//! The logs of Harbor: the Agent Trajectory Interchange Format (ATIF), version 1.

use serde_json::Value;

use super::{mini_swe_agent, swe_agent};
use crate::action::Actions;
use crate::fields::{field, list, number_at, object, optional, optional_list, text, text_at};
use crate::recorder::Recorder;
use crate::time::millis;
use crate::tools::Meaning;
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

/// The field that names the file in which a log goes on.
pub(crate) const CONTINUED: &str = "continued_trajectory_ref";

pub(super) fn is_log(data: &Value) -> bool {
    let version = data.get("schema_version").and_then(Value::as_str);
    version.is_some_and(|v| v.starts_with("ATIF-v1"))
}

/// Reads one log. What a subagent did is not included, only that it was started.
pub(super) fn read(data: &Value, context: Context) -> Trace {
    let harness = text_at(data, "/agent/name");
    let version = known_at(data, "/agent/version");
    let model = known_at(data, "/agent/model_name");
    let steps = field(data, "agent")
        .and_then(|agent| text(agent, "name"))
        .and_then(|harness| Ok((harness, steps(data)?)));
    let actions = steps.and_then(|(harness, steps)| {
        let mut actions = record(&steps, harness, context.recorder(harness))?;
        actions.harness_version.clone_from(&version);
        Ok(actions)
    });
    Trace {
        origin: Origin {
            harness,
            harness_version: version,
            agent: model.clone(),
            model,
            ..Origin::default()
        },
        actions,
        outcome: Outcome {
            cost_usd: number_at(data, "/final_metrics/total_cost_usd"),
            ..Outcome::default()
        },
    }
}

/// The text at a JSON pointer, unless it is what Harbor writes for something that it does not know.
pub(super) fn known_at(data: &Value, place: &str) -> Option<String> {
    text_at(data, place).filter(|text| text != "unknown")
}

/// One reply of the agent.
pub(super) struct Step<'a> {
    pub calls: Vec<Call<'a>>,
    pub at: Option<i64>,
}

pub(super) struct Call<'a> {
    pub tool: &'a str,
    pub arguments: &'a Value,
    /// What the log itself says about the call.
    pub meaning: Option<Meaning>,
}

fn steps(data: &Value) -> Result<Vec<Step<'_>>, TraceError> {
    if optional(data, CONTINUED).is_some() {
        return Err(TraceError::Unsupported {
            what: "a log that goes on in another file (continued_trajectory_ref)",
            instead: "Import the jobs folder of Harbor with the layout 'harbor', which puts the \
                      files together",
        });
    }
    let mut steps = Vec::new();
    for step in list(data, "steps")? {
        let copied = optional(step, "is_copied_context").is_some();
        let of_subagent = step.pointer("/extra/is_sidechain") == Some(&Value::Bool(true));
        if text(step, "source")? != "agent" || copied || of_subagent {
            continue;
        }
        let calls = optional_list(step, "tool_calls")?.iter().map(|call| {
            object(call, "arguments")?;
            Ok(Call {
                tool: text(call, "function_name")?,
                arguments: field(call, "arguments")?,
                meaning: None,
            })
        });
        steps.push(Step {
            calls: calls.collect::<Result<_, TraceError>>()?,
            at: step.get("timestamp").and_then(millis),
        });
    }
    Ok(steps)
}

/// Records the steps of an agent, in either version of the format.
pub(super) fn record(
    steps: &[Step],
    harness: &str,
    mut recorder: Recorder,
) -> Result<Actions, TraceError> {
    if steps.is_empty() {
        return Err(TraceError::NoReplies { status: None });
    }
    for (at, step) in steps.iter().enumerate() {
        let is_last = at + 1 == steps.len();
        let ran = if is_last && harness == "mini-swe-agent" {
            // This harness hands in the result with a command.
            let commands = step.calls.iter().map(|call| {
                let command = call.arguments.get("command").and_then(Value::as_str);
                command.unwrap_or_default()
            });
            mini_swe_agent::submission(None, &commands.collect::<Vec<_>>())
        } else {
            step.calls.len()
        };
        // The format is known here, so a reply without a call means an idle agent.
        if step.calls.is_empty() {
            recorder.request();
        }
        step.calls[ran..].iter().for_each(|_| recorder.request());
        for call in &step.calls[..ran] {
            // The rules for the tools come first, so that both versions of a log agree.
            let has_rule = recorder.rule(call.tool).is_some();
            let typed = swe_agent::typed_in_harbor(call.tool, call.arguments);
            match (typed, &call.meaning) {
                // The times of these steps are when Harbor wrote the log.
                (Some(typed), _) if !has_rule => swe_agent::typed_action(typed, &mut recorder),
                (_, Some(meaning)) if !has_rule => {
                    recorder.explained_call(call.tool, meaning.clone(), step.at);
                }
                _ => recorder.call(call.tool, call.arguments, step.at),
            }
        }
    }
    Ok(recorder.finish(None))
}
