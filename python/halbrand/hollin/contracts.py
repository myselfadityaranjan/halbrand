"""Core estimator contracts, frozen training-only preprocessing, and compatibility guards."""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Protocol, runtime_checkable

import numpy as np

from halbrand._bridge import verify_bundle_compatibility
from halbrand.hollin.scorers import finite_array


@dataclass(frozen=True)
class TrainingBatch:
    """Isolated training partition passed to estimators (no row/participant identities)."""

    values: np.ndarray
    validity_mask: np.ndarray
    labels: list[str]
    feature_names: list[str]
    units: list[str]
    exact_keys: list[str | None]
    view_name: str
    view_revision: str
    cutoff_ms: int
    candidate_set_version: str = "v1"


@dataclass(frozen=True)
class ScoringBatch:
    """Label-free feature matrix for scoring with explicit state and compatibility metadata."""

    values: np.ndarray
    validity_mask: np.ndarray
    feature_names: list[str]
    units: list[str]
    exact_keys: list[str | None]
    states: list[str]
    view_name: str
    view_revision: str
    cutoff_ms: int
    candidate_set_version: str = "v1"

    def compatibility_spec(self, model_id: str) -> dict[str, Any]:
        return {
            "model_id": model_id,
            "view_name": self.view_name,
            "view_revision": self.view_revision,
            "cutoff_ms": int(self.cutoff_ms),
            "candidate_set_version": self.candidate_set_version,
            "feature_names": list(self.feature_names),
            "units": list(self.units),
            "supported_profiles": ["default"],
        }


@dataclass(frozen=True)
class Margins:
    """Typed uncalibrated margins / scores returned by an estimator (Blueprint p. 26)."""

    classes: list[str]
    scores: np.ndarray  # shape: (n_rows, n_classes)
    score_kind: str = "uncalibrated_margin"

    def __post_init__(self) -> None:
        if self.scores.ndim != 2 or self.scores.shape[1] != len(self.classes):
            raise ValueError(
                f"Margins.scores must have shape (n, {len(self.classes)}), got {self.scores.shape}"
            )
        if not np.all(np.isfinite(self.scores)):
            raise ValueError("Margins.scores must contain only finite values")


@runtime_checkable
class AgentEstimator(Protocol):
    name: str
    audit_input: str  # "feature_vector" or "exact_key": what predictions depend on

    def fit(self, train: TrainingBatch, seed: int = 111) -> AgentEstimator: ...

    def score(self, batch: ScoringBatch) -> Margins: ...

    def to_state(self) -> dict[str, Any]: ...

    def load_state(self, state: dict[str, Any]) -> None: ...


@dataclass
class FrozenPreprocessor:
    """Training-only median imputation and robust standardization with column-order verification."""

    model_id: str
    expected_spec: dict[str, Any] = field(default_factory=dict)
    medians: np.ndarray | None = None
    scales: np.ndarray | None = None
    fitted: bool = False

    def fit(self, train: TrainingBatch) -> FrozenPreprocessor:
        x = np.asarray(train.values, dtype=np.float64)
        mask = np.asarray(train.validity_mask, dtype=bool)
        if x.ndim != 2 or x.shape[0] == 0:
            raise ValueError("TrainingBatch.values must be a nonempty 2D array")

        medians = np.zeros(x.shape[1], dtype=np.float64)
        scales = np.ones(x.shape[1], dtype=np.float64)
        for j in range(x.shape[1]):
            col_valid = x[mask[:, j], j]
            if col_valid.size > 0:
                med = float(np.median(col_valid))
                std = float(np.std(col_valid))
                medians[j] = med
                scales[j] = std if std > 1e-8 else 1.0
            else:
                medians[j] = 0.0
                scales[j] = 1.0

        self.medians = medians
        self.scales = scales
        self.expected_spec = {
            "model_id": self.model_id,
            "view_name": train.view_name,
            "view_revision": train.view_revision,
            "cutoff_ms": int(train.cutoff_ms),
            "candidate_set_version": train.candidate_set_version,
            "feature_names": list(train.feature_names),
            "units": list(train.units),
            "supported_profiles": ["default"],
        }
        self.fitted = True
        return self

    def to_state(self) -> dict[str, Any]:
        if self.medians is None or self.scales is None:
            raise RuntimeError("FrozenPreprocessor must be fitted before it is saved")
        return {
            "expected_spec": self.expected_spec,
            "medians": self.medians.tolist(),
            "scales": self.scales.tolist(),
        }

    def load_state(self, state: dict[str, Any]) -> None:
        shape = (len(state["expected_spec"]["feature_names"]),)
        self.expected_spec = state["expected_spec"]
        self.medians = finite_array(state["medians"], shape, "medians")
        self.scales = finite_array(state["scales"], shape, "scales")
        self.fitted = True

    def transform(self, batch: ScoringBatch) -> np.ndarray:
        if not self.fitted or self.medians is None or self.scales is None:
            raise RuntimeError("FrozenPreprocessor must be fitted on training rows first")
        # Enforce strict feature-column order and unit compatibility via Rust anor (Fault 10).
        verify_bundle_compatibility(self.expected_spec, batch.compatibility_spec(self.model_id))
        x = np.asarray(batch.values, dtype=np.float64).copy()
        mask = np.asarray(batch.validity_mask, dtype=bool)
        for j in range(x.shape[1]):
            invalid = ~mask[:, j] | ~np.isfinite(x[:, j])
            x[invalid, j] = self.medians[j]
            x[:, j] = (x[:, j] - self.medians[j]) / self.scales[j]
        return x

    def transform_training(self, train: TrainingBatch) -> np.ndarray:
        batch = ScoringBatch(
            values=train.values,
            validity_mask=train.validity_mask,
            feature_names=train.feature_names,
            units=train.units,
            exact_keys=train.exact_keys,
            states=["issued"] * len(train.labels),
            view_name=train.view_name,
            view_revision=train.view_revision,
            cutoff_ms=train.cutoff_ms,
            candidate_set_version=train.candidate_set_version,
        )
        return self.transform(batch)
