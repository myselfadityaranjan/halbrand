//! The tool calls in a message, in the forms that model APIs give them.

use serde_json::Value;

use crate::fields::{field, optional, optional_list, text};
use crate::tools::is_name;
use crate::trace::TraceError;

/// The parts of a message that hold a call. The model's service runs the first two kinds itself.
const USES: [&str; 3] = ["mcp_tool_use", "server_tool_use", "tool_use"];

pub(super) struct Call<'a> {
    pub id: Option<&'a str>,
    pub tool: &'a str,
    pub arguments: &'a Value,
}

impl Call<'_> {
    /// Whether both are the same call in two forms.
    fn repeats(&self, other: &Self) -> bool {
        match (self.id, other.id) {
            (Some(id), Some(other)) => id == other,
            _ => self.tool == other.tool,
        }
    }
}

/// The calls in a message. A message in a form that is not known here is refused, because its calls
/// would be missing without a word.
pub(super) fn calls_in(message: &Value) -> Result<Vec<Call<'_>>, TraceError> {
    refuse_unknown_forms(message, &["tool_calls", "function_call"])?;
    // Gemini has its calls in a list of this name.
    let parts = message.get("parts").and_then(Value::as_array);
    for part in parts.into_iter().flatten() {
        refuse_unknown_forms(part, &[])?;
    }
    let listed = optional_list(message, "tool_calls")?.iter().map(|call| {
        let id = call.get("id").and_then(Value::as_str);
        function(field(call, "function")?, id)
    });
    let mut listed = listed.collect::<Result<Vec<_>, _>>()?;
    if let Some(call) = optional(message, "function_call").filter(|_| listed.is_empty()) {
        listed.push(function(call, None)?);
    }
    // What the service ran itself is not always in the list, and came before the calls in it.
    let mut calls = uses_in(message, "input").collect::<Result<Vec<_>, _>>()?;
    calls.retain(|call| !listed.iter().any(|other| call.repeats(other)));
    calls.append(&mut listed);
    Ok(calls)
}

pub(super) fn function<'a>(
    function: &'a Value,
    id: Option<&'a str>,
) -> Result<Call<'a>, TraceError> {
    Ok(Call {
        id,
        tool: text(function, "name")?,
        arguments: function.get("arguments").unwrap_or(&Value::Null),
    })
}

/// The calls among the parts of a message, whose arguments have the name `arguments`.
pub(super) fn uses_in<'a>(
    message: &'a Value,
    arguments: &'a str,
) -> impl Iterator<Item = Result<Call<'a>, TraceError>> {
    let parts = message.get("content").and_then(Value::as_array);
    parts.into_iter().flatten().filter_map(move |part| {
        let kind = part.get("type").and_then(Value::as_str);
        if !kind.is_some_and(|kind| USES.contains(&kind)) {
            return refuse_unknown_forms(part, &[]).err().map(Err);
        }
        let read = || {
            Ok(Call {
                id: part.get("id").and_then(Value::as_str),
                tool: text(part, "name")?,
                arguments: field(part, arguments)?,
            })
        };
        Some(read())
    })
}

/// Refuses an object whose type, or a field besides those in `known`, is named like a call.
pub(super) fn refuse_unknown_forms(object: &Value, known: &[&str]) -> Result<(), TraceError> {
    let kind = object.get("type").and_then(Value::as_str);
    // A plain value can only describe the calls, such as their number.
    let fields = object.as_object().into_iter().flatten();
    let fields = fields.filter(|(_, value)| value.is_object() || value.is_array());
    let names = fields.map(|(name, _)| name.as_str());
    let names = names.filter(|name| !known.contains(name) && optional(object, name).is_some());
    match kind.into_iter().chain(names).find(|name| is_call(name)) {
        Some(name) => Err(TraceError::UnknownCall {
            name: name.to_owned(),
        }),
        None => Ok(()),
    }
}

/// Whether a name stands for calls, as `toolUse`, `function_call` and `tool-calls` do.
fn is_call(name: &str) -> bool {
    let letters = name.chars().filter(char::is_ascii_alphabetic);
    let letters = letters.collect::<String>().to_lowercase();
    let endings = ["call", "tooluse", "toolinvocation"];
    let letters = letters.strip_suffix('s').unwrap_or(&letters);
    is_name(name) && endings.iter().any(|ending| letters.ends_with(ending))
}
