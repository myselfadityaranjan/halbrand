"""Protocol A open-set abstention gating and full Blueprint p. 30 scorecard evaluation."""

from __future__ import annotations

from collections import Counter, defaultdict
from dataclasses import dataclass, field
from typing import Any

import numpy as np

from halbrand._bridge import brier_calibration, grouped_bootstrap_ci, zero_error_upper_bound
from halbrand.hollin.contracts import AgentEstimator, Margins, ScoringBatch, TrainingBatch
from halbrand.hollin.scorers import finite_array

# States set before scoring; a trial in one of them is never named.
SILENT_STATES = ("insufficient", "unsupported", "degraded")


@dataclass
class OpenSetGate:
    """Decides when a model may name a known agent.

    The gate starts closed and abstains on every trial. `calibrate` opens it only if some
    threshold keeps outsider naming within the limit and does better than saying nothing.
    """

    min_top_score: float = 0.55
    min_margin_gap: float = 0.10
    max_ood_z_distance: float = 4.5
    status: str = "not_calibrated"
    calibration: dict[str, int] = field(default_factory=dict)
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
        require_outsiders: bool = False,
    ) -> OpenSetGate:
        """Chooses the thresholds on calibration data only (Blueprint p. 27)."""
        n_known = len(cal_labels)
        n_out = len(outsider_x) if outsider_x is not None and outsider_margins is not None else 0
        self.calibration = {"known_trials": n_known, "outsider_trials": n_out}
        if n_known == 0:
            self.status = "no_calibration_trials"
            return self
        if n_out == 0 and require_outsiders:
            self.status = "no_calibration_outsiders"
            return self

        distances = self._ood_distances(cal_x)
        best_class = np.argmax(cal_margins.scores, axis=1)
        right = np.array([cal_margins.classes[int(i)] for i in best_class]) == cal_labels
        top_scores = (0.5, 0.55, 0.6, 0.65, 0.7, 0.75, 0.8, 0.85, 0.9)
        limits = {float(np.quantile(distances, q)) for q in (0.90, 0.95, 0.99, 1.0)} | {4.5}

        best: tuple[float, ...] | None = None
        for top_score in top_scores:
            for max_distance in sorted(limits):
                outsiders_named = 0
                if outsider_margins is not None and outsider_x is not None and n_out:
                    out_distances = self._ood_distances(outsider_x)
                    outsiders_named = int(
                        self._passes(outsider_margins, out_distances, top_score, max_distance).sum()
                    )
                    if outsiders_named > max_outsider_naming_rate * n_out:
                        continue
                named = self._passes(cal_margins, distances, top_score, max_distance)
                correct = int((named & right).sum())
                wrong = int((named & ~right).sum())
                # A wrong name costs twice what a right one earns; ties name fewer outsiders.
                value = (correct - 2 * wrong, -outsiders_named, correct, -top_score, -max_distance)
                if best is None or value > best:
                    best = value
                    self.min_top_score = top_score
                    self.max_ood_z_distance = max_distance
                    self.calibration.update(
                        correct=correct, wrong=wrong, outsiders_named=outsiders_named
                    )
        if best is None:
            self.status = "no_threshold_met_outsider_limit"
        elif best[0] <= 0:
            self.status = "no_threshold_beats_silence"
        else:
            self.status = "open"
        return self

    def to_state(self) -> dict[str, Any]:
        reference = None
        if self.known_centroid_ is not None and self.known_std_ is not None:
            reference = {"centre": self.known_centroid_.tolist(), "std": self.known_std_.tolist()}
        return {
            "status": self.status,
            "min_top_score": self.min_top_score,
            "min_margin_gap": self.min_margin_gap,
            "max_ood_z_distance": self.max_ood_z_distance,
            "calibration": self.calibration,
            "reference": reference,
        }

    @classmethod
    def from_state(cls, state: dict[str, Any]) -> OpenSetGate:
        top_score, margin_gap, distance = finite_array(
            [state["min_top_score"], state["min_margin_gap"], state["max_ood_z_distance"]],
            (3,),
            "gate thresholds",
        ).tolist()
        gate = cls(
            top_score,
            margin_gap,
            distance,
            status=str(state["status"]),
            calibration=dict(state["calibration"]),
        )
        if state["reference"] is not None:
            shape = (len(state["reference"]["centre"]),)
            gate.known_centroid_ = finite_array(state["reference"]["centre"], shape, "centre")
            gate.known_std_ = finite_array(state["reference"]["std"], shape, "std")
        return gate

    def _passes(
        self, margins: Margins, distances: np.ndarray, top_score: float, max_distance: float
    ) -> np.ndarray:
        ordered = np.sort(margins.scores, axis=1)
        runner_up = ordered[:, -2] if ordered.shape[1] > 1 else np.zeros(len(ordered))
        passes: np.ndarray = (
            (ordered[:, -1] >= top_score)
            & (ordered[:, -1] - runner_up >= self.min_margin_gap)
            & (distances <= max_distance)
        )
        return passes

    def _ood_distances(self, x: np.ndarray) -> np.ndarray:
        if self.known_centroid_ is None or self.known_std_ is None or x.shape[0] == 0:
            return np.zeros(x.shape[0], dtype=np.float64)
        z = (x - self.known_centroid_) / self.known_std_
        distances: np.ndarray = np.sqrt(np.mean(z * z, axis=1))
        return distances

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
        passes = self._passes(margins, dists, self.min_top_score, self.max_ood_z_distance)
        assessments: list[dict[str, Any]] = []

        for i in range(len(batch.states)):
            row_state = batch.states[i]
            top_idx = int(np.argmax(margins.scores[i]))
            top_score = float(margins.scores[i, top_idx])
            ood_dist = float(dists[i])

            if row_state in SILENT_STATES:
                state = row_state
                reason = f"upstream_{row_state}_evidence"
                label = None
            elif self.status != "open":
                state = "abstain"
                reason = f"gate_closed:{self.status}"
                label = None
            elif ood_dist > self.max_ood_z_distance:
                state = "abstain"
                reason = "out_of_distribution_distance"
                label = None
            elif not passes[i]:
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
                        top_score if margins.score_kind == "calibrated_probability" else None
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
    and optional `raw_score`. Uncertainty is measured across `group_id`, or across blocks if it is
    not given.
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
        c_correct = sum(1 for r in c_rows if r["state"] == "issued" and r["pred_label"] == cand)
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
    n_out_eligible = sum(1 for r in outsiders if r["state"] not in SILENT_STATES)
    n_out_named = sum(1 for r in outsiders if r["state"] == "issued")

    # Trials in one group are related, so the group is the unit of evidence.
    by_group: dict[str, list[dict[str, Any]]] = defaultdict(list)
    for r in known_rows:
        by_group[r.get("group_id", r["block_id"])].append(r)
    clusters = [
        (
            float(
                sum(
                    1 for r in rows if r["state"] == "issued" and r["pred_label"] == r["true_label"]
                )
            ),
            float(len(rows)),
        )
        for _, rows in sorted(by_group.items())
    ]
    bootstrap_accuracy = (
        grouped_bootstrap_ci(clusters, n_resamples=500, alpha=0.05, seed=seed)
        if len(clusters) >= 2
        else None
    )

    # A group without a single answer says nothing about how often answers are wrong.
    answered_blocks = len({r["block_id"] for r in issued_rows})
    answered_groups = len({r.get("group_id", r["block_id"]) for r in issued_rows})
    zero_err_bound = (
        zero_error_upper_bound(answered_groups, 0.05) if n_wrong == 0 and answered_groups else None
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
            "naming_rate_assigned": (n_out_named / n_out_assigned) if n_out_assigned > 0 else None,
            "naming_rate_eligible": (n_out_named / n_out_eligible) if n_out_eligible > 0 else None,
        },
        "paired_sensitivity": paired_factor_switches(known_rows),
        "uncertainty": {
            "blocks": len(by_block),
            "blocks_with_answers": answered_blocks,
            "independent_groups": len(by_group),
            "groups_with_answers": answered_groups,
            "bootstrap_group_accuracy": bootstrap_accuracy,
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
    require_outsiders: bool = False,
    max_outsider_naming_rate: float = 0.10,
    seed: int = 111,
) -> tuple[AgentEstimator, OpenSetGate]:
    """Fits an estimator strictly on `train`, then calibrates its open-set gate on `cal_batch`."""
    estimator.fit(train, seed=seed)
    preproc = estimator.preprocessor  # type: ignore[attr-defined]
    train_x = preproc.transform_training(train)
    gate = OpenSetGate().fit_ood_reference(train_x)
    if cal_batch is None or not cal_labels:
        gate.status = "no_calibration_trials"
        return estimator, gate
    outside = outsider_cal_batch
    gate.calibrate(
        estimator.score(cal_batch),
        preproc.transform(cal_batch),
        cal_labels,
        outsider_margins=estimator.score(outside) if outside is not None else None,
        outsider_x=preproc.transform(outside) if outside is not None else None,
        max_outsider_naming_rate=max_outsider_naming_rate,
        require_outsiders=require_outsiders,
    )
    return estimator, gate
