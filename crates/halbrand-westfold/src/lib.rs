//! `westfold` plans a study: which runs are missing, which tasks go into which part, and what the
//! design cannot show.

#![warn(missing_docs, unnameable_types)]

mod error;
mod factors;
mod groups;
mod links;
mod outsiders;
mod plan;
mod planner;
mod screen;
mod shortcut;
mod splits;
mod study_splits;
mod swaps;
mod tables;

pub use error::{WestfoldError, WestfoldResult};
pub use factors::{FactorStatus, FactorUse};
pub use groups::verify_disjoint_splits;
pub use links::{check_fit, FitProblems};
pub use outsiders::{AgentRoles, AGENT_RESERVED, AGENT_UNKNOWN};
pub use plan::{
    check_splits, check_splits_until, check_tables, plan, plan_until, LeftOut, Outsiders, Part,
    Plan, PlanReport, SplitOrigin, Step, Warning, WarningCode,
};
pub use planner::{
    analyze_coverage, CollectionPlan, CoverageStatus, MissingSlot, ObservedSlot,
    RepairRecommendation,
};
pub use splits::{assign_grouped_splits, SplitFraction, SplitRole, TrialSplitRow};
pub use study_splits::StudySplits;
pub use tables::{
    Context, ContextFields, Label, MadeWith, PlannedTrial, Retention, Settings, StudyTables, Trial,
};

// Only the tests of this crate use these.
#[doc(hidden)]
pub use factors::check_factor;
#[doc(hidden)]
pub use links::{link_agents, AgentLinks};
#[doc(hidden)]
pub use shortcut::{setup_shortcut, SetupField, SetupPair, SetupShortcut};
