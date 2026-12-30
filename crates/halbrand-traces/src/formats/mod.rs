//! One reader for each format, and how to tell the formats apart.

mod atif;
mod atif_v2;
mod calls;
mod claude_code;
mod codex;
mod inspect;
mod mini_swe_agent;
mod openhands;
mod openhands_sdk;
mod outage;
mod own;
mod swe_agent;

use serde_json::Value;

use crate::json::{parse_json, parse_lines};
use crate::trace::{read_value, Context, Trace, TraceError};

pub(crate) use atif::CONTINUED;
pub(crate) use inspect::from_archive;
pub(crate) use own::is_own;

/// How many lines, or files, are looked at to find out what something is.
pub(crate) const LOOKED_AT: usize = 10;

type Traces = Result<Vec<Trace>, TraceError>;
/// A line of a file and its number.
pub(crate) type Line = (usize, Value);

/// Reads the text of a file.
pub(crate) fn read(text: &str, context: Context) -> Traces {
    if let Some(data) = parse_json(text) {
        return read_value(data, context);
    }
    let mut lines = parse_lines(text, 1);
    from_lines(Start::of(&mut lines), lines, context)
}

/// Reads a file that holds one object.
pub(crate) fn from_object(data: Value, context: Context) -> Traces {
    if atif::is_log(&data) {
        Ok(vec![atif::read(&data, context)])
    } else if inspect::is_log(&data) {
        inspect::read(&data, context)
    } else if openhands::is_row(&data) {
        Ok(vec![openhands::read_row(&data, context)])
    } else if swe_agent::is_trajectory(&data) {
        Ok(vec![swe_agent::read(&data, context)])
    } else if mini_swe_agent::is_trajectory(&data) {
        Ok(vec![mini_swe_agent::read(&data, context)])
    } else if let Some(messages) = data.get("messages").and_then(Value::as_array) {
        Ok(vec![openhands::read(messages, context)])
    } else {
        let mut line = std::iter::once(Ok((1, data)));
        from_lines(Start::of(&mut line), line, context)
    }
}

/// Reads a file that holds one list.
pub(crate) fn from_list(entries: &[Value], context: Context) -> Traces {
    Ok(if openhands_sdk::is_log(entries) {
        vec![openhands_sdk::read(entries, context)]
    } else if openhands::is_log(entries) {
        vec![openhands::read(entries, context)]
    } else {
        Vec::new()
    })
}

/// Reads a conversation of the `OpenHands` agent SDK, which has a file for each event.
pub(crate) fn from_events(events: &[Value], context: Context) -> Trace {
    openhands_sdk::read(events, context)
}

/// The first lines of a file with one JSON value on each line, and what they say about the others.
#[derive(Default)]
pub(crate) struct Start {
    lines: Vec<Result<Line, TraceError>>,
    kind: Kind,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Each line is a run of a benchmark of `OpenHands`.
    Rows,
    /// Each line is a step or an end in the format of Halbrand.
    Own,
    /// All lines together are one run.
    #[default]
    Log,
}

impl Start {
    pub(crate) fn of(all: &mut impl Iterator<Item = Result<Line, TraceError>>) -> Self {
        let mut lines = Vec::new();
        while lines.len() < LOOKED_AT {
            let Some(line) = all.next() else { break };
            let is_row = matches!(&line, Ok((_, value)) if openhands::is_row(value));
            lines.push(line);
            if is_row {
                let kind = Kind::Rows;
                return Self { lines, kind };
            }
        }
        let mut values = lines.iter().flatten().map(|(_, value)| value);
        let kind = match values.next() {
            Some(first) if !atif_v2::is_log(first) && own::is_own(first, values, 1) => Kind::Own,
            _ => Kind::Log,
        };
        Self { lines, kind }
    }

    /// Whether every line can be read without the others, which matters for large files.
    pub(crate) fn stands_alone(&self) -> bool {
        self.kind != Kind::Log
    }
}

/// Reads a file with one JSON value on each line.
pub(crate) fn from_lines(
    start: Start,
    others: impl Iterator<Item = Result<Line, TraceError>>,
    context: Context,
) -> Traces {
    let Start { lines, kind } = start;
    let has_object = lines.iter().flatten().any(|(_, value)| value.is_object());
    // One wrong line does not make it another kind of file.
    if !matches!(lines.first(), Some(Ok(_))) && !has_object {
        return Err(TraceError::NotJson);
    }
    let mut lines = lines.into_iter().chain(others);
    match kind {
        Kind::Rows => lines
            .map(|line| Ok(openhands::read_row(&line?.1, context)))
            .collect(),
        Kind::Own => own::read(lines, context),
        Kind::Log => from_all_lines(lines.by_ref().collect::<Result<_, _>>()?, context),
    }
}

fn from_all_lines(lines: Vec<Line>, context: Context) -> Traces {
    if lines
        .first()
        .is_some_and(|(_, first)| atif_v2::is_log(first))
    {
        return atif_v2::read(&lines, context);
    }
    let entries: Vec<Value> = lines.into_iter().map(|(_, value)| value).collect();
    if codex::is_session(&entries) {
        return Ok(vec![codex::read(&entries, context)]);
    }
    if claude_code::is_session(&entries) {
        return Ok(vec![claude_code::read(&entries, context)]);
    }
    from_list(&entries, context)
}
