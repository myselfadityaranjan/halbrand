//! `estel`: what a table of traces can and cannot support, before any model is trained, and

#![warn(unnameable_types)]

//! intervals for what a model then does.

pub mod audit;
mod beta;
pub mod ceiling;
mod enumerate;
mod error;
pub mod frontier;
mod limits;
mod prices;
mod reduce;
mod relax;
mod search;
mod table;
mod threshold;
pub mod uncertainty;

pub use audit::{audit, AuditInput, AuditReport};
pub use ceiling::{empirical_ceiling, CeilingReport};
pub use enumerate::MAX_ENUM_WIDTH;
pub use error::{EstelError, EstelResult};
pub use frontier::{
    compute_frontier, within_budget, Examples, First, FrontierMethod, FrontierPoint,
    FrontierPointStatus, FrontierReport, FrontierStatus, SolverConfig, Witness, MAX_EXAMPLE_NAMES,
};
pub use limits::{Limits, StopReason, DEFAULT_WORK_LIMIT};
pub use table::{zero_budget_intersection, FrontierTable, Groups, ZeroBudgetReport};
pub use threshold::{profile_threshold_gap, ProfileGapReport, ProfileGapRow};
pub use uncertainty::{
    brier_calibration, clopper_pearson_ci, grouped_bootstrap_ci, grouped_interval,
    zero_error_upper_bound, BootstrapCi, CalibrationBin, CalibrationReport, ConfidenceInterval,
    GroupedInterval, GroupedMethod,
};
