"""Saves and loads trained models as plain JSON, so opening a bundle never runs code."""

from __future__ import annotations

from typing import Any

from halbrand.hollin.estimators import build_estimator
from halbrand.hollin.open_set import OpenSetGate

MODEL_FORMAT = "halbrand-model-1"


def dump_model(estimator: Any, gate: OpenSetGate) -> dict[str, Any]:
    """Everything needed to score with this model, as JSON values."""
    return {
        "format": MODEL_FORMAT,
        "estimator": {"name": estimator.name, "state": estimator.to_state()},
        "gate": gate.to_state(),
    }


def load_model(payload: dict[str, Any]) -> tuple[Any, OpenSetGate]:
    """Rebuilds a model from `dump_model`, refusing anything malformed."""
    if not isinstance(payload, dict) or payload.get("format") != MODEL_FORMAT:
        found = payload.get("format") if isinstance(payload, dict) else type(payload).__name__
        raise ValueError(f"unsupported model format {found!r}; expected {MODEL_FORMAT!r}")

    try:
        saved = payload["estimator"]
        estimator = build_estimator(saved["name"])
        estimator.load_state(saved["state"])
        return estimator, OpenSetGate.from_state(payload["gate"])
    except (KeyError, TypeError, ValueError, AttributeError) as exc:
        raise ValueError(f"malformed model file: {exc!r}") from exc
