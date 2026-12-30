"""Protocol A: models that name agents. Everything here is computed by the Rust core."""

from __future__ import annotations

import json
from collections.abc import Mapping, Sequence
from typing import Any, Literal

from halbrand import _core

EstimatorName = Literal["majority", "single_feature", "cell_purity", "logistic", "white_tree"]

ESTIMATORS: tuple[str, ...] = tuple(name for name, _ in _core.estimator_inputs())


def estimators_for_input(audit_input: str) -> list[str]:
    """Estimators whose scores depend on nothing but `exact_key` or `feature_vector`."""
    return [name for name, model_input in _core.estimator_inputs() if model_input == audit_input]


def check_estimator(name: str) -> None:
    """Refuses a name that is not an estimator, and lists the ones that are."""
    if name not in ESTIMATORS:
        raise ValueError(f"unknown estimator '{name}'; expected one of: {', '.join(ESTIMATORS)}")


def fit_models(request: Mapping[str, Any]) -> tuple[dict[str, Any], dict[str, dict[str, Any]]]:
    """Trains and calibrates models. Returns the fit report and a model file for each name."""
    found = json.loads(_core.fit_models_json(json.dumps(request)))
    return found["report"], found["models"]


class SealedTest:
    """A test of trained models that is ready to run.

    Creating one looks at no result. It fails if the models, the settings or the training data
    are not the ones that `fit.json` describes.
    """

    def __init__(self, request: Mapping[str, Any]) -> None:
        self._test = _core.SealedTest(json.dumps(request))

    def run(self, test_set: Mapping[str, int]) -> dict[str, Any]:
        """Scores the models. `test_set` says how often the test set was opened."""
        report: dict[str, Any] = json.loads(self._test.run_json(json.dumps(test_set)))
        return report


def fit_text(report: Mapping[str, Any]) -> str:
    """The fit report on one screen."""
    return _core.fit_report_text(json.dumps(report))


def evaluation_text(report: Mapping[str, Any]) -> str:
    """The evaluation on one screen."""
    return _core.evaluation_text(json.dumps(report))


def score_model(
    model: Mapping[str, Any], views: Sequence[Mapping[str, Any]]
) -> tuple[list[str], list[list[float]]]:
    """Scores feature views with a model file. Returns the agents and a row of scores per view."""
    found = json.loads(_core.score_model_json(json.dumps(model), json.dumps(views)))
    return found["agents"], found["scores"]


def compute_agent_scorecard(
    known: Sequence[Mapping[str, Any]],
    outsiders: Sequence[Mapping[str, Any]] = (),
    *,
    seed: int = 111,
) -> dict[str, Any]:
    """Counts right, wrong and silent answers without dropping any trial.

    Every row needs `trial_id`, `block_id`, `true_label`, `state` and `pred_label`.
    """
    raw = _core.scorecard_json(json.dumps(list(known)), json.dumps(list(outsiders)), seed)
    scorecard: dict[str, Any] = json.loads(raw)
    return scorecard


def setup_shortcut(
    context: Sequence[Mapping[str, Any]], labels: Sequence[str], groups: Sequence[str]
) -> float | None:
    """Share of trials whose agent can be guessed from the recording setup alone.

    It is measured on groups of related trials that were not used to learn the setups. `None`
    with fewer than two groups or two agents.
    """
    rows = [
        {"context": as_conditions(ctx), "label": label, "group": group}
        for ctx, label, group in zip(context, labels, groups, strict=True)
    ]
    return _core.setup_shortcut_json(json.dumps(rows))


def as_conditions(context: Mapping[str, Any]) -> dict[str, str]:
    """A context record as text. A value that was not recorded is empty."""
    return {field: "" if value is None else str(value) for field, value in context.items()}


def recording_digests(trials: Mapping[str, Sequence[Mapping[str, Any]]]) -> dict[str, str]:
    """A fingerprint of each trial's observations, to notice when a recording changed."""
    digests: dict[str, str] = json.loads(_core.recording_digests_json(json.dumps(trials)))
    return digests
