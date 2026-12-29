"""Protocol A open-set abstention gating and full Blueprint p. 30 scorecard evaluation."""

from __future__ import annotations

from collections import Counter, defaultdict
from dataclasses import dataclass
from typing import Any

import numpy as np

from halbrand._bridge import brier_calibration, grouped_bootstrap_ci, zero_error_upper_bound
from halbrand.hollin.contracts import AgentEstimator, Margins, ScoringBatch, TrainingBatch


@dataclass
class OpenSetGate:
    """Calibrated open-set rejection rule combining top-score threshold and OOD distance ceiling."""

    min_top_score: float = 0.55
    min_margin_gap: float = 0.10
    max_ood_z_distance: float = 4.5
    known_centroid_: np.ndarray | None = None
    known_std_: np.ndarray | None = None

    def fit_ood_reference(self, train_x: np.ndarray) -> OpenSetGate:
        self.known_centroid_ = np.mean(train_x, axis=0)
        std = np.std(train_x, axis=0)
        self.known_std_ = np.where(std > 1e-6, std, 1.0)
        return self

    def calibrate(
        self,
        cal_margins: Margins,
        cal_x: np.ndarray,
        cal_labels: list[str],
        *,
        outsider_margins: Margins | None = None,
        outsider_x: np.ndarray | None = None,
        max_outsider_naming_rate: float = 0.10,
    ) -> OpenSetGate:
        """Selects operating point on calibration data only (Blueprint p. 27)."""
        cal_dists = self._ood_distances(cal_x)
        top_scores = np.max(cal_margins.scores, axis=1)
        candidates_t = sorted({0.5, 0.55, 0.6, 0.65, 0.7, 0.75, 0.8, 0.85, 0.9})
        candidates_d = (
            sorted({float(np.quantile(cal_dists, q)) for q in (0.90, 0.95, 0.99, 1.0)} | {4.5})
            if cal_dists.size > 0
            else [4.5]
        )

        best_tuple: tuple[float, float, float, float] | None = None
        for t in candidates_t:
            for d_max in candidates_d:
                if outsider_margins is not None and outsider_x is not None and len(outsider_x) > 0:
                    out_top = np.max(outsider_margins.scores, axis=1)
                    out_dist = self._ood_distances(outsider_x)
                    out_named = np.sum((out_top >= t) & (out_dist <= d_max))
                    out_rate = float(out_named) / float(len(outsider_x))
                    if out_rate > max_outsider_naming_rate:
                        continue
                # Maximize correct issued known predictions on calibration set
                issued_mask = (top_scores >= t) & (cal_dists <= d_max)
                preds = [cal_margins.classes[int(i)] for i in np.argmax(cal_margins.scores, axis=1)]
                correct = sum(
                    1
                    for ok, pred, true in zip(issued_mask, preds, cal_labels, strict=True)
                    if ok and pred == true
                )
                wrong = sum(
                    1
                    for ok, pred, true in zip(issued_mask, preds, cal_labels, strict=True)
                    if ok and pred != true
                )
                score_obj = (float(correct - 2 * wrong), float(correct), -t, -d_max)
                if best_tuple is None or score_obj > best_tuple:
                    best_tuple = score_obj
                    self.min_top_score = t
                    self.max_ood_z_distance = d_max
        return self

    def _ood_distances(self, x: np.ndarray) -> np.ndarray:
        if self.known_centroid_ is None or self.known_std_ is None or x.shape[0] == 0:
            return np.zeros(x.shape[0], dtype=np.float64)
        z = (x - self.known_centroid_) / self.known_std_
        return np.sqrt(np.mean(z * z, axis=1))

    def decide(
        self,
        batch: ScoringBatch,
        margins: Margins,
        transformed_x: np.ndarray,
        *,
        question: str = "model_family",
        model_name: str = "candidate",
    ) -> list[dict[str, Any]]:
        """Emits Blueprint p. 32 scoped assessment objects with explicit silence states."""
        dists = self._ood_distances(transformed_x)
        assessments: list[dict[str, Any]] = []

        for i in range(len(batch.states)):
            row_state = batch.states[i]
            row_scores = margins.scores[i]
            order = np.argsort(row_scores)[::-1]
            top_idx = int(order[0])
            top_score = float(row_scores[top_idx])
            second_score = float(row_scores[int(order[1])]) if len(order) > 1 else 0.0
            gap = top_score - second_score
            ood_dist = float(dists[i])

            if row_state in ("insufficient", "unsupported", "degraded"):
                state = row_state
                reason = f"upstream_{row_state}_evidence"
                label = None
            elif ood_dist > self.max_ood_z_distance:
                state = "abstain"
                reason = "out_of_distribution_distance"
                label = None
            elif top_score < self.min_top_score or gap < self.min_margin_gap:
                state = "abstain"
                reason = "candidate_ambiguity"
                label = None
            else:
                state = "issued"
                reason = "passed_frozen_gate"
                label = margins.classes[top_idx]

            assessments.append(
                {
                    "question": question,
                    "state": state,
                    "reason": reason,
                    "candidate_set": batch.candidate_set_version,
                    "view": batch.view_name,
                    "as_of_ms": int(batch.cutoff_ms),
                    "score_kind": margins.score_kind,
                    "model": model_name,
                    "label": label,
                    "raw_score": top_score,
                    "calibrated_score": (
                        top_score if margins.score_kind.endswith("probability") else None
                    ),
                    "ood_distance": ood_dist,
                }
            )
        return assessments


def paired_factor_switches(
    records: list[dict[str, Any]],
) -> dict[str, Any]:
    """Measures prediction flips across matched `(block_id, candidate, runner)` pairs.

    Each record requires `block_id`, `true_label`, `runner`, `state`, and `pred_label`.
    """
    by_block: dict[str, list[dict[str, Any]]] = defaultdict(list)
    for r in records:
        by_block[r["block_id"]].append(r)

    runner_pairs = 0
    runner_switches_all = 0
    runner_switches_both_issued = 0
    agent_pairs = 0
    agent_switches_all = 0
    agent_switches_both_issued = 0

    for rows in by_block.values():
        # Runner swaps (same agent, different runner)
        by_agent: dict[str, list[dict[str, Any]]] = defaultdict(list)
        by_runner: dict[str, list[dict[str, Any]]] = defaultdict(list)
        for r in rows:
            by_agent[r["true_label"]].append(r)
            by_runner[r["runner"]].append(r)

        for grp in by_agent.values():
            grp_sorted = sorted(grp, key=lambda x: x["runner"])
            for i in range(len(grp_sorted)):
                for j in range(i + 1, len(grp_sorted)):
                    a, b = grp_sorted[i], grp_sorted[j]
                    runner_pairs += 1
                    if (a["state"], a["pred_label"]) != (b["state"], b["pred_label"]):
                        runner_switches_all += 1
                    if (
                        a["state"] == "issued"
                        and b["state"] == "issued"
                        and a["pred_label"] != b["pred_label"]
                    ):
                        runner_switches_both_issued += 1

        for grp in by_runner.values():
            grp_sorted = sorted(grp, key=lambda x: x["true_label"])
            for i in range(len(grp_sorted)):
                for j in range(i + 1, len(grp_sorted)):
                    a, b = grp_sorted[i], grp_sorted[j]
                    agent_pairs += 1
                    if (a["state"], a["pred_label"]) != (b["state"], b["pred_label"]):
                        agent_switches_all += 1
                    if (
                        a["state"] == "issued"
                        and b["state"] == "issued"
                        and a["pred_label"] != b["pred_label"]
                    ):
                        agent_switches_both_issued += 1

    return {
        "runner_pairs": runner_pairs,
        "change_runner_all_state": runner_switches_all,
        "change_runner_both_issued": runner_switches_both_issued,
        "agent_pairs": agent_pairs,
        "change_agent_all_state": agent_switches_all,
        "change_agent_both_issued": agent_switches_both_issued,
    }


def compute_agent_scorecard(
    known_rows: list[dict[str, Any]],
    outsider_rows: list[dict[str, Any]] | None = None,
    *,
    min_useful_coverage: float = 0.05,
    seed: int = 111,
) -> dict[str, Any]:
    """Computes the full Blueprint pp. 30-31 denominator-preserving scorecard.

    Each row has `trial_id`, `block_id`, `true_label`, `runner`, `state`, `pred_label`,
    and optional `raw_score`.
    """
    outsiders = outsider_rows or []
    state_counts = Counter(r["state"] for r in known_rows)
    n_assigned = len(known_rows)
    issued_rows = [r for r in known_rows if r["state"] == "issued"]
    n_issued = len(issued_rows)
    n_correct = sum(1 for r in issued_rows if r["pred_label"] == r["true_label"])
    n_wrong = n_issued - n_correct

    known_coverage = (n_issued / n_assigned) if n_assigned > 0 else 0.0
    # Blueprint Fault 07: selective error is undefined (None) when zero names are issued.
    selective_error = (n_wrong / n_issued) if n_issued > 0 else None
    passes_coverage_gate = known_coverage >= min_useful_coverage and n_issued > 0

    # Per-candidate recall over all assigned trials
    per_candidate: dict[str, dict[str, Any]] = {}
    for cand in sorted({r["true_label"] for r in known_rows}):
        c_rows = [r for r in known_rows if r["true_label"] == cand]
        c_correct = sum(
            1 for r in c_rows if r["state"] == "issued" and r["pred_label"] == cand
        )
        per_candidate[cand] = {
            "assigned": len(c_rows),
            "correct": c_correct,
            "recall": c_correct / len(c_rows) if c_rows else 0.0,
        }

    # Joint task success: blocks where EVERY assigned known row is issued and correct
    by_block: dict[str, list[dict[str, Any]]] = defaultdict(list)
    for r in known_rows:
        by_block[r["block_id"]].append(r)
    joint_success_blocks = [
        b
        for b, rows in sorted(by_block.items())
        if all(r["state"] == "issued" and r["pred_label"] == r["true_label"] for r in rows)
    ]

    # Outsider naming over both assigned and eligible outsiders
    out_states = Counter(r["state"] for r in outsiders)
    n_out_assigned = len(outsiders)
    n_out_eligible = sum(
        1 for r in outsiders if r["state"] not in ("insufficient", "unsupported", "degraded")
    )
    n_out_named = sum(1 for r in outsiders if r["state"] == "issued")

    # Block-level bootstrap uncertainty over known accuracy
    block_clusters = [
        (
            float(
                sum(
                    1
                    for r in rows
                    if r["state"] == "issued" and r["pred_label"] == r["true_label"]
                )
            ),
            float(len(rows)),
        )
        for _, rows in sorted(by_block.items())
    ]
    bootstrap_accuracy = (
        grouped_bootstrap_ci(block_clusters, n_resamples=500, alpha=0.05, seed=seed)
        if len(block_clusters) >= 2
        else None
    )

    zero_err_bound = (
        zero_error_upper_bound(len(by_block), 0.05)
        if n_wrong == 0 and len(by_block) > 0
        else None
    )

    # Proper Brier calibration on issued rows with valid probability scores
    cal_probs = [
        float(r["raw_score"])
        for r in issued_rows
        if r.get("raw_score") is not None and 0.0 <= float(r["raw_score"]) <= 1.0
    ]
    cal_outcomes = [
        bool(r["pred_label"] == r["true_label"])
        for r in issued_rows
        if r.get("raw_score") is not None and 0.0 <= float(r["raw_score"]) <= 1.0
    ]
    calibration = brier_calibration(cal_probs, cal_outcomes, num_bins=5) if cal_probs else None

    return {
        "known": {
            "assigned": n_assigned,
            "issued": n_issued,
            "correct": n_correct,
            "wrong": n_wrong,
            "abstain": state_counts["abstain"],
            "insufficient": state_counts["insufficient"],
            "unsupported": state_counts["unsupported"],
            "degraded": state_counts["degraded"],
            "coverage": known_coverage,
            "selective_error": selective_error,
            "passes_coverage_gate": passes_coverage_gate,
            "per_candidate": per_candidate,
        },
        "joint_task_success": {
            "scheduled_blocks": len(by_block),
            "passed_blocks": len(joint_success_blocks),
            "rate": len(joint_success_blocks) / len(by_block) if by_block else 0.0,
            "blocks": joint_success_blocks,
        },
        "outsider": {
            "assigned": n_out_assigned,
            "eligible": n_out_eligible,
            "named_wrongly": n_out_named,
            "abstain": out_states["abstain"],
            "insufficient": out_states["insufficient"],
            "unsupported": out_states["unsupported"],
            "naming_rate_assigned": (n_out_named / n_out_assigned) if n_out_assigned > 0 else 0.0,
            "naming_rate_eligible": (n_out_named / n_out_eligible) if n_out_eligible > 0 else 0.0,
        },
        "paired_sensitivity": paired_factor_switches(known_rows),
        "uncertainty": {
            "independent_blocks": len(by_block),
            "bootstrap_block_accuracy": bootstrap_accuracy,
            "zero_error_95_upper_limit": zero_err_bound,
        },
        "calibration": calibration,
    }


def fit_and_calibrate_estimator(
    estimator: AgentEstimator,
    train: TrainingBatch,
    cal_batch: ScoringBatch | None = None,
    cal_labels: list[str] | None = None,
    *,
    outsider_cal_batch: ScoringBatch | None = None,
    seed: int = 111,
) -> tuple[AgentEstimator, OpenSetGate]:
    """Fits an estimator strictly on `train`, then calibrates its open-set gate on `cal_batch`."""
    estimator.fit(train, seed=seed)
    preproc = estimator.preprocessor  # type: ignore[attr-defined]
    train_x = preproc.transform_training(train)
    gate = OpenSetGate().fit_ood_reference(train_x)
    if cal_batch is not None and cal_labels is not None and len(cal_labels) > 0:
        cal_margins = estimator.score(cal_batch)
        cal_x = preproc.transform(cal_batch)
        out_m = estimator.score(outsider_cal_batch) if outsider_cal_batch is not None else None
        out_x = preproc.transform(outsider_cal_batch) if outsider_cal_batch is not None else None
        gate.calibrate(cal_margins, cal_x, cal_labels, outsider_margins=out_m, outsider_x=out_x)
    return estimator, gate
