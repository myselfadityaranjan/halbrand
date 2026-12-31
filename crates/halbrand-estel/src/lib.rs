//! `estel`: what a table of traces can and cannot support, before any model is trained, and

#![warn(missing_docs, unnameable_types)]

//! intervals for what a model then does.

pub mod audit;
mod beta;
mod ceiling;
mod enumerate;
mod error;
mod frontier;
mod limits;
mod prices;
mod reduce;
mod relax;
mod search;
mod table;
mod threshold;
mod uncertainty;

pub use audit::{audit, AuditInput, AuditReport};
pub use ceiling::{empirical_ceiling, CeilingReport};
pub use enumerate::MAX_ENUM_WIDTH;
pub use error::{EstelError, EstelResult};
pub use frontier::{
    compute_frontier, Examples, First, FrontierMethod, FrontierPoint, FrontierPointStatus,
    FrontierReport, FrontierStatus, SolverConfig, Witness,
};
// Only the tests of this crate use these.
#[doc(hidden)]
pub use frontier::{within_budget, MAX_EXAMPLE_NAMES};
pub use limits::{Limits, StopReason};
pub use table::{zero_budget_intersection, FrontierTable, Groups, ZeroBudgetReport};
pub use threshold::{profile_threshold_gap, ProfileGapReport, ProfileGapRow};
pub use uncertainty::{
    brier_calibration, clopper_pearson_ci, grouped_bootstrap_ci, grouped_interval,
    zero_error_upper_bound, BootstrapCi, CalibrationBin, CalibrationReport, ConfidenceInterval,
    GroupedInterval, GroupedMethod,
};
