"""Builds a study from a folder of agent traces."""

from __future__ import annotations

import hashlib
import json
import re
from collections import Counter
from collections.abc import Iterable, Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from halbrand.adapters.traces import (
    SHARED_ACTIONS,
    Actions,
    harbor,
    is_harbor_log,
    mini_swe_agent,
    openhands,
    to_observations,
)
from halbrand.storage import RunBundle

LAYOUT = "{runner}/{agent}/{task}.json"
HARBOR = "harbor"
CUTOFFS = (5, 10, 20, 40)
_FIELDS = ("runner", "agent", "task")


def read_trace(data: Any) -> Actions | None:
    """Reads a trace in any supported format, or returns None if it is something else.

    Raises ValueError for a trace that does not say what the agent did.
    """
    is_log = isinstance(data, list) and all(isinstance(entry, dict) for entry in data)
    if is_harbor_log(data):
        read = harbor
    elif isinstance(data, dict) and isinstance(data.get("messages"), list):
        read = mini_swe_agent
    elif is_log and any("role" in entry or "action" in entry for entry in data):
        read = openhands
    else:
        return None
    try:
        actions = read(data)
    except (AttributeError, KeyError, TypeError) as problem:
        raise ValueError("it has an unexpected structure") from problem
    if not actions.requests:
        raise ValueError("no action in it was recognised, so its format may not be supported")
    return actions


def import_traces(
    folder: str | Path,
    out: str | Path,
    *,
    layout: str = LAYOUT,
    outsiders: Iterable[str] = (),
    cutoffs: Sequence[int] = CUTOFFS,
) -> dict[str, Any]:
    """Creates a study from every trace in `folder` and says what was found.

    `layout` tells where a file's path names the harness, the agent and the task. With "harbor", the
    folder holds Harbor jobs, and each trial's `result.json` names them instead. Each agent is
    expected on every task under each harness it was used with: a run without a usable trace stays
    in the study as failed. Agents in `outsiders` are used only to test for unknown agents.
    """
    folder = Path(folder)
    outsiders = set(outsiders)
    # Sorted by name, because paths sort differently on Windows.
    files = {p.relative_to(folder).as_posix(): p for p in folder.rglob("*") if p.is_file()}
    found = _Found()
    if layout == HARBOR:
        _read_harbor_jobs(files, found)
    else:
        _read_layout(files, _layout_pattern(layout), found)
    traces, unreadable, not_traces = found.traces, found.unreadable, found.not_traces
    if not any(traces.values()):
        raise ValueError(_nothing_found(folder, layout, unreadable))

    used_with = sorted({(runner, agent) for runner, agent, _ in traces})
    agents = sorted({agent for _, agent in used_with})
    if missing := sorted(outsiders - set(agents)):
        raise ValueError(f"no traces of outsider {', '.join(missing)}; found {', '.join(agents)}")
    candidates = [a for a in agents if a not in outsiders]
    if len(candidates) < 2:
        raise ValueError(
            f"a comparison needs at least two agents, but only {', '.join(candidates) or 'none'} "
            "was found besides the outsiders"
        )

    tasks = sorted({task for _, _, task in traces})
    trials = [(r, a, t, _identifier(f"{t}/{r}/{a}")) for t in tasks for r, a in used_with]
    bundle = RunBundle.init(out, _study_toml(candidates, cutoffs, bool(outsiders)))
    bundle.write_assignments(
        [
            {
                "trial_id": tid,
                "block_id": _identifier(task),
                "planned_role": "known" if agent in candidates else "outsider",
                "terminal_status": "completed" if traces.get((r, agent, task)) else "failed",
                "reason": None
                if traces.get((r, agent, task))
                else "unreadable_trace"
                if (r, agent, task) in traces
                else "no_trace",
            }
            for r, agent, task, tid in trials
        ]
    )
    bundle.write_observations(
        [
            event
            for r, agent, task, tid in trials
            if (actions := traces.get((r, agent, task)))
            for event in to_observations(tid, actions.shared)
        ]
    )
    bundle.write_context(
        [{"trial_id": tid, "task_lineage": task, "runner": r} for r, _, task, tid in trials]
    )
    bundle.write_labels(
        [{"trial_id": tid, "target": a, "source": "self_declared"} for _, a, _, tid in trials],
        allow_self_declared=True,
    )
    return {
        "bundle": str(out),
        "tasks": len(tasks),
        "runs": [
            {
                "runner": runner,
                "agent": agent,
                "traces": sum(bool(traces.get((runner, agent, t))) for t in tasks),
                "unreadable": sum(traces.get((runner, agent, t), 0) is None for t in tasks),
                "missing": sum((runner, agent, t) not in traces for t in tasks),
            }
            for runner, agent in used_with
        ],
        "unreadable": dict(sorted(unreadable.items())),
        "ignored_files": len(not_traces),
        "ignored_examples": not_traces[:5],
        "versions": {runner: sorted(seen) for runner, seen in sorted(found.versions.items())},
    }


_BROKEN = (json.JSONDecodeError, UnicodeDecodeError)
# Harbor's errors from grading, which starts after the agent has finished.
_GRADING_ERRORS = (
    "AddTestsDirError",
    "DownloadVerifierDirError",
    "RewardFileEmptyError",
    "RewardFileNotFoundError",
    "VerifierOutputParseError",
    "VerifierTimeoutError",
)


@dataclass
class _Found:
    """What a folder holds. A run whose trace cannot be used is there without actions."""

    traces: dict[tuple[str, str, str], Actions | None] = field(default_factory=dict)
    unreadable: Counter[str] = field(default_factory=Counter)
    not_traces: list[str] = field(default_factory=list)
    versions: dict[str, set[str]] = field(default_factory=dict)

    def failed(self, key: tuple[str, str, str], reason: str) -> None:
        self.unreadable[f"{key[0]}/{key[1]}: {reason}"] += 1
        self.traces[key] = None


def _read_layout(files: dict[str, Path], pattern: re.Pattern[str], found: _Found) -> None:
    for name, path in sorted(files.items()):
        where = pattern.fullmatch(name)
        if where is None:
            found.not_traces.append(name)
            continue
        key = (where["runner"], where["agent"], where["task"])
        try:
            actions = read_trace(_load(path))
        except ValueError as problem:
            # A damaged or locked file still stands for a run, which counts as failed.
            found.failed(key, str(problem))
            continue
        if actions is None:
            found.not_traces.append(name)
        else:
            found.traces[key] = actions


def _read_harbor_jobs(files: dict[str, Path], found: _Found) -> None:
    for name, path in sorted(files.items()):
        if path.name != "result.json":
            continue
        try:
            result = _load(path)
            # A job has a result.json of its own, which names no trial.
            if "trial_name" not in result:
                continue
            ran = result["agent_info"]
            model = (ran.get("model_info") or {}).get("name") or "unknown"
            key = (ran["name"], model, result["task_name"])
        except (KeyError, TypeError, ValueError):
            found.not_traces.append(name)  # Nothing says which run this was.
            continue
        if key in found.traces:
            raise ValueError(
                f"there are two runs of {key[2]} by {key[1]} in {key[0]}, and {name} is the "
                "second; keep one run of each task"
            )
        found.versions.setdefault(key[0], set()).add(ran["version"])
        log = name.removesuffix("result.json") + "agent/trajectory.json"
        try:
            if broken := _broken_by(result.get("exception_info")):
                raise ValueError(f"the run was cut short by {broken}")
            if log.replace(".json", ".atif.jsonl") in files and log not in files:
                raise ValueError(
                    "it only has an ATIF version 2 log; run Harbor with --atif-version 1"
                )
            if log not in files:
                raise ValueError("it has no agent/trajectory.json")
            actions = read_trace(_load(files[log]))
            if actions is None:
                raise ValueError("its agent/trajectory.json is not an ATIF version 1 log")
            found.traces[key] = actions
        except ValueError as problem:
            found.failed(key, str(problem))


def _broken_by(error: dict[str, Any] | None) -> str | None:
    """The error that ended a run, unless it was the agent's own doing or came after its work."""
    if not error or error["exception_type"] in _GRADING_ERRORS:
        return None
    # Harbor keeps the score of a run whose error was the agent's own, such as a timeout.
    return None if (error.get("policy") or {}).get("has_valid_reward") else error["exception_type"]


def _identifier(name: str) -> str:
    """A name as an id, which holds at most 64 plain characters."""
    if len(name) <= 64 and re.fullmatch(r"[\w./-]+", name, re.ASCII):
        return name
    digest = hashlib.sha256(name.encode()).hexdigest()[:12]
    return re.sub(r"[^\w./-]", "-", name, flags=re.ASCII)[:51] + "-" + digest


def _load(path: Path) -> Any:
    """The content of a JSON file, or a ValueError that says why there is none."""
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except OSError as problem:
        raise ValueError(f"the file could not be opened ({problem.strerror})") from problem
    except _BROKEN as problem:
        raise ValueError("not valid JSON") from problem


def _layout_pattern(layout: str) -> re.Pattern[str]:
    """Turns `{runner}/{agent}/{task}.json` into a pattern for paths inside the folder."""
    named: set[str] = set()
    pattern = ""
    for part in re.split(r"(\{\w*\})", layout):
        name = part[1:-1]
        if not part.startswith("{"):
            pattern += re.escape(part)
        elif name not in _FIELDS:
            raise ValueError(f"the layout uses {part}; it can use {{runner}}, {{agent}}, {{task}}")
        else:
            pattern += f"(?P={name})" if name in named else f"(?P<{name}>[^/]+)"
            named.add(name)
    if missing := [f"{{{f}}}" for f in _FIELDS if f not in named]:
        raise ValueError(f"the layout must say where {' and '.join(missing)} is in the path")
    return re.compile(pattern)


def _nothing_found(folder: Path, layout: str, unreadable: Counter[str]) -> str:
    if unreadable:
        reason, count = unreadable.most_common(1)[0]
        return (
            f"none of the {unreadable.total()} traces in {folder} can be read. The most common "
            f"reason ({count} times) was {reason}"
        )
    if layout == HARBOR:
        return f"no Harbor runs in {folder}: none of its folders has the result.json of a trial"
    return (
        f"no OpenHands or mini-swe-agent v1 traces in {folder} match the layout {layout}; use "
        "--layout to say where the path names the harness, the agent and the task, or "
        "--layout harbor for the jobs folder of Harbor"
    )


def _study_toml(candidates: list[str], cutoffs: Sequence[int], has_outsiders: bool) -> str:
    return f"""version = 1
recipe = "agent"
claim = "model_family"
candidates = {json.dumps(candidates)}
vary = ["runner"]
views = ["counts_v1", "counts_bit_v1", "order_v1"]
cutoffs_steps = {json.dumps(sorted(cutoffs))}
primary = "order_v1@{sorted(cutoffs)[len(cutoffs) // 2]}"
outside_candidate_test = {str(has_outsiders).lower()}

[extract]
vocabulary = {json.dumps(list(SHARED_ACTIONS))}
bit_target_kind = "read"
"""
