"""Halbrand: behavioral agent fingerprinting and biometric continuity framework."""

from halbrand._bridge import (
    analyze_coverage,
    apply_withdrawal,
    assign_grouped_splits,
    brier_calibration,
    clopper_pearson_ci,
    compute_frontier,
    core_version,
    descriptor_for_view,
    empirical_ceiling,
    ensure_record_permitted,
    grouped_bootstrap_ci,
    parse_study_toml,
    profile_threshold_gap,
    replay_and_extract_batch,
    replay_bounded_queue,
    sha256_hex,
    to_server_clock,
    validate_assignments,
    validate_labels,
    verify_bundle_compatibility,
    verify_disjoint_splits,
    zero_budget_intersection,
    zero_error_upper_bound,
)
from halbrand._solver import solve_frontier
from halbrand.storage import RunBundle
from halbrand.study import Study, compare_runs

__version__ = core_version()

__all__ = [
    "__version__",
    "RunBundle",
    "Study",
    "compare_runs",
    "analyze_coverage",
    "apply_withdrawal",
    "assign_grouped_splits",
    "brier_calibration",
    "clopper_pearson_ci",
    "compute_frontier",
    "core_version",
    "descriptor_for_view",
    "empirical_ceiling",
    "ensure_record_permitted",
    "grouped_bootstrap_ci",
    "parse_study_toml",
    "profile_threshold_gap",
    "replay_and_extract_batch",
    "replay_bounded_queue",
    "sha256_hex",
    "solve_frontier",
    "to_server_clock",
    "validate_assignments",
    "validate_labels",
    "verify_bundle_compatibility",
    "verify_disjoint_splits",
    "zero_budget_intersection",
    "zero_error_upper_bound",
]
