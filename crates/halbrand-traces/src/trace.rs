//! Readers for the trace formats of each harness.

use serde_json::{Map, Value};
use thiserror::Error;

use crate::action::{Action, Actions};
use crate::json::parse_json;
use crate::shell::shell_action;

/// Commands with one of these hand in the result and are not part of the work.
const SUBMIT: [&str; 2] = [
    "COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT",
    "MINI_SWE_AGENT_FINAL_OUTPUT",
];
/// Tools that touch neither the code nor the machine.
const PLANNING: [&str; 4] = ["think", "task_tracker", "todowrite", "todoread"];

/// Why a trace does not show what the agent did.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TraceError {
    #[error("it has an unexpected structure")]
    Structure,
    #[error("no action in it was recognised, so its format may not be supported")]
    NoActions,
    #[error(
        "this OpenHands trace does not say what the agent did: its actions are all recorded as \
         'Action: unknown'"
    )]
    ActionsNotRecorded,
    #[error("{harness} is not supported yet; Harbor logs can be read for {}", supported_in_harbor().join(", "))]
    UnsupportedHarness { harness: String },
}

type Result<T> = std::result::Result<T, TraceError>;

/// The tools of a harness, as far as Halbrand knows them.
#[derive(Clone, Copy)]
enum Tools {
    MiniSweAgent,
    OpenCode,
    OpenHands,
    OpenHandsSdk,
}

const HARBOR: [(&str, Tools); 4] = [
    ("mini-swe-agent", Tools::MiniSweAgent),
    ("opencode", Tools::OpenCode),
    ("opencode-v2", Tools::OpenCode),
    ("openhands-sdk", Tools::OpenHandsSdk),
];

impl Tools {
    /// The shared action behind one call, or `None` for planning. Unknown tools are `Other`.
    fn action(self, tool: &str, arguments: &Map<String, Value>) -> Option<Action> {
        if PLANNING.contains(&tool) {
            return None;
        }
        Some(match (self, tool) {
            (Self::MiniSweAgent | Self::OpenCode, "bash")
            | (Self::OpenCode, "shell")
            | (Self::OpenHands, "execute_bash")
            | (Self::OpenHandsSdk, "terminal") => shell_call(arguments),
            (Self::OpenHands, "str_replace_editor") | (Self::OpenHandsSdk, "file_editor") => {
                editor_call(arguments)
            }
            (Self::OpenHands, "execute_ipython_cell") => Action::Run,
            (Self::OpenCode, "list" | "read") => Action::Read,
            (Self::OpenCode, "glob" | "grep") => Action::Search,
            (Self::OpenCode, "apply_patch" | "edit" | "multiedit" | "patch" | "write") => {
                Action::Edit
            }
            _ => Action::Other,
        })
    }
}

fn shell_call(arguments: &Map<String, Value>) -> Action {
    let typed_into_a_running_program = match arguments.get("is_input") {
        Some(Value::Bool(typed)) => *typed,
        Some(Value::String(typed)) => typed.eq_ignore_ascii_case("true"),
        _ => false,
    };
    if typed_into_a_running_program {
        Action::Other
    } else {
        shell_action(command(arguments))
    }
}

fn editor_call(arguments: &Map<String, Value>) -> Action {
    match command(arguments) {
        "view" => Action::Read,
        "create" | "str_replace" | "insert" | "undo_edit" => Action::Edit,
        _ => Action::Other,
    }
}

fn command(arguments: &Map<String, Value>) -> &str {
    let command = arguments.get("command").and_then(Value::as_str);
    command.unwrap_or_default()
}

/// Reads a trace in any supported format. `None` means that it is something else.
pub fn read_trace(data: &Value) -> Result<Option<Actions>> {
    let actions = if is_harbor_log(data) {
        harbor(data)?
    } else if data.get("messages").is_some_and(Value::is_array) {
        mini_swe_agent(data)?
    } else if is_openhands(data) {
        openhands(data)?
    } else {
        return Ok(None);
    };
    if actions.requests == 0 {
        return Err(TraceError::NoActions);
    }
    Ok(Some(actions))
}

/// The harnesses whose Harbor logs can be read.
#[must_use]
pub fn supported_in_harbor() -> [&'static str; HARBOR.len()] {
    HARBOR.map(|(harness, _)| harness)
}

#[must_use]
pub fn is_harbor_log(trace: &Value) -> bool {
    let version = trace.get("schema_version").and_then(Value::as_str);
    version.is_some_and(|v| v.starts_with("ATIF-v1"))
}

/// Reads one log written by Harbor (ATIF version 1).
///
/// What a subagent did is not included, only that it was started.
pub fn harbor(trace: &Value) -> Result<Actions> {
    let harness = text(field(field(trace, "agent")?, "name")?)?;
    let Some((_, tools)) = HARBOR.iter().find(|(name, _)| *name == harness) else {
        return Err(TraceError::UnsupportedHarness {
            harness: harness.to_owned(),
        });
    };
    let mut actions = Actions {
        harness_version: version_at(trace, "/agent/version"),
        ..Actions::default()
    };
    for step in list(field(trace, "steps")?)? {
        let copied = optional(step, "is_copied_context").is_some();
        if text(field(step, "source")?)? != "agent" || copied {
            continue;
        }
        let calls = optional_list(step, "tool_calls")?;
        // The format is known here, so a reply without a call means an idle agent.
        actions.requests += calls.len().max(1);
        for call in calls {
            let name = text(field(call, "function_name")?)?;
            let arguments = object(field(call, "arguments")?)?;
            if name != "finish" && !submits(command(arguments)) {
                actions.add(name, tools.action(name, arguments));
            }
        }
    }
    Ok(actions)
}

fn is_openhands(data: &Value) -> bool {
    data.as_array().is_some_and(|entries| {
        entries.iter().all(Value::is_object)
            && entries
                .iter()
                .any(|e| e.get("role").is_some() || e.get("action").is_some())
    })
}

/// Reads one `OpenHands` trajectory, either its message list or its raw event log.
pub fn openhands(trace: &Value) -> Result<Actions> {
    let entries = list(trace)?;
    let mut actions = Actions::default();
    for entry in entries {
        for call in openhands_calls(entry)? {
            actions.requests += 1;
            let function = field(call, "function")?;
            let name = text(field(function, "name")?)?;
            if name != "finish" {
                let arguments = openhands_arguments(function)?;
                actions.add(name, Tools::OpenHands.action(name, &arguments));
            }
        }
    }
    if actions.tools.is_empty() {
        for entry in entries {
            if message_text(entry)?.starts_with("Action: unknown") {
                return Err(TraceError::ActionsNotRecorded);
            }
        }
    }
    Ok(actions)
}

/// The tool calls made in one message, or the one behind one event of the raw log.
fn openhands_calls(entry: &Value) -> Result<Vec<&Value>> {
    if entry.get("role").and_then(Value::as_str) == Some("assistant") {
        return Ok(optional_list(entry, "tool_calls")?.iter().collect());
    }
    let Some(made) = optional(entry, "tool_call_metadata") else {
        return Ok(Vec::new());
    };
    if entry.get("action").is_none() {
        return Ok(Vec::new());
    }
    // A reply can make several calls, and each of them has its own event.
    let id = field(made, "tool_call_id")?;
    let mut calls = Vec::new();
    for choice in list(field(field(made, "model_response")?, "choices")?)? {
        for call in optional_list(field(choice, "message")?, "tool_calls")? {
            if field(call, "id")? == id {
                calls.push(call);
            }
        }
    }
    Ok(calls)
}

/// The arguments of a call, which `OpenHands` stores as JSON text. Broken ones count as none.
fn openhands_arguments(function: &Value) -> Result<Map<String, Value>> {
    let Some(arguments) = optional(function, "arguments") else {
        return Ok(Map::new());
    };
    match parse_json(text(arguments)?) {
        Some(Value::Object(arguments)) => Ok(arguments),
        _ => Ok(Map::new()),
    }
}

/// Reads one mini-swe-agent v1 trajectory. Its only tool is `bash`.
pub fn mini_swe_agent(trace: &Value) -> Result<Actions> {
    let mut actions = Actions {
        harness_version: version_at(trace, "/info/mini_version"),
        ..Actions::default()
    };
    for message in list(field(trace, "messages")?)? {
        if object(message)?.get("role").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let text = message_text(message)?;
        let blocks = bash_blocks(&text);
        actions.requests += blocks.len();
        // The harness runs a reply only if it holds exactly one command.
        if let [command] = blocks[..] {
            if !submits(command) {
                actions.add("bash", Some(shell_action(command)));
            }
        }
    }
    Ok(actions)
}

/// The content of every fenced `bash` block.
fn bash_blocks(text: &str) -> Vec<&str> {
    const OPEN: &str = "```bash";
    const CLOSE: &str = "\n```";
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(OPEN) {
        rest = &rest[at + OPEN.len()..];
        if !rest.contains(CLOSE) {
            break;
        }
        let blank = rest.len() - rest.trim_start().len();
        // The block starts after the last blank line that still leaves room for its end.
        let block = rest[..blank].rmatch_indices('\n').find_map(|(newline, _)| {
            let start = newline + 1;
            let end = start + rest[start..].find(CLOSE)?;
            Some((start, end))
        });
        if let Some((start, end)) = block {
            blocks.push(&rest[start..end]);
            rest = &rest[end + CLOSE.len()..];
        }
    }
    blocks
}

fn submits(command: &str) -> bool {
    SUBMIT.iter().any(|marker| command.contains(marker))
}

/// The text of a message, which is either plain or split into parts.
fn message_text(message: &Value) -> Result<String> {
    match optional(message, "content") {
        None => Ok(String::new()),
        Some(Value::String(content)) => Ok(content.clone()),
        Some(content) => {
            let parts = list(content)?.iter().filter(|part| part.is_object());
            let texts: Result<Vec<&str>> = parts
                .map(|part| optional(part, "text").map_or(Ok(""), text))
                .collect();
            Ok(texts?.join("\n"))
        }
    }
}

fn version_at(trace: &Value, place: &str) -> Option<String> {
    let version = trace.pointer(place)?.as_str()?;
    (!version.is_empty()).then(|| version.to_owned())
}

fn field<'a>(value: &'a Value, name: &str) -> Result<&'a Value> {
    value.get(name).ok_or(TraceError::Structure)
}

/// A field that harnesses leave out, or fill with `null`, `false` or something empty, when there is
/// nothing to say.
fn optional<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.get(name).filter(|v| match v {
        Value::Null | Value::Bool(false) => false,
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        Value::Bool(true) | Value::Number(_) => true,
    })
}

fn optional_list<'a>(value: &'a Value, name: &str) -> Result<&'a [Value]> {
    optional(value, name).map_or(Ok(&[]), list)
}

fn list(value: &Value) -> Result<&[Value]> {
    let items = value.as_array().map(Vec::as_slice);
    items.ok_or(TraceError::Structure)
}

fn object(value: &Value) -> Result<&Map<String, Value>> {
    value.as_object().ok_or(TraceError::Structure)
}

fn text(value: &Value) -> Result<&str> {
    value.as_str().ok_or(TraceError::Structure)
}
