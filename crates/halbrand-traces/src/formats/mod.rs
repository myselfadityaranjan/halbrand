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

use crate::folder::LOOKED_AT;
use crate::trace::{Context, Trace, TraceError};

pub(crate) use atif::CONTINUED;
pub(crate) use own::is_own;

type Traces = Result<Vec<Trace>, TraceError>;
/// A line of a file and its number.
type Line = (usize, Value);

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
        from_all_lines(vec![(1, data)], context)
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

/// Reads a file with one JSON value on each line.
pub(crate) fn from_lines(
    mut lines: impl Iterator<Item = Result<Line, TraceError>>,
    context: Context,
) -> Traces {
    let (mut start, mut has_rows) = (Vec::new(), false);
    while !has_rows && start.len() < LOOKED_AT {
        let Some(line) = lines.next() else { break };
        has_rows = line
            .as_ref()
            .is_ok_and(|(_, value)| openhands::is_row(value));
        start.push(line);
    }
    let mut objects = start
        .iter()
        .flatten()
        .filter(|(_, value)| value.is_object());
    // One wrong line does not make it another kind of file.
    if !matches!(start.first(), Some(Ok(_))) && objects.next().is_none() {
        return Err(TraceError::NotJson);
    }
    let lines = start.into_iter().chain(lines);
    if has_rows {
        // Such a file can be large, so only one line at a time is kept.
        return lines
            .map(|line| Ok(openhands::read_row(&line?.1, context)))
            .collect();
    }
    let lines: Result<Vec<Line>, TraceError> = lines.collect();
    from_all_lines(lines?, context)
}

fn from_all_lines(lines: Vec<Line>, context: Context) -> Traces {
    let Some((_, first)) = lines.first() else {
        return Ok(Vec::new());
    };
    if atif_v2::is_log(first) {
        return atif_v2::read(&lines, context);
    }
    let others = lines.iter().take(LOOKED_AT).map(|(_, value)| value);
    if own::is_own(first, others, 1) {
        return own::read(&lines, context);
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
