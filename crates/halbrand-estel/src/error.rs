use halbrand_anor::printable;
use thiserror::Error;

pub type EstelResult<T> = Result<T, EstelError>;

/// Why the audit or a statistic has no answer. Names in the messages can come from someone else, so
/// their invisible characters are shown as codes.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EstelError {
    #[error("{}", printable(.detail))]
    EmptyInput { detail: String },

    #[error("{}", printable(.detail))]
    InvalidParameter { detail: String },

    #[error(
        "the audit target is {target} complete blocks, but the development trials have only {blocks}"
    )]
    TargetAboveBlocks { target: usize, blocks: usize },

    #[error("no development trial of a known agent was planned, so there is nothing to audit")]
    NoKnownTrials,

    #[error(
        "none of the {trials} development trials of known agents can be used in any view; most \
         often the reason is '{}'{advice}",
        printable(.reason)
    )]
    NoUsableEvidence {
        trials: usize,
        reason: String,
        advice: &'static str,
    },
}

pub(crate) fn invalid<T>(detail: impl Into<String>) -> EstelResult<T> {
    Err(EstelError::InvalidParameter {
        detail: detail.into(),
    })
}

pub(crate) fn empty<T>(detail: impl Into<String>) -> EstelResult<T> {
    Err(EstelError::EmptyInput {
        detail: detail.into(),
    })
}
