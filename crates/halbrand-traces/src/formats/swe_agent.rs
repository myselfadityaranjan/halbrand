//! The `.traj` files of SWE-agent.

use serde_json::{json, Value};

use crate::fields::{field, list, number_at, optional, optional_list, text, text_at};
use crate::json::parse_json;
use crate::recorder::Recorder;
use crate::shell::read_script;
use crate::tools::is_name;
use crate::trace::{status_name, Context, Origin, Outcome, Trace, TraceError};

const HARNESS: &str = "swe-agent";

pub(super) fn is_trajectory(data: &Value) -> bool {
    let steps = data.get("trajectory").and_then(Value::as_array);
    steps.is_some_and(|steps| {
        let is_step = |step: &Value| step.get("action").is_some() && step.get("response").is_some();
        steps.iter().all(is_step) && (data.get("info").is_some() || data.get("history").is_some())
    })
}

pub(super) fn read(data: &Value, context: Context) -> Trace {
    let version = text_at(data, "/info/swe_agent_version");
    let config = text_at(data, "/replay_config").and_then(|config| parse_json(&config));
    let actions = read_actions(data, context.recorder(HARNESS)).map(|recorder| {
        let version = version.clone();
        recorder.finish(version)
    });
    Trace {
        origin: Origin {
            harness: Some(HARNESS.to_owned()),
            harness_version: version,
            // Public runs exist whose recorded model is wrong, and the task is not always there,
            // so the path has to say both.
            model: config.and_then(|config| text_at(&config, "/agent/model/name")),
            ..Origin::default()
        },
        actions,
        outcome: Outcome {
            cost_usd: number_at(data, "/info/model_stats/instance_cost"),
            ..Outcome::default()
        },
    }
}

fn read_actions<'a>(data: &Value, mut recorder: Recorder<'a>) -> Result<Recorder<'a>, TraceError> {
    let steps = list(data, "trajectory")?;
    if steps.is_empty() {
        let status = text_at(data, "/info/exit_status");
        return Err(TraceError::NoReplies {
            status: status.as_deref().and_then(status_name),
        });
    }
    let calls = recorded_calls(data)?;
    if calls.is_empty() {
        for step in steps {
            typed_action(text(step, "action")?.trim(), &mut recorder);
        }
    } else {
        for (tool, arguments) in calls {
            recorder.call(tool, arguments, None);
        }
    }
    Ok(recorder)
}

/// The tool calls of the agent, if its model was given the tools as functions.
fn recorded_calls(data: &Value) -> Result<Vec<(&str, &Value)>, TraceError> {
    let mut calls = Vec::new();
    for message in optional_list(data, "history")? {
        let is_reply = message.get("role").is_some_and(|role| role == "assistant");
        if !is_reply || optional(message, "is_demo").is_some() {
            continue;
        }
        for call in optional_list(message, "tool_calls")? {
            let function = field(call, "function")?;
            let arguments = function.get("arguments").unwrap_or(&Value::Null);
            calls.push((text(function, "name")?, arguments));
        }
    }
    Ok(calls)
}

/// Records a step that was typed as a command line. It starts with a tool of the harness, or it is
/// a shell command.
fn typed_action(action: &str, recorder: &mut Recorder) {
    let mut words = action.split_whitespace();
    let Some(first) = words.next() else {
        recorder.request();
        return;
    };
    if first != "bash" && recorder.knows(first) {
        recorder.call(first, &json!({"command": words.next()}), None);
    } else if is_name(first) && read_script(action).unknown.contains(first) {
        // It may be a tool that was added to the harness, and only the user knows what it does.
        recorder.call(first, &Value::Null, None);
    } else {
        recorder.call("bash", &json!({"command": action}), None);
    }
}
