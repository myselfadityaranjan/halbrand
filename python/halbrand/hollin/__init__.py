"""`hollin` — Isolated training environment and recipe host for Protocol A & Protocol B."""

from halbrand.hollin.continuity import (
    ContinuityComparison,
    EnrolledReference,
    RobustContinuityComparator,
    evaluate_continuity_cohort,
    select_continuity_threshold,
)
from halbrand.hollin.contracts import (
    AgentEstimator,
    FrozenPreprocessor,
    Margins,
    ScoringBatch,
    TrainingBatch,
)
from halbrand.hollin.estimators import (
    CellPurityBaseline,
    ContextShortcutDiagnostic,
    LogisticBaseline,
    MajorityBaseline,
    SingleFeatureBaseline,
    WhiteTreeChallenger,
    build_estimator,
    estimators_for_input,
)
from halbrand.hollin.open_set import (
    OpenSetGate,
    compute_agent_scorecard,
    paired_factor_switches,
)

__all__ = [
    "AgentEstimator",
    "CellPurityBaseline",
    "ContextShortcutDiagnostic",
    "ContinuityComparison",
    "EnrolledReference",
    "FrozenPreprocessor",
    "LogisticBaseline",
    "MajorityBaseline",
    "Margins",
    "OpenSetGate",
    "RobustContinuityComparator",
    "ScoringBatch",
    "SingleFeatureBaseline",
    "TrainingBatch",
    "WhiteTreeChallenger",
    "build_estimator",
    "compute_agent_scorecard",
    "estimators_for_input",
    "evaluate_continuity_cohort",
    "paired_factor_switches",
    "select_continuity_threshold",
]
