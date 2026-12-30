use thiserror::Error;

use crate::schema::QualityFlag;
use crate::text::{printable, shortened};

/// Canonical result alias for `halbrand-anor`.
pub type AnorResult<T> = Result<T, AnorError>;

/// The most characters of a message about `study.toml`, which can name things of any length.
const LONGEST_DETAIL: usize = 1000;

/// Structured failure modes for schema validation, study configuration,
/// bundle compatibility checks, and record withdrawal enforcement.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnorError {
    #[error("duplicate trial_id '{trial_id}': there must be one row for each trial")]
    DuplicateTrialId { trial_id: String },

    /// The value is left out, because it could be private.
    #[error("{} {problem}{}", shortened(.field, 200), of_trial(.trial_id.as_deref()))]
    InvalidField {
        field: String,
        problem: String,
        trial_id: Option<String>,
    },

    #[error("quality_flags may hold only {}", quality_flags())]
    UnknownQualityFlag,

    #[error("invalid schema combination: {detail}")]
    InvalidSchemaCombination { detail: String },

    #[error("untrusted label source '{source_kind}' cannot enter primary evaluation for trial '{trial_id}'")]
    UntrustedLabelSource {
        trial_id: String,
        source_kind: String,
    },

    #[error("study.toml: version must be 1, the only one that Halbrand knows")]
    UnsupportedStudyVersion { found: u32 },

    #[error("study.toml: {}", shortened(.detail, LONGEST_DETAIL))]
    MalformedStudy { detail: String },

    #[error(
        "bundle column order mismatch at index {index}: expected '{expected}', found '{found}'"
    )]
    ColumnOrderMismatch {
        index: usize,
        expected: String,
        found: String,
    },

    #[error("bundle compatibility mismatch on '{field}': expected '{expected}', found '{found}'")]
    IncompatibleBundle {
        field: String,
        expected: String,
        found: String,
    },

    /// It does not repeat the reason, which can be private.
    #[error(
        "'{}' has been revoked and cannot be used: it was withdrawn, or made from something that was",
        printable(.record_id)
    )]
    WithdrawnRecord { record_id: String },

    /// It does not repeat the line, which can be private.
    #[error("study.toml, line {line}: {}", shortened(.problem, LONGEST_DETAIL))]
    UnreadableStudy { line: usize, problem: String },

    /// A stored file does not hold what it should.
    #[error("{0}")]
    Json(String),

    #[error("{place}: {problem}")]
    BadArgument { place: String, problem: String },

    #[error("bundle format {found} is not format {expected}")]
    UnsupportedBundleFormat { found: u32, expected: u32 },
}

impl AnorError {
    /// Says which trial a problem with a field belongs to.
    #[must_use]
    pub fn in_trial(mut self, trial: &str) -> Self {
        if let Self::InvalidField { trial_id, .. } = &mut self {
            *trial_id = Some(trial.to_owned());
        }
        self
    }
}

fn of_trial(trial_id: Option<&str>) -> String {
    trial_id.map_or_else(String::new, |id| format!(" (trial '{id}')"))
}

fn quality_flags() -> String {
    QualityFlag::ALL.map(QualityFlag::as_str).join(", ")
}
