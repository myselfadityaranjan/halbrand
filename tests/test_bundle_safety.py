"""Bundles must not run code, hide damage, or keep using withdrawn records."""

from __future__ import annotations

import json
import os
import pickle
import stat
import sys
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand.cli import main
from study_factory import make_study, trial

ESTIMATORS = ("majority", "single_feature", "cell_purity", "logistic", "white_tree")
PATHS = {"A": ("read", "open"), "B": ("open", "read"), "C": ("read", "read")}


def crossed_study(root: Path, *, blocks: int = 24) -> hb.Study:
    """Two agents on two runners, one participant per block, and outsiders in every stage."""
    roles = ["fit"] * (blocks // 2) + ["selection", "calibration", "test"] * (blocks // 6)
    trials = []
    for i, role in enumerate(roles):
        person = {"participant_id": f"person-{i:02d}"}
        for agent in "AB":
            for runner in "XY":
                trials.append(trial(f"b{i:02d}", agent, runner, PATHS[agent], split=role, **person))
        outside = {"fit": "outsider_dev", "selection": "outsider_dev"}.get(role, f"outsider_{role}")
        trials.append(
            trial(f"b{i:02d}", f"C-{outside}", "X", PATHS["C"], split=outside, outsider=True)
        )
    return make_study(root, trials, extra="[gate]\nmax_outsider_naming_rate = 0.5")


class Payload:
    def __init__(self, marker: Path) -> None:
        self.marker = marker

    def __reduce__(self) -> tuple[Any, ...]:
        return (Path.touch, (self.marker,))


# --- Models ------------------------------------------------------------------------------------


def test_evaluating_a_bundle_never_runs_code_from_it(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train()
    marker = tmp_path / "code-ran"
    for name in ("logistic", "white_tree"):
        (study.bundle.model_dir / f"{name}.pkl").write_bytes(pickle.dumps(Payload(marker)))
    hb.Study(study.root).evaluate()
    assert not marker.exists()


def test_bundles_from_the_first_release_are_refused_with_advice(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    path = study.bundle.manifest_path
    path.write_text(json.dumps({**study.bundle.read_manifest(), "schema_version": 1}))
    with pytest.raises(ValueError, match="format 1.*create the study again"):
        study.plan()


# --- Checksums ---------------------------------------------------------------------------------

STEP_THAT_READS = {
    "assignments.parquet": "plan",
    "observations.parquet": "audit",
    "context.parquet": "plan",
    "labels.parquet": "plan",
    "splits.parquet": "audit",
    "withdrawal_ledger.json": "plan",
    "model/logistic.json": "evaluate",
    "report/fit.json": "evaluate",
    "report/evaluation.json": "report",
}


@pytest.mark.parametrize("damage", ["changed", "deleted"])
@pytest.mark.parametrize("name", STEP_THAT_READS)
def test_damaged_files_are_named(tmp_path: Path, name: str, damage: str) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.audit()
    study.train()
    study.evaluate()
    path = study.root / name
    if damage == "deleted":
        path.unlink()
    else:
        data = bytearray(path.read_bytes())
        data[len(data) // 2] ^= 1
        path.write_bytes(bytes(data))
    with pytest.raises(ValueError, match=name):
        getattr(hb.Study(study.root), STEP_THAT_READS[name])()


def test_a_report_that_is_not_an_object_is_refused(tmp_path: Path) -> None:
    """A bundle made by someone else can hold any JSON, with a checksum that fits it."""
    study = crossed_study(tmp_path / "s.hb")
    study.bundle.write_report("plan.json", ["not", "a", "report"])  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="report/plan.json does not hold a JSON object"):
        study.bundle.read_report("plan.json")


def test_edited_study_toml_needs_a_new_plan_and_model(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train()
    path = study.bundle.study_toml_path
    path.write_text(path.read_text().replace("naming_rate = 0.5", "naming_rate = 0.4"))
    for step in (study.audit, study.train, study.evaluate):
        with pytest.raises(ValueError, match=r"study\.toml.*plan"):
            step()
    study.plan()
    study.audit()
    with pytest.raises(ValueError, match="gate.*changed.*train again"):
        study.evaluate()
    study.train()
    study.evaluate()


def test_a_new_study_never_replaces_an_existing_one(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.withdraw("person-00", "consent withdrawn")
    with pytest.raises(ValueError, match="already holds a study"):
        crossed_study(tmp_path / "s.hb")
    assert study.bundle.withdrawn_trials()


# --- Withdrawal --------------------------------------------------------------------------------


@pytest.mark.parametrize(
    "record",
    [
        "b11/B/Y",  # the 48th fit trial: v0.1.0 recorded only the first 32
        "b13/A/X",  # calibration
        "b13/C-outsider_calibration/X",
        "person-11",
    ],
)
def test_withdrawing_any_training_record_blocks_the_model(tmp_path: Path, record: str) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train()
    impact = study.withdraw(record, "consent withdrawn")
    assert {"model/logistic", "model/white_tree"} <= set(impact["tainted_artifacts"])
    with pytest.raises(ValueError, match="was withdrawn; run fit again"):
        hb.Study(study.root).evaluate()


def test_withdrawn_records_are_left_out_of_every_step(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    before = study.audit()
    study.train()
    study.evaluate()
    study.withdraw("person-00", "consent withdrawn")  # a fit block
    study.withdraw("person-14", "consent withdrawn")  # a test block

    report = study.report()
    assert report["audit"] is report["fit"] is report["evaluation"] is None
    assert "report/audit.json" in str(report["withheld"])
    assert "withdrawn" in str(study.report(as_markdown=True))

    plan = study.plan()
    assert plan["withdrawn_trials"] == 8
    audit = study.audit()
    # A withdrawn trial leaves its block incomplete; it does not make the block easier.
    view, view_before = (a["views"]["order_v1@800"] for a in (audit, before))
    assert list(view["evidence"]["incomplete_blocks"]) == ["b00"]
    assert view["evidence"]["blocks"] == view_before["evidence"]["blocks"]
    fit = study.train()
    assert fit["models"]["logistic"]["fit_trials"] == 44
    scored = study.evaluate()["models"]["logistic"]
    assert scored["scorecard"]["known"]["assigned"] == 12
    assert not any("b14" in p["trial_id"] for p in scored["known_predictions"])


def test_withdrawal_must_name_a_known_record(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    with pytest.raises(ValueError, match="person-99"):
        study.withdraw("person-99", "typo")


def test_a_damaged_table_does_not_stop_a_withdrawal(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train()
    study.bundle.context_path.write_bytes(b"PAR1")
    withdrawn = ["withdraw", str(study.root), "person-00", "--reason", "asked", "--json"]
    assert main(withdrawn) == 0
    impact = json.loads(capfd.readouterr().out)["impact"]
    assert impact["not_searched"] == ["context.parquet"]
    assert "model/logistic" in impact["tainted_artifacts"]
    with pytest.raises(ValueError, match="withdrawn"):
        study.bundle.read_model("logistic")
    study.bundle.labels_path.unlink()
    assert study.withdraw("b00/A/X", "asked")["not_searched"] == [
        "context.parquet",
        "labels.parquet",
    ]


def test_retrained_model_no_longer_depends_on_old_records(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train()
    study.withdraw("b00/A/X", "consent withdrawn")
    study.train()
    study.evaluate()
    # Withdrawing the same record again must not reach a model that never saw it.
    impact = study.withdraw("b00/A/X", "asked again")
    assert "model/logistic" not in impact["tainted_artifacts"]
    study.evaluate()


def test_deleting_withdrawn_records_removes_them_from_disk(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.audit()
    study.train()
    study.evaluate()
    study.withdraw("person-00", "consent withdrawn")
    deleted = study.delete_withdrawn()
    assert deleted["trials"] == 4
    assert "model/logistic" in deleted["artifacts"]
    files = ["assignments.parquet", "splits.parquet", "withdrawal_ledger.json"]
    assert [kept.split()[0] for kept in deleted["kept"]] == files
    assert not (study.bundle.model_dir / "logistic.json").exists()

    bundle = hb.Study(study.root).bundle
    for rows in (bundle.read_observations(), bundle.read_context(), bundle.read_labels()):
        assert rows and not any(r["trial_id"].startswith("b00/A") for r in rows)
    # The design still shows that the trials were planned, without saying whose they were.
    kept = [a for a in bundle.read_assignments() if a["trial_id"].startswith("b00/A")]
    assert [(a["participant_id"], a["reason"]) for a in kept] == [(None, "withdrawn")] * 2
    audit = study.audit()
    assert list(audit["views"]["order_v1@800"]["evidence"]["incomplete_blocks"]) == ["b00"]


@contextmanager
def in_use(path: Path) -> Iterator[None]:
    """Keeps a file where it is, as a program that has it open does on Windows."""
    if sys.platform == "win32":
        with path.open("rb"):
            yield
    elif hasattr(os, "chflags"):
        os.chflags(path, stat.UF_IMMUTABLE)
        try:
            yield
        finally:
            os.chflags(path, 0)
    else:
        pytest.skip("only an administrator can protect one file here")


@pytest.mark.parametrize(
    ("name", "message", "stored"),
    [
        # What replaces the old table is there already.
        (
            "observations.parquet",
            "change is stored, but .*observations.parquet.* do this again",
            True,
        ),
        # A file that has to go is moved away first, so nothing has happened yet.
        ("model/logistic.json", "logistic.json: ", False),
    ],
)
def test_deleting_reports_a_file_that_is_still_there(
    tmp_path: Path, name: str, message: str, stored: bool
) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train()
    study.withdraw("person-00", "consent withdrawn")
    old = (study.root / name).read_bytes()

    def rows_of_the_person() -> int:
        return sum(row["trial_id"].startswith("b00/A") for row in study.bundle.read_observations())

    rows = rows_of_the_person()
    assert rows
    with in_use(study.root / name):
        with pytest.raises(OSError, match=message):
            study.delete_withdrawn()
        assert (study.root / name).read_bytes() == old
        assert rows_of_the_person() == (0 if stored else rows)
        command = ["withdraw", str(study.root), "person-00", "--reason", "asked", "--delete"]
        assert main(command) == 2
    study.delete_withdrawn()
    assert rows_of_the_person() == 0
    assert old not in [path.read_bytes() for path in study.root.rglob("*") if path.is_file()]


def test_withdraw_from_the_command_line(tmp_path: Path, capfd: pytest.CaptureFixture[str]) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train()
    command = ["withdraw", str(study.root), "person-00", "--reason", "asked", "--delete", "--json"]
    assert main(command) == 0
    out = json.loads(capfd.readouterr().out)
    assert out["impact"]["requires_retraining"] is True
    assert out["deleted"]["trials"] == 4
    assert "each of the 4 deleted trials" in out["deleted"]["kept"][0]
    assert main(["test", str(study.root)]) == 2


# --- Test set ----------------------------------------------------------------------------------


def test_trials_used_in_training_cannot_be_test_trials(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train()
    sealed = {"b00": "test", "b00::outsider": "outsider_test"}
    moved = [
        {**s, "role": sealed.get(s["group_id"], s["role"])} for s in study.bundle.read_splits()
    ]
    study.bundle.write_splits(moved)
    with pytest.raises(ValueError, match="test trials were used to train"):
        study.evaluate()


def test_every_look_at_the_test_set_is_counted(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train(estimator="logistic", challenger=None)
    first = study.evaluate()
    unchanged = {"excluded": 0, "left_out": [], "added": []}
    assert first["test_set"] == {
        "times_opened": 1,
        "other_models_tested_before": 0,
        **unchanged,
    }
    assert first["warnings"] == []

    again = hb.Study(study.root).evaluate()
    assert again["test_set"] == {
        "times_opened": 2,
        "other_models_tested_before": 0,
        **unchanged,
    }
    assert again["warnings"] == []

    study.train(estimator="white_tree", challenger=None)
    second_model = study.evaluate()
    assert second_model["test_set"] == {
        "times_opened": 3,
        "other_models_tested_before": 1,
        **unchanged,
    }
    assert "already" in second_model["warnings"][0]
    assert "already" in str(study.report(as_markdown=True))
