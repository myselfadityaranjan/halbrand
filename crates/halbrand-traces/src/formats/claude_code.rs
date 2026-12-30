//! The session files of Claude Code, one entry on each line.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::action::Actions;
use crate::fields::{field, optional, optional_list, text, text_at};
use crate::recorder::Recorder;
use crate::time::millis;
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

const HARNESS: &str = "claude-code";
/// The model of messages that the harness wrote itself, such as errors.
const NO_MODEL: &str = "<synthetic>";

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
    let replies: Vec<&Value> = entries
        .iter()
        .filter(|entry| {
            let of_subagent = optional(entry, "isSidechain").is_some();
            let model = entry.pointer("/message/model");
            kind(entry) == Some("assistant") && !of_subagent && model.is_none_or(|m| m != NO_MODEL)
        })
        .collect();
    let version = replies.iter().rev().find_map(|r| text_at(r, "/version"));
    let model = replies.iter().find_map(|r| text_at(r, "/message/model"));
    let actions = read_actions(&replies, context.recorder(HARNESS)).map(|actions| Actions {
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

fn read_actions(entries: &[&Value], mut recorder: Recorder) -> Result<Actions, TraceError> {
    if entries.is_empty() {
        return Err(TraceError::NoReplies { status: None });
    }
    // One reply is spread over several lines, and a resumed session repeats earlier lines.
    let mut seen_calls = BTreeSet::new();
    let mut replies: Vec<(Option<&str>, bool)> = Vec::new();
    for entry in entries {
        let message = field(entry, "message")?;
        let id = message.get("id").and_then(Value::as_str);
        let at = entry.get("timestamp").and_then(millis);
        let content = match message.get("content") {
            Some(Value::String(_)) => &[],
            _ => optional_list(message, "content")?,
        };
        let mut called = false;
        for part in content.iter().filter(|part| kind(part) == Some("tool_use")) {
            called = true;
            if seen_calls.insert(text(part, "id")?) {
                recorder.call(text(part, "name")?, field(part, "input")?, at);
            }
        }
        match replies
            .iter_mut()
            .find(|(seen, _)| id.is_some() && *seen == id)
        {
            Some((_, calls)) => *calls |= called,
            None => replies.push((id, called)),
        }
    }
    for _ in replies.iter().filter(|(_, called)| !called) {
        recorder.request();
    }
    Ok(recorder.finish(None))
}
