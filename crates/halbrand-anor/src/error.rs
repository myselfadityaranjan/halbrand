use thiserror::Error;

/// Canonical result alias for `halbrand-anor`.
pub type AnorResult<T> = Result<T, AnorError>;

/// Structured failure modes for schema validation, study configuration,
/// bundle compatibility checks, and record withdrawal enforcement.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AnorError {
    #[error("duplicate trial_id detected in assignment register: '{trial_id}'")]
    DuplicateTrialId { trial_id: String },

    #[error("invalid identifier for field '{field}': '{value}' ({reason})")]
    InvalidIdentifier {
        field: String,
        value: String,
        reason: String,
    },

    #[error("invalid timestamp ordering for trial '{trial_id}' seq {seq}: occurred_ms ({occurred_ms}) > available_ms ({available_ms})")]
    InvalidTimestampOrder {
        trial_id: String,
        seq: u64,
        occurred_ms: i64,
        available_ms: i64,
    },

    #[error("negative timestamp for trial '{trial_id}' seq {seq}: occurred_ms={occurred_ms}, available_ms={available_ms}")]
    NegativeTimestamp {
        trial_id: String,
        seq: u64,
        occurred_ms: i64,
        available_ms: i64,
    },

    #[error("invalid schema combination: {detail}")]
    InvalidSchemaCombination { detail: String },

    #[error("untrusted label source '{source_kind}' cannot enter primary evaluation for trial '{trial_id}'")]
    UntrustedLabelSource {
        trial_id: String,
        source_kind: String,
    },

    #[error("unsupported study schema version {found}; expected version 1")]
    UnsupportedStudyVersion { found: u32 },

    #[error("malformed study configuration: {detail}")]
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

    #[error("record '{record_id}' has been revoked and cannot be used (reason: {reason})")]
    WithdrawnRecord { record_id: String, reason: String },

    #[error("TOML parse error: {0}")]
    TomlParse(String),

    #[error("JSON serialization error: {0}")]
    Json(String),

    #[error("I/O error: {0}")]
    Io(String),
}
