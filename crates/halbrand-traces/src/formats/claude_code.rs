//! The session files of Claude Code, one entry on each line.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::calls::uses_in;
use crate::action::Actions;
use crate::fields::{field, message_text, optional, text_at};
use crate::recorder::Recorder;
use crate::time::millis;
use crate::tools::is_name;
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

const HARNESS: &str = "claude-code";
/// The model of messages that the harness wrote itself, such as errors.
const NO_MODEL: &str = "<synthetic>";
/// Errors of the model's service that are the agent's own doing: it asked for something that cannot
/// be answered, such as more text than fits, or its answer was too long.
const OWN_ERRORS: [&str; 2] = ["invalid_request", "max_output_tokens"];
/// What older versions, which do not name the error, write when the context window is full.
const FULL: &str = "Prompt is too long";

pub(super) fn is_session(entries: &[Value]) -> bool {
    let is_message = |entry: &Value| {
        let of_agent_or_user = matches!(kind(entry), Some("assistant" | "user"));
        of_agent_or_user && entry.get("message").is_some() && entry.get("sessionId").is_some()
    };
    entries.iter().any(is_message)
}

fn kind(entry: &Value) -> Option<&str> {
    entry.get("type")?.as_str()
}

/// Reads one session. What subagents did is not included, only that they were started.
pub(super) fn read(entries: &[Value], context: Context) -> Trace {
    let of_agent = |entry: &&Value| {
        kind(entry) == Some("assistant") && optional(entry, "isSidechain").is_none()
    };
    let last = entries.iter().rfind(of_agent);
    let replies: Vec<&Value> = entries
        .iter()
        .filter(of_agent)
        .filter(|entry| {
            entry
                .pointer("/message/model")
                .is_none_or(|m| m != NO_MODEL)
        })
        .collect();
    let version = replies.iter().rev().find_map(|r| text_at(r, "/version"));
    let model = replies.iter().find_map(|r| text_at(r, "/message/model"));
    let actions = last.map_or(Ok(()), refuse_error);
    let actions = actions.and_then(|()| read_actions(&replies, context.recorder(HARNESS)));
    let actions = actions.map(|actions| Actions {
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

/// Refuses a session whose last message is an error of the model's service.
fn refuse_error(last: &Value) -> Result<(), TraceError> {
    if optional(last, "isApiErrorMessage").is_none() {
        return Ok(());
    }
    let name = text_at(last, "/error").filter(|name| is_name(name));
    let is_own = name
        .as_deref()
        .is_some_and(|name| OWN_ERRORS.contains(&name));
    if is_own || message_text(field(last, "message")?)?.starts_with(FULL) {
        return Ok(());
    }
    Err(TraceError::CutShort {
        reason: name.or_else(|| Some("an error of the model's service".to_owned())),
    })
}

fn read_actions(entries: &[&Value], mut recorder: Recorder) -> Result<Actions, TraceError> {
    if entries.is_empty() {
        return Err(TraceError::NoReplies { status: None });
    }
    // One reply is spread over several lines, and a resumed session repeats earlier lines.
    let mut seen_calls = BTreeSet::new();
    let mut replies: BTreeMap<&str, bool> = BTreeMap::new();
    for entry in entries {
        let message = field(entry, "message")?;
        let id = message.get("id").and_then(Value::as_str);
        let at = entry.get("timestamp").and_then(millis);
        let mut called = false;
        for call in uses_in(message, "input") {
            let call = call?;
            called = true;
            if call.id.is_none_or(|id| seen_calls.insert(id)) {
                recorder.call(call.tool, call.arguments, at);
            }
        }
        match id {
            Some(id) => *replies.entry(id).or_default() |= called,
            None if called => {}
            None => recorder.request(),
        }
    }
    let idle = replies.values().filter(|called| !**called);
    idle.for_each(|_| recorder.request());
    Ok(recorder.finish(None))
}
