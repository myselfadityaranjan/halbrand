//! `westfold` — Dataset partitioning, lineage leakage prevention, and crossed-factor
//! collection planning (Blueprint pp. 18, 24, 40).

pub mod planner;
pub mod splits;

pub use planner::{
    analyze_coverage, CollectionPlan, CoverageStatus, MissingSlot, ObservedSlot,
    RepairRecommendation,
};
pub use splits::{
    assign_grouped_splits, verify_disjoint_splits, SplitFraction, SplitRole, TrialSplitRow,
    WestfoldError, WestfoldResult,
};
