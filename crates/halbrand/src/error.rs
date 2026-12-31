//! Why a step of a study failed.

use halbrand_anor::text::printable;
use halbrand_anor::AnorError;
use halbrand_bundle::BundleError;
use halbrand_check::CheckError;
use halbrand_estel::EstelError;
use halbrand_gil::GilError;
use halbrand_hollin::{EstimatorName, HollinError, Stale};
use halbrand_traces::{ImportError, ToolMapError};
use halbrand_westfold::WestfoldError;
use thiserror::Error;

/// The result of a step.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a step failed, and what to do about it. The message names the file, trial or setting.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum Error {
    /// The files of the study cannot be read or changed, or do not fit together.
    #[error(transparent)]
    Study(BundleError),

    /// Another step has to run before this one.
    #[error("{file} has not been written yet; run {step} first")]
    StepFirst {
        /// What the other step writes.
        file: String,
        /// Its name.
        step: &'static str,
    },

    /// What another step wrote was made from a trial that was withdrawn since.
    #[error("{file} cannot be used, because a trial that it used was withdrawn; run {step} again")]
    Revoked {
        /// What the other step wrote.
        file: String,
        /// Its name.
        step: &'static str,
    },

    /// No study can be made from a folder of traces.
    #[error(transparent)]
    Import(#[from] ImportError),

    /// The rules for tools are not valid.
    #[error(transparent)]
    Tools(#[from] ToolMapError),

    /// The label of a trial contradicts the plan. The label itself can be private.
    #[error("labels.parquet, row {row}: target {problem} (trial '{}')", printable(.trial))]
    Label {
        /// The place of the label in the table, from 1.
        row: usize,
        /// The trial that it is about.
        trial: String,
        /// What is wrong with it.
        problem: &'static str,
    },

    /// The labels, groups or splits contradict each other.
    #[error(transparent)]
    Design(WestfoldError),

    /// The events of a trial cannot be measured.
    #[error(transparent)]
    Features(#[from] GilError),

    /// The recorded runs cannot be checked.
    #[error(transparent)]
    Check(CheckError),

    /// The development trials cannot be audited.
    #[error(transparent)]
    Audit(#[from] EstelError),

    /// No model could be trained, loaded or tested.
    #[error(transparent)]
    Models(HollinError),

    /// An option that was given to a step makes no sense.
    #[error("{0}")]
    Setting(String),

    /// Nothing is left to compare the agents on.
    #[error("no development trial has both a label and a context record; write the records of the runs first")]
    NothingToCheck,

    /// No run shows what its agent did.
    #[error("there are no runs to check: {0}")]
    NothingUsable(String),

    /// The study counts actions that nobody took.
    #[error(
        "the action vocabulary ({vocabulary}) matches none of the recorded events ({seen}); list \
         the actions to count under [extract] vocabulary in study.toml"
    )]
    Vocabulary {
        /// The actions that the study counts.
        vocabulary: String,
        /// The most common of the recorded ones.
        seen: String,
    },

    /// A model that does not say which trials it was made from.
    #[error(
        "nothing says which trials model/{0}.json was made from, so it cannot be tested; run fit \
         again"
    )]
    UnknownOrigin(String),

    /// Trials of the first test have no row any more, so nothing says which block is incomplete.
    #[error(
        "assignments.parquet has no row any more for {0} of the first test; put the rows back, \
         and use excluded_reason in splits.parquet to leave a trial out"
    )]
    TestTrialsGone(String),

    /// A report that this version cannot read.
    #[error("{0}")]
    Outdated(String),

    /// One of two runs was never tested.
    #[error("cannot compare {0}: it was not tested yet; run test on it first")]
    NotTested(String),

    /// The test of one of two runs does not belong to its latest training.
    #[error("cannot compare {run}: {why}")]
    Stale {
        /// The folder of the study.
        run: String,
        /// What changed since the test.
        why: Stale,
    },

    /// Someone asked the step to stop.
    #[error("the step was stopped before it was done, so its report was not stored")]
    Stopped,
}

impl From<BundleError> for Error {
    fn from(error: BundleError) -> Self {
        match error {
            BundleError::NotWritten(file) => match writer_of(&file) {
                Some(step) => Self::StepFirst { file, step },
                None => Self::Study(BundleError::NotWritten(file)),
            },
            BundleError::Rule(AnorError::WithdrawnRecord { record_id }) => {
                match writer_of(&record_id) {
                    Some(step) => Self::Revoked {
                        file: record_id,
                        step,
                    },
                    None => Self::Study(AnorError::WithdrawnRecord { record_id }.into()),
                }
            }
            BundleError::Stopped => Self::Stopped,
            other => Self::Study(other),
        }
    }
}

impl From<AnorError> for Error {
    fn from(error: AnorError) -> Self {
        BundleError::from(error).into()
    }
}

/// The step that writes a file of a study.
pub(crate) fn writer_of(file: &str) -> Option<&'static str> {
    if let Some(model) = file.strip_prefix("model/") {
        let name = model.strip_suffix(".json").unwrap_or(model);
        let trained = EstimatorName::ALL
            .iter()
            .any(|known| known.as_str() == name);
        return trained.then_some("fit");
    }
    Some(match file {
        "report/plan.json" => "plan",
        "report/check.json" => "check",
        "report/audit.json" => "audit",
        "report/evaluation.json" => "test",
        "report/fit.json" => "fit",
        _ => return None,
    })
}

impl From<WestfoldError> for Error {
    fn from(error: WestfoldError) -> Self {
        match error {
            WestfoldError::Stopped => Self::Stopped,
            other => Self::Design(other),
        }
    }
}

impl From<HollinError> for Error {
    fn from(error: HollinError) -> Self {
        match error {
            HollinError::Stopped => Self::Stopped,
            other => Self::Models(other),
        }
    }
}

impl From<CheckError> for Error {
    fn from(error: CheckError) -> Self {
        match error {
            CheckError::Stopped => Self::Stopped,
            other => Self::Check(other),
        }
    }
}
