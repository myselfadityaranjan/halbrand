//! The events of the `OpenHands` agent SDK, which is also the current engine of `OpenHands`.

use serde_json::Value;

use super::openhands;
use super::outage::refuse_outage;
use crate::action::Actions;
use crate::fields::{optional, text, text_at};
use crate::recorder::Recorder;
use crate::time::millis;
use crate::trace::{status_name, Context, Origin, Outcome, Trace, TraceError};

pub(super) fn is_log(entries: &[Value]) -> bool {
    let is_event = |e: &Value| kind(e).is_some_and(|kind| kind.ends_with("Event"));
    entries.iter().any(is_event)
}

fn kind(event: &Value) -> Option<&str> {
    event.get("kind")?.as_str()
}

pub(super) fn read(events: &[Value], context: Context) -> Trace {
    Trace {
        origin: Origin {
            harness: Some(openhands::HARNESS.to_owned()),
            says_end: events.iter().rev().find_map(ends).unwrap_or(false),
            ..Origin::default()
        },
        actions: read_actions(events, context.recorder(openhands::HARNESS)),
        outcome: Outcome::default(),
    }
}

/// Whether the conversation can end with this event, if it says something about that.
fn ends(event: &Value) -> Option<bool> {
    match kind(event)? {
        "ActionEvent" => Some(event.get("tool_name").is_some_and(|tool| tool == "finish")),
        "MessageEvent" => Some(event.get("source").is_some_and(|source| source == "agent")),
        "ConversationErrorEvent" => Some(true),
        _ => None,
    }
}

fn read_actions(events: &[Value], mut recorder: Recorder) -> Result<Actions, TraceError> {
    // The last error, if the conversation did not go on after it.
    let mut error = None;
    for event in events {
        let at = event.get("timestamp").and_then(millis);
        if matches!(kind(event), Some("ActionEvent" | "MessageEvent")) {
            error = None;
        }
        match kind(event) {
            // The SDK keeps a call that it could not understand, without its action.
            Some("ActionEvent") if optional(event, "action").is_none() => recorder.request(),
            Some("ActionEvent") => {
                let arguments = event
                    .pointer("/tool_call/arguments")
                    .unwrap_or(&Value::Null);
                recorder.call(text(event, "tool_name")?, arguments, at);
            }
            Some("MessageEvent") if event.get("source").is_some_and(|s| s == "agent") => {
                recorder.request();
            }
            Some("ACPToolCallEvent") => {
                return Err(TraceError::Unsupported {
                    what: "the steps of another agent that OpenHands started over ACP",
                    instead: "Import the logs of that agent instead",
                })
            }
            Some("ConversationErrorEvent") => error = text_at(event, "/code"),
            _ => {}
        }
    }
    if recorder.is_empty() {
        return Err(TraceError::NoReplies {
            status: error.as_deref().and_then(status_name),
        });
    }
    refuse_outage(error.as_deref())?;
    Ok(recorder.finish(None))
}
