use halbrand_anor::printable;
use thiserror::Error;

/// A result of this crate.
pub type EstelResult<T> = Result<T, EstelError>;

/// Why the audit or a statistic has no answer. Names in the messages can come from someone else, so
/// their invisible characters are shown as codes.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EstelError {
    /// There is nothing to compute from.
    #[error("{}", printable(.detail))]
    EmptyInput {
        /// What is missing.
        detail: String,
    },

    /// A value is not valid.
    #[error("{}", printable(.detail))]
    InvalidParameter {
        /// Which one, and what it needs.
        detail: String,
    },

    /// The audit should complete more blocks than there are.
    #[error(
        "the audit target is {target} complete blocks, but the development trials have only {blocks}"
    )]
    TargetAboveBlocks {
        /// How many it should complete.
        target: usize,
        /// How many there are.
        blocks: usize,
    },

    /// No run of a listed agent may be used for the audit.
    #[error("no development trial of a known agent was planned, so there is nothing to audit")]
    NoKnownTrials,

    /// No view shows enough of any run of a listed agent.
    #[error(
        "none of the {trials} development trials of known agents can be used in any view; most \
         often the reason is '{reason}'{advice}"
    )]
    NoUsableEvidence {
        /// How many runs of listed agents there are.
        trials: usize,
        /// The most frequent reason, as a code.
        reason: String,
        /// What to do about it, as the rest of a sentence. It can be empty.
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
