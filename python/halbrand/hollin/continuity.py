"""Protocol B, experimental: is a later session consistent with one enrolled profile?

A profile is built from earlier sessions and compared with one later probe at a time. The scales
come from other people, and comparisons without a result stay in the report.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any

import numpy as np


@dataclass(frozen=True)
class EnrolledReference:
    """A profile built only from earlier, approved sessions."""

    reference_id: str
    feature_medians: np.ndarray
    valid_mask: np.ndarray
    sample_count: int
    feature_names: list[str]
    units: list[str]
    input_mode: str = "mouse_keyboard"


@dataclass(frozen=True)
class ContinuityComparison:
    """Result of comparing one later probe against a single claimed reference."""

    reference_id: str
    is_genuine: bool
    state: str  # "issued", "insufficient", "unsupported"
    distance: float | None
    consistent: bool | None
    overlap_count: int
    reason: str
    slice_name: str = "familiar"


@dataclass
class RobustContinuityComparator:
    """Compares medians feature by feature and averages the scaled gaps."""

    min_samples: int = 3
    min_feature_overlap: int = 1
    scale_floor: float = 1.0
    allowed_input_modes: tuple[str, ...] = ("mouse_keyboard", "touch", "programmatic")
    scales_: np.ndarray | None = None
    weights_: np.ndarray | None = None
    threshold_: float | None = None
    feature_names_: list[str] = field(default_factory=list)
    units_: list[str] = field(default_factory=list)

    def fit_population(
        self,
        dev_values: np.ndarray,
        dev_mask: np.ndarray,
        feature_names: list[str],
        units: list[str],
        *,
        use_unit_scale: bool = False,
    ) -> RobustContinuityComparator:
        """Learns nonzero scale floors strictly on development participants."""
        x = np.asarray(dev_values, dtype=np.float64)
        mask = np.asarray(dev_mask, dtype=bool)
        n_feats = x.shape[1]
        scales = np.ones(n_feats, dtype=np.float64)
        if not use_unit_scale:
            for j in range(n_feats):
                valid = x[mask[:, j], j]
                if valid.size >= 2:
                    mad = float(np.median(np.abs(valid - np.median(valid))))
                    scales[j] = max(1.4826 * mad, self.scale_floor)
                else:
                    scales[j] = self.scale_floor
        self.scales_ = scales
        self.weights_ = np.ones(n_feats, dtype=np.float64)
        self.feature_names_ = list(feature_names)
        self.units_ = list(units)
        return self

    def enroll(
        self,
        reference_id: str,
        earlier_samples: np.ndarray,
        earlier_mask: np.ndarray,
        *,
        input_mode: str = "mouse_keyboard",
    ) -> EnrolledReference:
        """Constructs an immutable template from earlier approved enrollment samples."""
        arr = np.asarray(earlier_samples, dtype=np.float64)
        msk = np.asarray(earlier_mask, dtype=bool)
        n_samples, n_feats = arr.shape
        meds = np.zeros(n_feats, dtype=np.float64)
        valid = np.zeros(n_feats, dtype=bool)
        for j in range(n_feats):
            vals = arr[msk[:, j], j]
            if vals.size >= self.min_samples:
                meds[j] = float(np.median(vals))
                valid[j] = True
        return EnrolledReference(
            reference_id=reference_id,
            feature_medians=meds,
            valid_mask=valid,
            sample_count=n_samples,
            feature_names=list(self.feature_names_),
            units=list(self.units_),
            input_mode=input_mode,
        )

    def compare(
        self,
        reference: EnrolledReference,
        probe_samples: np.ndarray,
        probe_mask: np.ndarray,
        *,
        is_genuine: bool,
        probe_input_mode: str = "mouse_keyboard",
        probe_units: list[str] | None = None,
        slice_name: str = "familiar",
    ) -> ContinuityComparison:
        """The distance between a probe and the claimed profile, or the reason why there is none."""
        arr = np.asarray(probe_samples, dtype=np.float64)
        msk = np.asarray(probe_mask, dtype=bool)

        def no_result(state: str, reason: str, overlap: int = 0) -> ContinuityComparison:
            return ContinuityComparison(
                reference_id=reference.reference_id,
                is_genuine=is_genuine,
                state=state,
                distance=None,
                consistent=None,
                overlap_count=overlap,
                reason=reason,
                slice_name=slice_name,
            )

        if probe_input_mode not in self.allowed_input_modes:
            return no_result("unsupported", f"unsupported_input_mode:{probe_input_mode}")
        if probe_input_mode != reference.input_mode:
            return no_result("unsupported", "input_mode_differs_from_reference")
        if probe_units is not None and list(probe_units) != reference.units:
            return no_result("unsupported", "incompatible_feature_units")
        if arr.shape[0] < self.min_samples:
            reason = f"probe_samples_{arr.shape[0]}_below_min_{self.min_samples}"
            return no_result("insufficient", reason)
        if arr.ndim != 2 or arr.shape[1] != reference.feature_medians.size:
            return no_result("unsupported", "feature_count_differs_from_reference")
        if arr.shape != msk.shape:
            raise ValueError(f"probe_mask has shape {msk.shape}, but the samples have {arr.shape}")

        n_feats = arr.shape[1]
        probe_meds = np.zeros(n_feats, dtype=np.float64)
        probe_valid = np.zeros(n_feats, dtype=bool)
        for j in range(n_feats):
            vals = arr[msk[:, j], j]
            if vals.size >= self.min_samples:
                probe_meds[j] = float(np.median(vals))
                probe_valid[j] = True

        usable = reference.valid_mask & probe_valid
        overlap = int(np.sum(usable))
        if overlap < self.min_feature_overlap:
            reason = f"overlap_{overlap}_below_min_{self.min_feature_overlap}"
            return no_result("insufficient", reason, overlap)

        scales = self.scales_ if self.scales_ is not None else np.ones(n_feats, dtype=np.float64)
        weights = self.weights_ if self.weights_ is not None else np.ones(n_feats, dtype=np.float64)
        gaps = np.abs(probe_meds[usable] - reference.feature_medians[usable]) / scales[usable]
        w = weights[usable]
        distance = float(np.sum(gaps * w) / np.sum(w))
        consistent = (distance <= self.threshold_) if self.threshold_ is not None else None
        return ContinuityComparison(
            reference_id=reference.reference_id,
            is_genuine=is_genuine,
            state="issued",
            distance=distance,
            consistent=consistent,
            overlap_count=overlap,
            reason="scored_1to1_comparison",
            slice_name=slice_name,
        )


def select_continuity_threshold(
    dev_comparisons: list[ContinuityComparison],
    *,
    max_false_match_rate: float = 0.05,
) -> float | None:
    """The threshold that matches most genuine probes within `max_false_match_rate`.

    The smallest one wins a tie. `None` if no threshold matches any genuine probe.
    """
    scored = [c for c in dev_comparisons if c.state == "issued" and c.distance is not None]
    mates = [c.distance for c in scored if c.is_genuine and c.distance is not None]
    nonmates = [c.distance for c in scored if not c.is_genuine and c.distance is not None]
    if not mates or not nonmates:
        return None

    candidates = sorted({float(d) for d in mates + nonmates})
    feasible: list[tuple[int, float]] = []
    for cut in candidates:
        fm = sum(1 for d in nonmates if d <= cut)
        fmr = fm / len(nonmates)
        if fmr <= max_false_match_rate:
            tm = sum(1 for d in mates if d <= cut)
            feasible.append((tm, -cut))
    if not feasible or max(feasible)[0] == 0:
        return None
    return -max(feasible)[1]


def evaluate_continuity_cohort(
    comparisons: list[ContinuityComparison],
    threshold: float,
) -> dict[str, Any]:
    """Counts matches at a frozen threshold, along with every comparison that had no result."""
    out: dict[str, Any] = {"threshold": float(threshold)}
    for genuine, key in ((True, "mate"), (False, "nonmate")):
        group = [c for c in comparisons if c.is_genuine == genuine]
        scored = [c for c in group if c.state == "issued" and c.distance is not None]
        insufficient = sum(1 for c in group if c.state == "insufficient")
        unsupported = sum(1 for c in group if c.state == "unsupported")
        matches = sum(1 for c in scored if c.distance is not None and c.distance <= threshold)
        nonmatches = len(scored) - matches
        out[key] = {
            "assigned": len(group),
            "scored": len(scored),
            "insufficient": insufficient,
            "unsupported": unsupported,
            "matches": matches,
            "nonmatches": nonmatches,
            "rate": (matches / len(scored)) if scored else None,
        }

    mate_scored = out["mate"]["scored"]
    nonmate_scored = out["nonmate"]["scored"]
    out["false_match_rate"] = (
        out["nonmate"]["matches"] / nonmate_scored if nonmate_scored > 0 else None
    )
    out["false_nonmatch_rate"] = (
        out["mate"]["nonmatches"] / mate_scored if mate_scored > 0 else None
    )
    return out
