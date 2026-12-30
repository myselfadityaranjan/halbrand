//! The `.traj` files of SWE-agent.

use serde_json::{json, Value};

use crate::fields::{field, list, number_at, optional, optional_list, text, text_at};
use crate::json::parse_json;
use crate::recorder::Recorder;
use crate::shell::read_script;
use crate::tools::{is_name, Rule};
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
            typed_action(text(step, "action")?, &mut recorder);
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

/// The command line in a call from a log of Harbor, which gives every step of SWE-agent this tool.
pub(super) fn typed_in_harbor<'a>(tool: &str, arguments: &'a Value) -> Option<&'a str> {
    let typed = arguments.get("raw_action")?.as_str()?;
    (tool == "swe_agent_action").then_some(typed)
}

/// Records a step that was typed as a command line. It starts with a tool of the harness, or it is
/// a shell command.
pub(super) fn typed_action(action: &str, recorder: &mut Recorder) {
    let action = action.trim();
    let end = action.find(char::is_whitespace).unwrap_or(action.len());
    let (first, rest) = action.split_at(end);
    match recorder.rule(first) {
        _ if first.is_empty() => recorder.request(),
        Some(rule) if first != "bash" => {
            recorder.call(first, &typed_arguments(rule, rest.trim_start()), None);
        }
        // It may be a tool that was added to the harness, and only the user knows what it does.
        None if is_name(first) && read_script(action).unknown.contains(first) => {
            recorder.call(first, &Value::Null, None);
        }
        _ => recorder.call("bash", &json!({"command": action}), None),
    }
}

/// What stands behind the name of a tool, under the names that its rule asks for.
fn typed_arguments(rule: &Rule, rest: &str) -> Value {
    match rule {
        // The shell reads the line first, and then the tool runs its words, as `eval` does.
        Rule::Shell { arguments, .. } => arguments
            .iter()
            .map(|name| (name.clone(), format!("eval {rest}")))
            .collect(),
        Rule::Python { argument } => json!({argument: rest}),
        Rule::By { argument, .. } => json!({argument: rest.split_whitespace().next()}),
        Rule::Does(_) | Rule::Ignore | Rule::Finish => Value::Null,
    }
}
