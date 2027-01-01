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
mod otel;
mod outage;
mod own;
mod swe_agent;

use std::borrow::Borrow;
use std::iter;

use serde_json::Value;

use crate::json::{parse_json, parse_lines};
use crate::trace::{read_value, Context, Trace, TraceError};

pub(crate) use atif::CONTINUED;
pub(crate) use inspect::from_archive;
pub(crate) use otel::{is_export_start, read as read_exports, refuse_binary};

/// How many lines, or files, are looked at to find out what something is.
pub(crate) const LOOKED_AT: usize = 10;

type Traces = Result<Vec<Trace>, TraceError>;
/// A line of a file and its number.
pub(crate) type Line = (usize, Value);

/// Reads the text of a file.
pub(crate) fn read(text: &str, context: Context) -> Traces {
    let lines = || parse_lines(text, 1);
    let kind = match one_value(text) {
        Ok(Some(data)) => return read_value(data, context),
        Ok(None) => Kind::of(lines()),
        Err(problem) => Err(problem),
    };
    if let Err(TraceError::NotJson) = kind {
        otel::refuse_other_text(text)?;
    }
    match kind? {
        Kind::Nothing => Ok(Vec::new()),
        Kind::Alone(kind) => kind.read(lines(), context),
        Kind::Together => together(lines().collect::<Result<_, _>>()?, context),
    }
}

/// The value that a text holds as a whole, or `None` if it can hold one on each line.
fn one_value(text: &str) -> Result<Option<Value>, TraceError> {
    let mut full = text.lines().filter(|line| !line.trim().is_empty());
    let first = full.next().filter(|_| full.next().is_some());
    // A first line that is a value cannot be the start of one that goes over several lines.
    if first.is_some_and(|line| parse_json(line).is_some()) {
        return Ok(None);
    }
    match parse_json(text) {
        None if first.is_none() => Err(TraceError::NotJson),
        value => Ok(value),
    }
}

/// All values in the text of a file, which is one value, a list of them, or one on each line.
pub(crate) fn values(text: &str) -> Result<Vec<Value>, TraceError> {
    match one_value(text) {
        Ok(Some(Value::Array(values))) => Ok(values),
        Ok(Some(value)) => Ok(vec![value]),
        Ok(None) | Err(_) => parse_lines(text, 1).map(|line| Ok(line?.1)).collect(),
    }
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
        match Kind::of(iter::once(Ok((1, &data))))? {
            Kind::Alone(kind) => kind.read(iter::once(Ok((1, data))), context),
            Kind::Together | Kind::Nothing => together(vec![(1, data)], context),
        }
    }
}

/// Reads a file that holds one list.
pub(crate) fn from_list(entries: &[Value], context: Context) -> Traces {
    Ok(if openhands_sdk::is_log(entries) {
        vec![openhands_sdk::read(entries, context)]
    } else if openhands::is_log(entries) {
        vec![openhands::read(entries, context)]
    } else if otel::is_export(entries) {
        otel::read(entries, context)?
    } else {
        otel::refuse_other_forms(entries)?;
        Vec::new()
    })
}

/// Reads a conversation of the `OpenHands` agent SDK, which has a file for each event.
pub(crate) fn from_events(events: &[Value], context: Context) -> Trace {
    openhands_sdk::read(events, context)
}

/// What a file with one JSON value on each line is.
pub(crate) enum Kind {
    /// There are several lines, and each of the first ones is a value, but no object.
    Nothing,
    /// All lines together are one run.
    Together,
    /// Every line can be read without the others, which matters for large files.
    Alone(Alone),
}

pub(crate) enum Alone {
    /// Each line is a run of a benchmark of `OpenHands`.
    Rows,
    /// Each line is a step or an end in the format of Halbrand.
    Own,
}

impl Kind {
    /// Judged by the first lines, each of which is dropped before the next one is read.
    pub(crate) fn of<V: Borrow<Value>>(
        lines: impl Iterator<Item = Result<(usize, V), TraceError>>,
    ) -> Result<Self, TraceError> {
        let (mut is_json, mut is_log, mut is_own) = (false, false, false);
        let mut is_first = true;
        let (mut seen, mut others) = (0, 0);
        for line in lines.take(LOOKED_AT) {
            seen += 1;
            let value = match line {
                Ok((_, value)) => value,
                Err(TraceError::LineNotJson { .. }) => continue,
                Err(problem) => return Err(problem),
            };
            let value = value.borrow();
            if openhands::is_row(value) {
                return Ok(Self::Alone(Alone::Rows));
            }
            // One wrong line does not make it another kind of file.
            is_json |= seen == 1 || value.is_object();
            others += usize::from(!value.is_object());
            is_log |= is_first && atif_v2::is_log(value);
            is_own |= own::is_line(value, is_first, 1);
            is_first = false;
        }
        if !is_json {
            Err(TraceError::NotJson)
        } else if seen > 1 && others == seen {
            Ok(Self::Nothing)
        } else if is_own && !is_log {
            Ok(Self::Alone(Alone::Own))
        } else {
            Ok(Self::Together)
        }
    }
}

impl Alone {
    pub(crate) fn read<V: Borrow<Value>>(
        self,
        lines: impl Iterator<Item = Result<(usize, V), TraceError>>,
        context: Context,
    ) -> Traces {
        match self {
            Self::Rows => lines
                .map(|line| Ok(openhands::read_row(line?.1.borrow(), context)))
                .collect(),
            Self::Own => own::read(lines, context),
        }
    }
}

/// Whether the first lines show that a file was meant for the format of Halbrand, even if something
/// in them is wrong.
pub(crate) fn is_own<V: Borrow<Value>>(
    lines: impl Iterator<Item = Result<(usize, V), TraceError>>,
) -> bool {
    let mut lines = lines.take(LOOKED_AT).flatten().enumerate();
    lines.any(|(at, (_, value))| {
        let value = value.borrow();
        !openhands::is_row(value) && own::is_line(value, at == 0, 2)
    })
}

fn together(lines: Vec<Line>, context: Context) -> Traces {
    if lines
        .first()
        .is_some_and(|(_, first)| atif_v2::is_log(first))
    {
        return atif_v2::read(&lines, context);
    }
    let entries: Vec<Value> = lines.into_iter().map(|(_, value)| value).collect();
    if codex::is_of_subagent(&entries) {
        return Ok(Vec::new());
    }
    if codex::is_session(&entries) {
        return Ok(vec![codex::read(&entries, context)]);
    }
    if claude_code::is_session(&entries) {
        return Ok(vec![claude_code::read(&entries, context)]);
    }
    from_list(&entries, context)
}
