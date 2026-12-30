"""What `Study.audit` and `halbrand audit` say about studies that are easy to judge by hand."""

from __future__ import annotations

import json
import os
import random
import sys
from pathlib import Path
from typing import Any

import pytest

from halbrand.cli import main
from halbrand.study import report_text
from study_factory import make_study, trial

KINDS = ("read", "open", "point", "scroll", "wait")
KNOWN = {"A": ("read", "open"), "B": ("open", "read")}


def steady(blocks: int) -> list[dict[str, Any]]:
    """Each agent always takes the same path, in both harnesses."""
    return [trial(f"b{i}", a, r, KNOWN[a]) for i in range(blocks) for a in KNOWN for r in "XY"]


def stranger(*kinds: str, block: str = "b0", agent: str = "C") -> dict[str, Any]:
    return trial(block, agent, "X", kinds, split="outsider_dev", outsider=True)


def once(blocks: int) -> list[dict[str, Any]]:
    """Every trial takes a path that nobody takes again."""
    rng = random.Random(1)
    paths: set[tuple[str, ...]] = set()
    while len(paths) < 2 * blocks:
        paths.add(tuple(rng.choices(KINDS, k=8)))
    found = sorted(paths)
    rng.shuffle(found)
    return [trial(f"b{i}", a, "X", found.pop()) for i in range(blocks) for a in KNOWN]


def test_agents_that_differ_are_worth_a_test(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", steady(6) + [stranger("wait", "wait")])
    found = study.audit(target=6)["recommendation"]
    assert found == {
        "status": "test_on_fresh_data",
        "view": "order_v1@800",
        "input": "feature_vector",
        "estimators": ["logistic", "single_feature", "white_tree"],
        "minimum": 0,
        "at_most": 0,
        "outsiders_usable": 1,
        "outsiders_assigned": 1,
        "keys": 2,
        "repeated_keys": 2,
        "shuffle": {"shuffles": 19, "passed": 0, "undecided": 0, "stopped_by": None},
        "target": 6,
        "budget": 0,
        "max_known_errors": 0,
        "views_without_evidence": [],
    }


def test_a_pass_that_random_names_reach_too_is_not_a_recommendation(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", once(12) + [stranger("wait", "wait")])
    report = study.audit(target=12)
    found = report["recommendation"]
    assert found["status"] == "bound_is_uninformative"
    assert (found["shuffle"]["passed"], found["shuffle"]["undecided"]) == (19, 0)
    assert (found["keys"], found["repeated_keys"]) == (24, 0)
    assert report == study.audit(target=12), "the shuffles are the same every time"


def test_a_view_that_saw_nothing_is_not_a_view_that_fails(tmp_path: Path) -> None:
    rows = [*steady(6), stranger("wait", "wait")]
    study = make_study(tmp_path / "s.hb", rows, cutoffs=(1, 800))
    report = study.audit(target=6)
    assert report["views"]["order_v1@1"]["feature_vector"]["answer"] == {
        "status": "no_usable_evidence",
        "reason": "insufficient_uninterrupted_actions",
    }
    assert report["recommendation"]["views_without_evidence"] == ["order_v1@1"]


def test_outsiders_that_left_no_evidence_are_not_a_pass(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", [*steady(6), stranger(), stranger(agent="D")])
    report = study.audit(target=6)
    assert report["recommendation"]["status"] == "outsiders_not_assessed"
    evidence = report["views"]["order_v1@800"]["evidence"]
    assert (evidence["outsiders_assigned"], evidence["outsiders_usable"]) == (2, 0)


def test_allowed_mistakes_count_without_outsiders(tmp_path: Path) -> None:
    rows = steady(6)
    rows[0]["kinds"] = list(KNOWN["B"])
    study = make_study(tmp_path / "s.hb", rows, views=("path_v1",))
    assert study.audit(target=5)["recommendation"]["status"] == "no_listed_view_passes"
    report = study.audit(target=5, max_known_errors=1)
    assert report["recommendation"]["status"] == "outsiders_not_assessed"
    assert report["views"]["path_v1@800"]["blocks_in_reach"] == {"at_least": 5, "at_most": 5}


@pytest.mark.parametrize(
    ("request_", "message"),
    [
        ({"target": 0}, "at least 1 complete block"),
        ({"target": -1}, "target is a whole number from 0 to"),
        ({"target": 10**20 - 1}, "target is a whole number from 0 to"),
        ({"target": 7}, "target is 7 complete blocks, but the development trials have only 6"),
        ({"budget": -5}, "budget is a whole number from 0 to"),
        ({"max_known_errors": -3}, "max_known_errors is a whole number from 0 to"),
    ],
)
def test_a_request_that_makes_no_sense_is_refused(
    tmp_path: Path, request_: dict[str, int], message: str, capfd: pytest.CaptureFixture[str]
) -> None:
    study = make_study(tmp_path / "s.hb", steady(6) + [stranger("wait", "wait")])
    with pytest.raises(ValueError, match=message):
        study.audit(**request_)
    [(name, value)] = request_.items()
    assert main(["audit", str(study.root), f"--{name.replace('_', '-')}={value}"]) == 2
    if value < 0:
        message = "give a whole number from 0 to 1000000000"
    assert message in capfd.readouterr().err


@pytest.mark.parametrize("width", [21, 64, 70])
def test_a_width_that_enumeration_cannot_finish_is_refused(tmp_path: Path, width: int) -> None:
    with pytest.raises(ValueError, match=f"at most 20 \\(got {width}\\)"):
        make_study(
            tmp_path / "s.hb", steady(2), extra=f"[audit]\nsolver_width_cap = {width}"
        ).audit()


@pytest.mark.parametrize(
    ("change", "reason"),
    [
        ({"kinds": []}, "'no_visible_events_at_cutoff'. Check that the observations were written"),
        ({"status": "timed_out"}, "timed_out"),
    ],
)
def test_a_study_without_evidence_is_an_error(
    tmp_path: Path, change: dict[str, Any], reason: str, capfd: pytest.CaptureFixture[str]
) -> None:
    rows = [{**row, **change} for row in steady(3)]
    rows.append(stranger("wait", "wait"))
    study = make_study(tmp_path / "s.hb", rows, views=("counts_v1",))
    with pytest.raises(ValueError, match="none of the 12 development trials") as error:
        study.audit()
    assert reason in str(error.value)
    assert main(["audit", str(study.root)]) == 2
    assert reason in capfd.readouterr().err


def test_a_study_without_labels_is_an_error(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", [{**row, "labelled": False} for row in steady(3)])
    with pytest.raises(ValueError, match="has both a label and a context record"):
        study.audit()


def test_a_study_without_known_trials_is_an_error(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", [stranger("wait", "wait")])
    with pytest.raises(ValueError, match="no run of a known agent"):
        study.audit()


def test_the_command_prints_one_screen(tmp_path: Path, capfd: pytest.CaptureFixture[str]) -> None:
    study = make_study(tmp_path / "s.hb", steady(6) + [stranger("wait", "wait")])
    assert main(["audit", str(study.root), "--target", "6"]) == 0
    text = capfd.readouterr().out
    lines = text.splitlines()
    assert len(lines) <= 30 and max(map(len, lines[:-1])) <= 100, text
    assert "\n\norder_v1@800 is worth a test on fresh data" in text
    assert "  order_v1@800  6 of 6" in text
    assert lines[-1] == f"Full report: {study.root}/report/audit.json"

    assert main(["audit", str(study.root), "--target", "6", "--json"]) == 0
    full = json.loads(capfd.readouterr().out)
    assert (full.pop("format"), full.pop("command")) == (1, "audit")
    assert full == study.bundle.read_report("audit.json") == study.audit(target=6)


@pytest.mark.skipif(sys.platform == "win32", reason="needs folders that are read-only")
def test_the_command_names_no_file_if_the_study_is_read_only(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    study = make_study(tmp_path / "s.hb", steady(6) + [stranger("wait", "wait")])
    for has_earlier_report in (False, True):
        study.root.chmod(0o555)
        try:
            if os.access(study.root, os.W_OK):
                pytest.skip("the administrator can write everywhere")
            assert main(["audit", str(study.root), "--target", "6"]) == 0
        finally:
            study.root.chmod(0o755)
        text = capsys.readouterr().out
        assert "This report was not stored" in " ".join(text.split())
        assert "Full report:" not in text
        assert study.bundle.has_report("audit.json") == has_earlier_report
        study.audit(target=5)


def test_the_study_report_says_the_answer_in_words(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", steady(6) + [stranger("wait", "wait")])
    study.audit(target=6)
    text = study.report(as_markdown=True)
    assert "- Feasibility audit: order_v1@800 is worth a test on fresh data" in text
    assert "{" not in text.split("Feasibility audit:")[1].splitlines()[0]


def test_a_report_from_another_version_is_refused() -> None:
    with pytest.raises(ValueError, match="run audit again"):
        report_text("audit", {"scope": "development_table_only"})


def test_a_condition_is_part_of_the_design(tmp_path: Path) -> None:
    rows = [
        trial(f"b{i}", a, "X", KNOWN[a], context={"condition": c}, trial_id=f"b{i}/{a}/{c}")
        for i in range(3)
        for a in KNOWN
        for c in ("quiet", "loud")
    ]
    del rows[-1]
    report = make_study(tmp_path / "s.hb", rows).audit()
    missing = report["views"]["order_v1@800"]["evidence"]["incomplete_blocks"]
    assert missing == {"b2": ["slot_not_assigned:B/X/loud"]}


def test_the_seed_of_the_study_shuffles_the_names(tmp_path: Path) -> None:
    rows = [trial(f"b{i}", a, "X", KNOWN[a]) for i in range(3) for a in KNOWN]
    rows.append(stranger("wait", "wait"))

    def passed(seed: int) -> int:
        study = make_study(tmp_path / f"{seed}.hb", rows, extra=f"seed = {seed}")
        found: int = study.audit(target=3)["recommendation"]["shuffle"]["passed"]
        return found

    # Two of the 8 ways to swap the names keep the agents apart, so about 5 of 19 pass.
    assert {seed: passed(seed) for seed in (111, 1, 2)} == {111: 7, 1: 3, 2: 5}
