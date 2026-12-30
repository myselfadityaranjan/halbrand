"""Builds small synthetic `.hb` studies so tests can drive faults through `hb.Study`."""

from __future__ import annotations

from collections.abc import Iterable, Sequence
from pathlib import Path
from typing import Any

import halbrand as hb
from halbrand.storage import RunBundle


def event(
    trial_id: str, seq: int, kind: str, available_ms: int, **overrides: Any
) -> dict[str, Any]:
    """One observation that occurred 10 ms before it became available."""
    return {
        "trial_id": trial_id,
        "stream_id": "main",
        "seq": seq,
        "event_kind": kind,
        "occurred_ms": available_ms - 10,
        "available_ms": available_ms,
        "clock_domain": "service_availability",
        "unit": "count",
        "segment_id": 0,
        "input_mode": "programmatic",
        "quality_flags": [],
        "revision": 1,
        **overrides,
    }


def trial(
    block: str,
    agent: str,
    runner: str,
    kinds: Sequence[str],
    *,
    split: str = "fit",
    outsider: bool = False,
    status: str = "completed",
    labelled: bool = True,
    granularity: str = "event_stream",
    context: dict[str, Any] | None = None,
    trial_id: str | None = None,
    **assignment: Any,
) -> dict[str, Any]:
    return {
        "trial_id": trial_id or f"{block}/{agent}/{runner}",
        "block": block,
        "agent": agent,
        "runner": runner,
        "kinds": list(kinds),
        "split": split,
        "outsider": outsider,
        "status": status,
        "labelled": labelled,
        "context": {"source_granularity": granularity, **(context or {})},
        "assignment": assignment,
    }


def study_toml(
    *,
    candidates: Iterable[str] = ("A", "B"),
    views: Iterable[str] = ("order_v1",),
    cutoffs: Iterable[int] = (800,),
    extra: str = "",
) -> str:
    def quoted(items: Iterable[str]) -> str:
        return ", ".join(f'"{x}"' for x in items)

    views, cutoffs = list(views), list(cutoffs)
    return f"""version = 1
recipe = "agent"
claim = "model_family"
candidates = [{quoted(candidates)}]
views = [{quoted(views)}]
cutoffs_ms = [{", ".join(str(c) for c in cutoffs)}]
primary = "{views[0]}@{cutoffs[-1]}"
{extra}
"""


def make_study(
    root: Path, trials: list[dict[str, Any]], *, write_splits: bool = True, **toml: Any
) -> hb.Study:
    bundle = RunBundle.init(root, study_toml(**toml))
    assignments, observations, context, labels, splits = [], [], [], [], []
    for t in trials:
        tid = t["trial_id"]
        assignments.append(
            {
                "trial_id": tid,
                "block_id": t["block"],
                "planned_role": "outsider" if t["outsider"] else "known",
                "terminal_status": t["status"],
                **t["assignment"],
            }
        )
        context.append(
            {
                "trial_id": tid,
                "task_lineage": t["block"],
                "runner": t["runner"],
                "condition": "default",
                **t["context"],
            }
        )
        if t["labelled"]:
            labels.append({"trial_id": tid, "target": t["agent"], "source": "verified_lab"})
        group = f"{t['block']}::outsider" if t["outsider"] else t["block"]
        splits.append(
            {"trial_id": tid, "group_id": group, "role": t["split"], "excluded_reason": None}
        )
        observations += [event(tid, i, k, 100 + 100 * i) for i, k in enumerate(t["kinds"])]
    bundle.write_assignments(assignments)
    bundle.write_observations(observations)
    bundle.write_context(context)
    bundle.write_labels(labels)
    if write_splits:
        bundle.write_splits(splits)
    return hb.Study(root)
