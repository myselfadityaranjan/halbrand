//! The first engine of `OpenHands`: message lists, event logs, and the rows of its benchmarks.

use std::borrow::Borrow;

use serde_json::Value;

use super::calls::{calls_in, function, refuse_unknown_forms, Call};
use super::openhands_sdk;
use super::outage::refuse_outage;
use crate::action::Actions;
use crate::fields::{field, list, message_text, number_at, optional, optional_list, text_at};
use crate::recorder::Recorder;
use crate::time::millis;
use crate::trace::{status_name, Context, Origin, Outcome, Trace, TraceError};

pub(super) const HARNESS: &str = "openhands";

pub(super) fn is_log<V: Borrow<Value>>(entries: &[V]) -> bool {
    let mut entries = entries.iter().map(Borrow::borrow);
    let is_entry = |e: &Value| e.get("role").is_some() || e.get("action").is_some();
    entries.clone().all(Value::is_object) && entries.any(is_entry)
}

/// Reads one trajectory, either its message list or its raw event log.
pub(super) fn read(entries: &[Value], context: Context) -> Trace {
    // Other harnesses write such lists too, so the format does not say which one it was.
    Trace {
        origin: Origin::default(),
        actions: read_actions(entries, context.recorder(HARNESS)),
        outcome: Outcome::default(),
    }
}

/// Whether this is one line of the `output.jsonl` that a benchmark of `OpenHands` writes, even if
/// its history is damaged.
pub(super) fn is_row(data: &Value) -> bool {
    let is_history = |h: &Value| h.is_array() || h.is_null() || data.get("metadata").is_some();
    data.get("history").is_some_and(is_history) && data.get("instance_id").is_some()
}

pub(super) fn read_row(row: &Value, context: Context) -> Trace {
    let model =
        text_at(row, "/metadata/llm/model").or_else(|| text_at(row, "/metadata/llm_config/model"));
    let version = text_at(row, "/metadata/openhands_sdk_version");
    let attempt = row.get("attempt").and_then(Value::as_u64);
    let error = text_at(row, "/error");
    let actions = optional_list(row, "history").and_then(|history| {
        if history.is_empty() {
            return Err(TraceError::NoReplies {
                status: error.as_deref().and_then(status_name),
            });
        }
        refuse_outage(error.as_deref())?;
        if openhands_sdk::is_log(history) {
            return openhands_sdk::read(history, context).actions;
        }
        // Older rows pair each action with its result.
        let events: Vec<&Value> = history
            .iter()
            .flat_map(|entry| match entry {
                Value::Array(pair) => pair,
                other => std::slice::from_ref(other),
            })
            .collect();
        if is_log(&events) {
            read_actions(&events, context.recorder(HARNESS))
        } else {
            Err(TraceError::NoActions)
        }
    });
    let solved = ["/test_result/report/resolved", "/report/resolved"];
    Trace {
        origin: Origin {
            harness: Some(HARNESS.to_owned()),
            harness_version: version.clone(),
            agent: model.clone(),
            model,
            task: text_at(row, "/instance_id"),
            group: None,
            repeat: attempt.filter(|n| *n > 1).map(|n| n.to_string()),
            complete: false,
            says_end: true,
            spans: None,
        },
        actions: actions.map(|actions| Actions {
            harness_version: version,
            ..actions
        }),
        outcome: Outcome {
            score: None,
            solved: solved
                .iter()
                .find_map(|place| row.pointer(place)?.as_bool()),
            cost_usd: number_at(row, "/metrics/accumulated_cost"),
        },
    }
}

fn read_actions<V: Borrow<Value>>(
    entries: &[V],
    mut recorder: Recorder,
) -> Result<Actions, TraceError> {
    let entries = || entries.iter().map(Borrow::borrow);
    for entry in entries() {
        let at = entry.get("timestamp").and_then(millis);
        for call in calls(entry)? {
            recorder.call(call.tool, call.arguments, at);
        }
    }
    if recorder.is_empty() {
        for entry in entries() {
            if message_text(entry)?.starts_with("Action: unknown") {
                return Err(TraceError::ActionsNotRecorded);
            }
        }
        return Err(TraceError::NoActions);
    }
    Ok(recorder.finish(None))
}

/// The tool calls made in one message, or the one behind one event of the raw log.
fn calls(entry: &Value) -> Result<Vec<Call<'_>>, TraceError> {
    if entry.get("role").and_then(Value::as_str) == Some("assistant") {
        return calls_in(entry);
    }
    let Some(made) = optional(entry, "tool_call_metadata") else {
        // Some lists have a call as an entry of its own, next to the messages.
        if entry.get("role").is_none() {
            refuse_unknown_forms(entry, &[])?;
        }
        return Ok(Vec::new());
    };
    if entry.get("action").is_none() {
        return Ok(Vec::new());
    }
    // A reply can make several calls, and each of them has its own event.
    let id = field(made, "tool_call_id")?;
    let mut calls = Vec::new();
    for choice in list(field(made, "model_response")?, "choices")? {
        for call in optional_list(field(choice, "message")?, "tool_calls")? {
            if field(call, "id")? == id {
                calls.push(function(field(call, "function")?, None)?);
            }
        }
    }
    Ok(calls)
}
