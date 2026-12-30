"""Types of the compiled Rust core. Names ending in `_json` take and return JSON text."""

__all__ = [
    "core_version",
    "sha256_hex_bytes",
    "parse_study_toml_json",
    "validate_assignments_json",
    "validate_labels_json",
    "verify_bundle_compatibility_json",
    "descriptor_for_view_json",
    "replay_and_extract_batch_json",
    "replay_bounded_queue_json",
    "to_server_clock_json",
    "analyze_coverage_json",
    "assign_grouped_splits_json",
    "verify_disjoint_splits_json",
    "compute_frontier_json",
    "zero_budget_intersection_json",
    "empirical_ceiling_json",
    "profile_threshold_gap_json",
    "zero_error_upper_bound_py",
    "clopper_pearson_ci_json",
    "grouped_bootstrap_ci_json",
    "brier_calibration_json",
    "check_trials_json",
    "register_artifacts_json",
    "apply_withdrawal_json",
    "ensure_record_permitted_json",
    "list_tools",
    "plan_import_json",
    "read_trace_json",
    "shell_action",
]

def core_version() -> str: ...
def check_trials_json(trials_json: str) -> tuple[str, str]: ...
def sha256_hex_bytes(data: bytes) -> str: ...
def parse_study_toml_json(src: str) -> str: ...
def validate_assignments_json(records_json: str) -> bool: ...
def validate_labels_json(
    labels_json: str, allow_inferred: bool, allow_self_declared: bool
) -> bool: ...
def verify_bundle_compatibility_json(expected_json: str, actual_json: str) -> bool: ...
def descriptor_for_view_json(view: str, options_json: str | None = None) -> str: ...
def replay_and_extract_batch_json(
    trials_json: str,
    cutoff_ms: int,
    view: str,
    options_json: str | None = None,
    source_granularity: str = "event_stream",
    quarantine_policy: str = "quarantine",
    require_zero_origin: bool = True,
) -> str: ...
def replay_bounded_queue_json(
    trial_id: str, observations_json: str, capacity: int, cutoff_ms: int
) -> str: ...
def to_server_clock_json(records_json: str, clock_json: str) -> str: ...
def analyze_coverage_json(
    observed_json: str,
    candidates: list[str],
    runners: list[str],
    conditions: list[str],
    unit_cost: float = 1.0,
) -> str: ...
def assign_grouped_splits_json(
    trials: list[tuple[str, str]],
    fit: float,
    selection: float,
    calibration: float,
    test: float,
    seed: int = 111,
) -> str: ...
def verify_disjoint_splits_json(rows_json: str) -> bool: ...
def compute_frontier_json(
    groups_json: str,
    outsiders_json: str,
    enum_width_limit: int = 16,
    allow_branch_and_bound: bool = True,
    bnb_width_limit: int = 64,
    bnb_node_budget: int = 500_000,
    incomplete_groups: list[str] = ...,
) -> str: ...
def zero_budget_intersection_json(
    groups_json: str, outsiders_json: str, incomplete_groups: list[str] = ...
) -> str: ...
def empirical_ceiling_json(rows: list[tuple[str, str]]) -> str: ...
def profile_threshold_gap_json(
    genuine_json: str,
    nonmates_json: str,
    assigned_pairs: int,
    assigned_nonmates: int,
    targets: list[int],
) -> str: ...
def zero_error_upper_bound_py(n: int, alpha: float) -> float: ...
def clopper_pearson_ci_json(k: int, n: int, alpha: float) -> str: ...
def grouped_bootstrap_ci_json(
    clusters: list[tuple[float, float]],
    n_resamples: int = 1000,
    alpha: float = 0.05,
    seed: int = 111,
) -> str: ...
def brier_calibration_json(probs: list[float], outcomes: list[bool], num_bins: int = 10) -> str: ...
def register_artifacts_json(
    ledger_json: str, artifacts: list[tuple[str, str, list[str]]]
) -> str: ...
def apply_withdrawal_json(ledger_json: str, record_id: str, reason: str) -> str: ...
def ensure_record_permitted_json(ledger_json: str, record_id: str) -> bool: ...
def plan_import_json(
    folder: str, layout: str, outsiders: set[str], cutoffs: list[int], tools: str | None
) -> str: ...
def read_trace_json(trace: str, tools: str | None = None) -> str | None: ...
def list_tools(folder: str, layout: str, tools: str | None) -> str: ...
def shell_action(command: str) -> str: ...
