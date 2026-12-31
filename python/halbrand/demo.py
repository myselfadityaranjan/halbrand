"""Made-up studies whose answers are known, to try Halbrand and to test it.

Each function returns the text of `study.toml` and the tables of a study, as lists of dicts that
`RunBundle` writes. `Study.synthetic` writes a whole study to disk.
"""

from __future__ import annotations

from collections.abc import Sequence
from pathlib import Path
from typing import Any, Literal

from halbrand import _core

__all__ = [
    "DEFAULT_SEED",
    "companion_agent_cohort",
    "companion_continuity_cohort",
    "east_west_panel",
    "experiment_preset",
    "grey_havens_archive",
    "harness_study",
    "nine_agent_benchmark",
    "write_harness_traces",
]

DEFAULT_SEED = 111


def experiment_preset(
    candidate_count: Literal[3, 7, 9] = 9,
    *,
    seed: int = DEFAULT_SEED,
) -> str:
    """The text of a `study.toml` for 3, 7 or 9 made-up agents."""
    return _core.demo_study_toml(candidate_count, seed)


def harness_study(*, seed: int = DEFAULT_SEED) -> dict[str, Any]:
    """Four coding agents on 60 tasks in two harnesses, for `halbrand check`.

    `careful` and `quick` differ in the same way in both harnesses. `twin-a` and `twin-b` have the
    same habits, but each harness makes one of them reproduce the problem first.
    """
    return _core.harness_study(seed)


def write_harness_traces(folder: str | Path, *, seed: int = DEFAULT_SEED) -> int:
    """Writes the runs of `harness_study` as traces that `halbrand import` reads.

    `folder` must be new or empty. Returns how many runs there are.
    """
    return _core.write_demo_traces(folder, seed)


def east_west_panel() -> dict[str, Any]:
    """Two agents and an outsider on two tasks in two runners, with one run of each.

    Up to 450 ms, a rule that names both agents in one task also has to name the outsider once. By
    800 ms, the second action settles it.
    """
    return {**_core.east_west_study(), "vocabulary": ["O", "P", "R", "S", "W"]}


def companion_agent_cohort(
    *,
    fit_blocks: int = 40,
    test_blocks: int = 20,
    calibration_blocks: int = 20,
) -> dict[str, Any]:
    """Two agents that do the same things in another order, three outsiders, and their splits.

    Nothing in it is random. The order gives the right agent in 80% of the runs, and the counts of
    actions give nothing.
    """
    return _core.companion_study(fit_blocks, test_blocks, calibration_blocks)


def companion_continuity_cohort(
    *,
    people_per_cohort: int = 30,
    min_samples: int = 3,
    shift: int = 6,
) -> dict[str, Any]:
    """People compared with their own profile and with that of the person before them.

    Every person has one number, the usual time between keys. `shift` is what a changed device adds
    to it. A comparison is whether the person is the enrolled one, and the distance, which is `None`
    if the later session has fewer than `min_samples` samples.
    """
    return _core.continuity_study(people_per_cohort, min_samples, shift)


def nine_agent_benchmark(
    *,
    blocks: int = 30,
    runners: Sequence[str] = ("runner-1", "runner-2", "runner-3"),
    seed: int = DEFAULT_SEED,
) -> dict[str, Any]:
    """Nine agents and three outsiders on every task in every runner.

    Each agent has an order of three actions of its own. In 8% of the runs of the nine agents,
    chosen by the seed, the first two actions are swapped.
    """
    return {
        **_core.nine_agents_study(blocks, list(runners), seed),
        "candidates": [f"agent-{i:02d}" for i in range(1, 10)],
        "runners": list(runners),
    }


def grey_havens_archive(*, seed: int = DEFAULT_SEED) -> dict[str, Any]:
    """The nine agents on 7 tasks in two runners, with participants who can withdraw.

    One planned run timed out before anything was recorded.
    """
    return {
        **_core.archive_study(seed),
        "candidates": [f"agent-{i:02d}" for i in range(1, 10)],
        "runners": ["runner-1", "runner-2"],
    }
