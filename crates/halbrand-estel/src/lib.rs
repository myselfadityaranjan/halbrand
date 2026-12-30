//! `estel` — Feasibility optimization (exact Minimum p-Union) and statistical confidence
//! estimation (Blueprint pp. 17, 19-23, 30-31).

pub mod ceiling;
pub mod frontier;
pub mod uncertainty;

pub use ceiling::{empirical_ceiling, CeilingReport};
pub use frontier::{
    compute_frontier, compute_frontier_partial, profile_threshold_gap, zero_budget_intersection,
    zero_budget_intersection_partial, EstelError, EstelResult, FrontierPoint, FrontierPointStatus,
    FrontierReport, FrontierStatus, ProfileGapReport, ProfileGapRow, SolverConfig,
    ZeroBudgetReport,
};
pub use uncertainty::{
    brier_calibration, clopper_pearson_ci, grouped_bootstrap_ci, zero_error_upper_bound,
    BootstrapCi, CalibrationBin, CalibrationReport, ConfidenceInterval,
};
