use halbrand_anor::text::{printable, shortened};
use halbrand_anor::AnorError;
use halbrand_ithil::IthilError;
use thiserror::Error;

pub type GilResult<T> = Result<T, GilError>;

/// Why features could not be extracted. Names in the messages can come from someone else, so their
/// invisible characters are shown as codes.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GilError {
    #[error(
        "view '{view}' needs the order of events, but the source is summary_only and has none"
    )]
    SummaryOnlyForbidsAdjacency { view: String },

    #[error("unrecognized view name: '{}' (the views are {known})", shortened(.view, 80))]
    UnknownView { view: String, known: String },

    #[error(
        "trial '{}' was given events of another trial; group the events by their trial_id",
        printable(.trial_id)
    )]
    EventsOfAnotherTrial { trial_id: String },

    #[error(
        "the default vocabulary ({vocabulary}) matches none of the recorded events ({seen}), so \
         there is nothing to count; list the actions to count in the setting 'vocabulary'"
    )]
    NothingToCount { vocabulary: String, seen: String },

    #[error("invalid extractor configuration: {detail}")]
    InvalidConfig { detail: String },

    #[error(transparent)]
    Replay(#[from] IthilError),
}

impl From<AnorError> for GilError {
    fn from(error: AnorError) -> Self {
        let detail = match error {
            AnorError::MalformedStudy { detail } => detail,
            other => other.to_string(),
        };
        Self::InvalidConfig { detail }
    }
}
