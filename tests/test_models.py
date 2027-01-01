"""Models that name agents, checked against scikit-learn and through whole studies."""

from __future__ import annotations

import json
import re
import shutil
from collections.abc import Callable
from pathlib import Path
from typing import Any

import numpy as np
import pytest
from sklearn.linear_model import LogisticRegression
from sklearn.tree import DecisionTreeClassifier

import halbrand as hb
from halbrand.cli import main
from halbrand.models import (
    EstimatorName,
    estimators_for_input,
    score_model,
)
from halbrand.storage.bundle import RunBundle
from study_factory import make_study, trial

SPLITS = {"fit": 6, "selection": 3, "calibration": 6, "test": 4}
KNOWN = {"A": ("read", "open"), "B": ("open", "read")}
FAR = ("wait", "wait", "wait", "wait")

# --- Against scikit-learn ----------------------------------------------------------------


KINDS = ("read", "open", "run", "wait", "edit", "test")


def random_study(root: Path, seed: int) -> tuple[hb.Study, np.ndarray, np.ndarray, list[str]]:
    """Two to five agents, each with its own habits, and what a model sees of the runs to fit.

    Some runs have one action only, so nobody knows what their second action was.
    """
    rng = np.random.default_rng(seed)
    agents = [f"agent-{i}" for i in range(int(rng.integers(2, 6)))]
    kinds = KINDS[: int(rng.integers(2, len(KINDS) + 1))]
    habits = rng.choice([1, 4, 12], (len(agents), len(kinds)))

    def run(agent: int) -> list[str]:
        counts = rng.poisson(habits[agent])
        actions = [kind for kind, n in zip(kinds, counts, strict=True) for _ in range(n)]
        few = len(actions) < 2 or rng.random() < 0.1
        return ["read"] if few else [str(a) for a in rng.permutation(actions)]

    splits = {**SPLITS, "fit": int(rng.integers(6, 13))}
    rows = [
        trial(f"{split}-{i}", agent, runner, run(a), split=split)
        for split, count in splits.items()
        for i in range(count)
        for a, agent in enumerate(agents)
        for runner in ("X", "Y")
    ]
    rows[0]["kinds"] = ["read"]
    vocabulary = f"[extract]\nvocabulary = {json.dumps(kinds)}"
    views, cutoffs = ["counts_bit_v1"], [100_000]
    study = make_study(
        root, rows, candidates=agents, views=views, cutoffs=cutoffs, extra=vocabulary
    )
    to_fit = [r for r in rows if r["split"] == "fit"]
    events: dict[str, list[dict[str, Any]]] = {r["trial_id"]: [] for r in to_fit}
    for row in study.bundle.read_observations():
        events.get(row["trial_id"], []).append(row)
    (table,) = hb.extract_features(
        [{"trial_id": t, "observations": o} for t, o in events.items()],
        views,
        cutoffs,
        options={"vocabulary": list(kinds)},
    )
    values = np.array([row["values"] for row in table["rows"]])
    mask = np.array([row["validity_mask"] for row in table["rows"]])
    assert 0 < (~mask).sum() < len(mask)
    return study, values, mask, [r["agent"] for r in to_fit]


def fitted(study: hb.Study, name: EstimatorName) -> dict[str, Any]:
    report = study.train(estimator=name, challenger=None)
    assert report["negative_control"] is False
    model: dict[str, Any] = json.loads((study.root / f"model/{name}.json").read_text())
    return model


def as_views(values: np.ndarray, mask: np.ndarray, model: dict[str, Any]) -> list[dict[str, Any]]:
    expected = model["estimator"]["state"]["preprocessor"]["expected_spec"]
    return [
        {
            **{k: expected[k] for k in ("view_name", "view_revision", "feature_names", "units")},
            "trial_id": f"t{i}",
            "cutoff_ms": expected["cutoff_ms"],
            "values": row.tolist(),
            "validity_mask": known.tolist(),
            "coverage": 1.0,
            "state": "issued",
            "exact_key": str(i),
            "available_at_ms": 0,
        }
        for i, (row, known) in enumerate(zip(values, mask, strict=True))
    ]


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
def test_logistic_regression_agrees_with_scikit_learn_at_its_optimum(
    seed: int, tmp_path: Path
) -> None:
    study, values, mask, labels = random_study(tmp_path / "s.hb", seed)
    model = fitted(study, "logistic")
    x = standardized(model, values, mask)
    oracle = LogisticRegression(tol=1e-10, max_iter=20_000).fit(x, labels)
    agents, scores = score_model(model, as_views(values, mask, model))
    assert agents == list(oracle.classes_)
    np.testing.assert_allclose(scores, oracle.predict_proba(x), atol=1e-5)


@pytest.mark.parametrize("seed", range(25))
def test_every_split_of_the_tree_is_as_good_as_the_one_of_scikit_learn(
    seed: int, tmp_path: Path
) -> None:
    study, values, mask, labels = random_study(tmp_path / "s.hb", seed)
    model = fitted(study, "white_tree")
    # Like scikit-learn, the tree compares numbers in single precision.
    x, y = standardized(model, values, mask).astype(np.float32), np.array(labels)
    tree = model["estimator"]["state"]["tree"]
    agents, scores = score_model(model, as_views(values, mask, model))

    def disorder(rows: np.ndarray) -> float:
        shares = np.array([np.mean(y[rows] == agent) for agent in agents])
        return float(len(rows) * (1 - np.sum(shares**2)))

    def check(node: int, rows: np.ndarray, depth: int) -> None:
        best = DecisionTreeClassifier(max_depth=1, min_samples_leaf=3).fit(x[rows], y[rows]).tree_
        if tree["left"][node] < 0:
            assert depth == 5 or best.node_count == 1
            shares = [np.mean(y[rows] == agent) for agent in agents]
            np.testing.assert_allclose([scores[r] for r in rows], [shares] * len(rows), atol=1e-12)
            return
        column = x[rows, tree["feature"][node]]
        goes_left = column <= tree["threshold"][node]
        left, right = rows[goes_left], rows[~goes_left]
        assert min(len(left), len(right)) >= 3
        middle = (float(column[goes_left].max()) + float(column[~goes_left].min())) / 2
        assert tree["threshold"][node] == pytest.approx(middle, rel=1e-9, abs=1e-9)
        by_best = best.n_node_samples[1:] @ best.impurity[1:]
        assert disorder(left) + disorder(right) == pytest.approx(by_best, rel=1e-9, abs=1e-9)
        check(tree["left"][node], left, depth + 1)
        check(tree["right"][node], right, depth + 1)

    check(0, np.arange(len(y)), 0)


def test_estimators_by_input() -> None:
    assert estimators_for_input("exact_key") == ["cell_purity"]
    vectors = ["logistic", "majority", "residual_logistic", "single_feature", "white_tree"]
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


def test_an_empty_name_is_no_estimator(tmp_path: Path) -> None:
    """It could be a setting that nobody filled in, so it does not mean the usual choice."""
    study = study_at(tmp_path / "s.hb")
    study.train(challenger=None)
    for step in (
        lambda: study.train(estimator=""),  # type: ignore[arg-type]
        lambda: study.train(challenger=""),  # type: ignore[arg-type]
        lambda: study.evaluate(model_name=""),  # type: ignore[arg-type]
    ):
        with pytest.raises(ValueError, match="unknown estimator ''; expected one of: majority"):
            step()
    assert study.bundle.read_manifest()["test_set_openings"] == []


def test_the_command_line_offers_the_estimators_that_exist(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    assert main(["fit", str(tmp_path), "--challenger", "forest"]) == 2
    message = capfd.readouterr().err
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


def test_a_test_of_models_from_an_earlier_version_is_shown(tmp_path: Path) -> None:
    """Earlier versions wrote no checksum of a model into `fit.json`."""
    study = study_at(tmp_path / "s.hb")
    study.train()
    old = study.bundle.read_report("fit.json")
    for field in ("training_records_sha256", "selected_because", "unlabelled_trials"):
        del old[field]
    for model in old["models"].values():
        del model["sha256"]
    study.bundle.write_report("fit.json", old)
    tested = study.evaluate()
    summary = study.report()
    assert isinstance(summary, dict)
    assert (summary["evaluation"], summary["withheld"]) == (tested, [])
    assert "Model `logistic`" in study.report(as_markdown=True)


def test_an_evaluation_from_before_another_selection_is_withheld(tmp_path: Path) -> None:
    """Selection trials decide which model counts, but they do not change a model file."""
    study = study_at(tmp_path / "s.hb")
    before = study.train()
    study.evaluate()
    labels = study.bundle.read_labels()
    study.bundle.write_labels([x for x in labels if not x["trial_id"].startswith("selection-0")])
    after = study.train()
    checksums = [{n: m["sha256"] for n, m in fit["models"].items()} for fit in (before, after)]
    assert checksums[0] == checksums[1]
    summary = study.report()
    assert isinstance(summary, dict)
    assert summary["evaluation"] is None
    assert "the data for training have changed since; run test again" in summary["withheld"][0]
    study.evaluate()
    assert study.report()["evaluation"] is not None  # type: ignore[index]


@pytest.mark.parametrize(
    ("withdrawn", "withheld"),
    [("fit-0/A/X", True), ("lossy/A/X", False), ("test-0/A/X", True)],
)
def test_a_withdrawal_reaches_the_evaluation(
    tmp_path: Path, withdrawn: str, withheld: bool
) -> None:
    """No model learned from the trial that lost events, so the evaluation does not need it."""
    lossy = trial("lossy", "A", "X", KNOWN["A"], dropped_events=3)
    study = study_at(tmp_path / "s.hb", [*known(), *far_outsiders(), lossy])
    study.train(challenger=None)
    study.evaluate()
    study.withdraw(withdrawn, "consent withdrawn")
    node = study.bundle.read_ledger()["graph"]["nodes"]["report/evaluation.json"]
    assert node["revoked"] is withheld


def test_an_evaluation_whose_training_was_withdrawn_is_withheld(tmp_path: Path) -> None:
    study = study_at(tmp_path / "s.hb")
    study.train()
    study.evaluate()
    study.withdraw("selection-0/A/X", "consent withdrawn")
    summary = study.report()
    assert isinstance(summary, dict)
    assert summary["fit"] is None and summary["evaluation"] is None
    assert summary["withheld"][-1].endswith("missing or withheld; run fit and test again")


def swap_labels(bundle: RunBundle, block: str) -> None:
    labels = bundle.read_labels()
    for label in labels:
        if label["trial_id"].startswith(block):
            label["target"] = {"A": "B", "B": "A"}[label["target"]]
    bundle.write_labels(labels)


def drop_recording(bundle: RunBundle, trial_id: str) -> None:
    rows = bundle.read_observations()
    bundle.write_observations([row for row in rows if row["trial_id"] != trial_id])


def change_context(bundle: RunBundle, trial_id: str, **changed: Any) -> None:
    rows = bundle.read_context()
    bundle.write_context([row | changed if row["trial_id"] == trial_id else row for row in rows])


@pytest.mark.parametrize(
    ("change", "again"),
    [
        (lambda b: swap_labels(b, "test-0/"), "the test data changed"),
        (lambda b: drop_recording(b, "test-0/A/X"), "the test data changed"),
        (lambda b: change_context(b, "test-0/A/X", site="new"), "the test data changed"),
        (lambda b: swap_labels(b, "fit-0/"), "the training data changed"),
        (lambda b: drop_recording(b, "selection-0/A/X"), "the training data changed"),
    ],
    ids=["test labels", "test recording", "test context", "fit labels", "selection recording"],
)
def test_an_evaluation_of_data_that_changed_since_is_withheld(
    tmp_path: Path, change: Callable[[RunBundle], None], again: str
) -> None:
    study = study_at(tmp_path / "a.hb")
    study.train()
    study.evaluate()
    shutil.copytree(tmp_path / "a.hb", tmp_path / "b.hb")
    change(study.bundle)
    summary = study.report()
    assert isinstance(summary, dict)
    assert summary["fit"] is not None and summary["evaluation"] is None
    assert again in summary["withheld"][0]
    with pytest.raises(ValueError, match=again):
        hb.compare_runs(tmp_path / "b.hb", tmp_path / "a.hb")
    study.train()
    tested = study.evaluate()
    assert study.report()["evaluation"] == tested  # type: ignore[index]


@pytest.mark.parametrize("accepted", [True, False], ids=["planned again", "only edited"])
@pytest.mark.parametrize(
    ("setting", "why"),
    [
        (
            "[gate]\nmax_outsider_naming_rate = 0.5",
            r"gate\.max_outsider_naming_rate in study\.toml changed since training, from 0\.1 to "
            r"0\.5; run fit and test again",
        ),
        (
            'claim = "model_release"',
            "claim in study.toml changed since the test, from .* run test again",
        ),
        ('vary = ["runner"]', "vary in study.toml changed since the test, from .* run test again"),
    ],
    ids=["limit", "claim", "vary"],
)
def test_an_evaluation_under_other_settings_is_withheld(
    tmp_path: Path, setting: str, why: str, accepted: bool
) -> None:
    study = study_at(tmp_path / "a.hb")
    study.train()
    tested = study.evaluate()
    shutil.copytree(tmp_path / "a.hb", tmp_path / "b.hb")
    path = study.bundle.study_toml_path
    before = path.read_text()
    name = setting.split(" = ")[0]
    kept = [line for line in before.splitlines() if not line.startswith(f"{name} = ")]
    path.write_text("\n".join([*kept, setting, ""]))
    if accepted:
        study.plan()
    summary = study.report()
    assert isinstance(summary, dict)
    assert summary["evaluation"] is None
    assert re.search(why, summary["withheld"][0])
    with pytest.raises(ValueError, match=why):
        hb.compare_runs(tmp_path / "b.hb", tmp_path / "a.hb")

    # Another comment changes no setting, and the old settings are the ones of the test.
    path.write_text(f"# As it was.\n{before}")
    assert study.report()["evaluation"] == tested  # type: ignore[index]


def test_text_from_a_file_cannot_add_lines_to_a_report(tmp_path: Path) -> None:
    study = study_at(tmp_path / "s.hb")
    study.train()
    study.evaluate()
    # Recordings cannot hold such text, but a report may come from somewhere else.
    evaluation = study.bundle.read_report("evaluation.json")
    evaluation["warnings"].append("\x1b[2Jodd\n- Model `fake`: always right")
    study.bundle.write_report("evaluation.json", evaluation)
    markdown = study.report(as_markdown=True)
    assert isinstance(markdown, str)
    assert "\x1b" not in markdown and "\n- Model `fake`" not in markdown
    assert r"- Warning: `\u{1b}[2Jodd\n- Model 'fake': always right`" in markdown


def test_a_study_that_lost_its_grouping_field_can_still_be_reported(tmp_path: Path) -> None:
    rows = known() + far_outsiders()
    for row in rows:
        row["context"] = {"site": row["block"]}
    study = study_at(tmp_path / "s.hb", rows, extra='group_by = ["site"]')
    study.train()
    study.evaluate()
    assert study.report()["evaluation"] is not None  # type: ignore[index]
    # One gap is filled from the other runs of the task, so all of them have to lose it.
    for row in rows:
        if row["block"] == "test-0":
            change_context(study.bundle, row["trial_id"], site=None)
    withheld = study.report()["withheld"]  # type: ignore[index]
    assert "cannot be checked against the study: group_by uses site" in withheld[0]


def test_a_missing_or_revoked_report_says_which_step_to_run(tmp_path: Path) -> None:
    study = study_at(tmp_path / "s.hb")
    with pytest.raises(ValueError, match=r"fit\.json has not been written yet; run fit first"):
        study.evaluate()
    study.train()
    with pytest.raises(ValueError, match="it was not tested yet; run test on it first"):
        hb.compare_runs(tmp_path / "s.hb", tmp_path / "s.hb")
    study.evaluate()
    study.withdraw("selection-0/A/X", "consent withdrawn")
    with pytest.raises(ValueError, match="a trial that it used was withdrawn; run fit again"):
        study.evaluate()
    study.withdraw("test-0/A/X", "consent withdrawn")
    with pytest.raises(ValueError, match="a trial that it used was withdrawn; run test again"):
        hb.compare_runs(tmp_path / "s.hb", tmp_path / "s.hb")


def test_known_trials_without_a_label_are_counted_and_warned_about(tmp_path: Path) -> None:
    rows = known() + far_outsiders()
    for row in rows:
        row["labelled"] = not row["trial_id"].startswith(("fit-0", "fit-1", "test-0/A", "outsider"))
    study = study_at(tmp_path / "s.hb", rows)
    (warning,) = [w for w in study.plan()["warnings"] if "known trials" in w]
    assert warning.startswith("10 known trials (fit-0/A/X, fit-0/A/Y, fit-0/B/X, ...) without a")
    report = study.train(challenger=None)
    assert report["unlabelled_trials"] == {"fit": 8}
    assert report["models"]["logistic"]["fit_trials"] == 16


def test_a_test_without_any_trial_left_says_why(tmp_path: Path) -> None:
    study = study_at(tmp_path / "s.hb")
    study.train(challenger=None)
    for row in known({"test": 4}):
        study.withdraw(row["trial_id"], "consent withdrawn")
    with pytest.raises(ValueError, match="all 16 test trials of known agents were withdrawn"):
        study.evaluate()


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
    study.withdraw("outsider_test-o0/D/X", "consent withdrawn")
    study.train(challenger=None)
    card = study.evaluate()["models"]["logistic"]["scorecard"]
    assert (card["known"]["correct"], card["known"]["withdrawn"]) == (15, 1)
    assert (card["outsider"]["assigned"], card["outsider"]["withdrawn"]) == (9, 1)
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


def test_a_field_of_your_own_is_one_condition_and_a_session_id_is_none(tmp_path: Path) -> None:
    rows = known() + far_outsiders()
    for i, row in enumerate(rows):
        row["context"]["session"] = f"s{i}"
        if row["split"] == "test":
            row["context"]["note"] = "seen"
    study = study_at(tmp_path / "s.hb", rows)
    assert all("factors_json" not in record for record in study.bundle.read_context())
    study.train(challenger=None)
    report = study.evaluate()
    unseen = "16 of 26 test trials ran on note = seen, unlike every trial the model learned from"
    assert report["warnings"] == [unseen]
    assert set(report["models"]["logistic"]["slices"]) == {"note", "runner"}
    assert report["models"]["logistic"]["wide_fields"] == {}


def test_a_pair_agrees_in_every_other_factor_that_the_study_varies(tmp_path: Path) -> None:
    rows = known()
    for row in rows:
        row["context"]["platform"] = "mac" if row["runner"] == "X" else "linux"

    def pairs(name: str, vary: str) -> tuple[int, int]:
        extra = f"outside_candidate_test = false\nvary = {vary}"
        study = study_at(tmp_path / name, rows, extra=extra)
        study.train(challenger=None)
        found = study.evaluate()["models"]["logistic"]["scorecard"]["paired_sensitivity"]
        return found["runner_pairs"], found["agent_pairs"]

    assert pairs("one.hb", '["runner"]') == (8, 8)
    assert pairs("two.hb", '["runner", "platform"]') == (0, 8)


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


def test_runs_with_other_training_data_are_not_called_alike(tmp_path: Path) -> None:
    """The second run has too little in common between its agents, and learned from less."""
    rows = known() + far_outsiders()
    first = study_at(tmp_path / "a.hb", rows)
    early = ("fit", "selection")
    apart = [
        r for r in rows if r["split"] not in early or (r["agent"] == "A") == (r["runner"] == "X")
    ]
    second = study_at(tmp_path / "b.hb", apart)
    for study in (first, second):
        study.train(challenger=None, allow_negative_control=True)
        study.evaluate()
    found = hb.compare_runs(tmp_path / "a.hb", tmp_path / "b.hb")
    assert found["compared_trials"] == 16
    assert found["training_data"] == "different"
    assert found["changed_settings"] == {"negative_control": {"a": False, "b": True}}
    assert (found["negative_control_a"], found["negative_control_b"]) == (False, True)


def test_a_run_trained_again_must_be_tested_again_before_comparing(tmp_path: Path) -> None:
    """The old evaluation would say that the new training changed nothing."""
    study = study_at(tmp_path / "a.hb")
    study.train()
    study.evaluate()
    shutil.copytree(tmp_path / "a.hb", tmp_path / "b.hb")
    second = hb.Study(tmp_path / "b.hb")
    second.train(estimator="majority", challenger=None)
    with pytest.raises(ValueError, match=r"cannot compare .*b\.hb: .* tested other models"):
        hb.compare_runs(tmp_path / "a.hb", tmp_path / "b.hb")
    second.evaluate()
    found = hb.compare_runs(tmp_path / "a.hb", tmp_path / "b.hb")
    assert found["changed_settings"] == {"model": {"a": "logistic", "b": "majority"}}
    assert found["training_data"] == "same"


def test_fit_test_and_compare_print_one_screen_or_everything(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    study_at(tmp_path / "s.hb")
    path = str(tmp_path / "s.hb")

    def output(*args: str) -> str:
        assert main(list(args)) == 0
        return capfd.readouterr().out

    text = output("fit", path)
    assert "logistic was asked for first, and no other model did better" in " ".join(text.split())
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
