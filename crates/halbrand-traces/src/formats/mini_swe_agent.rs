//! mini-swe-agent, whose only tool is a shell. The format of version 1 keeps the text of each reply,
//! and the format of versions 2 and 3 also lists the commands in it.

use regex::{Regex, RegexBuilder};
use serde_json::{json, Value};

use super::calls::{calls_in, function, Call};
use super::outage::refuse_outage;
use crate::fields::{list, message_text, number_at, optional_list, text, text_at};
use crate::json::parse_json;
use crate::recorder::Recorder;
use crate::time::millis;
use crate::trace::{status_name, Context, Origin, Outcome, Trace, TraceError};

const HARNESS: &str = "mini-swe-agent";
const TOOL: &str = "bash";
/// How version 1 finds a command, unless its configuration says something else.
const COMMAND: &str = r"```bash\s*\n(.*?)\n```";
/// The memory that a recorded pattern can take, in bytes. The time for a search grows with it. One
/// `\w` needs 50,000.
const LARGEST_PATTERN: usize = 1 << 17;
/// Where a file keeps the pattern that found its commands.
const ACTION_REGEX: &str = "/info/config/agent/action_regex";
/// A command that prints one of these hands in the result.
const SUBMIT: [&str; 3] = [
    "COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT",
    "MICRO_SWE_AGENT_FINAL_OUTPUT",
    "MINI_SWE_AGENT_FINAL_OUTPUT",
];

/// The commands in one reply of the agent.
struct Reply {
    commands: Vec<String>,
    at: Option<i64>,
}

/// Whether this is a trajectory. Early ones do not name their format, and record no tool calls. The
/// commands in the text of another harness can be quotes, which nobody ran.
pub(super) fn is_trajectory(data: &Value) -> bool {
    let has_calls = |message: &Value| calls_in(message).map_or(true, |calls| !calls.is_empty());
    let messages = data.get("messages").and_then(Value::as_array);
    messages
        .is_some_and(|m| m.iter().any(lists_commands) || is_early(data) && !m.iter().any(has_calls))
        || text_at(data, "/trajectory_format").is_some_and(|format| format.starts_with(HARNESS))
}

/// Whether a file has what only this harness writes: the pattern that finds its commands, or
/// exactly these numbers about the model.
fn is_early(data: &Value) -> bool {
    let has = |place: &str| data.pointer(place).is_some();
    let stats = data.pointer("/info/model_stats").and_then(Value::as_object);
    let has_stats = stats.is_some_and(|stats| {
        stats.len() == 2 && stats.contains_key("api_calls") && stats.contains_key("instance_cost")
    });
    has(ACTION_REGEX) || has_stats && has("/info/exit_status") && has("/info/submission")
}

fn lists_commands(message: &Value) -> bool {
    message.pointer("/extra/actions").is_some()
}

pub(super) fn read(data: &Value, context: Context) -> Trace {
    let model = text_at(data, "/info/config/model/model_name");
    Trace {
        origin: Origin {
            harness: Some(HARNESS.to_owned()),
            harness_version: text_at(data, "/info/mini_version"),
            agent: model.clone(),
            model,
            task: text_at(data, "/instance_id"),
            says_end: text_at(data, "/info/exit_status").is_some(),
            ..Origin::default()
        },
        actions: read_actions(data, context.recorder(HARNESS)).map(|recorder| {
            let version = text_at(data, "/info/mini_version");
            recorder.finish(version)
        }),
        outcome: Outcome {
            cost_usd: number_at(data, "/info/model_stats/instance_cost"),
            ..Outcome::default()
        },
    }
}

fn read_actions<'a>(data: &Value, mut recorder: Recorder<'a>) -> Result<Recorder<'a>, TraceError> {
    let messages = list(data, "messages")?;
    if !messages.iter().all(Value::is_object) {
        return Err(TraceError::Structure {
            problem: "'messages' holds something that is not an object".to_owned(),
        });
    }
    let is_newer = match text_at(data, "/trajectory_format").as_deref() {
        Some("mini-swe-agent-1") => false,
        Some("mini-swe-agent-1.1") => true,
        Some(other) if other.starts_with(HARNESS) => {
            return Err(TraceError::UnknownVersion {
                format: HARNESS,
                version: other.to_owned(),
            })
        }
        _ => messages.iter().any(lists_commands),
    };
    let status = text_at(data, "/info/exit_status");
    let mut replies = if !is_newer {
        commands_in_text(messages, &pattern(data)?)?
    } else {
        listed_commands(messages)?
    };
    if replies.is_empty() {
        return Err(TraceError::NoReplies {
            status: status.as_deref().and_then(status_name),
        });
    }
    refuse_outage(status.as_deref())?;
    if is_newer {
        let idle = replies.iter().filter(|reply| reply.commands.is_empty());
        idle.for_each(|_| recorder.request());
    }
    // Version 1 refuses a reply with several commands, so it cannot hand in a result either.
    let last = replies.last_mut();
    if let Some(last) = last.filter(|last| is_newer || last.commands.len() == 1) {
        let submission = submission(status.as_deref(), &last.commands);
        for _ in last.commands.drain(submission..) {
            recorder.request();
        }
    }
    for reply in &replies {
        if !is_newer && reply.commands.len() > 1 {
            reply.commands.iter().for_each(|_| recorder.request());
            continue;
        }
        for command in &reply.commands {
            recorder.call(TOOL, &json!({"command": command}), reply.at);
        }
    }
    if recorder.is_empty() {
        return Err(TraceError::NoActions);
    }
    Ok(recorder)
}

fn commands_in_text(messages: &[Value], pattern: &Regex) -> Result<Vec<Reply>, TraceError> {
    let replies = messages.iter().filter(|message| is_reply(message));
    // With an unusual pattern, each search can go through all of the text. Two commands are enough
    // to know that the harness refused the reply.
    let is_usual = pattern.as_str() == COMMAND;
    let most = if is_usual { usize::MAX } else { 2 };
    replies
        .map(|message| {
            let text = message_text(message)?;
            let found = pattern.captures_iter(&text).take(most);
            let found = found.filter_map(|found| {
                let command = found.get(1).or_else(|| found.get(0))?;
                Some(command.as_str().to_owned())
            });
            Ok(Reply {
                commands: found.collect(),
                at: time_of(message),
            })
        })
        .collect()
}

/// The commands that the harness noted for each message, or the calls of the model if a file lost
/// these notes.
fn listed_commands(messages: &[Value]) -> Result<Vec<Reply>, TraceError> {
    let mut replies = Vec::new();
    let mut has_notes = false;
    for message in messages {
        let noted = message
            .get("extra")
            .filter(|extra| extra.get("actions").is_some_and(|a| !a.is_null()));
        let commands = match noted {
            Some(extra) => {
                let actions = optional_list(extra, "actions")?.iter();
                let commands = actions.map(|action| text(action, "command").map(str::to_owned));
                has_notes = true;
                commands.collect::<Result<Vec<_>, _>>()?
            }
            None if is_reply(message) => {
                // The harness refuses all calls of a reply if it cannot run one.
                let calls = calls_of(message)?;
                let commands = calls.iter().map(command_of);
                commands.collect::<Option<_>>().unwrap_or_default()
            }
            None => continue,
        };
        // The harness runs what a message lists, whoever wrote it.
        if is_reply(message) || !commands.is_empty() {
            let at = time_of(message);
            replies.push(Reply { commands, at });
        }
    }
    let has_calls = |message: &Value| calls_of(message).map_or(true, |calls| !calls.is_empty());
    let is_idle = || has_notes && !messages.iter().filter(|m| is_reply(m)).any(has_calls);
    if !replies.is_empty() && replies.iter().all(|r| r.commands.is_empty()) && !is_idle() {
        return Err(TraceError::Structure {
            problem: "none of its messages says which commands ran".to_owned(),
        });
    }
    Ok(replies)
}

fn calls_of(message: &Value) -> Result<Vec<Call<'_>>, TraceError> {
    let mut calls = calls_in(message)?;
    for item in optional_list(message, "output")? {
        if item.get("type").and_then(Value::as_str) == Some("function_call") {
            calls.push(function(item, None)?);
        }
    }
    Ok(calls)
}

fn command_of(call: &Call) -> Option<String> {
    let parsed = call.arguments.as_str().and_then(parse_json);
    let arguments = parsed.as_ref().unwrap_or(call.arguments);
    let command = arguments.get("command")?.as_str()?;
    (call.tool == TOOL).then(|| command.to_owned())
}

fn is_reply(message: &Value) -> bool {
    let is = |name: &str, value: &str| message.get(name).and_then(Value::as_str) == Some(value);
    is("role", "assistant") || is("object", "response")
}

fn time_of(message: &Value) -> Option<i64> {
    message.pointer("/extra/timestamp").and_then(millis)
}

fn pattern(data: &Value) -> Result<Regex, TraceError> {
    let recorded = text_at(data, ACTION_REGEX);
    RegexBuilder::new(recorded.as_deref().unwrap_or(COMMAND))
        .dot_matches_new_line(true)
        .size_limit(LARGEST_PATTERN)
        .build()
        .map_err(|problem| TraceError::Pattern {
            problem: match problem {
                regex::Error::CompiledTooBig(_) => "it is too large".to_owned(),
                _ => "it is not valid, or it looks ahead, looks back or refers back".to_owned(),
            },
        })
}

/// The number of commands in the last reply that ran before the agent handed in its result.
///
/// `status` is how the harness says that the run ended.
pub(super) fn submission(status: Option<&str>, last_reply: &[impl AsRef<str>]) -> usize {
    let submits = |command: &dyn AsRef<str>| SUBMIT.iter().any(|m| command.as_ref().contains(m));
    let marked = last_reply.iter().position(|command| submits(command));
    match status {
        None => marked.unwrap_or(last_reply.len()),
        Some("Submitted") => marked.unwrap_or(last_reply.len().saturating_sub(1)),
        Some(_) => last_reply.len(),
    }
}
