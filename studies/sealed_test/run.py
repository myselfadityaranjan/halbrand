"""Runs the sealed test in PLAN.md through Harbor. Only --go spends money.

    python studies/sealed_test/run.py prepare DATA            # task folders and Harbor jobs
    python studies/sealed_test/run.py pilot DATA [--go]       # 6 tasks, 72 runs
    python studies/sealed_test/run.py gates DATA --billed USD --settings-seen
    python studies/sealed_test/run.py main DATA [--go]        # 80 tasks, up to 960 runs
    python studies/sealed_test/run.py status DATA
    python studies/sealed_test/run.py seal DATA               # checksums of the sealed logs

DATA is a folder outside the repository. Harbor reads the key from OPENROUTER_API_KEY. The key's own
credit limit, set on OpenRouter, is what caps the spending.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import urllib.request
from collections import Counter, defaultdict
from collections.abc import Iterator
from pathlib import Path
from typing import Any

HERE = Path(__file__).parent
HARBOR_VERSION = "0.32.0"
REPLIES = 45
EFFORT = "medium"
AT_ONCE = 8
AGENT_SECONDS = 3600
SEED = 2026

# Model -> (host, other endpoints of that host, USD per million tokens: input, cached, output)
MODELS: dict[str, tuple[str, list[str], tuple[float, float, float]]] = {
    "anthropic/claude-haiku-5.5": ("anthropic", [], (0.10, 0.01, 0.50)),
    "openai/gpt-5.6-luna": ("openai", [], (0.20, 0.02, 1.20)),
    "qwen/qwen3.8-flash": ("alibaba", ["alibaba/us-east-1"], (0.15, 0.016, 0.47)),
    "z-ai/glm-5.3-flash": (
        "fireworks",
        ["fireworks/spot", "fireworks/us"],
        (0.15, 0.03, 0.50),
    ),
}
DROPPED_IF_TOO_DEAR = "openai/gpt-5.6-luna"
HARNESSES = {"mini-swe-agent": "3.1.0", "openhands-sdk": "1.73.1", "opencode-v2": "2.6.7"}

# The images start with conda's own Python first, which lacks the packages of the project. A login
# shell repairs that, but not every harness opens one, so the project's Python goes first for all.
PROJECT_BIN = "/opt/conda/envs/testbed/bin"
IMAGE_PATH = (
    f"/opt/conda/bin:{PROJECT_BIN}:/opt/conda/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:"
    "/usr/bin:/sbin:/bin:/lib/jvm/java-17-openjdk-amd64/bin"
)

# The gates of the pilot.
MIN_READABLE, MAX_OTHER, MIN_CACHED = 0.90, 0.10, 0.70
RESERVE, MOST_CREDIT = 1.25, 80.0

# Harbor's errors that come from the container or the API, never from what the agent did.
RETRIED = [
    "AgentSetupTimeoutError",
    "ApiConnectionClosedError",
    "ApiConnectionError",
    "ApiError",
    "ApiInternalServerError",
    "ApiOverloadedError",
    "ApiRateLimitError",
    "ApiResponseStalledError",
    "EnvironmentStartTimeoutError",
    "HealthcheckError",
    "MemoryLimitExceededError",
    "NetworkConnectionError",
    "SandboxBuildFailedError",
    "SandboxLikelyOutOfMemoryError",
    "UnknownApiError",
]
# Something outside the run stopped it: no credit, a wrong key or setting, or Ctrl-C.
MADE_AGAIN = [
    "AgentAuthenticationError",
    "ApiProviderResourceNotFoundError",
    "ApiUsageLimitError",
    "CancelledError",
    "ModelNotFoundError",
    "UnsupportedModelParametersError",
]


def request_body(model: str) -> dict[str, Any]:
    """What every request must carry: one host, its normal service, and the same effort."""
    host, others, _ = MODELS[model]
    return {
        "provider": {"only": [host], "ignore": others, "allow_fallbacks": False},
        "service_tier": "default",
        "reasoning": {"effort": EFFORT},
    }


def agent(harness: str, model: str, data: Path) -> dict[str, Any]:
    """One harness and model, as Harbor's job file wants it."""
    body = request_body(model)
    options: dict[str, Any] = {"version": HARNESSES[harness]}
    if harness == "mini-swe-agent":
        options["config_file"] = str(_mini_config(model, data))
    elif harness == "openhands-sdk":
        # Its own default is high effort, so it has to be set here too.
        options |= {"max_iterations": REPLIES, "reasoning_effort": EFFORT}
        options["config"] = {"litellm_extra_body": body}
    else:
        options["disable_web_search"] = True
        options["opencode_config"] = {
            "agents": {"build": {"steps": REPLIES}, "title": {"disabled": True}},
            "providers": {"openrouter": {"models": {model: {"body": body}}}},
        }
    return {"name": harness, "model_name": f"openrouter/{model}", "kwargs": options}


def _mini_config(model: str, data: Path) -> Path:
    return data / "mini" / f"{model.replace('/', '_')}.yaml"


def job(task: str, group: str, models: list[str], data: Path) -> dict[str, Any]:
    """All runs of one task, made together and in shuffled order."""
    agents = [agent(h, m, data) for h in HARNESSES for m in models]
    random.Random(f"{SEED}:{task}").shuffle(agents)
    return {
        "job_name": task,
        "jobs_dir": str(data / "runs" / group),
        "n_concurrent_trials": AT_ONCE,
        "atif_versions": ["1"],
        "retry": {"max_retries": 2, "include_exceptions": RETRIED},
        "environment": {"type": "docker"},
        "verifier": {"disable": True},
        "agents": agents,
        "tasks": [{"path": str(data / "tasks" / task)}],
    }


def task_list() -> dict[str, Any]:
    return json.loads((HERE / "tasks.json").read_text())


def write_tasks(data: Path, statements: dict[str, str]) -> None:
    """Writes the Harbor folder of every task, after checking that its text has not changed."""
    for task in (t for group in task_list()["groups"].values() for t in group):
        statement = statements[task["task"]]
        if hashlib.sha256(statement.encode()).hexdigest() != task["statement_sha256"]:
            raise SystemExit(f"the text of {task['task']} is not the one the list was made from")
        folder = data / "tasks" / task["task"]
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "instruction.md").write_text(statement, encoding="utf-8")
        (folder / "task.toml").write_text(
            f"""schema_version = "1.4"

[agent]
timeout_sec = {AGENT_SECONDS}

[environment]
docker_image = "{task["image"]}"
workdir = "/testbed"

[environment.env]
PATH = "{":".join(dict.fromkeys([PROJECT_BIN, *IMAGE_PATH.split(":")]))}"
"""
        )


def prepare(data: Path) -> None:
    import pyarrow.parquet as pq

    source = task_list()["source"]
    name = f"{source['split']}-00000-of-00001.parquet"
    url = f"https://huggingface.co/datasets/{source['dataset']}/resolve/{source['revision']}/data/"
    data.mkdir(parents=True, exist_ok=True)
    if not (data / name).exists():
        with urllib.request.urlopen(url + name, timeout=120) as answer:
            (data / name).write_bytes(answer.read())
    table = pq.read_table(data / name, columns=["instance_id", "problem_statement"])
    write_tasks(data, {r["instance_id"]: r["problem_statement"] for r in table.to_pylist()})
    for model in MODELS:
        # YAML can hold plain JSON.
        config = {
            "agent": {"step_limit": REPLIES},
            "model": {"model_kwargs": {"extra_body": request_body(model)}},
        }
        path = _mini_config(model, data)
        path.parent.mkdir(exist_ok=True)
        path.write_text(json.dumps(config, indent=1))
    print(f"Wrote {len(list((data / 'tasks').iterdir()))} task folders to {data / 'tasks'}")


def start(data: Path, groups: list[str], models: list[str], go: bool) -> None:
    """Runs what is not done yet, one task at a time. Can be stopped and started again."""
    jobs = [(t["task"], g) for g in groups for t in task_list()["groups"][g]]
    random.Random(SEED).shuffle(jobs)
    todo = [(t, g) for t, g in jobs if not _finished(data / "runs" / g / t)]
    runs = len(models) * len(HARNESSES)
    print(f"{len(todo)} of {len(jobs)} tasks to do, {runs} runs each, {len(todo) * runs} in all")
    if not go:
        print("Nothing was started. Add --go to start, which spends money.")
        return
    _ready(data)
    images = {t["task"]: t["image"] for found in task_list()["groups"].values() for t in found}
    for task, group in todo:
        check_image(images[task])
        folder = data / "runs" / group / task
        if folder.exists():
            command = ["harbor", "job", "resume", "--job-path", str(folder)]
            command += [word for e in MADE_AGAIN for word in ("--filter-error-type", e)]
        else:
            path = data / "jobs" / f"{task}.json"
            path.parent.mkdir(exist_ok=True)
            path.write_text(json.dumps(job(task, group, models, data), indent=1))
            command = ["harbor", "run", "--config", str(path)]
        # Harbor reports how it is used to its makers unless told not to.
        subprocess.run(command, check=True, env={**os.environ, "HARBOR_TELEMETRY": "off"})
        errors = Counter(map(_error, results(folder)))
        if stopped := {e: errors[e] for e in MADE_AGAIN if errors[e]}:
            raise SystemExit(
                f"Stopped in {task}: {stopped}. Fix the cause and start again. Only these runs "
                "will be made again."
            )
        if not set(errors) - set(RETRIED):
            raise SystemExit(
                f"Stopped: no run of {task} worked ({dict(errors)}). Look into it before going on. "
                f"To try the task again, move {folder} away. If its container cannot start at all, "
                "PLAN.md allows a spare task instead."
            )


def check_image(image: str) -> None:
    """Downloads an image if it is missing, and makes sure that it starts as the others do."""
    show = ["docker", "image", "inspect", "--format", "{{json .Config.Env}}", image]
    found = subprocess.run(show, capture_output=True, text=True)
    if found.returncode:
        subprocess.run(["docker", "pull", "--platform", "linux/amd64", image], check=True)
        found = subprocess.run(show, capture_output=True, text=True, check=True)
    if f"PATH={IMAGE_PATH}" not in json.loads(found.stdout):
        raise SystemExit(f"{image} has another PATH than the images this test was set up for")


def _finished(folder: Path) -> bool:
    """Whether every run of a task was made, except those that were stopped from outside."""
    path = folder / "result.json"
    if not path.exists() or json.loads(path.read_text())["finished_at"] is None:
        return False
    return not set(MADE_AGAIN) & set(map(_error, results(folder)))


def _ready(data: Path) -> None:
    if not os.environ.get("OPENROUTER_API_KEY"):
        raise SystemExit("OPENROUTER_API_KEY is not set")
    if not (data / "tasks").exists():
        raise SystemExit("run `prepare` first")
    for tool in ("harbor", "docker"):
        if shutil.which(tool) is None:
            raise SystemExit(f"{tool} is not installed")
    found = subprocess.run(["harbor", "--version"], capture_output=True, text=True).stdout
    if HARBOR_VERSION not in found:
        raise SystemExit(f"this test needs Harbor {HARBOR_VERSION}, not {found.strip()}")


def results(folder: Path) -> Iterator[dict[str, Any]]:
    """Harbor's summary of each run: who ran, how it ended, tokens. Never what the agent did."""
    for path in sorted(folder.rglob("result.json")):
        result = json.loads(path.read_text())
        if "trial_name" in result:
            yield result


def _error(result: dict[str, Any]) -> str | None:
    return (result.get("exception_info") or {}).get("exception_type")


def _who(result: dict[str, Any]) -> tuple[str, str]:
    return result["agent_info"]["name"], result["agent_info"]["model_info"]["name"]


def tokens(result: dict[str, Any]) -> tuple[int, int, int]:
    """Input tokens, how many of them were cached, and output tokens."""
    used = result.get("agent_result") or {}
    counts = [used.get(k) or 0 for k in ("n_input_tokens", "n_cache_tokens", "n_output_tokens")]
    return counts[0], counts[1], counts[2]


def list_price(result: dict[str, Any]) -> float:
    """What a run cost at list prices. It leaves out cache writes, which only the bill has."""
    whole, cached, output = tokens(result)
    price = MODELS[_who(result)[1]][2]
    return ((whole - cached) * price[0] + cached * price[1] + output * price[2]) / 1e6


def summary(folder: Path) -> list[dict[str, Any]]:
    """One row per harness and model, from Harbor's summaries only."""
    found = defaultdict(list)
    for result in results(folder):
        found[_who(result)].append(result)
    rows = []
    for (harness, model), runs in sorted(found.items()):
        whole, cached = (sum(tokens(r)[i] for r in runs) for i in (0, 1))
        rows.append(
            {
                "harness": harness,
                "model": model,
                "runs": len(runs),
                "errors": dict(Counter(e for r in runs if (e := _error(r)))),
                "cached": cached / whole if whole else 0.0,
                "list_price": sum(map(list_price, runs)),
            }
        )
    return rows


def forecast(billed: float, rows: list[dict[str, Any]], tasks: int) -> dict[str, float]:
    """Credit needed for the main test, with all models and without the one that may be dropped."""
    runs = sum(r["runs"] for r in rows)
    kept = [r for r in rows if r["model"] != DROPPED_IF_TOO_DEAR]
    share = sum(r["list_price"] for r in kept) / sum(r["list_price"] for r in rows)
    every = tasks * len(HARNESSES)
    return {
        "all": billed / runs * every * len(MODELS) * RESERVE,
        "without_dropped": billed
        * share
        / sum(r["runs"] for r in kept)
        * every
        * (len(MODELS) - 1)
        * RESERVE,
    }


def judge_pilot(
    rows: list[dict[str, Any]], needed: dict[str, float], settings_seen: bool
) -> dict[str, Any]:
    """Applies the gates. Each row also has `readable` and `other`, from the pilot's logs."""
    failed = []
    if len(rows) < len(HARNESSES) * len(MODELS):
        failed.append("some combinations of harness and model have no runs")
    for r in rows:
        name = f"{r['harness']} with {r['model']}"
        if r["readable"] < MIN_READABLE:
            failed.append(f"{name}: only {r['readable']:.0%} of runs gave a readable log")
        if r["other"] >= MAX_OTHER:
            failed.append(f"{name}: {r['other']:.0%} of actions are `other`")
        if r["cached"] < MIN_CACHED:
            failed.append(f"{name}: only {r['cached']:.0%} of input was cached")
    if not settings_seen:
        failed.append("nobody has checked the hosts, the reasoning effort and the limit notices")
    models = list(MODELS)
    credit = needed["all"]
    if credit > MOST_CREDIT:
        models.remove(DROPPED_IF_TOO_DEAR)
        credit = needed["without_dropped"]
    if credit > MOST_CREDIT:
        failed.append(f"the forecast is ${credit:.2f}, over ${MOST_CREDIT:.0f}")
    return {"passed": not failed, "failed": failed, "models": models, "credit": round(credit, 2)}


def gates(data: Path, billed: float, settings_seen: bool) -> None:
    from halbrand.adapters import import_traces
    from halbrand.storage import RunBundle

    folder = data / "runs" / "pilot"
    rows = summary(folder)
    with tempfile.TemporaryDirectory() as scratch:
        study = Path(scratch) / "pilot.hb"
        report = import_traces(folder, study, layout="harbor")
        bundle = RunBundle(study)
        ran_in = {row["trial_id"]: row["runner"] for row in bundle.read_context()}
        ran = {row["trial_id"]: row["target"] for row in bundle.read_labels()}
        kinds: dict[tuple[str, str], Counter[str]] = defaultdict(Counter)
        for event in bundle.read_observations():
            trial = event["trial_id"]
            kinds[ran_in[trial], ran[trial]][event["event_kind"]] += 1
    read = {(r["runner"], r["agent"]): r["traces"] for r in report["runs"]}
    for row in rows:
        seen = kinds[row["harness"], row["model"]]
        row["readable"] = read[row["harness"], row["model"]] / len(task_list()["groups"]["pilot"])
        row["other"] = seen["other"] / seen.total() if seen else 1.0
    needed = forecast(billed, rows, sum(len(task_list()["groups"][g]) for g in MAIN))
    verdict = judge_pilot(rows, needed, settings_seen)
    out = {"billed": billed, "forecast": needed, **verdict, "combinations": rows}
    (HERE / "pilot.json").write_text(json.dumps(out, indent=1) + "\n")
    print(json.dumps(out, indent=1))


MAIN = ("development", "sealed")


def seal(data: Path) -> None:
    """Commits to the sealed logs before anyone reads them."""
    groups = task_list()["groups"]
    folders = [data / "runs" / group / t["task"] for group in MAIN for t in groups[group]]
    if left := sum(not _finished(folder) for folder in folders):
        raise SystemExit(f"{left} of {len(folders)} tasks are not finished yet")
    sums = checksums(data / "runs" / "sealed")
    (HERE / "sealed_sums.json").write_text(json.dumps(sums, indent=1) + "\n")
    print(f"Wrote the checksums of {len(sums)} files. Commit sealed_sums.json now.")


def checksums(folder: Path) -> dict[str, str]:
    return {
        path.relative_to(folder).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted(folder.rglob("*.json"))
        if path.name in ("result.json", "trajectory.json")
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("prepare", "pilot", "gates", "main", "status", "seal"):
        command = commands.add_parser(name)
        command.add_argument("data", type=Path)
        if name in ("pilot", "main"):
            command.add_argument("--go", action="store_true", help="Start. This spends money.")
        if name == "gates":
            command.add_argument("--billed", type=float, required=True, metavar="USD")
            command.add_argument(
                "--settings-seen",
                action="store_true",
                help="OpenRouter's activity page showed the right host and reasoning effort for "
                "every model, and no log mentions a step limit before reply 45.",
            )
    args = parser.parse_args()
    data = args.data.expanduser().resolve()
    if HERE.parent.parent in data.parents:
        sys.exit("DATA must be outside the repository")
    if args.command == "prepare":
        prepare(data)
    elif args.command == "pilot":
        start(data, ["pilot"], list(MODELS), args.go)
    elif args.command == "gates":
        gates(data, args.billed, args.settings_seen)
    elif args.command == "seal":
        seal(data)
    elif args.command == "status":
        for group in ("pilot", *MAIN):
            for r in summary(data / "runs" / group):
                print(
                    f"{group:12} {r['harness']:15} {r['model']:27} {r['runs']:3} runs  "
                    f"{r['cached']:4.0%} cached  ${r['list_price']:.2f}  {r['errors'] or ''}"
                )
    else:
        path = HERE / "pilot.json"
        pilot = json.loads(path.read_text()) if path.exists() else {"passed": False}
        if not pilot["passed"]:
            sys.exit("the pilot has not passed its gates, so the main test cannot start")
        start(data, list(MAIN), pilot["models"], args.go)


if __name__ == "__main__":
    main()
