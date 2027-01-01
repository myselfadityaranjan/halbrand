//! What a trace says, whatever its format is.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::action::Actions;
use crate::formats;
use crate::recorder::Recorder;
use crate::spans::Spans;
use crate::tools::{is_name, ToolMap};

/// One run of an agent, as far as its trace describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// Which run it is.
    pub origin: Origin,
    /// What the agent did, or why the trace does not say so.
    pub actions: Result<Actions, TraceError>,
    /// How the run ended.
    pub outcome: Outcome,
}

/// What a trace says about the run it belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin {
    /// The harness.
    pub harness: Option<String>,
    /// The version of the harness.
    pub harness_version: Option<String>,
    /// The agent.
    pub agent: Option<String>,
    /// The task.
    pub task: Option<String>,
    /// The tasks that this one belongs to, such as those of one repository.
    pub group: Option<String>,
    /// What tells repeated runs of the same task apart.
    pub repeat: Option<String>,
    /// The model that the harness recorded. It can be another name for the agent, and in some
    /// traces it is wrong.
    pub model: Option<String>,
    /// Whether the trace was written for Halbrand, so that it says everything about its run.
    pub complete: bool,
    /// Whether the trace would say that an outage ended the run.
    pub says_end: bool,
    /// What else there is to say about a run that was read from spans of OpenTelemetry.
    pub spans: Option<Spans>,
}

/// How a run ended, as far as the trace says so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    /// The points that the task gave, on the scale of the benchmark.
    pub score: Option<f64>,
    /// Whether the task was solved.
    pub solved: Option<bool>,
    /// What the run cost, in US dollars.
    pub cost_usd: Option<f64>,
}

impl Outcome {
    /// Whether the trace says anything about it.
    #[must_use]
    pub fn is_known(&self) -> bool {
        *self != Self::default()
    }

    /// What is left of it if something other than the agent ended the run. That still cost money,
    /// but the result says nothing about the agent.
    pub(crate) fn without_result(self) -> Self {
        Self {
            score: None,
            solved: None,
            ..self
        }
    }
}

/// Why a trace does not show what the agent did.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TraceError {
    /// The file is not valid JSON.
    #[error("not valid JSON")]
    NotJson,
    /// A line of the file is not valid JSON.
    #[error("line {line} is not valid JSON")]
    LineNotJson {
        /// The line, counted from 1.
        line: usize,
    },
    /// The file cannot be read.
    #[error("{problem}")]
    NotRead {
        /// Why not.
        problem: String,
    },
    /// The file is not built like the format that it seems to have.
    #[error("it has an unexpected structure: {problem}")]
    Structure {
        /// What is different.
        problem: String,
    },
    /// Nothing in it looks like something that an agent did.
    #[error(
        "no action in it was recognised, so its format may not be supported. Write such runs in \
         the format of Halbrand, which is in docs/import.md"
    )]
    NoActions,
    /// The run ended before the agent did anything.
    #[error("{}", no_replies(.status.as_deref()))]
    NoReplies {
        /// How the harness says the run ended.
        status: Option<String>,
    },
    /// It records calls in a form that Halbrand does not know.
    #[error(
        "it records calls as '{name}', a form that Halbrand does not know, so some of what the \
         agent did would be missing. Please report it. Until then, write such runs in the format \
         of Halbrand, which is in docs/import.md"
    )]
    UnknownCall {
        /// What it calls them.
        name: String,
    },
    /// The file of OpenTelemetry has only logs or metrics.
    #[error(
        "an OpenTelemetry file without spans cannot be read. Export the traces as OTLP JSON, \
         because logs and metrics do not say what an agent did in which order"
    )]
    NoSpans,
    /// The file of OpenTelemetry has no call that Halbrand knows.
    #[error(
        "none of its spans is the call of a tool in a form that Halbrand knows. It has {seen}. The \
         calls of these programs are known: {known}. If yours is newer or another one, please \
         report what its spans are called"
    )]
    NoToolSpans {
        /// What it has instead.
        seen: String,
        /// The programs whose calls Halbrand knows.
        known: String,
    },
    /// Its spans do not prove which calls the agent made.
    #[error("its spans do not show which tool calls the agent made: {problem}")]
    NotProven {
        /// Why they do not, and what helps, as the end of the message.
        problem: String,
    },
    /// The agent itself called no tool.
    #[error(
        "it holds no tool call of the agent itself, only {}. These do not count. A run needs the \
         span of its agent (gen_ai.operation.name = invoke_agent), or a question to a model \
         beside its calls",
        whose(*.of_subagents, *.outside)
    )]
    OnlyOthers {
        /// Calls of subagents, and calls inside another call.
        of_subagents: usize,
        /// Calls that belong to no agent.
        outside: usize,
    },
    /// Something other than the agent ended the run.
    #[error("the run did not end by itself{}", of_reason(.reason.as_deref()))]
    CutShort {
        /// What it was, if the trace says so.
        reason: Option<String>,
    },
    /// The trace has steps, but does not say what they did.
    #[error(
        "this OpenHands trace does not say what the agent did: its actions are all recorded as \
         'Action: unknown'"
    )]
    ActionsNotRecorded,
    /// The format has a version that Halbrand does not know.
    #[error("Halbrand does not know the version {version} of the {format} format")]
    UnknownVersion {
        /// The format.
        format: &'static str,
        /// The version.
        version: String,
    },
    /// Halbrand does not read this kind of file.
    #[error("{what} cannot be read. {instead}")]
    Unsupported {
        /// What kind it is.
        what: &'static str,
        /// What to use instead, as a sentence.
        instead: &'static str,
    },
    /// The harness found commands with a pattern that Halbrand cannot use.
    #[error(
        "the harness found commands with a pattern (action_regex) that Halbrand cannot use: \
         {problem}"
    )]
    Pattern {
        /// What is wrong with it.
        problem: String,
    },
    /// A part of the file cannot be read.
    #[error("its part {part} cannot be read: {problem}")]
    Part {
        /// The part.
        part: String,
        /// What is wrong with it.
        problem: String,
    },
    /// A mistake in the format of Halbrand itself.
    #[error("line {line}: {problem}")]
    Line {
        /// The line, counted from 1.
        line: usize,
        /// What is wrong with it.
        problem: String,
    },
}

impl From<String> for TraceError {
    fn from(problem: String) -> Self {
        Self::NotRead { problem }
    }
}

impl TraceError {
    /// Whether the file is still known to be about a run.
    pub(crate) fn is_of_run(&self) -> bool {
        match self {
            Self::NoReplies { status } => status.is_some(),
            Self::UnknownCall { .. }
            | Self::CutShort { .. }
            | Self::ActionsNotRecorded
            | Self::UnknownVersion { .. }
            | Self::Pattern { .. }
            | Self::Part { .. }
            | Self::NotProven { .. }
            | Self::OnlyOthers { .. } => true,
            Self::NotJson
            | Self::LineNotJson { .. }
            | Self::NotRead { .. }
            | Self::Structure { .. }
            | Self::NoActions
            | Self::NoSpans
            | Self::NoToolSpans { .. }
            | Self::Unsupported { .. }
            | Self::Line { .. } => false,
        }
    }
}

fn no_replies(status: Option<&str>) -> String {
    match status {
        Some(status) => format!("the run ended with {status} before the agent did anything"),
        None => "the run ended before the agent did anything".to_owned(),
    }
}

fn whose(of_subagents: usize, outside: usize) -> String {
    match (of_subagents, outside) {
        (calls, 0) => format!("{calls} of subagents or inside another call"),
        (0, calls) => format!("{calls} outside of any agent"),
        _ => format!(
            "{of_subagents} of subagents or inside another call and {outside} outside of any agent"
        ),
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
        Recorder::new(self.tools.of(self.harness, &[table]))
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
    formats::read(text, Context { tools, harness })
}

/// Reads a file whose text is one JSON value.
pub(crate) fn read_value(data: Value, context: Context) -> Result<Vec<Trace>, TraceError> {
    match data {
        Value::Array(entries) => formats::from_list(&entries, context),
        Value::Object(_) => formats::from_object(data, context),
        _ => Ok(Vec::new()),
    }
}

/// Reads the events of one conversation of `OpenHands`.
pub(crate) fn read_events(events: &[Value], context: Context) -> Trace {
    formats::from_events(events, context)
}
