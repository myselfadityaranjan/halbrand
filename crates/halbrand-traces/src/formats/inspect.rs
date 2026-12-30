//! Inspect logs that were written as JSON, or turned into it.

use serde_json::{Map, Value};

use super::calls::uses_in;
use super::Traces;
use crate::action::Actions;
use crate::fields::{field, list, object, optional, optional_list, text, text_at};
use crate::recorder::Recorder;
use crate::trace::{status_name, Context, Origin, Outcome, Trace, TraceError};

const HARNESS: &str = "inspect";
/// How a log refers to a long text that it keeps elsewhere.
const ATTACHMENT: &str = "attachment://";

pub(super) fn is_log(data: &Value) -> bool {
    data.pointer("/eval/task").is_some() && data.pointer("/eval/model").is_some()
}

/// Reads the samples of one evaluation. Each of them is one run.
pub(super) fn read(data: &Value, context: Context) -> Traces {
    let samples = optional_list(data, "samples")?;
    if samples.is_empty() {
        return Err(TraceError::NoReplies {
            status: text_at(data, "/status").as_deref().and_then(status_name),
        });
    }
    let task = text(field(data, "eval")?, "task")?;
    let version = text_at(data, "/eval/packages/inspect_ai");
    let model = text_at(data, "/eval/model");
    let solver = text_at(data, "/eval/solver");
    // The report names the solver as the harness, so the rules of the user can do so too.
    let context = Context {
        harness: context.harness.or(solver.as_deref()),
        ..context
    };
    let traces = samples.iter().map(|sample| {
        let id = match field(sample, "id")? {
            Value::String(id) => id.clone(),
            other => other.to_string(),
        };
        let epoch = sample.get("epoch").and_then(Value::as_u64);
        let actions = read_sample(sample, context.recorder(HARNESS)).map(|actions| Actions {
            harness_version: version.clone(),
            ..actions
        });
        Ok(Trace {
            origin: Origin {
                harness: solver.clone().or_else(|| Some(HARNESS.to_owned())),
                harness_version: version.clone(),
                agent: model.clone(),
                model: model.clone(),
                task: Some(format!("{task}/{id}")),
                repeat: epoch.filter(|n| *n > 1).map(|n| n.to_string()),
                complete: false,
                says_end: true,
            },
            actions,
            outcome: outcome(sample),
        })
    });
    traces.collect()
}

fn read_sample(sample: &Value, mut recorder: Recorder) -> Result<Actions, TraceError> {
    if let Some(error) = optional(sample, "error") {
        let message = text_at(error, "/message");
        return Err(TraceError::CutShort {
            reason: message.as_deref().and_then(status_name),
        });
    }
    for message in list(sample, "messages")? {
        if text(message, "role")? != "assistant" {
            continue;
        }
        let calls = optional_list(message, "tool_calls")?;
        // The model's service ran these calls itself.
        let uses = uses_in(message, "arguments").collect::<Result<Vec<_>, _>>()?;
        // The format is known here, so a reply without a call means an idle agent.
        if calls.is_empty() && uses.is_empty() {
            recorder.request();
        }
        for call in uses {
            recorder.call(call.tool, call.arguments, None);
        }
        for call in calls {
            // Such a call never reached the tool.
            if optional(call, "parse_error").is_some() {
                recorder.request();
                continue;
            }
            let arguments = with_attachments(object(call, "arguments")?, sample);
            recorder.call(text(call, "function")?, &arguments, None);
        }
    }
    if recorder.is_empty() {
        return Err(TraceError::NoReplies { status: None });
    }
    Ok(recorder.finish(None))
}

fn with_attachments(arguments: &Map<String, Value>, sample: &Value) -> Value {
    let kept = |value: &Value| {
        let id = value.as_str()?.strip_prefix(ATTACHMENT)?;
        sample.get("attachments")?.get(id).cloned()
    };
    let arguments = arguments.iter();
    arguments
        .map(|(name, value)| (name.clone(), kept(value).unwrap_or_else(|| value.clone())))
        .collect()
}

/// The score of a sample, if only one scorer gave one.
fn outcome(sample: &Value) -> Outcome {
    let scores = sample.get("scores").and_then(Value::as_object);
    let only = scores.filter(|scores| scores.len() == 1);
    let value = only.and_then(|scores| scores.values().next()?.get("value"));
    let (score, solved) = match value {
        Some(Value::Bool(solved)) => (None, Some(*solved)),
        Some(Value::Number(score)) => (score.as_f64(), None),
        Some(Value::String(grade)) => match grade.as_str() {
            "C" => (Some(1.0), Some(true)),
            "P" => (Some(0.5), Some(false)),
            "I" | "N" => (Some(0.0), Some(false)),
            _ => (None, None),
        },
        _ => (None, None),
    };
    Outcome {
        score,
        solved,
        cost_usd: None,
    }
}
