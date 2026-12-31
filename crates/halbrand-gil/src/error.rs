use halbrand_anor::text::{printable, shortened};
use halbrand_anor::AnorError;
use halbrand_ithil::IthilError;
use thiserror::Error;

/// A result of this crate.
pub type GilResult<T> = Result<T, GilError>;

/// Why features could not be extracted. Names in the messages can come from someone else, so their
/// invisible characters are shown as codes.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GilError {
    /// The source did not record the order of events, and the view needs it.
    #[error(
        "view '{view}' needs the order of events, but the source is summary_only and has none"
    )]
    SummaryOnlyForbidsAdjacency {
        /// The view.
        view: String,
    },

    /// No view has this name.
    #[error("unrecognized view name: '{}' (the views are {known})", shortened(.view, 80))]
    UnknownView {
        /// The name.
        view: String,
        /// The names of all views.
        known: String,
    },

    /// The events of one run hold an event of another.
    #[error(
        "trial '{}' was given events of another trial; group the events by their trial_id",
        printable(.trial_id)
    )]
    EventsOfAnotherTrial {
        /// The run that was given the event.
        trial_id: String,
    },

    /// The setting `vocabulary` was left out, and none of the default actions was recorded.
    #[error(
        "the default vocabulary ({vocabulary}) matches none of the recorded events ({seen}), so \
         there is nothing to count; list the actions to count in the setting 'vocabulary'"
    )]
    NothingToCount {
        /// The default actions.
        vocabulary: String,
        /// Some of the actions that were recorded.
        seen: String,
    },

    /// A setting is not valid.
    #[error("invalid extractor configuration: {detail}")]
    InvalidConfig {
        /// Which one, and what it needs.
        detail: String,
    },

    /// The events could not be put in order.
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
