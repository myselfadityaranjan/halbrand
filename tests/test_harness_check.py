"""`halbrand check` on whole studies. The statistics are tested in `crates/halbrand-check`."""

from __future__ import annotations

import json
import random
import signal
import threading
import time
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand import _core
from halbrand.cli import main
from study_factory import make_study, trial

READER, EDITOR, EVEN = (8, 1), (1, 8), (1, 1)


def runs(
    habits: dict[tuple[str, str], tuple[int, int]], tasks: int = 60, **changes: Any
) -> list[dict[str, Any]]:
    """Each agent mixes `read` and `open` in a way that can depend on its harness."""
    rng = random.Random(7)
    return [
        trial(f"t{i}", agent, harness, rng.choices(("read", "open"), weights, k=6), **changes)
        for i in range(tasks)
        for (agent, harness), weights in habits.items()
    ]


def check(tmp_path: Path, rows: list[dict[str, Any]], **options: Any) -> dict[str, Any]:
    return study(tmp_path / "s.hb", rows, **options).check()


def study(root: Path, rows: list[dict[str, Any]], **options: Any) -> hb.Study:
    toml = {"views": ("counts_v1", "order_v1"), "extra": "outside_candidate_test = false"}
    return make_study(root, rows, **toml | options)


SAME_IN_BOTH = {("A", "X"): READER, ("B", "X"): EDITOR, ("A", "Y"): READER, ("B", "Y"): EDITOR}
SWAPPED = SAME_IN_BOTH | {("A", "Y"): EDITOR, ("B", "Y"): READER}


@pytest.mark.parametrize(
    ("habits", "verdict", "answer"),
    [
        (SAME_IN_BOTH, "holds", "no"),
        (SWAPPED, "depends_on_harness", "yes"),
        ({("A", "X"): READER, ("B", "Y"): EDITOR}, "confounded", "yes"),
        ({("A", "X"): READER, ("B", "X"): EDITOR}, "one_harness", "cannot_tell"),
    ],
)
def test_answers(
    tmp_path: Path, habits: dict[tuple[str, str], tuple[int, int]], verdict: str, answer: str
) -> None:
    report = check(tmp_path, runs(habits))
    assert (report["comparisons"][0]["verdict"], report["answer"]) == (verdict, answer)


def test_only_completed_development_runs_count(tmp_path: Path) -> None:
    rows = runs(SAME_IN_BOTH, tasks=70)
    for t in rows:
        number = int(t["block"][1:])
        if number >= 60:
            t["split"] = "test"
        elif number < 5 and (t["agent"], t["runner"]) == ("B", "Y"):
            t["status"] = "failed"
    rows[-60]["assignment"] = {"dropped_events": 1}
    rows[-64]["kinds"] = []
    report = check(tmp_path, rows)
    assert (report["scope"], report["tasks_held_back"]) == ("development_tasks", 10)
    assert (report["comparisons"][0]["tasks"], report["without_actions"]) == (53, 1)


def test_related_tasks_count_once(tmp_path: Path) -> None:
    rows = runs(SAME_IN_BOTH)
    for t in rows:
        t["context"]["task_lineage"] = f"family-{int(t['block'][1:]) % 9}"
    [row] = check(tmp_path, rows)["comparisons"]
    assert (row["verdict"], row["tasks"], row["runs"]) == ("too_few_tasks", 9, 240)


def test_runs_under_different_conditions_are_not_mixed(tmp_path: Path) -> None:
    rows = runs(SAME_IN_BOTH, tasks=20)
    for t in rows:
        if t["agent"] == "B":
            t["context"]["condition"] = "low_effort"
    [row] = check(tmp_path, rows)["comparisons"]
    assert (row["verdict"], row["tasks"]) == ("too_few_tasks", 0)


@pytest.mark.parametrize(("old", "new"), [("1.0", "2.0"), (1, 2), (1.5, 2.5)])
def test_versions_are_read_from_the_context(
    tmp_path: Path, old: str | float, new: str | float
) -> None:
    rows = runs({("A", "X"): READER, ("B", "X"): EDITOR}, tasks=20)
    for t in rows:
        t["context"]["harness_version"] = old if t["agent"] == "A" else new
    report = check(tmp_path, rows)
    assert report["comparisons"][0]["verdict"] == "confounded_by_version"
    assert report["versions"] == {"X": {"A": [str(old)], "B": [str(new)]}}


def test_withdrawing_a_run_withholds_the_check(tmp_path: Path) -> None:
    made = study(tmp_path / "s.hb", runs(SAME_IN_BOTH))
    made.check()
    assert "Harness check, `A` vs `B`" in str(made.report(as_markdown=True))
    made.withdraw("t0/A/X", "asked to")
    assert made.report()["check"] is None
    [row] = made.check()["comparisons"]
    assert row["tasks"] == 59


def test_a_check_before_the_split_uses_all_tasks_and_the_plan_says_so(tmp_path: Path) -> None:
    made = study(tmp_path / "s.hb", runs(SAME_IN_BOTH), write_splits=False)
    before = made.check()
    assert (before["scope"], before["comparisons"][0]["tasks"]) == ("all_tasks", 60)
    assert not made.bundle.read_splits()
    assert any("already used the test tasks" in w for w in made.plan()["warnings"])
    after = made.check()
    assert after["scope"] == "development_tasks"
    assert after["comparisons"][0]["tasks"] + after["tasks_held_back"] == 60
    # The newer check replaced the report, but the tasks were seen all the same.
    assert any("already used the test tasks" in w for w in made.plan()["warnings"])

    planned_first = study(tmp_path / "p.hb", runs(SAME_IN_BOTH), write_splits=False)
    planned_first.plan()
    planned_first.check()
    assert not any("already used" in w for w in planned_first.plan()["warnings"])


def test_a_misspelled_agent_is_an_error(tmp_path: Path) -> None:
    with pytest.raises(ValueError, match="labels.parquet, row 2: target is not in candidates"):
        check(tmp_path, runs(SAME_IN_BOTH, tasks=2), candidates=("A", "b"))


def test_check_from_the_command_line(tmp_path: Path, capfd: pytest.CaptureFixture[str]) -> None:
    study(tmp_path / "no.hb", runs(SAME_IN_BOTH))
    study(tmp_path / "yes.hb", runs({("A", "X"): READER, ("B", "Y"): EDITOR}))
    study(tmp_path / "open.hb", runs({("A", "X"): READER, ("B", "X"): EDITOR}))
    assert main(["check", str(tmp_path / "no.hb")]) == 0
    shown = capfd.readouterr().out
    assert "NO. What sets them apart in their first 800 ms holds in both harnesses." in shown
    assert "A vs B  X, Y        60  within" in shown
    assert max(map(len, shown.splitlines())) <= 100
    assert main(["check", str(tmp_path / "yes.hb")]) == 3
    shown = capfd.readouterr().out
    assert "YES. These agents have no completed runs in the same harness" in shown
    assert "A vs B  A: X; B: Y" in shown and "Within" not in shown
    assert main(["check", str(tmp_path / "yes.hb"), "--json"]) == 3
    assert json.loads(capfd.readouterr().out)["comparisons"][0]["verdict"] == "confounded"
    assert main(["check", str(tmp_path / "open.hb")]) == 4


def test_many_agents_still_fit_on_one_screen(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    agents = "ABCDEFGH"
    study(tmp_path / "s.hb", runs({(a, "X"): EVEN for a in agents}, tasks=1), candidates=agents)
    assert main(["check", str(tmp_path / "s.hb")]) == 4
    shown = capfd.readouterr().out
    assert "... and 20 more, listed in the JSON report (--json on the command line)" in shown
    assert len(shown.splitlines()) < 25


def test_a_check_can_be_interrupted() -> None:
    kinds = ("read", "open")
    agents = [f"agent-{i}" for i in range(24)]
    rng = random.Random(3)

    def run(agent: str, harness: str, task: int) -> dict[str, Any]:
        event = {"trial_id": f"{agent}/{harness}/{task}", "stream_id": "main", "revision": 1}
        event |= {"clock_domain": "step_order", "unit": "count", "segment_id": 0}
        event |= {"input_mode": "programmatic"}
        acted = enumerate(rng.choices(kinds, k=6))
        times = ("occurred_ms", "available_ms")
        return {
            "trial_id": event["trial_id"],
            "agent": agent,
            "harness": harness,
            "task": f"t{task}",
            "group": f"t{task}",
            "completed": True,
            "source_granularity": "event_stream",
            "observations": [
                event | {"seq": i, "event_kind": kind} | dict.fromkeys(times, i)
                for i, kind in acted
            ],
        }

    asked = {
        "agents": agents,
        "views": ["counts_v1", "order_v1"],
        "cutoffs": [2, 4, 6],
        "unit": "steps",
        "extract": {"vocabulary": kinds},
        "trials": [run(a, h, t) for a in agents for h in "XY" for t in range(100)],
        "seed": 1,
    }
    text = json.dumps(asked)
    timer = threading.Timer(0.2, signal.raise_signal, [signal.SIGINT])
    before = signal.signal(signal.SIGINT, signal.default_int_handler)
    worked = time.process_time()
    try:
        with pytest.raises(KeyboardInterrupt):
            timer.start()
            _core.check_trials_json(text)
        # The whole check takes more than 30 seconds of processor time.
        assert time.process_time() - worked < 10
    finally:
        timer.cancel()
        signal.signal(signal.SIGINT, before)
