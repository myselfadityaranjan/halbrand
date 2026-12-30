"""Builds a study from a folder of agent traces."""

from __future__ import annotations

import json
import re
from collections import Counter
from collections.abc import Iterable, Sequence
from pathlib import Path
from typing import Any

from halbrand.adapters.traces import (
    SHARED_ACTIONS,
    Actions,
    mini_swe_agent,
    openhands,
    to_observations,
)
from halbrand.storage import RunBundle

LAYOUT = "{runner}/{agent}/{task}.json"
CUTOFFS = (5, 10, 20, 40)
_FIELDS = ("runner", "agent", "task")


def read_trace(data: Any) -> Actions | None:
    """Reads a trace in any supported format, or returns None if it is something else.

    Raises ValueError for a trace that does not say what the agent did.
    """
    is_log = isinstance(data, list) and all(isinstance(entry, dict) for entry in data)
    if isinstance(data, dict) and isinstance(data.get("messages"), list):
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

    `layout` tells where a file's path names the harness, the agent and the task. Each agent is
    expected on every task under each harness it was used with: a run without a usable trace stays
    in the study as failed. Agents in `outsiders` are used only to test for unknown agents.
    """
    folder = Path(folder)
    outsiders = set(outsiders)
    pattern = _layout_pattern(layout)
    traces: dict[tuple[str, str, str], Actions | None] = {}
    unreadable: Counter[str] = Counter()
    not_traces = []
    # Sorted by name, because paths sort differently on Windows.
    files = {p.relative_to(folder).as_posix(): p for p in folder.rglob("*") if p.is_file()}
    for name, path in sorted(files.items()):
        where = pattern.fullmatch(name)
        if where is None:
            not_traces.append(name)
            continue
        key = (where["runner"], where["agent"], where["task"])
        try:
            actions = read_trace(json.loads(path.read_text(encoding="utf-8")))
        except (OSError, ValueError) as problem:
            # A damaged or locked file still stands for a run, which counts as failed.
            if isinstance(problem, OSError):
                reason = f"the file could not be opened ({problem.strerror})"
            else:
                reason = "not valid JSON" if isinstance(problem, _BROKEN) else str(problem)
            unreadable[f"{key[0]}/{key[1]}: {reason}"] += 1
            traces[key] = None
            continue
        if actions is None:
            not_traces.append(name)
        else:
            traces[key] = actions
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
    trials = [(r, a, t, f"{t}/{r}/{a}") for t in tasks for r, a in used_with]
    bundle = RunBundle.init(out, _study_toml(candidates, cutoffs, bool(outsiders)))
    bundle.write_assignments(
        [
            {
                "trial_id": tid,
                "block_id": task,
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
    }


_BROKEN = (json.JSONDecodeError, UnicodeDecodeError)


def _layout_pattern(layout: str) -> re.Pattern[str]:
    """Turns `{runner}/{agent}/{task}.json` into a pattern for paths inside the folder."""
    named: set[str] = set()
    pattern = ""
    for part in re.split(r"(\{\w*\})", layout):
        field = part[1:-1]
        if not part.startswith("{"):
            pattern += re.escape(part)
        elif field not in _FIELDS:
            raise ValueError(f"the layout uses {part}; it can use {{runner}}, {{agent}}, {{task}}")
        else:
            pattern += f"(?P={field})" if field in named else f"(?P<{field}>[^/]+)"
            named.add(field)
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
    return (
        f"no OpenHands or mini-swe-agent v1 traces in {folder} match the layout {layout}; use "
        "--layout to say where the path names the harness, the agent and the task"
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
