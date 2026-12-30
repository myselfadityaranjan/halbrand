"""Builds a study from a folder of agent traces. The Rust crate `halbrand-traces` reads them."""

from __future__ import annotations

import json
from collections.abc import Iterable, Sequence
from pathlib import Path

from halbrand import _core
from halbrand.reports import ImportReport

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
) -> ImportReport:
    """Creates a study from every trace in `folder` and says what was found.

    `layout` tells where a file's path names the harness, the agent and the task, and optionally the
    `{run}` of a repeated task, the `{version}` of the harness and the `{group}` of related tasks.
    What the path does not name comes from the file, if its format says it. With "harbor", the
    folder holds Harbor jobs, and each trial's `result.json` names them instead. Each agent is
    expected on every task under each harness it was used with: a run without a usable trace stays
    in the study as failed. Agents in `outsiders` are used only to test for unknown agents.

    `tools` is the path of a file that says what tools do. Without it, a tool that Halbrand does not
    know stops the import; `list_tools` writes such a file for you to fill in.

    >>> import halbrand as hb
    >>> found = hb.import_traces("traces", "study.hb")
    >>> found["tasks"], found["warnings"]
    (40, [])
    >>> hb.Study("study.hb").check()["answer"]
    'yes'
    """
    text = _core.import_study(folder, out, layout, set(outsiders), list(cutoffs), tools)
    report: ImportReport = json.loads(text)
    return {**report, "bundle": str(Path(out))}


def list_tools(folder: str | Path, *, layout: str = LAYOUT, tools: str | Path | None = None) -> str:
    """Lists the tools in a folder of traces, and what each counts as, as a file for `tools`.

    Tools that Halbrand does not know have a question mark.

    >>> import halbrand as hb
    >>> print(hb.list_tools("traces"))
    [harness-1]
    bash = { shell = "command" }  # 80 calls in 80 runs
    <BLANKLINE>
    [harness-2]
    bash = { shell = "command" }  # 80 calls in 80 runs
    """
    return _core.list_tools(folder, layout, tools)
