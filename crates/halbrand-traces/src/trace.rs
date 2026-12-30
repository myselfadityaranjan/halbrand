//! What a trace says, whatever its format is.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::action::Actions;
use crate::formats;
use crate::json::{parse_json, parse_lines};
use crate::recorder::Recorder;
use crate::tools::{is_name, ToolMap};

/// One run of an agent, as far as its trace describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    pub origin: Origin,
    /// What the agent did, or why the trace does not say so.
    pub actions: Result<Actions, TraceError>,
    pub outcome: Outcome,
}

/// What a trace says about the run it belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin {
    pub harness: Option<String>,
    pub harness_version: Option<String>,
    pub agent: Option<String>,
    pub task: Option<String>,
    /// What tells repeated runs of the same task apart.
    pub repeat: Option<String>,
    /// The model that the harness recorded. It can be another name for the agent, and in some
    /// traces it is wrong.
    pub model: Option<String>,
    /// Whether the trace was written for Halbrand, so that it says everything about its run.
    pub complete: bool,
    /// Whether the trace would say that an outage ended the run.
    pub says_end: bool,
}

/// How a run ended, as far as the trace says so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    /// The points that the task gave, on the scale of the benchmark.
    pub score: Option<f64>,
    pub solved: Option<bool>,
    pub cost_usd: Option<f64>,
}

impl Outcome {
    #[must_use]
    pub fn is_known(&self) -> bool {
        *self != Self::default()
    }
}

/// Why a trace does not show what the agent did.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TraceError {
    #[error("not valid JSON")]
    NotJson,
    #[error("line {line} is not valid JSON")]
    LineNotJson { line: usize },
    #[error("it has an unexpected structure: {problem}")]
    Structure { problem: String },
    #[error("no action in it was recognised, so its format may not be supported")]
    NoActions,
    #[error("{}", no_replies(.status.as_deref()))]
    NoReplies {
        /// How the harness says the run ended.
        status: Option<String>,
    },
    #[error(
        "it records calls as '{name}', a form that Halbrand does not know, so some of what the \
         agent did would be missing. Write such runs in the format of Halbrand, which is in \
         docs/data-contract.md"
    )]
    UnknownCall { name: String },
    #[error("the run did not end by itself{}", of_reason(.reason.as_deref()))]
    CutShort { reason: Option<String> },
    #[error(
        "this OpenHands trace does not say what the agent did: its actions are all recorded as \
         'Action: unknown'"
    )]
    ActionsNotRecorded,
    #[error("Halbrand does not know the version {version} of the {format} format")]
    UnknownVersion {
        format: &'static str,
        version: String,
    },
    #[error("{what} cannot be read. {instead}")]
    Unsupported {
        what: &'static str,
        instead: &'static str,
    },
    #[error(
        "the harness found commands with a pattern (action_regex) that Halbrand cannot use: \
         {problem}"
    )]
    Pattern { problem: String },
    /// A mistake in the format of Halbrand itself.
    #[error("line {line}: {problem}")]
    Line { line: usize, problem: String },
}

fn no_replies(status: Option<&str>) -> String {
    match status {
        Some(status) => format!("the run ended with {status} before the agent did anything"),
        None => "the run ended before the agent did anything".to_owned(),
    }
}

fn of_reason(reason: Option<&str>) -> String {
    reason.map_or_else(String::new, |reason| format!(": {reason}"))
}

/// The name at the start of a message of a harness, such as `RetryError` in `RetryError: ...`. A
/// message can also be a sentence, which has none.
pub(crate) fn status_name(message: &str) -> Option<String> {
    let name = message.split([':', '(', '\n']).next()?.trim();
    is_name(name).then(|| name.to_owned())
}

/// What the readers need to know besides the trace itself.
#[derive(Clone, Copy)]
pub(crate) struct Context<'a> {
    pub tools: &'a ToolMap,
    /// The name of the harness in the study, if it is known before the trace is read.
    pub harness: Option<&'a str>,
}

impl<'a> Context<'a> {
    /// `table` names the harness whose tools the format has.
    pub(crate) fn recorder(self, table: &'a str) -> Recorder<'a> {
        Recorder::new(self.tools.of(self.harness, table))
    }
}

/// Reads the text of a file in any supported format. The list is empty if it is something else.
///
/// `harness` is the name that the study has for the harness, which can have a section of its own in
/// the tool map.
pub fn read_traces(
    text: &str,
    tools: &ToolMap,
    harness: Option<&str>,
) -> Result<Vec<Trace>, TraceError> {
    let context = Context { tools, harness };
    match parse_json(text) {
        Some(data) => read_value(data, tools, harness),
        None => formats::from_lines(parse_lines(text), context),
    }
}

/// Reads a file whose text is one JSON value.
pub(crate) fn read_value(
    data: Value,
    tools: &ToolMap,
    harness: Option<&str>,
) -> Result<Vec<Trace>, TraceError> {
    let context = Context { tools, harness };
    match data {
        Value::Array(entries) => formats::from_list(&entries, context),
        Value::Object(_) => formats::from_object(data, context),
        _ => Ok(Vec::new()),
    }
}

/// Reads the events of one conversation of `OpenHands`.
pub(crate) fn read_events(events: &[Value], tools: &ToolMap, harness: Option<&str>) -> Trace {
    formats::from_events(events, Context { tools, harness })
}
