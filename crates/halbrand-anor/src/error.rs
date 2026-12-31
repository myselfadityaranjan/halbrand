use thiserror::Error;

use crate::schema::QualityFlag;
use crate::text::{printable, shortened};

/// A result of this crate.
pub type AnorResult<T> = Result<T, AnorError>;

/// The most characters of a message about `study.toml`, which can name things of any length.
const LONGEST_DETAIL: usize = 1000;

/// Why a record, a setting or a file cannot be used.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnorError {
    /// A table has two rows for one run.
    #[error("duplicate trial_id '{trial_id}': there must be one row for each trial")]
    DuplicateTrialId {
        /// The run.
        trial_id: String,
    },

    /// A field of a record is not valid. Its value is left out, because it could be private.
    #[error("{} {problem}{}", shortened(.field, 200), of_trial(.trial_id.as_deref()))]
    InvalidField {
        /// Its name, sometimes with the place in a list.
        field: String,
        /// What is wrong, as the rest of a sentence that starts with the name.
        problem: String,
        /// The run that it belongs to, if it belongs to one.
        trial_id: Option<String>,
    },

    /// `quality_flags` holds something else than a [`QualityFlag`].
    #[error("quality_flags may hold only {}", quality_flags())]
    UnknownQualityFlag,

    /// Something else is wrong with a table or an event.
    #[error("invalid schema combination: {detail}")]
    InvalidSchemaCombination {
        /// What it is.
        detail: String,
    },

    /// The study does not accept labels from this source.
    #[error("untrusted label source '{source_kind}' cannot enter primary evaluation for trial '{trial_id}'")]
    UntrustedLabelSource {
        /// The run with the label.
        trial_id: String,
        /// Where the label comes from, such as `self_declared`.
        source_kind: String,
    },

    /// `study.toml` has another version than 1.
    #[error("study.toml: version must be 1, the only one that Halbrand knows")]
    UnsupportedStudyVersion {
        /// Its version.
        found: u32,
    },

    /// A setting in `study.toml` is missing or not allowed.
    #[error("study.toml: {}", shortened(.detail, LONGEST_DETAIL))]
    MalformedStudy {
        /// Which one, and what it needs.
        detail: String,
    },

    /// The features have another order than those that a model learned from.
    #[error(
        "bundle column order mismatch at index {index}: expected '{expected}', found '{found}'"
    )]
    ColumnOrderMismatch {
        /// The first place that differs, counted from 0.
        index: usize,
        /// The feature that the model expects there.
        expected: String,
        /// The feature that is there.
        found: String,
    },

    /// The features are not of the kind that a model learned from.
    #[error("bundle compatibility mismatch on '{field}': expected '{expected}', found '{found}'")]
    IncompatibleBundle {
        /// What differs, such as `view_name`.
        field: String,
        /// What the model expects.
        expected: String,
        /// What it got.
        found: String,
    },

    /// Something was withdrawn, or made from something that was. The message does not repeat the
    /// reason, which can be private.
    #[error(
        "'{}' has been revoked and cannot be used: it was withdrawn, or made from something that was",
        printable(.record_id)
    )]
    WithdrawnRecord {
        /// The run, participant, model or report.
        record_id: String,
    },

    /// `study.toml` is not valid TOML, or a setting has a value of another type. The message does not
    /// repeat the line, which can be private.
    #[error("study.toml, line {line}: {}", shortened(.problem, LONGEST_DETAIL))]
    UnreadableStudy {
        /// The line that is not valid, counted from 1.
        line: usize,
        /// What is wrong with it.
        problem: String,
    },

    /// A stored file does not hold what it should.
    #[error("{0}")]
    Json(String),

    /// A value that a program passed as JSON is not valid.
    #[error("{place}: {problem}")]
    BadArgument {
        /// Where it is in the JSON.
        place: String,
        /// What is wrong with it.
        problem: String,
    },

    /// Another version of Halbrand wrote the study, in another file format.
    #[error("bundle format {found} is not format {expected}")]
    UnsupportedBundleFormat {
        /// The format of the study.
        found: u32,
        /// The format that this version reads.
        expected: u32,
    },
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
