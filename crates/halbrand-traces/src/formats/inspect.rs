//! Logs of Inspect, packed as it writes them by default, or as JSON.

use serde_json::{Map, Value};

use super::calls::uses_in;
use super::Traces;
use crate::action::Actions;
use crate::archive::Archive;
use crate::fields::{field, list, object, optional, optional_list, text, text_at};
use crate::json::parse_json;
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
    let log = Log::of(data)?;
    let samples = optional_list(data, "samples")?;
    if samples.is_empty() {
        return Err(log.without_samples());
    }
    let context = log.context(context);
    samples.iter().map(|s| log.trace(s, context)).collect()
}

/// Reads a log as Inspect writes it by default: a ZIP file with a part for each sample.
pub(crate) fn from_archive(archive: &mut Archive, context: Context) -> Traces {
    // The first one is written at the end of the evaluation, and the other one at its start.
    let about = ["header.json", "_journal/start.json"];
    let about = about.into_iter().find(|name| archive.has(name));
    let Some(about) = about else {
        return Err(TraceError::Unsupported {
            what: "A ZIP file that is not a log of Inspect",
            instead: "Unpack it first",
        });
    };
    let log = part(archive, about, |log| match is_log(log) {
        true => Log::of(log),
        false => Err(TraceError::Part {
            part: about.to_owned(),
            problem: "it does not name the task and the model".to_owned(),
        }),
    })?;
    let names = archive.names("samples/");
    if names.is_empty() {
        return Err(log.without_samples());
    }
    let context = log.context(context);
    let traces = names.into_iter().map(|name| {
        let trace = part(archive, &name, |sample| log.trace(sample, context));
        trace.or_else(|problem| log.lost(&name, problem))
    });
    traces.collect()
}

/// Hands the values of one part to `read`, which must not keep them.
fn part<T>(
    archive: &mut Archive,
    name: &str,
    read: impl FnOnce(&Value) -> Result<T, TraceError>,
) -> Result<T, TraceError> {
    let data = archive.read(name, |text| parse_json(text).map(|data| read(&data)));
    let data = data.and_then(|data| data.ok_or_else(|| "it is not valid JSON".to_owned()));
    data.unwrap_or_else(|problem| {
        Err(TraceError::Part {
            part: name.to_owned(),
            problem,
        })
    })
}

/// What a log says about all of its samples.
struct Log {
    task: String,
    model: Option<String>,
    solver: Option<String>,
    version: Option<String>,
    status: Option<String>,
}

impl Log {
    fn of(data: &Value) -> Result<Self, TraceError> {
        Ok(Self {
            task: text(field(data, "eval")?, "task")?.to_owned(),
            model: text_at(data, "/eval/model"),
            solver: text_at(data, "/eval/solver"),
            version: text_at(data, "/eval/packages/inspect_ai"),
            status: text_at(data, "/status").as_deref().and_then(status_name),
        })
    }

    fn without_samples(self) -> TraceError {
        TraceError::NoReplies {
            status: self.status,
        }
    }

    /// The report names the solver as the harness, so the rules of the user can do so too.
    fn context<'a>(&'a self, context: Context<'a>) -> Context<'a> {
        Context {
            harness: context.harness.or(self.solver.as_deref()),
            ..context
        }
    }

    fn trace(&self, sample: &Value, context: Context) -> Result<Trace, TraceError> {
        let id = match field(sample, "id")? {
            Value::String(id) => id.clone(),
            other => other.to_string(),
        };
        let epoch = sample.get("epoch").and_then(Value::as_u64);
        let actions = read_sample(sample, context.recorder(HARNESS)).map(|actions| Actions {
            harness_version: self.version.clone(),
            ..actions
        });
        Ok(Trace {
            origin: self.origin(&id, epoch),
            actions,
            outcome: outcome(sample),
        })
    }

    /// The run of a sample that cannot be read. The name of its part says which one it was, as
    /// `samples/3_epoch_1.json` does.
    fn lost(&self, part: &str, problem: TraceError) -> Result<Trace, TraceError> {
        let name = part.strip_prefix("samples/");
        let name = name.and_then(|name| name.strip_suffix(".json")?.rsplit_once("_epoch_"));
        let Some((id, Ok(epoch))) = name.map(|(id, epoch)| (id, epoch.parse())) else {
            return Err(problem);
        };
        Ok(Trace {
            origin: self.origin(id, Some(epoch)),
            actions: Err(problem),
            outcome: Outcome::default(),
        })
    }

    fn origin(&self, id: &str, epoch: Option<u64>) -> Origin {
        let harness = self.solver.as_deref().unwrap_or(HARNESS);
        Origin {
            harness: Some(harness.to_owned()),
            harness_version: self.version.clone(),
            agent: self.model.clone(),
            model: self.model.clone(),
            task: Some(format!("{}/{id}", self.task)),
            group: None,
            repeat: epoch.filter(|n| *n > 1).map(|n| n.to_string()),
            complete: false,
            says_end: true,
            spans: None,
        }
    }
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
