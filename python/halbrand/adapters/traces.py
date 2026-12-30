"""What an agent did, according to its trace. The Rust crate `halbrand-traces` does the reading."""

from __future__ import annotations

import json
from collections.abc import Iterable
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from halbrand import _core

SHARED_ACTIONS = ("read", "search", "edit", "run", "test", "other")


@dataclass(frozen=True)
class Actions:
    """What an agent did, as (step number, name) pairs counted from 1.

    `tools` uses the harness's own tool names. `shared` uses `SHARED_ACTIONS`, and leaves out steps
    that touch neither the code nor the machine, so its step numbers can skip. `requests` counts
    everything the agent asked for in the harness's format, including what the harness refused; a
    reply that was refused as a whole counts once. `harness_version` is there if the trace says it.
    """

    tools: list[tuple[int, str]]
    shared: list[tuple[int, str]]
    requests: int
    harness_version: str | None = None


def read_trace(text: str, *, tools: str | Path | None = None) -> Actions | None:
    """Reads the content of a trace file of one run, or returns None if it is something else.

    The format is detected; docs/data-contract.md lists the formats. `tools` is the path of a file
    that says what tools do, for tools that Halbrand does not know. Raises ValueError for a trace
    that does not say what the agent did, and for one with unknown tools.
    """
    found = _core.read_trace_json(text, tool_map(tools))
    if found is None:
        return None
    actions = json.loads(found)
    return Actions(
        tools=[(step, name) for step, name in actions["tools"]],
        shared=[(step, name) for step, name in actions["shared"]],
        requests=actions["requests"],
        harness_version=actions["harness_version"],
    )


def tool_map(path: str | Path | None) -> str | None:
    """The text of a file that says what tools do."""
    return None if path is None else Path(path).read_text(encoding="utf-8")


def to_observations(trial_id: str, actions: Iterable[tuple[int, str]]) -> list[dict[str, Any]]:
    """Events for a study with `cutoffs_steps`: the step number stands in for time."""
    return [
        {
            "trial_id": trial_id,
            "seq": seq,
            "event_kind": name,
            "occurred_ms": step,
            "available_ms": step,
            "clock_domain": "step_order",
        }
        for seq, (step, name) in enumerate(actions)
    ]
