//! The session files ("rollouts") of Codex, one entry on each line.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::action::Actions;
use crate::fields::{field, text, text_at};
use crate::recorder::Recorder;
use crate::time::millis;
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

const HARNESS: &str = "codex";

pub(super) fn is_session(entries: &[Value]) -> bool {
    let is_start = |entry: &Value| kind(entry) == Some("session_meta");
    entries.iter().any(is_start)
}

fn kind(entry: &Value) -> Option<&str> {
    entry.get("type")?.as_str()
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
    for entry in entries {
        let Some(payload) = entry.get("payload") else {
            continue;
        };
        match (kind(entry), kind(payload)) {
            (Some("event_msg"), Some("user_message")) => turns.push(Turn::new()),
            // The user took these turns back.
            (Some("event_msg"), Some("thread_rolled_back")) => {
                let count = payload.get("num_turns").and_then(Value::as_u64);
                let count = count.and_then(|n| usize::try_from(n).ok()).unwrap_or(1);
                turns.truncate(turns.len().saturating_sub(count).max(1));
            }
            (Some("response_item"), Some(of)) => {
                let id = payload.get("call_id").and_then(Value::as_str);
                let at = entry.get("timestamp").and_then(millis);
                let asked = asked(of, payload, at)?;
                if let Some(asked) = asked.filter(|_| id.is_none_or(|id| seen.insert(id))) {
                    if let Some(turn) = turns.last_mut() {
                        turn.push(asked);
                    }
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
        return Err(TraceError::NoReplies { status: None });
    }
    Ok(recorder.finish(None))
}

fn asked<'a>(
    kind: &str,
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
        "web_search_call" => ("web_search_call", Value::Null),
        "tool_search_call" => ("tool_search", Value::Null),
        "image_generation_call" => ("image_generation_call", Value::Null),
        _ => return Ok(None),
    };
    Ok(Some(Asked::Call(Call {
        tool,
        arguments,
        at,
    })))
}
