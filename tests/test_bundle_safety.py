"""Bundles must not run code, hide damage, or keep using withdrawn records."""

from __future__ import annotations

import json
import pickle
from pathlib import Path
from typing import Any

import numpy as np
import pytest

import halbrand as hb
from halbrand.cli import main
from halbrand.hollin import TrainingBatch, build_estimator, dump_model, load_model
from halbrand.hollin.open_set import OpenSetGate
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


def noisy_batch(rows: int = 200, features: int = 5, classes: int = 3) -> TrainingBatch:
    rng = np.random.default_rng(111)
    labels = rng.integers(classes, size=rows)
    values = rng.normal(size=(rows, features)) + 0.7 * labels[:, None]
    return TrainingBatch(
        values=values,
        validity_mask=rng.random((rows, features)) > 0.1,
        labels=[f"agent-{c}" for c in labels],
        feature_names=[f"f{i}" for i in range(features)],
        units=["count"] * features,
        exact_keys=[f"key-{i % 17}" for i in range(rows)],
        view_name="counts_v1",
        view_revision="r1",
        cutoff_ms=800,
    )


def as_scoring(train: TrainingBatch) -> Any:
    from halbrand.hollin import ScoringBatch

    return ScoringBatch(
        values=train.values,
        validity_mask=train.validity_mask,
        feature_names=train.feature_names,
        units=train.units,
        exact_keys=train.exact_keys,
        states=["issued"] * len(train.labels),
        view_name=train.view_name,
        view_revision=train.view_revision,
        cutoff_ms=train.cutoff_ms,
    )


@pytest.mark.parametrize("classes", [2, 3])
@pytest.mark.parametrize("name", ESTIMATORS)
def test_saved_models_score_exactly_as_before(name: str, classes: int) -> None:
    train = noisy_batch(classes=classes)
    fitted = build_estimator(name).fit(train)
    x = fitted.preprocessor.transform_training(train)
    gate = OpenSetGate(status="open").fit_ood_reference(x)
    loaded, loaded_gate = load_model(json.loads(json.dumps(dump_model(fitted, gate))))

    batch = as_scoring(train)
    before, after = fitted.score(batch), loaded.score(batch)
    assert after.classes == before.classes
    np.testing.assert_array_equal(after.scores, before.scores)
    assert loaded_gate.decide(batch, after, x) == gate.decide(batch, before, x)


@pytest.mark.parametrize("classes", [2, 3])
def test_scores_match_scikit_learn(classes: int) -> None:
    from sklearn.linear_model import LogisticRegression
    from sklearn.tree import DecisionTreeClassifier

    train = noisy_batch(classes=classes)
    for name, reference in (
        ("logistic", LogisticRegression(max_iter=1000, random_state=111)),
        ("white_tree", DecisionTreeClassifier(max_depth=5, min_samples_leaf=3, random_state=111)),
    ):
        fitted = build_estimator(name).fit(train)
        x = fitted.preprocessor.transform_training(train)
        expected = reference.fit(x, train.labels).predict_proba(x)
        np.testing.assert_allclose(fitted.score(as_scoring(train)).scores, expected, atol=1e-12)


def broken(model: dict[str, Any], kind: str) -> dict[str, Any]:
    state = model["estimator"]["state"]
    if kind == "not_a_number":
        state["preprocessor"]["medians"][0] = float("nan")
    elif kind == "wrong_shape":
        state["preprocessor"]["scales"].pop()
    elif kind == "endless_tree":
        state["tree"]["left"][0] = 0
    elif kind == "unknown_estimator":
        model["estimator"]["name"] = "os.system"
    elif kind == "unknown_format":
        model["format"] = "halbrand-model-99"
    return model


@pytest.mark.parametrize(
    "kind",
    ["not_a_number", "wrong_shape", "endless_tree", "unknown_estimator", "unknown_format"],
)
def test_malformed_models_are_refused(kind: str) -> None:
    train = noisy_batch()
    fitted = build_estimator("white_tree").fit(train)
    gate = OpenSetGate().fit_ood_reference(fitted.preprocessor.transform_training(train))
    with pytest.raises(ValueError, match="model"):
        load_model(broken(dump_model(fitted, gate), kind))


def test_bundles_from_the_first_release_are_refused_with_advice(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    manifest = study.bundle.read_manifest()
    study.bundle.write_manifest({**manifest, "schema_version": 1})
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
    study.bundle._write_json("report/plan.json", ["not", "a", "report"])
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
    with pytest.raises(ValueError, match="revoked"):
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
    assert not (study.bundle.model_dir / "logistic.json").exists()

    bundle = hb.Study(study.root).bundle
    for rows in (bundle.read_observations(), bundle.read_context(), bundle.read_labels()):
        assert rows and not any(r["trial_id"].startswith("b00/A") for r in rows)
    # The design still shows that the trials were planned, without saying whose they were.
    kept = [a for a in bundle.read_assignments() if a["trial_id"].startswith("b00/A")]
    assert [(a["participant_id"], a["reason"]) for a in kept] == [(None, "withdrawn")] * 2
    audit = study.audit()
    assert list(audit["views"]["order_v1@800"]["evidence"]["incomplete_blocks"]) == ["b00"]


def test_withdraw_from_the_command_line(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train()
    command = ["withdraw", str(study.root), "person-00", "--reason", "asked", "--delete", "--json"]
    assert main(command) == 0
    out = json.loads(capsys.readouterr().out)
    assert out["impact"]["requires_retraining"] is True
    assert out["deleted"]["trials"] == 4
    assert main(["test", str(study.root)]) == 2


# --- Test set ----------------------------------------------------------------------------------


def test_trials_used_in_training_cannot_be_test_trials(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train()
    moved = [
        {**s, "role": "test"} if s["group_id"] == "b00" else s for s in study.bundle.read_splits()
    ]
    study.bundle.write_splits(moved)
    with pytest.raises(ValueError, match="4 test trials were used to train logistic"):
        study.evaluate()


def test_every_look_at_the_test_set_is_counted(tmp_path: Path) -> None:
    study = crossed_study(tmp_path / "s.hb")
    study.train(estimator="logistic", challenger=None)
    first = study.evaluate()
    assert first["test_set"] == {"times_opened": 1, "other_models_tested_before": 0}
    assert first["warnings"] == []

    again = hb.Study(study.root).evaluate()
    assert again["test_set"] == {"times_opened": 2, "other_models_tested_before": 0}
    assert again["warnings"] == []

    study.train(estimator="white_tree", challenger=None)
    second_model = study.evaluate()
    assert second_model["test_set"] == {"times_opened": 3, "other_models_tested_before": 1}
    assert "already" in second_model["warnings"][0]
    assert "already" in str(study.report(as_markdown=True))
