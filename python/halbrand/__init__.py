"""Finds out whether a comparison between AI agents is about the agents or about their harness.

>>> import halbrand as hb
>>> study = hb.Study.from_traces("traces", "study.hb")
>>> study.check()["answer"]
'yes'

The types of all results are in `halbrand.reports`.
"""

from halbrand import _core
from halbrand._bridge import (
    analyze_coverage,
    assign_grouped_splits,
    brier_calibration,
    clopper_pearson_ci,
    compute_frontier,
    descriptor_for_view,
    empirical_ceiling,
    extract_features,
    grouped_bootstrap_ci,
    grouped_interval,
    parse_study_toml,
    profile_threshold_gap,
    replay_and_extract_batch,
    to_server_clock,
    validate_assignments,
    validate_labels,
    verify_disjoint_splits,
    zero_budget_intersection,
    zero_error_upper_bound,
)
from halbrand.adapters.folder import import_traces, list_tools
from halbrand.errors import (
    HalbrandError,
    InternalError,
    NotReadyError,
    StudyNotFoundError,
    TracesError,
    UnknownToolsError,
    UnreadableStudyError,
    WithdrawnError,
    WrongTypeError,
)
from halbrand.storage import RunBundle
from halbrand.study import Study, compare_runs, report_text

__version__ = _core.core_version()

__all__ = [
    "__version__",
    # Studies
    "Study",
    "import_traces",
    "list_tools",
    "compare_runs",
    "report_text",
    "RunBundle",
    # What can go wrong
    "HalbrandError",
    "InternalError",
    "NotReadyError",
    "StudyNotFoundError",
    "TracesError",
    "UnknownToolsError",
    "UnreadableStudyError",
    "WithdrawnError",
    "WrongTypeError",
    # Single calculations
    "analyze_coverage",
    "assign_grouped_splits",
    "brier_calibration",
    "clopper_pearson_ci",
    "compute_frontier",
    "descriptor_for_view",
    "empirical_ceiling",
    "extract_features",
    "grouped_bootstrap_ci",
    "grouped_interval",
    "parse_study_toml",
    "profile_threshold_gap",
    "replay_and_extract_batch",
    "to_server_clock",
    "validate_assignments",
    "validate_labels",
    "verify_disjoint_splits",
    "zero_budget_intersection",
    "zero_error_upper_bound",
]
