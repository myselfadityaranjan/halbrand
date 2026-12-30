"""`halbrand check` must tell what belongs to an agent from what belongs to its harness."""

from __future__ import annotations

import json
import random
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand.cli import main
from study_factory import make_study, trial

READER, EDITOR, EVEN = (8, 1), (1, 8), (1, 1)


def runs(
    habits: dict[tuple[str, str], tuple[int, int]], tasks: int = 60, **changes: Any
) -> list[dict[str, Any]]:
    """Each agent mixes `read` and `open` in a way that can depend on its harness."""
    rng = random.Random(7)
    return [
        trial(
            f"t{i}", agent, harness, rng.choices(("read", "open"), weights, k=6), **changes
        )
        for i in range(tasks)
        for (agent, harness), weights in habits.items()
    ]


def check(tmp_path: Path, rows: list[dict[str, Any]], **toml: Any) -> dict[str, Any]:
    options = {"views": ("counts_v1", "order_v1"), "extra": "outside_candidate_test = false"}
    return make_study(tmp_path / "s.hb", rows, **options | toml).check()


SAME_IN_BOTH = {("A", "X"): READER, ("B", "X"): EDITOR, ("A", "Y"): READER, ("B", "Y"): EDITOR}
SWAPPED = SAME_IN_BOTH | {("A", "Y"): EDITOR, ("B", "Y"): READER}


@pytest.mark.parametrize(
    ("habits", "verdict", "clear"),
    [
        (SAME_IN_BOTH, "holds", True),
        (SWAPPED, "depends_on_harness", False),
        (dict.fromkeys(SAME_IN_BOTH, EVEN), "no_difference", True),
        # The harness changes what everyone does, but the agents differ in the same way in both.
        (SAME_IN_BOTH | {("A", "Y"): (9, 1), ("B", "Y"): (2, 8)}, "holds", True),
        ({("A", "X"): READER, ("B", "Y"): EDITOR}, "confounded", False),
        ({("A", "X"): READER, ("B", "X"): EDITOR}, "one_harness", False),
    ],
)
def test_verdicts(
    tmp_path: Path, habits: dict[tuple[str, str], tuple[int, int]], verdict: str, clear: bool
) -> None:
    report = check(tmp_path, runs(habits))
    assert (report["verdict"], report["clear"]) == (verdict, clear)


def test_a_classifier_that_only_learned_the_harness_scores_below_chance(tmp_path: Path) -> None:
    [row] = check(tmp_path, runs(SWAPPED))["comparisons"]
    assert row["accuracy"]["same"] > 0.9
    assert row["accuracy"]["other"] < 0.1
    assert row["drop_interval"][0] > 0.8


def test_too_few_independent_tasks_give_no_verdict(tmp_path: Path) -> None:
    """Sixty copies of ten tasks are ten tasks."""
    assert check(tmp_path / "few", runs(SWAPPED, tasks=29))["verdict"] == "too_few_tasks"
    rows = runs(SWAPPED)
    for t in rows:
        t["context"]["task_lineage"] = f"family-{int(t['block'][1:]) % 10}"
    [row] = check(tmp_path / "copies", rows)["comparisons"]
    assert (row["verdict"], row["tasks"], row["runs"]) == ("too_few_tasks", 10, 240)


def test_only_matched_and_completed_development_runs_count(tmp_path: Path) -> None:
    rows = runs(SAME_IN_BOTH, tasks=70)
    for t in rows:
        number = int(t["block"][1:])
        if number >= 60:
            t["split"] = "test"
        elif number < 5 and (t["agent"], t["runner"]) == ("B", "Y"):
            t["status"] = "failed"
    [row] = check(tmp_path, rows)["comparisons"]
    assert row["tasks"] == 55


def test_an_agent_without_a_completed_run_is_not_blamed_on_the_harness(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    rows = runs(SAME_IN_BOTH)
    for t in rows:
        if t["agent"] == "B":
            t["status"] = "failed"
    make_study(tmp_path / "s.hb", rows, extra="outside_candidate_test = false")
    assert main(["check", str(tmp_path / "s.hb")]) == 3
    shown = capsys.readouterr().out
    assert "CAN'T TELL. At least one of these agents has no completed run with" in shown
    assert "A: X, Y; B: none" in shown


@pytest.mark.parametrize(
    ("idle_tasks", "verdict", "tasks"), [(60, "no_runs", None), (35, "too_few_tasks", 25)]
)
def test_runs_without_recorded_actions_are_no_evidence(
    tmp_path: Path, idle_tasks: int, verdict: str, tasks: int | None
) -> None:
    """Agents that both did nothing look alike, but that must not count as a clean result."""
    rows = runs(dict.fromkeys(SAME_IN_BOTH, EVEN))
    for t in rows:
        if int(t["block"][1:]) < idle_tasks:
            t["kinds"] = []
    report = check(tmp_path, rows)
    [row] = report["comparisons"]
    assert (row["verdict"], row.get("tasks"), report["clear"]) == (verdict, tasks, False)
    assert report["without_actions"] == 4 * idle_tasks


def test_a_run_without_event_order_only_limits_its_own_comparisons(tmp_path: Path) -> None:
    """A and B do the same things, in an order that depends on the harness."""
    forward, backward = ["read", "read", "open", "open"], ["open", "open", "read", "read"]
    order = {("A", "X"): forward, ("B", "X"): backward, ("A", "Y"): backward, ("B", "Y"): forward}
    rows = [trial(f"t{i}", *who, kinds) for i in range(40) for who, kinds in order.items()]
    third = [trial(f"t{i}", "C", harness, forward) for i in range(40) for harness in "XY"]
    third[0]["context"]["source_granularity"] = "summary_only"
    found = {
        tuple(r["agents"]): r
        for r in check(tmp_path, rows + third, candidates=("A", "B", "C"))["comparisons"]
    }
    assert found["A", "B"]["verdict"] == "depends_on_harness"
    assert {m.split("@")[0] for m in found["A", "B"]["measured_on"]} == {"counts_v1", "order_v1"}
    assert {m.split("@")[0] for m in found["A", "C"]["measured_on"]} == {"counts_v1"}


def test_each_pair_of_agents_and_harnesses_gets_its_own_answer(tmp_path: Path) -> None:
    """A and B differ alike in X and Y, but the other way round in Z. C only ever ran in X."""
    habits = SAME_IN_BOTH | {("A", "Z"): EDITOR, ("B", "Z"): READER, ("C", "X"): EVEN}
    report = check(tmp_path, runs(habits), candidates=("A", "B", "C"))
    found = {(*r["agents"], *r["harnesses"]): r["verdict"] for r in report["comparisons"]}
    assert found == {
        ("A", "B", "X", "Y"): "holds",
        ("A", "B", "X", "Z"): "depends_on_harness",
        ("A", "B", "Y", "Z"): "depends_on_harness",
        ("A", "C", "X"): "one_harness",
        ("B", "C", "X"): "one_harness",
    }
    assert report["verdict"] == "depends_on_harness"


def test_repeated_runs_are_all_used(tmp_path: Path) -> None:
    rows = runs(SAME_IN_BOTH, tasks=30)
    again = [{**t, "trial_id": f"{t['trial_id']}/again"} for t in runs(SAME_IN_BOTH, tasks=30)]
    [row] = check(tmp_path, rows + again)["comparisons"]
    assert (row["tasks"], row["runs"]) == (30, 240)


def test_withdrawing_a_run_withholds_the_check(tmp_path: Path) -> None:
    study = make_study(
        tmp_path / "s.hb", runs(SAME_IN_BOTH), extra="outside_candidate_test = false"
    )
    study.check()
    assert "Harness check, A vs B" in str(study.report(as_markdown=True))
    study.withdraw("t0/A/X", "asked to")
    assert study.report()["check"] is None
    [row] = study.check()["comparisons"]
    assert row["tasks"] == 59


def test_check_from_the_command_line(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    extra = "outside_candidate_test = false"
    make_study(tmp_path / "good.hb", runs(SAME_IN_BOTH), extra=extra)
    make_study(tmp_path / "bad.hb", runs({("A", "X"): READER, ("B", "Y"): EDITOR}), extra=extra)
    assert main(["check", str(tmp_path / "good.hb")]) == 0
    shown = capsys.readouterr().out
    assert "NO. What sets these agents apart holds in both harnesses." in shown
    assert "A vs B  X, Y        60" in shown
    assert max(map(len, shown.splitlines())) <= 100
    assert main(["check", str(tmp_path / "bad.hb")]) == 3
    shown = capsys.readouterr().out
    assert "YES. These agents have no completed runs in the same harness" in shown
    assert "A vs B  A: X; B: Y" in shown and "Within" not in shown
    assert main(["check", str(tmp_path / "bad.hb"), "--json"]) == 3
    assert json.loads(capsys.readouterr().out)["verdict"] == "confounded"


def test_many_agents_still_fit_on_one_screen(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    agents = "ABCDEFGH"
    rows = runs({(a, "X"): EVEN for a in agents}, tasks=1)
    make_study(
        tmp_path / "s.hb", rows, candidates=agents, extra="outside_candidate_test = false"
    )
    assert main(["check", str(tmp_path / "s.hb")]) == 3
    shown = capsys.readouterr().out
    assert "... and 18 more, listed with --json" in shown
    assert len(shown.splitlines()) < 25


def test_the_public_api_has_it() -> None:
    assert callable(hb.Study.check)
