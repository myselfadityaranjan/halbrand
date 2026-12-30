"""Models that name agents, checked against scikit-learn and through whole studies."""

from __future__ import annotations

import json
import re
import shutil
from collections import Counter
from pathlib import Path
from typing import Any

import numpy as np
import pytest
from sklearn.linear_model import LogisticRegression
from sklearn.tree import DecisionTreeClassifier

import halbrand as hb
from halbrand.cli import main
from halbrand.hollin import (
    RobustContinuityComparator,
    estimators_for_input,
    evaluate_continuity_cohort,
    score_model,
    select_continuity_threshold,
)
from halbrand.hollin.models import fit_models, setup_shortcut
from study_factory import make_study, trial

SPLITS = {"fit": 6, "selection": 3, "calibration": 6, "test": 4}
KNOWN = {"A": ("read", "open"), "B": ("open", "read")}
FAR = ("wait", "wait", "wait", "wait")

# --- Against scikit-learn ----------------------------------------------------------------


def view(name: str, values: np.ndarray, mask: np.ndarray) -> dict[str, Any]:
    return {
        "trial_id": name,
        "cutoff_ms": 800,
        "view_name": "counts_v1",
        "view_revision": "r1",
        "feature_names": [f"f{i}" for i in range(len(values))],
        "units": ["count"] * len(values),
        "values": values.tolist(),
        "validity_mask": mask.tolist(),
        "coverage": 1.0,
        "state": "issued",
        "exact_key": str(values.tolist()),
        "available_at_ms": 800,
    }


def random_problem(seed: int) -> tuple[np.ndarray, np.ndarray, list[str]]:
    """Features on different scales, some of them unmeasured, for two to five agents."""
    rng = np.random.default_rng(seed)
    agents, columns = int(rng.integers(2, 6)), int(rng.integers(2, 8))
    rows = int(rng.integers(12, 25)) * agents
    truth = np.arange(rows) % agents
    centres = rng.normal(0, 1.5, (agents, columns))
    values = (centres[truth] + rng.normal(size=(rows, columns))) * rng.choice([0.1, 1, 50], columns)
    mask = rng.random((rows, columns)) > 0.1
    return values, mask, [f"agent {t}" for t in truth]


def fit(
    name: str, values: np.ndarray, mask: np.ndarray, labels: list[str]
) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    views = [view(f"t{i}", *row) for i, row in enumerate(zip(values, mask, strict=True))]
    request = {
        "estimator": name,
        "challenger": None,
        "settings": {
            "candidates": sorted(set(labels)),
            "extract": {},
            "gate": {"max_outsider_naming_rate": 0.1},
            "group_by": [],
            "outside_candidate_test": False,
            "primary": "counts_v1@800",
            "seed": 111,
        },
        "view": "counts_v1",
        "cutoff_ms": 800,
        "cutoff_unit": "ms",
        "negative_control": False,
        "missing_trials": 0,
        "trials": [
            {
                "record": {
                    "trial_id": v["trial_id"],
                    "block_id": v["trial_id"],
                    "group_id": v["trial_id"],
                    "role": "fit",
                    "label": label,
                    "terminal_status": "completed",
                    "dropped_events": 0,
                    "context": {},
                    "recording_sha256": "",
                },
                "view": v,
            }
            for v, label in zip(views, labels, strict=True)
        ],
    }
    return fit_models(request)[1][name], views


def standardized(model: dict[str, Any], values: np.ndarray, mask: np.ndarray) -> np.ndarray:
    """The columns that a model learned from, by its own medians and scales."""
    scaling = model["estimator"]["state"]["preprocessor"]
    medians, scales = np.array(scaling["medians"]), np.array(scaling["scales"])
    for column, (median, scale) in enumerate(zip(medians, scales, strict=True)):
        measured = values[mask[:, column], column]
        assert median == pytest.approx(np.median(measured), rel=1e-12)
        assert scale == pytest.approx(np.std(measured), rel=1e-12)
    return (np.where(mask, values, medians) - medians) / scales


@pytest.mark.parametrize("seed", range(25))
def test_logistic_regression_agrees_with_scikit_learn_at_its_optimum(seed: int) -> None:
    values, mask, labels = random_problem(seed)
    model, views = fit("logistic", values, mask, labels)
    x = standardized(model, values, mask)
    oracle = LogisticRegression(tol=1e-10, max_iter=20_000).fit(x, labels)
    agents, scores = score_model(model, views)
    assert agents == list(oracle.classes_)
    np.testing.assert_allclose(scores, oracle.predict_proba(x), atol=1e-5)


@pytest.mark.parametrize("seed", range(25))
def test_the_tree_is_the_one_that_scikit_learn_grows(seed: int) -> None:
    values, mask, labels = random_problem(seed)
    model, views = fit("white_tree", values, mask, labels)
    x = standardized(model, values, mask)
    oracle = DecisionTreeClassifier(max_depth=5, min_samples_leaf=3, random_state=111)
    oracle.fit(x, labels)
    found = model["estimator"]["state"]["tree"]
    inner = [i for i, child in enumerate(found["left"]) if child >= 0]
    assert found["left"] == oracle.tree_.children_left.tolist()
    assert found["right"] == oracle.tree_.children_right.tolist()
    assert [found["feature"][i] for i in inner] == oracle.tree_.feature[inner].tolist()
    np.testing.assert_allclose(
        [found["threshold"][i] for i in inner], oracle.tree_.threshold[inner], rtol=1e-12
    )
    np.testing.assert_allclose(
        score_model(model, views)[1], oracle.predict_proba(x), rtol=0, atol=1e-12
    )


def folds_of(groups: list[str]) -> list[int]:
    """Puts the largest group first, and each one into the emptiest fold.

    GroupKFold does the same, but the order of its equal groups depends on the processor.
    """
    sizes = Counter(groups)
    filled = [0] * min(5, len(sizes))
    folds = {}
    for group in sorted(sizes, key=lambda g: (sizes[g], g), reverse=True):
        folds[group] = filled.index(min(filled))
        filled[folds[group]] += sizes[group]
    return [folds[g] for g in groups]


def shortcut_by_scikit_learn(
    context: list[dict[str, str]], labels: list[str], groups: list[str]
) -> float:
    rows = [{f"{k}={v}" for k, v in c.items()} for c in context]
    truth, folds, right = np.array(labels), np.array(folds_of(groups)), 0
    for fold in range(folds.max() + 1):
        learn, test = np.flatnonzero(folds != fold), np.flatnonzero(folds == fold)
        names = sorted(set().union(*(rows[i] for i in learn)))
        encoded = np.array([[float(n in row) for n in names] for row in rows])
        agents = np.unique(truth[learn])
        if len(agents) == 1:
            right += (truth[test] == agents[0]).sum()
            continue
        oracle = LogisticRegression(tol=1e-11, max_iter=20_000).fit(encoded[learn], truth[learn])
        shares = oracle.predict_proba(encoded[test])
        # Equal shares are a tie, which the first agent wins.
        first = (shares >= shares.max(axis=1, keepdims=True) - 1e-6).argmax(axis=1)
        right += (oracle.classes_[first] == truth[test]).sum()
    return right / len(labels)


@pytest.mark.parametrize("seed", range(20))
def test_the_setup_shortcut_agrees_with_scikit_learn(seed: int) -> None:
    rng = np.random.default_rng(seed)
    rows = int(rng.integers(12, 60))
    labels = [f"agent {i}" for i in rng.integers(0, 3, rows)]
    labels[:2] = ["agent 0", "agent 1"]
    follows = rng.random(rows) < 0.6
    context = [
        {
            "runner": label if f else f"r{rng.integers(0, 3)}",
            "platform": f"p{rng.integers(0, 2)}",
        }
        for label, f in zip(labels, follows, strict=True)
    ]
    groups = [f"g{i}" for i in rng.integers(0, 7, rows)]
    groups[:2] = ["g0", "g1"]
    assert setup_shortcut(context, labels, groups) == pytest.approx(
        shortcut_by_scikit_learn(context, labels, groups)
    )


def test_the_setup_shortcut_needs_something_to_compare() -> None:
    context = [{"runner": "X"}, {"runner": "Y"}]
    assert setup_shortcut(context, ["A", "B"], ["same", "same"]) is None
    assert setup_shortcut(context, ["A", "A"], ["one", "two"]) is None
    context, labels = [{"runner": "X"}, {"runner": "Y"}] * 10, ["A", "B"] * 10
    assert setup_shortcut(context, labels, [f"g{i // 2}" for i in range(20)]) == 1.0


def test_estimators_by_input() -> None:
    assert estimators_for_input("exact_key") == ["cell_purity"]
    vectors = ["majority", "single_feature", "logistic", "white_tree"]
    assert estimators_for_input("feature_vector") == vectors


# --- Whole studies -----------------------------------------------------------------------


def known(splits: dict[str, int] = SPLITS, **context: Any) -> list[dict[str, Any]]:
    return [
        trial(f"{split}-{i}", agent, runner, path, split=split, context=dict(context))
        for split, count in splits.items()
        for i in range(count)
        for agent, path in KNOWN.items()
        for runner in ("X", "Y")
    ]


def outsiders(split: str, agent: str, kinds: tuple[str, ...], n: int = 10) -> list[dict[str, Any]]:
    return [trial(f"{split}-o{i}", agent, "X", kinds, split=split, outsider=True) for i in range(n)]


def far_outsiders() -> list[dict[str, Any]]:
    return outsiders("outsider_calibration", "C", FAR) + outsiders("outsider_test", "D", FAR)


def study_at(root: Path, rows: list[dict[str, Any]] | None = None, **toml: Any) -> hb.Study:
    return make_study(root, rows or known() + far_outsiders(), views=("path_v1",), **toml)


def test_a_failed_training_leaves_nothing_behind(tmp_path: Path) -> None:
    """A wrong challenger name used to be noticed after the first model was written."""
    study = study_at(tmp_path / "s.hb")
    before = study.bundle.read_ledger()
    with pytest.raises(ValueError, match="unknown estimator 'white_tre'; expected one of: maj"):
        study.train(estimator="majority", challenger="white_tre")  # type: ignore[arg-type]
    assert study.bundle.read_ledger() == before
    assert not list((tmp_path / "s.hb").glob("model/*"))


def test_the_command_line_offers_the_estimators_that_exist(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    with pytest.raises(SystemExit):
        main(["fit", str(tmp_path), "--challenger", "forest"])
    message = capsys.readouterr().err
    assert all(name in message for name in ("majority", "cell_purity", "white_tree", "none"))


def test_a_model_trained_again_cannot_be_tested_with_the_old_report(tmp_path: Path) -> None:
    study = study_at(tmp_path / "s.hb")
    study.train(challenger=None)
    report = study.bundle.read_report("fit.json")
    study.train(estimator="white_tree", challenger=None)
    # An old report beside new models, as after a restored file.
    report["models"]["white_tree"] = report["models"].pop("logistic")
    report["selected_model"] = "white_tree"
    study.bundle.write_report("fit.json", report, sources=[])
    with pytest.raises(ValueError, match="is not the model that report/fit.json describes"):
        study.evaluate()
    assert study.bundle.read_manifest()["test_set_openings"] == []


def test_an_evaluation_of_older_models_is_withheld(tmp_path: Path) -> None:
    study = study_at(tmp_path / "s.hb")
    study.train()
    study.evaluate()
    assert study.report()["evaluation"] is not None  # type: ignore[index]
    study.train(estimator="majority", challenger=None)
    summary = study.report()
    assert isinstance(summary, dict)
    assert summary["evaluation"] is None
    assert any("tested other models" in line for line in summary["withheld"])
    markdown = study.report(as_markdown=True)
    assert "tested other models" in markdown and "Model `logistic`" not in markdown


def test_labels_or_splits_changed_after_training_stop_the_test(tmp_path: Path) -> None:
    study = study_at(tmp_path / "s.hb")
    study.train()
    labels, splits = study.bundle.read_labels(), study.bundle.read_splits()
    for x in labels:
        if x["trial_id"] in ("fit-0/A/X", "fit-0/B/X"):
            x["target"] = "AB".replace(x["target"], "")
    study.bundle.write_labels(labels)
    with pytest.raises(ValueError, match="the training data changed since training"):
        study.evaluate()
    study.train()
    for x in splits:
        if x["group_id"] == "selection-0":
            x["role"] = "calibration"
    study.bundle.write_splits(splits)
    with pytest.raises(ValueError, match="the training data changed since training"):
        study.evaluate()


def test_a_relative_of_a_training_trial_cannot_join_the_test(tmp_path: Path) -> None:
    study = study_at(tmp_path / "s.hb")
    splits = study.bundle.read_splits()
    late = next(x for x in splits if x["trial_id"] == "fit-0/A/X")
    late["excluded_reason"] = "recorded late"
    study.bundle.write_splits(splits)
    study.train()
    late.update(excluded_reason=None, role="test", group_id="another name for fit-0")
    study.bundle.write_splits(splits)
    with pytest.raises(ValueError, match="split leakage detected"):
        study.evaluate()
    assert study.bundle.read_manifest()["test_set_openings"] == []


def test_unlabelled_test_trials_are_counted_on_their_own(tmp_path: Path) -> None:
    rows = known() + far_outsiders()
    for row in [r for r in rows if r["split"] == "test"][:2]:
        row["labelled"] = False
    study = study_at(tmp_path / "s.hb", rows)
    study.train(challenger=None)
    result = study.evaluate()["models"]["logistic"]
    counts = result["scorecard"]["known"]
    assert (counts["correct"], counts["wrong"], counts["unlabelled"]) == (14, 0, 2)
    assert set(counts["per_candidate"]) == {"A", "B"}
    assert {p["true_label"] for p in result["known_predictions"]} == {"A", "B", None}


def test_a_withdrawn_test_trial_is_counted_and_its_block_does_not_pass(tmp_path: Path) -> None:
    study = study_at(tmp_path / "s.hb")
    study.withdraw("test-0/A/X", "consent withdrawn")
    study.train(challenger=None)
    card = study.evaluate()["models"]["logistic"]["scorecard"]
    assert (card["known"]["correct"], card["known"]["withdrawn"]) == (15, 1)
    assert card["joint_task_success"]["passed_blocks"] == 3
    assert card["joint_task_success"]["scheduled_blocks"] == 4
    assert "withdrawn after planning" in study.report(as_markdown=True)


def test_a_condition_that_every_test_trial_shares_is_not_hidden(tmp_path: Path) -> None:
    rows = known({k: n for k, n in SPLITS.items() if k != "test"}, platform="desktop")
    rows += known({"test": 4}, platform="tablet")
    study = study_at(tmp_path / "s.hb", rows + far_outsiders())
    study.train(challenger=None)
    report = study.evaluate()
    tablet = report["models"]["logistic"]["slices"]["platform"]["tablet"]
    assert (tablet["seen_in_fit"], tablet["seen_in_calibration"]) == (False, False)
    assert any("platform = (not recorded) or tablet" in w for w in report["warnings"])


def test_cell_purity_obeys_the_outsider_limit(tmp_path: Path) -> None:
    rows = known() + outsiders("outsider_calibration", "C", KNOWN["A"])
    rows += outsiders("outsider_test", "D", KNOWN["A"])
    study = study_at(tmp_path / "s.hb", rows)
    report = study.train(estimator="cell_purity", challenger=None)
    assert report["models"]["cell_purity"]["gate"]["status"] == "no_threshold_met_outsider_limit"
    card = study.evaluate()["models"]["cell_purity"]["scorecard"]
    assert card["outsider"]["named_wrongly"] == 0


def test_runs_with_other_recordings_are_not_compared(tmp_path: Path) -> None:
    first = study_at(tmp_path / "a.hb")
    rows = known() + far_outsiders()
    for row in rows:
        if row["trial_id"].startswith("test-0"):
            row["kinds"] = [*row["kinds"], "edit"]
    second = study_at(tmp_path / "b.hb", rows)
    for study in (first, second):
        study.train(challenger=None)
        study.evaluate()
    found = hb.compare_runs(tmp_path / "a.hb", tmp_path / "b.hb")
    assert found["left_out"]["different_recordings"] == 4
    assert found["compared_trials"] == 12


def test_fit_test_and_compare_print_one_screen_or_everything(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    study_at(tmp_path / "s.hb")
    path = str(tmp_path / "s.hb")

    def output(*args: str) -> str:
        assert main(list(args)) == 0
        return capsys.readouterr().out

    text = output("fit", path)
    assert "logistic was asked for first, and no other model did better" in text
    assert re.search(r"Model +Right +Wrong +Silent +Outsiders named", text)
    assert json.loads(output("fit", path, "--json"))["selected_because"] == "tied"
    text = output("test", path)
    assert re.search(r"logistic +16 +0 +0 +0 of 10", text)
    data = json.loads(output("test", path, "--json"))
    assert data["models"]["logistic"]["scorecard"]["known"]["correct"] == 16

    shutil.copytree(path, tmp_path / "copy.hb")
    copy = str(tmp_path / "copy.hb")
    assert "16 trials compared, in 4 independent groups." in output("compare", path, copy)
    assert json.loads(output("compare", path, copy, "--json"))["both_correct"] == 16


# --- Protocol B --------------------------------------------------------------------------


def comparator() -> RobustContinuityComparator:
    found = RobustContinuityComparator(min_samples=3, min_feature_overlap=1)
    people = np.array([[60.0], [70.0], [80.0]])
    ones = np.ones_like(people, dtype=bool)
    return found.fit_population(people, ones, ["key_gap_ms"], ["milliseconds"])


def test_a_touch_profile_is_not_compared_with_a_mouse_probe() -> None:
    model = comparator()
    samples = np.array([[60.0], [61.0], [62.0]])
    mask = np.ones_like(samples, dtype=bool)
    profile = model.enroll("p", samples, mask, input_mode="touch")
    mouse = model.compare(profile, samples, mask, is_genuine=True)
    assert (mouse.state, mouse.reason) == ("unsupported", "input_mode_differs_from_reference")
    assert mouse.distance is None
    touch = model.compare(profile, samples, mask, is_genuine=True, probe_input_mode="touch")
    assert (touch.state, touch.distance) == ("issued", 0.0)


def test_a_probe_with_other_features_is_unsupported() -> None:
    model = comparator()
    samples = np.array([[60.0], [61.0], [62.0]])
    profile = model.enroll("p", samples, np.ones_like(samples, dtype=bool))
    for columns in (0, 2):
        probe = np.ones((3, columns))
        found = model.compare(profile, probe, probe > 0, is_genuine=True)
        assert found.reason == "feature_count_differs_from_reference"
    empty = model.compare(profile, np.empty((0, 1)), np.empty((0, 1), dtype=bool), is_genuine=True)
    assert (empty.state, empty.reason) == ("insufficient", "probe_samples_0_below_min_3")
    with pytest.raises(ValueError, match="probe_mask has shape"):
        model.compare(profile, samples, np.ones((2, 1), dtype=bool), is_genuine=True)


def test_protocol_b_continuity_device_shift_and_threshold_selection() -> None:
    comp = RobustContinuityComparator(min_samples=3, min_feature_overlap=1)
    dev_x = np.array([[60.0], [65.0], [70.0], [75.0], [80.0]])
    comp.fit_population(
        dev_x,
        np.ones_like(dev_x, dtype=bool),
        ["key_gap_ms"],
        ["milliseconds"],
        use_unit_scale=True,
    )

    # Enroll 10 profiles and compare genuine vs shifted nonmate
    refs = []
    for i in range(10):
        center = 60.0 + i * 5.0
        arr = np.array([[center - 1.0], [center], [center + 1.0]])
        refs.append(comp.enroll(f"p-{i}", arr, np.ones_like(arr, dtype=bool)))

    dev_comps = []
    for i, ref in enumerate(refs):
        c_val = float(ref.feature_medians[0])
        mate_probe = np.array([[c_val], [c_val + 1.0], [c_val - 1.0]])
        other = refs[(i + 1) % len(refs)]
        o_val = float(other.feature_medians[0])
        nonmate_probe = np.array([[o_val], [o_val + 1.0], [o_val - 1.0]])
        dev_comps.append(
            comp.compare(ref, mate_probe, np.ones((3, 1), dtype=bool), is_genuine=True)
        )
        dev_comps.append(
            comp.compare(ref, nonmate_probe, np.ones((3, 1), dtype=bool), is_genuine=False)
        )

    thresh = select_continuity_threshold(dev_comps, max_false_match_rate=0.05)
    assert thresh is not None
    comp.threshold_ = thresh

    # Evaluate shifted probes (+6 offset) with frozen threshold -> FNMR spikes
    shifted_comps = []
    for ref in refs:
        c_val = float(ref.feature_medians[0]) + 6.0
        mate_probe = np.array([[c_val], [c_val + 1.0], [c_val - 1.0]])
        shifted_comps.append(
            comp.compare(
                ref,
                mate_probe,
                np.ones((3, 1), dtype=bool),
                is_genuine=True,
                slice_name="device_shift",
            )
        )
    # Also include an unsupported input mode probe
    shifted_comps.append(
        comp.compare(
            refs[0],
            np.array([[60.0], [60.0], [60.0]]),
            np.ones((3, 1), dtype=bool),
            is_genuine=True,
            probe_input_mode="assisted",
            slice_name="device_shift",
        )
    )
    report = evaluate_continuity_cohort(shifted_comps, thresh)
    assert report["mate"]["unsupported"] == 1
    assert report["false_nonmatch_rate"] == 1.0
