//! Find out whether a comparison between AI agents is about the agents or about the harness they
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

pub use halbrand_anor::WithdrawalImpact;
pub use halbrand_bundle::{Bundle, Deleted, NewStudy, Withdrawal};
pub use halbrand_check::diff::Answer as DiffAnswer;
pub use halbrand_check::{Answer, Verdict};
pub use halbrand_estel::AuditReport;
pub use halbrand_hollin::{Comparison, EstimatorName, EvaluationReport, FitReport};
pub use halbrand_traces::{Layout, ToolMap};
pub use halbrand_westfold::PlanReport;

/// The rows of a study's tables, for a program that fills them itself through [`Study::bundle`].
pub mod records {
    pub use halbrand_anor::{
        AssignmentRecord, ClockDomain, ContextRecord, Factor, InputMode, LabelRecord, LabelSource,
        ObservationRecord, OutcomeRecord, PhysicalUnit, PlannedRole, QualityFlag,
        SourceGranularity, TerminalStatus,
    };
    pub use halbrand_bundle::Trust;
    pub use halbrand_westfold::{SplitRole, TrialSplitRow};
}

/// Compiles the example in the readme.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
