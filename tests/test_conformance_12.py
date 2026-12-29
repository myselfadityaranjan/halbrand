"""Blueprint Page-40 12-Fault Conformance Suite (each fault with failing and positive controls)."""

from __future__ import annotations

import json
from collections import defaultdict
from pathlib import Path

import numpy as np
import pytest

import halbrand as hb
from halbrand.hollin import (
    ContinuityComparison,
    ScoringBatch,
    TrainingBatch,
    WhiteTreeChallenger,
    compute_agent_scorecard,
    evaluate_continuity_cohort,
    select_continuity_threshold,
)
from halbrand.niniel import (
    companion_agent_cohort,
    companion_continuity_cohort,
    east_west_panel,
    grey_havens_archive,
)
from halbrand.storage import RunBundle

WEST_GATE = Path(__file__).resolve().parent / "fixtures" / "west_gate"


def test_fault_01_runner_shortcut(tmp_path: Path) -> None:
    """01 Runner shortcut: refuse unqualified fit on diagonal A/X, B/Y; allow negative control."""
    cohort = companion_agent_cohort(fit_blocks=6, test_blocks=4)
    labels = {lbl["trial_id"]: lbl["target"] for lbl in cohort["labels"]}
    ctx = {c["trial_id"]: c for c in cohort["context"]}

    # Keep only diagonal (A, X) and (B, Y) in fit partition
    def keep_diag(tid: str, split: str) -> bool:
        if split != "fit":
            return True
        return (labels[tid], ctx[tid]["runner"]) in {("A", "X"), ("B", "Y")}

    splits_map = {s["trial_id"]: s["role"] for s in cohort["splits"]}
    keep_ids = {
        a["trial_id"]
        for a in cohort["assignments"]
        if keep_diag(a["trial_id"], splits_map[a["trial_id"]])
    }

    bundle = RunBundle.init(tmp_path / "diag.hb", cohort["study_toml"])
    bundle.write_assignments([a for a in cohort["assignments"] if a["trial_id"] in keep_ids])
    bundle.write_observations([o for o in cohort["observations"] if o["trial_id"] in keep_ids])
    bundle.write_context([c for c in cohort["context"] if c["trial_id"] in keep_ids])
    bundle.write_labels([lbl for lbl in cohort["labels"] if lbl["trial_id"] in keep_ids])
    bundle.write_splits([s for s in cohort["splits"] if s["trial_id"] in keep_ids])

    study = hb.Study(bundle.root)
    plan = study.plan()
    assert plan["status"] == "confounded_no_overlap"
    assert plan["coverage"]["missing_count"] > 0

    with pytest.raises(ValueError, match="refusing unqualified attribution training"):
        study.train(estimator="logistic", challenger=None)

    # Explicitly labeled negative control is permitted for diagnostic comparison
    fit = study.train(estimator="logistic", challenger=None, allow_negative_control=True)
    assert "logistic" in fit["models"]

    # Positive control: crossed study passes cleanly
    crossed = hb.Study.synthetic(tmp_path / "crossed.hb", preset="companion")
    assert crossed.plan()["status"] == "crossed"


def test_fault_02_related_splits() -> None:
    """02 Related splits: clone/sibling crossing partition boundaries fails and names group."""
    valid = [
        {"trial_id": "t1", "group_id": "lineage-alpha", "role": "fit", "excluded_reason": None},
        {"trial_id": "t2", "group_id": "lineage-alpha", "role": "fit", "excluded_reason": None},
        {"trial_id": "t3", "group_id": "lineage-beta", "role": "test", "excluded_reason": None},
    ]
    assert hb.verify_disjoint_splits(valid) is True

    leaked = list(valid) + [
        {"trial_id": "t4", "group_id": "lineage-alpha", "role": "test", "excluded_reason": None}
    ]
    with pytest.raises(ValueError, match="lineage-alpha"):
        hb.verify_disjoint_splits(leaked)


def test_fault_03_future_evidence() -> None:
    """03 Future evidence: event occurring before cutoff but arriving after cutoff is excluded."""
    trial = [
        {
            "trial_id": "t-clock",
            "observations": [
                {
                    "trial_id": "t-clock",
                    "stream_id": "main",
                    "seq": 0,
                    "event_kind": "read",
                    "occurred_ms": 170,
                    "available_ms": 390,
                    "clock_domain": "service_availability",
                    "unit": "count",
                    "segment_id": 0,
                    "input_mode": "programmatic",
                    "quality_flags": [],
                    "revision": 1,
                },
                {
                    "trial_id": "t-clock",
                    "stream_id": "main",
                    "seq": 1,
                    "event_kind": "open",
                    "occurred_ms": 620,
                    "available_ms": 930,
                    "clock_domain": "service_availability",
                    "unit": "count",
                    "segment_id": 0,
                    "input_mode": "programmatic",
                    "quality_flags": [],
                    "revision": 1,
                },
            ],
        }
    ]
    at_800 = hb.replay_and_extract_batch(trial, 800, "counts_v1")[0]
    assert at_800["replay"]["total_visible_events"] == 1
    assert at_800["replay"]["late_excluded_events"] == 1

    # Positive control at 1000 ms includes both events
    at_1000 = hb.replay_and_extract_batch(trial, 1000, "counts_v1")[0]
    assert at_1000["replay"]["total_visible_events"] == 2
    assert at_1000["replay"]["late_excluded_events"] == 0


def test_fault_04_false_chronology() -> None:
    """04 False chronology: summary-only source rejects order_v1 but allows counts_v1."""
    trial = [
        {
            "trial_id": "t-sum",
            "observations": [
                {
                    "trial_id": "t-sum",
                    "stream_id": "main",
                    "seq": 0,
                    "event_kind": "read",
                    "occurred_ms": 100,
                    "available_ms": 120,
                    "clock_domain": "service_availability",
                    "unit": "count",
                    "segment_id": 0,
                    "input_mode": "programmatic",
                    "quality_flags": [],
                    "revision": 1,
                }
            ],
        }
    ]
    with pytest.raises(ValueError, match="summary_only"):
        hb.replay_and_extract_batch(trial, 500, "order_v1", source_granularity="summary_only")

    ok = hb.replay_and_extract_batch(trial, 500, "counts_v1", source_granularity="summary_only")
    assert ok[0]["view"]["state"] == "issued"


def test_fault_05_colliding_inputs() -> None:
    """05 Colliding inputs: reject disjoint passes at zero budget; deduplicate shared rows."""
    panel = east_west_panel()
    obs_by_t: dict[str, list[dict]] = defaultdict(list)
    for o in panel["observations"]:
        obs_by_t[o["trial_id"]].append(o)
    labels = {lbl["trial_id"]: lbl["target"] for lbl in panel["labels"]}
    opts = {
        "vocabulary": panel["vocabulary"],
        "bit_target_kind": "R",
        "min_timing_pairs": 2,
        "min_path_actions": 2,
        "scroll_burst_pause_ms": 500,
        "allowed_typing_modes": ["mouse_keyboard"],
        "allowed_pointer_modes": ["mouse_keyboard", "programmatic"],
    }
    res450 = hb.replay_and_extract_batch(
        [
            {"trial_id": a["trial_id"], "observations": obs_by_t[a["trial_id"]]}
            for a in panel["assignments"]
        ],
        450,
        "counts_v1",
        options=opts,
    )
    fmap = {x["trial_id"]: x["view"]["exact_key"] for x in res450}
    groups: dict[str, list[tuple[str, str]]] = defaultdict(list)
    outsiders: dict[str, str] = {}
    for a in panel["assignments"]:
        tid = a["trial_id"]
        if a["planned_role"] == "outsider":
            outsiders[tid] = fmap[tid]
        else:
            groups[a["block_id"]].append((fmap[tid], labels[tid]))

    front = hb.compute_frontier(dict(groups), outsiders)
    assert front["curve"][1]["minimum"] == 1  # Zero budget impossible despite each runner passing 1

    # Shared outsider row deduplication check
    shared = hb.compute_frontier(
        {"v": [("q", "A")], "w": [("q", "A")]},
        {"o1": "q", "o2": "q"},
    )
    assert shared["curve"][1]["minimum"] == 2
    assert shared["curve"][2]["minimum"] == 2  # Not double-counted to 4


def test_fault_06_absent_candidate_conflicts_and_unresolved_cap() -> None:
    """06 Absent candidate: conflicting knowns -> impossible; width > cap -> unresolved."""
    conflict = hb.compute_frontier(
        {"east": [("same", "A")], "west": [("same", "B")]},
        {"out1": "other"},
    )
    assert conflict["conflicting_keys"] == ["same"]
    assert conflict["curve"][1]["status"] == "impossible"

    wide_groups = {f"g{i}": [(f"k{i}", "A")] for i in range(17)}
    unresolved = hb.compute_frontier(
        wide_groups, {"o0": "k0"}, enum_width_limit=16, allow_branch_and_bound=False
    )
    assert unresolved["status"] == "unresolved"

    # Positive control: exact branch-and-bound resolves width 17 cleanly
    resolved = hb.compute_frontier(
        wide_groups, {"o0": "k0"}, enum_width_limit=16, allow_branch_and_bound=True
    )
    assert resolved["status"] == "exact"


def test_fault_07_no_names_issued() -> None:
    """07 No names issued: zero coverage -> undefined selective_error and failed coverage gate."""
    silent = [
        {
            "trial_id": f"t-{i}",
            "block_id": f"b-{i // 2}",
            "true_label": "A" if i % 2 == 0 else "B",
            "runner": "X",
            "state": "abstain",
            "pred_label": None,
            "raw_score": 0.5,
        }
        for i in range(4)
    ]
    sc_silent = compute_agent_scorecard(silent)
    assert sc_silent["known"]["coverage"] == 0.0
    assert sc_silent["known"]["selective_error"] is None
    assert sc_silent["known"]["passes_coverage_gate"] is False

    # Positive control
    active = [dict(r, state="issued", pred_label=r["true_label"]) for r in silent]
    sc_active = compute_agent_scorecard(active)
    assert sc_active["known"]["coverage"] == 1.0
    assert sc_active["known"]["selective_error"] == 0.0
    assert sc_active["known"]["passes_coverage_gate"] is True


def test_fault_08_changed_device() -> None:
    """08 Changed device: frozen threshold reports familiar vs shifted slices separately."""
    cohort = companion_continuity_cohort(people_per_cohort=30, min_samples=3, shift=6)

    def to_comps(
        items: list[tuple[bool, int | None]], slice_name: str
    ) -> list[ContinuityComparison]:
        return [
            ContinuityComparison(
                reference_id=f"p-{i}",
                is_genuine=mate,
                state="issued" if d is not None else "insufficient",
                distance=float(d) if d is not None else None,
                consistent=None,
                overlap_count=1 if d is not None else 0,
                reason="ok" if d is not None else "sparse",
                slice_name=slice_name,
            )
            for i, (mate, d) in enumerate(items)
        ]

    thresh = select_continuity_threshold(to_comps(cohort["dev_familiar"], "dev"))
    assert thresh == 2.0
    fam = evaluate_continuity_cohort(to_comps(cohort["eval_familiar"], "familiar"), thresh)
    shf = evaluate_continuity_cohort(to_comps(cohort["eval_shifted"], "shifted"), thresh)
    assert fam["false_nonmatch_rate"] < shf["false_nonmatch_rate"]
    assert fam["mate"]["insufficient"] == 3 and shf["mate"]["insufficient"] == 3


def test_fault_09_dropped_attempts_reconciled(tmp_path: Path) -> None:
    """09 Dropped attempts: planned timed-out trial with zero observations stays in denominator."""
    gh = grey_havens_archive(seed=111)
    bundle = RunBundle.init(tmp_path / "grey_havens.hb", gh["study_toml"])
    bundle.write_assignments(gh["assignments"])
    bundle.write_observations(gh["observations"])
    bundle.write_context(gh["context"])
    bundle.write_labels(gh["labels"])

    assignments = bundle.read_assignments()
    obs_trials = {o["trial_id"] for o in bundle.read_observations()}
    missing_traces = [a for a in assignments if a["trial_id"] not in obs_trials]
    assert len(missing_traces) == 1
    assert missing_traces[0]["terminal_status"] == "timed_out"
    assert missing_traces[0]["reason"] == "browser_navigation_timeout"


def test_fault_10_model_mismatch_reordered_columns() -> None:
    """10 Model mismatch: swapped columns with equal array shape fail prior to inference."""
    compat = json.loads((WEST_GATE / "schema_compat.json").read_text(encoding="utf-8"))
    assert hb.verify_bundle_compatibility(compat["expected"], compat["valid_actual"]) is True
    with pytest.raises(ValueError, match="column order mismatch"):
        hb.verify_bundle_compatibility(compat["expected"], compat["swapped_columns_actual"])

    # Also verify inside hollin WhiteTreeChallenger scoring path
    x = np.array([[1.0, 0.0], [0.0, 1.0], [1.0, 0.1], [0.1, 1.0]])
    train = TrainingBatch(
        values=x,
        validity_mask=np.ones_like(x, dtype=bool),
        labels=["A", "B", "A", "B"],
        feature_names=["col_a", "col_b"],
        units=["count", "count"],
        exact_keys=["a", "b", "a", "b"],
        view_name="counts_v1",
        view_revision="gil-1.0.0",
        cutoff_ms=800,
    )
    wt = WhiteTreeChallenger().fit(train, seed=111)
    bad_batch = ScoringBatch(
        values=x,
        validity_mask=np.ones_like(x, dtype=bool),
        feature_names=["col_b", "col_a"],
        units=["count", "count"],
        exact_keys=["a", "b", "a", "b"],
        states=["issued"] * 4,
        view_name="counts_v1",
        view_revision="gil-1.0.0",
        cutoff_ms=800,
    )
    with pytest.raises(ValueError, match="column order mismatch"):
        wt.score(bad_batch)


def test_fault_11_runtime_overload_bounded_queue() -> None:
    """11 Runtime overload: saturating bounded queue records loss count and degraded state."""
    obs = [
        {
            "trial_id": "t-load",
            "stream_id": "main",
            "seq": i,
            "event_kind": "read",
            "occurred_ms": i * 10,
            "available_ms": i * 10 + 5,
            "clock_domain": "service_availability",
            "unit": "count",
            "segment_id": 0,
            "input_mode": "programmatic",
            "quality_flags": [],
            "revision": 1,
        }
        for i in range(6)
    ]
    overloaded = hb.replay_bounded_queue("t-load", obs, capacity=3, cutoff_ms=100)
    assert overloaded["ingestion"]["dropped_count"] == 3
    assert overloaded["ingestion"]["state"] == "degraded"
    assert overloaded["replay"]["state"] == "degraded"

    # Positive control: sufficient queue capacity remains issued
    healthy = hb.replay_bounded_queue("t-load", obs, capacity=10, cutoff_ms=100)
    assert healthy["ingestion"]["dropped_count"] == 0
    assert healthy["replay"]["state"] == "issued"


def test_fault_12_withdrawal_lineage_taints_and_blocks(tmp_path: Path) -> None:
    """12 Withdrawal: revoking a record taints derived artifacts and blocks future evaluation."""
    study = hb.Study.synthetic(tmp_path / "grey_havens_withdraw.hb", preset="companion")
    study.plan()
    study.train(estimator="logistic", challenger=None)

    # First trial in fit split enters lineage of model/logistic
    fit_tid = [s["trial_id"] for s in study.bundle.read_splits() if s["role"] == "fit"][0]
    impact = study.bundle.revoke_record(fit_tid, "participant_revoked_consent")
    assert impact["requires_retraining"] is True
    assert "model/logistic" in impact["tainted_artifacts"]
    assert impact["audit_entry"]["action"] == "delete_views_and_trigger_retraining_review"

    with pytest.raises(ValueError, match="revoked"):
        study.evaluate(model_name="logistic")
