"""Builds a study from a folder of agent traces. The Rust crate `halbrand-traces` reads them."""

from __future__ import annotations

import json
from collections.abc import Iterable, Sequence
from pathlib import Path
from typing import Any

from halbrand import _core

LAYOUT = "{harness}/{agent}/{task}.json"
CUTOFFS = (5, 10, 20, 40)


def import_traces(
    folder: str | Path,
    out: str | Path,
    *,
    layout: str = LAYOUT,
    outsiders: Iterable[str] = (),
    cutoffs: Sequence[int] = CUTOFFS,
    tools: str | Path | None = None,
) -> dict[str, Any]:
    """Creates a study from every trace in `folder` and says what was found.

    `layout` tells where a file's path names the harness, the agent and the task, and optionally the
    `{run}` of a repeated task and the `{version}` of the harness. What the path does not name comes
    from the file, if its format says it. With "harbor", the folder holds Harbor jobs, and each
    trial's `result.json` names them instead. Each agent is expected on every task under each
    harness it was used with: a run without a usable trace stays in the study as failed. Agents in
    `outsiders` are used only to test for unknown agents.

    `tools` is the path of a file that says what tools do. Without it, a tool that Halbrand does not
    know stops the import; `list_tools` writes such a file for you to fill in.
    """
    report: dict[str, Any] = json.loads(
        _core.import_study(folder, out, layout, set(outsiders), list(cutoffs), tools)
    )
    return {"bundle": str(out), **report}


def list_tools(folder: str | Path, *, layout: str = LAYOUT, tools: str | Path | None = None) -> str:
    """Lists the tools in a folder of traces, and what each counts as, as a file for `tools`.

    Tools that Halbrand does not know have a question mark.
    """
    return _core.list_tools(folder, layout, tools)
