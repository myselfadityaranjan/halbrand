"""Builds a study from a folder of agent traces. The Rust crate `halbrand-traces` reads them."""

from __future__ import annotations

import json
import os
import shutil
from collections.abc import Iterable, Sequence
from pathlib import Path
from typing import Any

from halbrand import _core
from halbrand.adapters.traces import to_observations
from halbrand.storage import RunBundle

LAYOUT = "{harness}/{agent}/{task}.json"
CUTOFFS = (5, 10, 20, 40)


def import_traces(
    folder: str | Path,
    out: str | Path,
    *,
    layout: str = LAYOUT,
    outsiders: Iterable[str] = (),
    cutoffs: Sequence[int] = CUTOFFS,
) -> dict[str, Any]:
    """Creates a study from every trace in `folder` and says what was found.

    `layout` tells where a file's path names the harness, the agent and the task, and optionally the
    `{run}` of a repeated task and the `{version}` of the harness. With "harbor", the folder holds
    Harbor jobs, and each trial's `result.json` names them instead. Each agent is expected on every
    task under each harness it was used with: a run without a usable trace stays in the study as
    failed. Agents in `outsiders` are used only to test for unknown agents.
    """
    return import_with_text(folder, out, layout, outsiders, cutoffs)[0]


def import_with_text(
    folder: str | Path,
    out: str | Path,
    layout: str = LAYOUT,
    outsiders: Iterable[str] = (),
    cutoffs: Sequence[int] = CUTOFFS,
) -> tuple[dict[str, Any], str]:
    """Does the work of `import_traces`, and also returns its report as text."""
    out = Path(out)
    RunBundle.check_is_free(out)
    found = json.loads(_core.plan_import_json(str(folder), layout, set(outsiders), list(cutoffs)))
    # The study appears under its name only when it is complete.
    unfinished = out.with_name(f".{out.name}.{os.getpid()}")
    try:
        _write(RunBundle.init(unfinished, found["study_toml"]), found["trials"])
        out.parent.mkdir(parents=True, exist_ok=True)
        if out.exists():
            out.rmdir()
        unfinished.rename(out)
    except BaseException:
        shutil.rmtree(unfinished, ignore_errors=True)
        raise
    return {"bundle": str(out), **found["report"]}, found["text"]


def _write(bundle: RunBundle, trials: list[dict[str, Any]]) -> None:
    bundle.write_assignments(
        [
            {
                "trial_id": t["trial_id"],
                "block_id": t["block_id"],
                "planned_role": "outsider" if t["outsider"] else "known",
                "terminal_status": "failed" if t["failed"] else "completed",
                "reason": t["failed"],
            }
            for t in trials
        ]
    )
    bundle.write_observations(
        [event for t in trials for event in to_observations(t["trial_id"], t["actions"])]
    )
    bundle.write_context(
        [
            {
                "trial_id": t["trial_id"],
                "task_lineage": t["task"],
                "runner": t["harness"],
                **({"harness_version": v} if (v := t["harness_version"]) else {}),
            }
            for t in trials
        ]
    )
    bundle.write_labels(
        [
            {"trial_id": t["trial_id"], "target": t["agent"], "source": "self_declared"}
            for t in trials
        ],
        allow_self_declared=True,
    )
