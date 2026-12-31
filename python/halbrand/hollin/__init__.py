"""Models that name agents, and experimental functions that compare a person with themselves."""

from halbrand.hollin.continuity import (
    ContinuityComparison,
    EnrolledReference,
    RobustContinuityComparator,
    evaluate_continuity_cohort,
    select_continuity_threshold,
)
from halbrand.hollin.models import (
    EstimatorName,
    compute_agent_scorecard,
    estimators_for_input,
    score_model,
)

__all__ = [
    "ContinuityComparison",
    "EnrolledReference",
    "EstimatorName",
    "RobustContinuityComparator",
    "compute_agent_scorecard",
    "estimators_for_input",
    "evaluate_continuity_cohort",
    "score_model",
    "select_continuity_threshold",
]
