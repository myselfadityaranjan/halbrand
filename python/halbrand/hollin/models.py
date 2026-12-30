"""Models that name agents. Everything here is computed by the Rust core."""

from __future__ import annotations

import json
from collections.abc import Mapping, Sequence
from typing import Any, Literal

from halbrand import _core

EstimatorName = Literal["majority", "single_feature", "cell_purity", "logistic", "white_tree"]

ESTIMATORS: tuple[str, ...] = tuple(name for name, _ in _core.estimator_inputs())


def estimators_for_input(audit_input: str) -> list[str]:
    """Estimators whose scores depend on nothing but `exact_key` or `feature_vector`."""
    inputs = _core.estimator_inputs()
    return sorted(name for name, model_input in inputs if model_input == audit_input)


def score_model(
    model: Mapping[str, Any], views: Sequence[Mapping[str, Any]]
) -> tuple[list[str], list[list[float]]]:
    """Scores feature views with a model file. Returns the agents and a row of scores per view."""
    found = json.loads(_core.score_model_json(json.dumps(model), json.dumps(views)))
    return found["agents"], found["scores"]


def compute_agent_scorecard(
    known: Sequence[Mapping[str, Any]],
    outsiders: Sequence[Mapping[str, Any]] = (),
) -> dict[str, Any]:
    """Counts right, wrong and silent answers without dropping any trial.

    Every row needs `trial_id`, `block_id`, `true_label`, `state` and `pred_label`.
    """
    raw = _core.scorecard_json(json.dumps(list(known)), json.dumps(list(outsiders)))
    scorecard: dict[str, Any] = json.loads(raw)
    return scorecard
