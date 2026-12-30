//! The first engine of `OpenHands`: message lists, event logs, and the rows of its benchmarks.

use serde_json::Value;

use super::openhands_sdk;
use crate::action::Actions;
use crate::fields::{field, list, message_text, number_at, optional, optional_list, text, text_at};
use crate::recorder::Recorder;
use crate::time::millis;
use crate::trace::{status_name, Context, Origin, Outcome, Trace, TraceError};

pub(super) const HARNESS: &str = "openhands";
/// What errors of the machine or of the model's service have in their names. They end a run in the
/// middle, unlike a limit that the agent reached or a loop that it was stuck in.
const OUTAGES: [&str; 12] = [
    "AgentRuntime",
    "AuthenticationError",
    "ConnectionError",
    "InternalServerError",
    "LLMTimeoutError",
    "RateLimitError",
    "ServiceUnavailableError",
    "litellm.Timeout",
    "STATUS$ERROR_LLM_AUTHENTICATION",
    "STATUS$ERROR_LLM_INTERNAL_SERVER_ERROR",
    "STATUS$ERROR_LLM_OUT_OF_CREDITS",
    "STATUS$ERROR_LLM_SERVICE_UNAVAILABLE",
];

pub(super) fn is_log(entries: &[Value]) -> bool {
    let is_entry = |e: &Value| e.get("role").is_some() || e.get("action").is_some();
    entries.iter().all(Value::is_object) && entries.iter().any(is_entry)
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

/// Whether this is one line of the `output.jsonl` that a benchmark of `OpenHands` writes.
pub(super) fn is_row(data: &Value) -> bool {
    let history = data.get("history");
    history.is_some_and(|h| h.is_array() || h.is_null()) && data.get("instance_id").is_some()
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
        error.as_deref().map_or(Ok(()), refuse_outage)?;
        if openhands_sdk::is_log(history) {
            return openhands_sdk::read(history, context).actions;
        }
        // Older rows pair each action with its result.
        let events: Vec<Value> = history
            .iter()
            .flat_map(|entry| match entry {
                Value::Array(pair) => pair.clone(),
                other => vec![other.clone()],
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
            repeat: attempt.filter(|n| *n > 1).map(|n| n.to_string()),
            complete: false,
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

/// Refuses a run that such an error ended.
pub(super) fn refuse_outage(error: &str) -> Result<(), TraceError> {
    match OUTAGES.iter().find(|name| error.contains(**name)) {
        Some(name) => Err(TraceError::CutShort {
            reason: status_name(error).or_else(|| Some((*name).to_owned())),
        }),
        None => Ok(()),
    }
}

fn read_actions(entries: &[Value], mut recorder: Recorder) -> Result<Actions, TraceError> {
    for entry in entries {
        let at = entry.get("timestamp").and_then(millis);
        for (name, arguments) in calls(entry)? {
            recorder.call(name, arguments, at);
        }
    }
    if recorder.is_empty() {
        for entry in entries {
            if message_text(entry)?.starts_with("Action: unknown") {
                return Err(TraceError::ActionsNotRecorded);
            }
        }
        return Err(TraceError::NoActions);
    }
    Ok(recorder.finish(None))
}

/// The name of a tool, and the arguments of a call.
type Call<'a> = (&'a str, &'a Value);

/// The tool calls that a message holds, in any of the forms that model APIs give them.
pub(super) fn calls_in(message: &Value) -> Result<Vec<Call<'_>>, TraceError> {
    let listed = optional_list(message, "tool_calls")?;
    if !listed.is_empty() {
        let functions = listed.iter().map(|call| function(field(call, "function")?));
        return functions.collect();
    }
    if let Some(call) = optional(message, "function_call") {
        return Ok(vec![function(call)?]);
    }
    let parts = message.get("content").and_then(Value::as_array);
    let uses = parts.into_iter().flatten().filter(|part| {
        let kind = part.get("type");
        kind.is_some_and(|kind| kind == "tool_use")
    });
    uses.map(|part| Ok((text(part, "name")?, field(part, "input")?)))
        .collect()
}

fn function(call: &Value) -> Result<Call<'_>, TraceError> {
    let arguments = optional(call, "arguments").unwrap_or(&Value::Null);
    Ok((text(call, "name")?, arguments))
}

/// The tool calls made in one message, or the one behind one event of the raw log.
fn calls(entry: &Value) -> Result<Vec<Call<'_>>, TraceError> {
    if entry.get("role").and_then(Value::as_str) == Some("assistant") {
        return calls_in(entry);
    }
    let Some(made) = optional(entry, "tool_call_metadata") else {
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
                calls.push(function(field(call, "function")?)?);
            }
        }
    }
    Ok(calls)
}
