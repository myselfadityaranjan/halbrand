"""Tries every step after the runs on the old traces, before any money is spent.

    python studies/sealed_test/rehearse.py ~/halbrand-data/swe-bench SCRATCH

Writes the traces of the first study as if Harbor had made them, then runs the pilot's gates and
both halves of the analysis on them. The names of the new models stand in for the old ones, and the
token counts are made up, so nothing here says anything about the new models.

The third harness is not real either: it is the OpenHands runs again, in OpenCode's words. So the
right answers for it are known. Between those two the drop must be zero, and the check must not say
YES.
"""

from __future__ import annotations

import hashlib
import itertools
import json
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from typing import Any

import run

# Last, because that folder has an analyse.py too.
sys.path.append(str(run.HERE.parent / "swe_bench_harness"))

from analyse import as_table, develop, open_sealed
from build import MODELS

from halbrand.adapters import harbor, mini_swe_agent, openhands
from halbrand.adapters.traces import _BASH_BLOCK, _arguments, _openhands_calls, _text

NAMES = dict(zip(MODELS, run.MODELS, strict=True))
GROUPS = ("pilot", *run.MAIN)
SAME = ("opencode-v2", "openhands-sdk")
_EDITS = {"view": "read", "create": "write", "str_replace": "edit", "insert": "edit"}
Call = tuple[str, dict[str, Any]]


def calls(source: str, trace: Any) -> list[Call]:
    if source == "mini":
        said = [_text(m) for m in trace["messages"] if m.get("role") == "assistant"]
        replies = map(_BASH_BLOCK.findall, said)
        return [("bash", {"command": blocks[0]}) for blocks in replies if len(blocks) == 1]
    found = [call for entry in trace for call in _openhands_calls(entry)]
    return [(call["function"]["name"], _arguments(call)) for call in found]


def renamed(harness: str, call: Call) -> Call:
    """An OpenHands call as the new harness would have written it."""
    name, arguments = call
    if name == "execute_bash":
        return ("shell" if harness == "opencode-v2" else "terminal"), arguments
    if name == "str_replace_editor" and harness == "opencode-v2":
        return _EDITS.get(arguments.get("command", ""), "edit"), {}
    if name == "think" and harness == "opencode-v2":
        return "todowrite", {}
    return ("file_editor" if name == "str_replace_editor" else name), arguments


def write_run(job: tuple[Path, str, str, Path]) -> str | None:
    """Writes one run as a Harbor trial, and says so if its actions came out differently."""
    path, harness, model, folder = job
    source = path.parts[-3]
    trace = json.loads(path.read_text(encoding="utf-8")) if path.exists() else None
    folder.mkdir(parents=True)
    result: dict[str, Any] = {
        "trial_name": folder.name,
        "task_name": path.stem,
        "agent_info": {
            "name": harness,
            "version": run.HARNESSES[harness],
            "model_info": {"name": model, "provider": "openrouter"},
        },
        "agent_result": {"n_input_tokens": 1000, "n_cache_tokens": 900, "n_output_tokens": 50},
        "exception_info": None,
    }
    if trace is None:
        error = {"exception_type": "ApiError", "policy": {"has_valid_reward": False}}
        result["exception_info"] = error
    (folder / "result.json").write_text(json.dumps(result))
    if trace is None:
        return None
    made = calls(source, trace)
    if source != "mini":
        made = [renamed(harness, call) for call in made]
    steps = [
        {
            "step_id": n,
            "source": "agent",
            "message": "",
            "tool_calls": [{"tool_call_id": str(n), "function_name": f, "arguments": a}],
        }
        for n, (f, a) in enumerate(made, 1)
    ]
    log = {"schema_version": "ATIF-v1.7", "agent": {"name": harness}, "steps": steps}
    (folder / "agent").mkdir()
    (folder / "agent" / "trajectory.json").write_text(json.dumps(log))
    before = (mini_swe_agent if source == "mini" else openhands)(trace).shared
    return None if harbor(log).shared == before else f"{harness} {model} {path.stem}"


def main() -> None:
    traces, scratch = (Path(p).expanduser().resolve() for p in sys.argv[1:3])
    tasks = sorted(
        {p.stem for p in (traces / "openhands" / MODELS[0]).glob("*__*-*.json")},
        key=lambda t: hashlib.sha256(f"rehearsal:{t}".encode()).hexdigest(),
    )
    sizes = [len(run.task_list()["groups"][g]) for g in GROUPS]
    starts = [0, *itertools.accumulate(sizes)]
    jobs = []
    for group, start, size in zip(GROUPS, starts, sizes, strict=False):
        for task, model, harness in itertools.product(
            tasks[start : start + size], MODELS, run.HARNESSES
        ):
            source = "mini" if harness == "mini-swe-agent" else "openhands"
            folder = scratch / "runs" / group / task / f"{harness}-{model}"
            jobs.append((traces / source / model / f"{task}.json", harness, NAMES[model], folder))
    for folder in {job[3].parent for job in jobs}:
        folder.mkdir(parents=True)
        (folder / "result.json").write_text(json.dumps({"finished_at": "2026-12-29"}))
    with ProcessPoolExecutor() as pool:
        changed = [c for c in pool.map(write_run, jobs, chunksize=8) if c]
    assert not changed, f"these runs were read differently as Harbor logs: {changed[:5]}"
    print(f"{len(jobs)} runs read the same as Harbor logs")

    used = {
        group: [{"task": t} for t in tasks[start : start + size]]
        for group, start, size in zip(GROUPS, starts, sizes, strict=False)
    }
    (scratch / "tasks.json").write_text(json.dumps({"groups": used}))
    run.HERE = scratch
    run.gates(scratch, billed=3.66, settings_seen=True)
    run.seal(scratch)
    develop(scratch, scratch, rehearsal=True)
    found = open_sealed(scratch, scratch, rehearsal=True)
    rows = found.pop("rows")
    print(as_table(rows))
    print(json.dumps(found, indent=1))
    twins = [r for r in rows if tuple(r["harnesses"]) == SAME]
    assert len(twins) == 6 and all(r["drop"] == 0 for r in twins), "the twin harness differs"
    assert all(r["check"] != "YES" for r in twins), "the check blames a harness that is the same"
    print("The twin harness gave the answers it must give.")
    stand_ins = ", ".join(f"{new} = {old}" for old, new in NAMES.items())
    print(f"The names above stand in for: {stand_ins}")


if __name__ == "__main__":
    main()
