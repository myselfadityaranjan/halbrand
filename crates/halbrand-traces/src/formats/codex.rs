//! The session files ("rollouts") of Codex, one entry on each line.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::action::Actions;
use crate::fields::{field, optional, text, text_at};
use crate::recorder::Recorder;
use crate::time::millis;
use crate::tools::is_name;
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

const HARNESS: &str = "codex";
/// Errors that are the agent's own doing, because it reached a limit.
const OWN_ERRORS: [&str; 2] = ["context_window_exceeded", "session_budget_exceeded"];
/// Errors about a wish of the user, which the turn goes on after.
const HARMLESS_ERRORS: [&str; 2] = ["active_turn_not_steerable", "thread_rollback_failed"];

pub(super) fn is_session(entries: &[Value]) -> bool {
    let is_start = |entry: &Value| kind(entry) == Some("session_meta");
    entries.iter().any(is_start)
}

fn kind(entry: &Value) -> Option<&str> {
    entry.get("type")?.as_str()
}

/// Whether this is what a subagent did, which has a file of its own beside that of its agent.
pub(super) fn is_of_subagent(entries: &[Value]) -> bool {
    let start = entries
        .iter()
        .find(|entry| kind(entry) == Some("session_meta"));
    start.is_some_and(|start| start.pointer("/payload/source/subagent").is_some())
}

pub(super) fn read(entries: &[Value], context: Context) -> Trace {
    let first = |wanted: &str, place: &str| {
        let of_kind = |entry: &&Value| kind(entry) == Some(wanted);
        entries
            .iter()
            .filter(of_kind)
            .find_map(|e| text_at(e, place))
    };
    let version = first("session_meta", "/payload/cli_version");
    let model = first("turn_context", "/payload/model");
    let actions = read_actions(entries, context.recorder(HARNESS)).map(|actions| Actions {
        harness_version: version.clone(),
        ..actions
    });
    Trace {
        origin: Origin {
            harness: Some(HARNESS.to_owned()),
            harness_version: version,
            agent: model.clone(),
            model,
            says_end: true,
            ..Origin::default()
        },
        actions,
        outcome: Outcome::default(),
    }
}

/// What the agent did in answer to one message of the user.
type Turn<'a> = Vec<Asked<'a>>;

enum Asked<'a> {
    Call(Call<'a>),
    /// A message without a call.
    Reply,
}

struct Call<'a> {
    tool: &'a str,
    arguments: Value,
    at: Option<i64>,
}

fn read_actions(entries: &[Value], mut recorder: Recorder) -> Result<Actions, TraceError> {
    let mut turns: Vec<Turn> = vec![Turn::new()];
    let mut seen = BTreeSet::new();
    // What ended the last turn, if the agent did not go on after it.
    let mut stopped = None;
    let mut is_open = false;
    let message = message_of_user(entries);
    for entry in entries {
        let Some(payload) = entry.get("payload") else {
            continue;
        };
        match (kind(entry), kind(payload)) {
            (Some("event_msg"), _) if message(payload) => turns.push(Turn::new()),
            // The user took these turns back.
            (Some("event_msg"), Some("thread_rolled_back")) => {
                let count = payload.get("num_turns").and_then(Value::as_u64);
                let count = count.and_then(|n| usize::try_from(n).ok()).unwrap_or(1);
                turns.truncate(turns.len().saturating_sub(count).max(1));
                stopped = None;
            }
            (Some("event_msg"), Some(of)) => {
                is_open = match of {
                    "task_started" | "turn_started" => true,
                    "task_complete" | "turn_complete" | "turn_aborted" => false,
                    _ => is_open,
                };
                stopped = stop(of, payload).or(stopped);
            }
            (Some("response_item"), Some(of)) => {
                let id = payload.get("call_id").and_then(Value::as_str);
                let at = entry.get("timestamp").and_then(millis);
                let asked = asked(of, payload, at)?;
                if let Some(asked) = asked.filter(|_| id.is_none_or(|id| seen.insert(id))) {
                    if let Some(turn) = turns.last_mut() {
                        turn.push(asked);
                    }
                    stopped = None;
                }
            }
            _ => {}
        }
    }
    let mut idle = 0;
    for turn in &turns {
        let mut called = false;
        for asked in turn {
            if let Asked::Call(call) = asked {
                called = true;
                recorder.call(call.tool, &call.arguments, call.at);
            }
        }
        idle += usize::from(!called && !turn.is_empty());
    }
    (0..idle).for_each(|_| recorder.request());
    if recorder.is_empty() {
        return Err(TraceError::NoReplies { status: stopped });
    }
    match stopped {
        Some(reason) if !OWN_ERRORS.contains(&&*reason) => Err(TraceError::CutShort {
            reason: Some(reason),
        }),
        None if is_open => Err(TraceError::CutShort { reason: None }),
        _ => Ok(recorder.finish(None)),
    }
}

/// Finds the messages of the user. Newer versions write them as items only.
fn message_of_user(entries: &[Value]) -> fn(&Value) -> bool {
    let is_event = |payload: &Value| kind(payload) == Some("user_message");
    let is_item = |payload: &Value| {
        let of = payload.pointer("/item/type");
        kind(payload) == Some("item_completed") && of.is_some_and(|of| of == "UserMessage")
    };
    let mut payloads = entries.iter().filter_map(|entry| entry.get("payload"));
    match payloads.any(is_event) {
        true => is_event,
        false => is_item,
    }
}

/// The name of what stopped the agent, if this event says that something did.
fn stop(event: &str, payload: &Value) -> Option<String> {
    let error = match event {
        "error" => Some(payload),
        "task_complete" | "turn_complete" | "turn_aborted" => optional(payload, "error"),
        _ => None,
    };
    let Some(error) = error else {
        // The user stopped it, or something that runs Codex did.
        let reason = text_at(payload, "/reason").filter(|_| event == "turn_aborted");
        return reason.filter(|reason| reason == "interrupted");
    };
    let info = error.get("codex_error_info");
    let name = info.and_then(|info| match info {
        Value::Object(fields) => fields.keys().next().cloned(),
        other => other.as_str().map(str::to_owned),
    });
    let name = name.filter(|name| is_name(name));
    let name = name.unwrap_or_else(|| "an error of the model's service".to_owned());
    (!HARMLESS_ERRORS.contains(&&*name)).then_some(name)
}

fn asked<'a>(
    kind: &'a str,
    payload: &'a Value,
    at: Option<i64>,
) -> Result<Option<Asked<'a>>, TraceError> {
    let (tool, arguments) = match kind {
        "message" if payload.get("role").is_some_and(|role| role == "assistant") => {
            return Ok(Some(Asked::Reply))
        }
        "function_call" => (text(payload, "name")?, field(payload, "arguments")?.clone()),
        // The input of these is plain text.
        "custom_tool_call" => {
            let input = json!({"input": field(payload, "input")?});
            (text(payload, "name")?, input)
        }
        "local_shell_call" => {
            let command = payload.pointer("/action/command").unwrap_or(&Value::Null);
            ("local_shell_call", json!({"command": command}))
        }
        "tool_search_call" => ("tool_search", Value::Null),
        // The service of the model has tools of its own, such as `web_search_call`.
        other if other.ends_with("_call") => (other, Value::Null),
        _ => return Ok(None),
    };
    Ok(Some(Asked::Call(Call {
        tool,
        arguments,
        at,
    })))
}
