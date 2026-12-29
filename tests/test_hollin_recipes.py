"""Tests for the `hollin` training environment (Protocol A, white_tree, and Protocol B)."""

from __future__ import annotations

import numpy as np
import pytest

from halbrand.hollin import (
    CellPurityBaseline,
    ContextShortcutDiagnostic,
    LogisticBaseline,
    MajorityBaseline,
    RobustContinuityComparator,
    ScoringBatch,
    SingleFeatureBaseline,
    TrainingBatch,
    WhiteTreeChallenger,
    compute_agent_scorecard,
    evaluate_continuity_cohort,
    select_continuity_threshold,
)
from halbrand.hollin.open_set import fit_and_calibrate_estimator


def _synthetic_batches() -> tuple[TrainingBatch, ScoringBatch, list[str], ScoringBatch]:
    rng = np.random.default_rng(111)
    n = 80
    xa = rng.normal(loc=[2.0, 0.2, 1.0], scale=0.3, size=(n // 2, 3))
    xb = rng.normal(loc=[0.2, 2.0, 1.0], scale=0.3, size=(n // 2, 3))
    x = np.vstack([xa, xb])
    labels = ["A"] * (n // 2) + ["B"] * (n // 2)
    keys = ["read>open"] * (n // 2) + ["open>read"] * (n // 2)
    train = TrainingBatch(
        values=x,
        validity_mask=np.ones_like(x, dtype=bool),
        labels=labels,
        feature_names=["f_read_open", "f_open_read", "f_points"],
        units=["count", "count", "count"],
        exact_keys=keys,
        view_name="path_v1",
        view_revision="gil-1.0.0",
        cutoff_ms=800,
    )

    x_eval = np.vstack(
        [
            rng.normal(loc=[2.0, 0.2, 1.0], scale=0.3, size=(10, 3)),
            rng.normal(loc=[0.2, 2.0, 1.0], scale=0.3, size=(10, 3)),
        ]
    )
    eval_labels = ["A"] * 10 + ["B"] * 10
    eval_batch = ScoringBatch(
        values=x_eval,
        validity_mask=np.ones_like(x_eval, dtype=bool),
        feature_names=["f_read_open", "f_open_read", "f_points"],
        units=["count", "count", "count"],
        exact_keys=["read>open"] * 10 + ["open>read"] * 10,
        states=["issued"] * 20,
        view_name="path_v1",
        view_revision="gil-1.0.0",
        cutoff_ms=800,
    )

    # Far-away outsider cluster
    x_out = rng.normal(loc=[10.0, 10.0, 10.0], scale=0.2, size=(10, 3))
    out_batch = ScoringBatch(
        values=x_out,
        validity_mask=np.ones_like(x_out, dtype=bool),
        feature_names=["f_read_open", "f_open_read", "f_points"],
        units=["count", "count", "count"],
        exact_keys=["open>open"] * 10,
        states=["issued"] * 10,
        view_name="path_v1",
        view_revision="gil-1.0.0",
        cutoff_ms=800,
    )
    return train, eval_batch, eval_labels, out_batch


def test_protocol_a_estimators_open_set_gate_and_column_swap_guard() -> None:
    train, eval_batch, eval_labels, out_batch = _synthetic_batches()

    for est in (
        MajorityBaseline(),
        SingleFeatureBaseline(),
        CellPurityBaseline(min_support=5, min_purity=0.75),
        LogisticBaseline(),
        WhiteTreeChallenger(),
    ):
        est.fit(train, seed=111)
        margins = est.score(eval_batch)
        assert margins.scores.shape == (20, 2)

    # Fit and calibrate white_tree challenger
    wt, gate = fit_and_calibrate_estimator(
        WhiteTreeChallenger(),
        train,
        eval_batch,
        eval_labels,
        outsider_cal_batch=out_batch,
        seed=111,
    )
    wt_margins = wt.score(eval_batch)
    wt_x = wt.preprocessor.transform(eval_batch)
    decisions = gate.decide(eval_batch, wt_margins, wt_x, model_name="white_tree")
    assert sum(1 for d in decisions if d["state"] == "issued") >= 16

    # Outsider cluster should trigger OOD abstention
    out_decisions = gate.decide(
        out_batch,
        wt.score(out_batch),
        wt.preprocessor.transform(out_batch),
        model_name="white_tree",
    )
    assert all(d["state"] == "abstain" for d in out_decisions)

    # Blueprint Fault 10: reordered feature columns with identical shape must fail before inference
    swapped = ScoringBatch(
        values=eval_batch.values,
        validity_mask=eval_batch.validity_mask,
        feature_names=["f_open_read", "f_read_open", "f_points"],
        units=eval_batch.units,
        exact_keys=eval_batch.exact_keys,
        states=eval_batch.states,
        view_name=eval_batch.view_name,
        view_revision=eval_batch.view_revision,
        cutoff_ms=eval_batch.cutoff_ms,
    )
    with pytest.raises(ValueError, match="column order mismatch"):
        wt.score(swapped)


def test_context_shortcut_diagnostic_and_all_abstain_scorecard() -> None:
    ctx = [{"runner": "X"} for _ in range(10)] + [{"runner": "Y"} for _ in range(10)]
    labels = ["A"] * 10 + ["B"] * 10
    diag = ContextShortcutDiagnostic().fit(ctx, labels, seed=111)
    assert diag.accuracy(ctx, labels) == 1.0

    # Blueprint Fault 07: all-abstain model has 0 coverage and undefined selective_error
    abstain_rows = [
        {
            "trial_id": f"t-{i}",
            "block_id": f"b-{i // 2}",
            "true_label": "A" if i % 2 == 0 else "B",
            "runner": "X",
            "state": "abstain",
            "pred_label": None,
            "raw_score": 0.4,
        }
        for i in range(6)
    ]
    sc = compute_agent_scorecard(abstain_rows)
    assert sc["known"]["coverage"] == 0.0
    assert sc["known"]["selective_error"] is None
    assert sc["known"]["passes_coverage_gate"] is False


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
