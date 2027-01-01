"""The sealed test follows its plan: its rules, its spending guards and its seal."""

from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path
from typing import Any

import numpy as np
import pytest

STUDY = Path(__file__).parent.parent / "studies" / "sealed_test"
if not STUDY.exists():
    pytest.skip("the studies are not installed with the package", allow_module_level=True)
sys.path.insert(0, str(STUDY))

import analyse  # noqa: E402
import run  # noqa: E402
import tasks  # noqa: E402

GROUPS = json.loads((STUDY / "tasks.json").read_text())["groups"]


def test_the_task_list_follows_the_rule() -> None:
    assert [len(GROUPS[g]) for g in ("pilot", "development", "sealed")] == [6, 40, 40]
    order = [t["project"] for g in ("pilot", "development", "sealed", "spare") for t in GROUPS[g]]
    assert order == sorted(order, key=lambda p: tasks.sha256(f"sealed-test:{p}"))
    assert not set(order) & set(tasks.SEEN)
    projects = [{t["project"] for t in found} for found in GROUPS.values()]
    assert sum(map(len, projects)) == len(set().union(*projects)), "a project is in two groups"
    assert all("@sha256:" in t["image"] for found in GROUPS.values() for t in found)


def test_a_project_is_never_split_between_groups(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(tasks, "SIZES", {"pilot": 1, "development": 2, "sealed": 2})
    made = [{"task": f"{p}-{n}", "project": p} for p in "abcdef" for n in range(3)]
    made.append({"task": "seen", "project": "django/django"})
    groups = tasks.choose(made)
    assert [len(g) for g in groups.values()] == [1, 2, 2, 9]
    projects = [{t["project"] for t in g} for g in groups.values()]
    assert sum(map(len, projects)) == 6


def test_every_run_has_one_host_the_same_effort_and_a_limit(tmp_path: Path) -> None:
    job = run.job("t1", "sealed", list(run.MODELS), tmp_path)
    assert len({(a["name"], a["model_name"]) for a in job["agents"]}) == 12
    assert job["verifier"]["disable"] and job["atif_versions"] == ["1"]
    assert "sealed" in job["jobs_dir"]
    for model, (host, _, _) in run.MODELS.items():
        body = run.request_body(model)
        assert body["provider"]["only"] == [host]
        assert body["provider"]["allow_fallbacks"] is False
        assert body["service_tier"] == "default" and body["reasoning"] == {"effort": "medium"}
        kwargs = {a["name"]: a["kwargs"] for a in job["agents"] if a["model_name"].endswith(model)}
        assert kwargs["openhands-sdk"]["config"]["litellm_extra_body"] == body
        assert kwargs["openhands-sdk"]["max_iterations"] == 45
        config = kwargs["opencode-v2"]["opencode_config"]
        assert config["providers"]["openrouter"]["models"][model]["body"] == body
        assert config["agents"]["build"]["steps"] == 45


def test_mini_swe_agent_is_told_what_it_cannot_look_up(tmp_path: Path) -> None:
    """It stops after the first reply of a model whose context window it does not know."""
    for model in run.MODELS:
        config = run.mini_config(model)
        assert config["agent"] == {"step_limit": 45}
        assert config["model"]["context_window"] == 1_000_000
        assert config["model"]["model_kwargs"] == {"extra_body": run.request_body(model)}


def test_qwen_is_cached_in_every_harness(tmp_path: Path) -> None:
    """Alibaba only caches what is marked. OpenCode marks it by itself; the other two do not, and
    LiteLLM removes their marks on its own OpenRouter route."""
    for model in run.MODELS:
        marked = model == "qwen/qwen3.8-flash"
        assert ("set_cache_control" in run.mini_config(model)["model"]) == marked
        for harness in run.HARNESSES:
            agent = run.agent(harness, model, tmp_path)
            plain = marked and harness != "opencode-v2"
            assert agent.get("model_api_format") == ("openai_chat_completions" if plain else None)
            # Without the address, this route would send the key to OpenAI.
            assert agent.get("base_url") == ("https://openrouter.ai/api/v1" if plain else None)
        config = run.agent("openhands-sdk", model, tmp_path)["kwargs"]["config"]
        assert config.get("capability_overrides", {}) == (
            {"supports_prompt_cache": True} if marked else {}
        )


def test_an_arm_computer_runs_the_arm_build_of_opencode(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """Its Intel build crashes when it is emulated."""
    models = list(run.MODELS)
    assert "mounts" not in run.job("t1", "pilot", models, tmp_path)["environment"]
    (tmp_path / run.ARM_BUILD).mkdir()
    mounts = run.job("t1", "pilot", models, tmp_path)["environment"]["mounts"]
    assert all(m["read_only"] and m["source"].startswith(str(tmp_path)) for m in mounts)
    assert "/usr/local/bin/opencode" in {m["target"] for m in mounts}

    (tmp_path / run.ARM_BUILD).rmdir()
    (tmp_path / "tasks").mkdir()
    monkeypatch.setenv("OPENROUTER_API_KEY", "none")
    monkeypatch.setattr(run, "ON_ARM", True)
    with pytest.raises(SystemExit, match="run `prepare`"):
        run._ready(tmp_path)


def test_a_changed_task_text_is_refused(tmp_path: Path) -> None:
    texts = {t["task"]: "another text" for found in GROUPS.values() for t in found}
    with pytest.raises(SystemExit, match="is not the one"):
        run.write_tasks(tmp_path, texts)


def test_every_harness_finds_the_python_of_the_project(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """The images put another Python first, and only some harnesses open a shell that fixes it."""
    text = "a task"
    one = {"task": "t1", "image": "i@sha256:1", "statement_sha256": tasks.sha256(text)}
    monkeypatch.setattr(run, "task_list", lambda: {"groups": {"pilot": [one]}})
    run.write_tasks(tmp_path, {"t1": text})
    task = tomllib.loads((tmp_path / "tasks" / "t1" / "task.toml").read_text())
    path = task["environment"]["env"]["PATH"].split(":")
    assert path[0] == "/opt/conda/envs/testbed/bin"
    assert set(path) == set(run.IMAGE_PATH.split(":"))


@pytest.mark.parametrize("found", [run.IMAGE_PATH, "/usr/bin"])
def test_an_image_that_is_set_up_differently_is_refused(
    monkeypatch: pytest.MonkeyPatch, found: str
) -> None:
    def docker(command: list[str], **options: Any) -> Any:
        assert command[0] == "docker" and command[-1] == "i@sha256:1"
        shown = json.dumps(["LANG=C", f"PATH={found}"])
        return subprocess.CompletedProcess(command, 0, stdout=shown)

    monkeypatch.setattr(subprocess, "run", docker)
    if found == run.IMAGE_PATH:
        run.check_image("i@sha256:1")
    else:
        with pytest.raises(SystemExit, match="PATH"):
            run.check_image("i@sha256:1")


def refuse(*args: Any, **kwargs: Any) -> None:
    raise AssertionError("a command was started")


def test_nothing_starts_without_go(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.setattr(subprocess, "run", refuse)
    run.start(tmp_path, ["pilot"], list(run.MODELS), go=False)
    shown = capsys.readouterr().out
    assert "6 of 6 tasks to do, 12 runs each, 72 in all" in shown and "Nothing was started" in shown


def test_the_main_test_needs_a_passed_pilot(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(run, "HERE", tmp_path / "a" / "b" / "c")
    monkeypatch.setattr(sys, "argv", ["run.py", "main", str(tmp_path / "data"), "--go"])
    with pytest.raises(SystemExit, match="pilot has not passed"):
        run.main()


CRASH = "NonZeroAgentExitCodeError"
NO_CREDIT = f"{CRASH}: litellm.APIError: This request requires more credits, or fewer max_tokens."


def finish(data: Path, group: str, task: str, errors: list[str | None]) -> None:
    folder = data / "runs" / group / task
    for n, error in enumerate(errors):
        (folder / str(n)).mkdir(parents=True, exist_ok=True)
        kind, _, message = (error or "").partition(": ")
        result = {
            "trial_name": str(n),
            "task_name": task,
            "agent_info": {
                "name": list(run.HARNESSES)[n * 3 // len(errors)],
                "model_info": {"name": list(run.MODELS)[n % 4]},
            },
            "exception_info": error and {"exception_type": kind, "exception_message": message},
        }
        (folder / str(n) / "result.json").write_text(json.dumps(result))
    (folder / "result.json").write_text(json.dumps({"finished_at": "2027-01-01"}))


@pytest.mark.parametrize(
    ("errors", "stopped_by"),
    [
        ([None] * 11 + ["ApiError"], None),
        ([None] * 11 + ["ApiUsageLimitError"], "Stopped in .*ApiUsageLimitError"),
        (["AgentAuthenticationError"] * 12, "Stopped in .*AgentAuthenticationError"),
        (["EnvironmentStartTimeoutError"] * 12, "no run of .* worked"),
        # The agents report an empty account as an ordinary crash.
        ([None] * 11 + [NO_CREDIT], "Stopped in .*ApiUsageLimitError"),
        ([None] * 9 + [CRASH] * 3, None),
        ([None] * 8 + [CRASH] * 4, "no run of opencode-v2 worked"),
    ],
)
def test_spending_stops_when_runs_cannot_work(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, errors: list[str | None], stopped_by: str
) -> None:
    started: list[list[str]] = []
    kept: list[int] = []

    def harbor(command: list[str], **options: Any) -> None:
        assert options["env"]["HARBOR_TELEMETRY"] == "off"
        started.append(command)
        path = Path(command[-1]) if "--config" in command else Path(command[4])
        task = path.stem if "--config" in command else path.name
        if "resume" in command:
            kept.append(len(list(path.glob("*/result.json"))))
        finish(tmp_path, "pilot", task, errors if len(started) == 1 else [None] * 12)

    monkeypatch.setattr(run, "_ready", lambda data: None)
    monkeypatch.setattr(run, "check_image", lambda image: None)
    monkeypatch.setattr(subprocess, "run", harbor)
    if stopped_by:
        with pytest.raises(SystemExit, match=stopped_by):
            run.start(tmp_path, ["pilot"], list(run.MODELS), go=True)
        assert len(started) == 1
        run.start(tmp_path, ["pilot"], list(run.MODELS), go=True)
        # Runs that something outside stopped are made again; the others are left alone.
        resumed = [c for c in started if "resume" in c]
        assert len(resumed) == ("Stopped in" in stopped_by)
        assert kept == ([errors.count(None)] if resumed else [])
    else:
        run.start(tmp_path, ["pilot"], list(run.MODELS), go=True)
        assert len(started) == 6


def pilot_rows(**changed: float) -> list[dict[str, Any]]:
    good = {"runs": 6, "readable": 1.0, "other": 0.02, "cached": 0.9, "list_price": 0.3}
    rows = [{"harness": h, "model": m, **good} for h in run.HARNESSES for m in run.MODELS]
    rows[0] |= changed
    return rows


def test_the_forecast_is_the_bill_scaled_up() -> None:
    needed = run.forecast(3.60, pilot_rows(), 80)
    assert needed == pytest.approx({"all": 60.0, "without_dropped": 45.0})


def test_the_pilot_gates() -> None:
    fits = {"all": 60.0, "without_dropped": 45.0}
    assert run.judge_pilot(pilot_rows(), fits, True)["passed"]
    for bad in ({"readable": 5 / 6}, {"other": 0.10}, {"cached": 0.69}):
        verdict = run.judge_pilot(pilot_rows(**bad), fits, True)
        assert not verdict["passed"] and len(verdict["failed"]) == 1
    assert not run.judge_pilot(pilot_rows()[1:], fits, True)["passed"]
    assert not run.judge_pilot(pilot_rows(), fits, False)["passed"]
    dear = run.judge_pilot(pilot_rows(), {"all": 90.0, "without_dropped": 70.0}, True)
    assert dear["passed"] and dear["credit"] == 70.0 and len(dear["models"]) == 3
    too_dear = {"all": 130.0, "without_dropped": 81.0}
    assert not run.judge_pilot(pilot_rows(), too_dear, True)["passed"]


MATTERS, SMALL, OPEN = "harness matters", "no large effect", "open"


@pytest.mark.parametrize(
    ("answers", "effect", "check"),
    [
        ([("YES", MATTERS)] * 9 + [("NO", SMALL)] * 9, "real", "trusted"),
        ([("NO", SMALL)] * 15 + [("YES", MATTERS)] * 3, "did not repeat", "trusted"),
        ([("NO", SMALL)] * 14 + [("YES", MATTERS)] * 4, "mixed", "trusted"),
        ([("YES", MATTERS)] * 17 + [("NO", MATTERS)], "real", "trusted"),
        ([("YES", MATTERS)] * 16 + [("YES", SMALL)] * 2, "real", "loses the headline"),
        # Without enough answers, nothing is confirmed and nothing is refuted.
        ([("CAN'T TELL", MATTERS)] * 18, "real", "unconfirmed"),
        ([("NO", OPEN)] * 18, "mixed", "unconfirmed"),
        ([("CAN'T TELL", OPEN)] * 10 + [("NO", SMALL)] * 8, "mixed", "unconfirmed"),
    ],
)
def test_the_decision_rules(answers: list[tuple[str, str]], effect: str, check: str) -> None:
    found = analyse.judge([{"check": c, "sealed": s} for c, s in answers])
    assert (found["harness_effect"], found["check"]) == (effect, check)


def test_comparisons_without_runs_still_count() -> None:
    """A harness with no usable runs must not make the test easier to pass."""
    models, two = list(run.MODELS), ["mini-swe-agent", "openhands-sdk"]
    seen = [
        {"agents": [models[0], other], "harnesses": two, "answer": "yes"} for other in models[1:]
    ]
    alone = {"agents": models[:2], "harnesses": two[:1], "answer": "yes"}
    rows = analyse.planned([*seen, alone], models)
    assert len(rows) == 18 and len(analyse.planned(seen, models[1:])) == 9
    assert [r["check"] for r in rows].count("YES") == 3
    assert [r["check"] for r in rows].count("CAN'T TELL") == 15
    for row in rows:
        row["sealed"] = MATTERS if row["check"] == "YES" else OPEN
    found = analyse.judge(rows)
    assert (found["harness_effect"], found["check"]) == ("mixed", "unconfirmed")


def test_the_third_harness_rule() -> None:
    assert analyse.judge_third(0.2, 0.1, [0.01, 0.2])["answer"] == "carries over"
    assert analyse.judge_third(0.2, 0.1, [0.0, 0.2])["answer"] == "not enough"
    assert analyse.judge_third(0.2, 0.09, [0.01, 0.2])["answer"] == "not enough"
    assert analyse.judge_third(0.0, 0.1, [0.01, 0.2])["answer"] == "not answered"


def test_the_sealed_outcome() -> None:
    def says(*drops: tuple[float, float, float]) -> str:
        return analyse.outcome([{"drop": d, "interval": [low, high]} for d, low, high in drops])

    assert says((0.10, 0.01, 0.2)) == MATTERS
    assert says((0.05, 0.01, 0.09)) == SMALL
    assert says((0.12, -0.01, 0.2)) == says((0.05, 0.01, 0.1)) == OPEN
    # One cutoff is enough to matter, and all of them are needed to rule it out.
    assert says((0.0, -0.05, 0.05), (0.10, 0.01, 0.2)) == MATTERS
    assert says((0.0, -0.05, 0.05), (0.05, 0.01, 0.1)) == OPEN


def test_the_sealed_score_knows_what_carries_over() -> None:
    """A reads and B edits. The second harness makes both do much more of everything, which changes
    nothing between them. In the third it is the other way round."""
    rng = np.random.default_rng(1)

    def runs(prefix: str) -> analyse.Runs:
        return {
            (agent, harness, f"{prefix}{task}"): {
                cutoff: [rng.normal([sign, -sign], 1.0) * scale + more] for cutoff in (5, 10)
            }
            for agent, side in (("A", 1), ("B", -1))
            for harness, sign, scale, more in (
                ("X", side, 1, 0),
                ("Y", side, 9, 40),
                ("Z", -side, 1, 0),
            )
            for task in range(60)
        }

    development, sealed = runs("d"), runs("s")
    same = analyse.score_comparison(development, sealed, ("A", "B"), ("X", "Y"))
    turned = analyse.score_comparison(development, sealed, ("A", "B"), ("X", "Z"))
    assert same["drop"] < 0.05 and same["drops"][0]["within"] > 0.9
    assert (turned["sealed"], turned["drops"][1]["across"] < 0.1) == (MATTERS, True)


def test_a_second_run_of_a_task_is_refused(tmp_path: Path) -> None:
    """Otherwise a folder that was set aside for a second try could replace the real run."""
    call = {
        "tool_call_id": "1",
        "function_name": "bash",
        "arguments": {"command": "cat a.py"},
    }
    log = {
        "schema_version": "ATIF-v1.7",
        "agent": {"name": "mini-swe-agent", "version": "3"},
        "steps": [{"step_id": 1, "source": "agent", "message": "", "tool_calls": [call]}],
    }

    def write(name: str, model: str) -> None:
        folder = tmp_path / "runs" / "t1" / name
        (folder / "agent").mkdir(parents=True)
        info = {"name": "mini-swe-agent", "version": "3", "model_info": {"name": model}}
        result = {"trial_name": name, "task_name": "t1", "agent_info": info, "exception_info": None}
        (folder / "result.json").write_text(json.dumps(result))
        (folder / "agent" / "trajectory.json").write_text(json.dumps(log))

    def read(out: str) -> analyse.Runs:
        return analyse.read_runs(analyse.study(tmp_path / "runs", tmp_path / out))

    write("first", "m")
    write("other", "n")
    assert len(read("one.hb")) == 2
    write("second", "m")
    with pytest.raises(SystemExit, match="more than one run of t1 by m in mini-swe-agent"):
        read("two.hb")


def test_a_half_finished_test_cannot_be_sealed(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(run, "HERE", tmp_path)
    (tmp_path / "tasks.json").write_text(json.dumps({"groups": GROUPS}))
    tasks_of = [(group, t["task"]) for group in run.MAIN for t in GROUPS[group]]
    for group, task in tasks_of[:-1]:
        finish(tmp_path, group, task, [None])
    with pytest.raises(SystemExit, match="1 of 80 tasks"):
        run.seal(tmp_path)
    assert not (tmp_path / "sealed_sums.json").exists()
    finish(tmp_path, *tasks_of[-1], [None])
    run.seal(tmp_path)
    assert len(json.loads((tmp_path / "sealed_sums.json").read_text())) == 80


@pytest.mark.parametrize("step", ["gates", "seal", "develop"])
def test_a_folder_that_was_only_renamed_stops_every_step(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, step: str
) -> None:
    """The gates counted it as another task, and a sealed half with it could never be opened."""
    monkeypatch.setattr(run, "HERE", tmp_path)
    (tmp_path / "tasks.json").write_text(json.dumps({"groups": GROUPS}))
    for group in ("pilot", *run.MAIN):
        for task in GROUPS[group]:
            finish(tmp_path, group, task["task"], [None])
    group = {"gates": "pilot", "seal": "sealed", "develop": "development"}[step]
    first = GROUPS[group][0]["task"]
    runs = tmp_path / "runs" / group
    shutil.copytree(runs / first, runs / f"{first}-old")
    with pytest.raises(SystemExit, match=f"more than one run of {first} by .* Move the folder"):
        if step == "gates":
            run.gates(tmp_path, 1.0, True)
        elif step == "seal":
            run.seal(tmp_path)
        else:
            (tmp_path / "sealed_sums.json").write_text("{}")
            analyse.develop(tmp_path, tmp_path, rehearsal=True)
    assert step == "develop" or not (tmp_path / "sealed_sums.json").exists()


def test_the_check_answers_only_after_the_seal(tmp_path: Path) -> None:
    with pytest.raises(SystemExit, match=r"commit sealed_sums.json"):
        analyse.develop(tmp_path, tmp_path)


def test_the_sealed_half_opens_once_and_only_as_it_was_sealed(tmp_path: Path) -> None:
    out, data = tmp_path / "study", tmp_path / "data"
    out.mkdir()
    finish(data, "sealed", "t1", [None])
    with pytest.raises(SystemExit, match=r"commit development.json and sealed_sums.json"):
        analyse.open_sealed(data, out)
    (out / "development.json").write_text("[]")
    (out / "sealed_sums.json").write_text(json.dumps(run.checksums(data / "runs" / "sealed")))
    subprocess.run(["git", "init", "-q"], cwd=out, check=True)
    with pytest.raises(SystemExit, match="commit development.json"):
        analyse.open_sealed(data, out)
    finish(data, "sealed", "t1", ["ApiError"])
    with pytest.raises(SystemExit, match="not the ones"):
        analyse.open_sealed(data, out, rehearsal=True)
    (out / "results.json").write_text("{}")
    with pytest.raises(SystemExit, match="opened already"):
        analyse.open_sealed(data, out, rehearsal=True)


def test_boat_backend_refuses_to_spend_without_go(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    run.start(tmp_path, ["pilot"], list(run.MODELS), go=False, backend="boat")
    out = capsys.readouterr().out
    assert "boat.dev native Linux x86_64" in out
    assert "Nothing was started. Add --go" in out
