//! Find out whether a comparison between AI agents is about the agents or about the harness they

#![warn(unnameable_types)]

//! ran in.
//!
//! A [`Study`] is a folder with the recorded runs of some agents on shared tasks. This makes one
//! from the traces of two agents that both ran in two harnesses, and checks it:
//!
//! ```
//! use halbrand::{ImportOptions, Study};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let folder = tempfile::tempdir()?;
//! # let folder = folder.path();
//! // Each file is the trace of one run: harness/agent/task.json
//! for task in 0..40 {
//!     for (harness, agent, command) in [
//!         ("harness-1", "agent-a", "grep -r main ."),
//!         ("harness-1", "agent-b", "pytest"),
//!         ("harness-2", "agent-a", "cat main.py"),
//!         ("harness-2", "agent-b", "cat main.py"),
//!     ] {
//!         let reply = format!("Task {task}.\n```bash\n{command}\n```");
//!         let trace = serde_json::json!({
//!             "messages": [{ "role": "assistant", "content": reply }],
//!             "trajectory_format": "mini-swe-agent-1",
//!         });
//!         let file = folder.join(format!("traces/{harness}/{agent}/{task}.json"));
//!         std::fs::create_dir_all(file.parent().unwrap())?;
//!         std::fs::write(file, trace.to_string())?;
//!     }
//! }
//!
//! let traces = folder.join("traces");
//! let (study, import) = Study::import(traces, folder.join("study.hb"), &ImportOptions::default())?;
//! assert_eq!(import.tasks, 40);
//!
//! // The agents behave differently in the first harness only.
//! let check = study.check()?;
//! println!("{check}");
//! assert_eq!(check.found.comparisons[0].verdict.answer(), halbrand::Answer::Yes);
//! # Ok(())
//! # }
//! ```
//!
//! [`Study::plan`] splits the tasks, [`Study::audit`] asks whether any rule could name the agents,
//! [`Study::fit`] trains models that do, and [`Study::test`] scores them on tasks that were kept for
//! it. [`Study::report`] puts all results together. Every result can be printed and serialized, and
//! is stored in the folder too.
//!
//! What a function takes or returns is at the top of this crate. What is inside it is in one of four
//! modules: [`reports`], [`records`], [`settings`] and [`errors`].

mod audit;
mod check;
#[cfg(feature = "cli")]
pub mod cli;
mod compare;
pub mod demo;
mod diff;
mod error;
mod features;
mod fit;
mod import;
mod plan;
mod report;
mod results;
mod select;
mod stop;
mod study;
mod tables;
mod test;

pub use audit::AuditOptions;
pub use check::{check_traces, CheckReport, CheckScope};
pub use compare::compare;
pub use diff::{diff, DiffOptions, DiffReport};
pub use error::{Error, Result};
pub use fit::FitOptions;
pub use import::{ImportOptions, ImportReport};
pub use report::StudyReport;
pub use select::Selection;
pub use stop::StopSignal;
pub use study::Study;
pub use test::TestOptions;

#[doc(inline)]
pub use halbrand_bundle::{Bundle, Deleted as Deletion, NewStudy, Withdrawal};
#[doc(inline)]
pub use halbrand_check::diff::Answer as DiffAnswer;
#[doc(inline)]
pub use halbrand_check::{Answer, Verdict};
#[doc(inline)]
pub use halbrand_estel::AuditReport;
#[doc(inline)]
pub use halbrand_hollin::{ComparisonReport, EstimatorName, EvaluationReport, FitReport};
#[doc(inline)]
pub use halbrand_traces::{Layout, ToolMap};
#[doc(inline)]
pub use halbrand_westfold::PlanReport;
/// Turns a report into JSON. Some records hold a value of it.
pub use serde_json;

/// What [`Study::bundle`] reads and writes: the rows of the tables, the manifest and the list of what
/// was withdrawn.
///
/// The page [Files of a study](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/data-contract.md)
/// says which tables a study needs, with an example.
pub mod records {
    #[doc(inline)]
    pub use halbrand_anor::{
        ArtifactLineageGraph, ArtifactNode, AssignmentRecord, ClockDomain, ContextRecord, Factor,
        ImportedWith, InputMode, LabelRecord, LabelSource, ObservationRecord, OutcomeRecord,
        PhysicalUnit, PlannedRole, QualityFlag, RunManifest as Manifest, SourceGranularity,
        TerminalStatus, TestOpening, ViewDescriptor, WithdrawalAuditEntry as WithdrawalRecord,
        WithdrawalLedger,
    };
    #[doc(inline)]
    pub use halbrand_bundle::{IncompleteTrials, Observations, Record, Tables, TestUse, Trust};
    #[doc(inline)]
    pub use halbrand_westfold::{SplitRole, TrialSplitRow};
}

/// What is inside a report.
///
/// The types have the names of the page
/// [Reports as JSON](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/reports.md), which
/// Python uses too.
pub mod reports {
    #[doc(inline)]
    pub use halbrand_anor::{
        AssessmentState, ClaimLevel, ImportedWith, RunManifest as Manifest, TestOpening,
        ViewDescriptor, WithdrawalAuditEntry as WithdrawalRecord, WithdrawalImpact,
    };
    #[doc(inline)]
    pub use halbrand_check::{
        Answer, AtCutoff, Comparison as HarnessComparison, Estimate, HarnessEffect, LengthAlone,
        NotCompared, Report as CheckFindings, ScoreComparison, ScoreVerdict, Verdict,
    };
    #[doc(inline)]
    pub use halbrand_estel::audit::{
        Answer as AuditAnswer, Assessment, BlocksInReach, Choice, Decision, EvidenceReport,
        InputKind, KeyReport, Pass as AuditPass, Recommendation as AuditRecommendation,
        Request as AuditRequest, ShuffleCheck, ViewReport, VocabularyCoverage,
    };
    #[doc(inline)]
    pub use halbrand_estel::{
        CeilingReport, FrontierMethod, FrontierPoint, FrontierPointStatus, FrontierReport,
        FrontierStatus, GroupedInterval, GroupedMethod, StopReason, Witness, ZeroBudgetReport,
    };
    #[doc(inline)]
    pub use halbrand_hollin::{
        AgentScore, Calibration as GateCalibration, Change, Counts, Cutoff, EstimatorName,
        FittedModel, GateReport, GateRules, GateSettings, GateStatus, JointSuccess, KnownCounts,
        KnownScore, LeftOut, LeftOutTrial, LimitCheck, ModelInput, ModelResult, Named, Outcome,
        OutsiderAgent, OutsiderComparison, OutsiderCounts, OutsiderScore, PairedSensitivity,
        PairedTest, Prediction, Reliability, ReliabilityBin, RuleReport, ScoreCalibration,
        ScoreLimits, Scorecard, Scored, ScoredTrial, SelectedBecause, SelectionResult,
        Settings as ModelSettings, Slice, Slices, TestSet, TrainingData, Uncertainty, WideField,
        WithdrawnTrial,
    };
    #[doc(inline)]
    pub use halbrand_traces::{
        Cell as ImportedRuns, Known, SpanCounts, ToolUse, Unreadable as UnreadableTraces,
    };
    #[doc(inline)]
    pub use halbrand_westfold::{
        CollectionPlan, CoverageStatus, FactorStatus, FactorUse, LeftOut as ReasonLeftOut,
        MissingSlot, Outsiders, Part, RepairRecommendation, SplitOrigin, SplitRole,
        Step as LimitedStep, Warning as DesignProblem, WarningCode,
    };

    /// What is inside a [`DiffReport`](crate::DiffReport).
    pub mod diff {
        #[doc(inline)]
        pub use halbrand_check::diff::{
            Answer, Behaviour, BehaviourVerdict, Change, ChangedTask, Comparison, HarnessRuns,
            Outcome, Range, Report, Results, ToldApart, Unfair, Unknown, Verdict, Version,
        };
    }
}

/// What is inside a `study.toml` and a [`Layout`].
///
/// The page [Settings of a study](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/settings.md)
/// explains each setting.
pub mod settings {
    #[doc(inline)]
    pub use halbrand_anor::study::GateConfig;
    #[doc(inline)]
    pub use halbrand_anor::{
        AuditConfig, ClaimLevel, ContinuityConfig, ExtractConfig, PrivacyConfig, RecipeKind,
        StudyConfig,
    };
    #[doc(inline)]
    pub use halbrand_traces::Pattern;
}

/// What is inside an [`Error`].
pub mod errors {
    #[doc(inline)]
    pub use halbrand_anor::AnorError;
    #[doc(inline)]
    pub use halbrand_bundle::BundleError;
    #[doc(inline)]
    pub use halbrand_check::CheckError;
    #[doc(inline)]
    pub use halbrand_estel::EstelError;
    #[doc(inline)]
    pub use halbrand_gil::GilError;
    #[doc(inline)]
    pub use halbrand_hollin::{Change, HollinError, Stale};
    #[doc(inline)]
    pub use halbrand_ithil::IthilError;
    #[doc(inline)]
    pub use halbrand_traces::{ImportError, ToolMapError, UnknownTools};
    #[doc(inline)]
    pub use halbrand_westfold::WestfoldError;
}

/// Compiles the example in the readme.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
