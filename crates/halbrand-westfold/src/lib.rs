//! `westfold` plans a study: which runs are missing, which tasks go into which part, and what the

#![warn(unnameable_types)]

//! design cannot show.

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
pub use factors::{check_factor, FactorStatus, FactorUse};
pub use groups::verify_disjoint_splits;
pub use links::{check_fit, link_agents, AgentLinks, FitProblems};
pub use outsiders::{AgentRoles, AGENT_RESERVED, AGENT_UNKNOWN};
pub use plan::{
    check_splits, check_tables, plan, LeftOut, Outsiders, Part, Plan, PlanReport, SplitOrigin,
    Step, Warning, WarningCode,
};
pub use planner::{
    analyze_coverage, CollectionPlan, CoverageStatus, MissingSlot, ObservedSlot,
    RepairRecommendation,
};
pub use shortcut::{setup_shortcut, SetupField, SetupPair, SetupShortcut};
pub use splits::{assign_grouped_splits, SplitFraction, SplitRole, TrialSplitRow, SPLIT_RULE};
pub use study_splits::StudySplits;
pub use tables::{
    Context, ContextFields, Label, MadeWith, PlannedTrial, Retention, Settings, StudyTables, Trial,
};
