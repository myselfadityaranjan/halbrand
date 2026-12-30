//! What the spans of OpenTelemetry say about a run besides its actions.

use std::collections::BTreeSet;

/// How many characters of a value are shown.
pub(crate) const SHOWN: usize = 60;

/// What the spans of one run say, and what they leave out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spans {
    /// Attributes and their values that can name the run. Only the user knows which of them do.
    pub names: Vec<(String, String)>,
    /// The conversation that the run belongs to.
    pub conversation: Option<String>,
    /// The libraries that wrote the calls.
    pub written_by: BTreeSet<String>,
    /// Kinds of work that Halbrand does not know.
    pub unknown_operations: BTreeSet<String>,
    /// Whether the run is what one agent did. Otherwise, it is all that a trace holds.
    pub has_agent: bool,
    /// Whether spans are missing that others name as their parent.
    pub lacks_spans: bool,
    /// Whether the agent or one of its calls has no end.
    pub lacks_ends: bool,
    /// Whether the agent or one of its calls lost attributes, because there were too many.
    pub lacks_attributes: bool,
    /// The calls that the agent made itself.
    pub calls: usize,
    /// Calls whose arguments are not there, were cut or cannot be read.
    pub calls_without_arguments: usize,
    /// Calls that ran at the same time as another one.
    pub overlapping_calls: usize,
    /// Calls that the agent asked for, but that never ran.
    pub calls_not_run: usize,
    /// Calls of agents that this one started. If such an agent has a trace of its own, the first run
    /// of the file counts its calls.
    pub calls_of_subagents: usize,
    /// Calls in the same trace that no agent made.
    pub calls_outside: usize,
    /// Lines of the file with logs or metrics. Only its first run counts them.
    pub skipped_lines: usize,
}
