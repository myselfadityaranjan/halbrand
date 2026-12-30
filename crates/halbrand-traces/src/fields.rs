//! Reads the fields of a trace, and says which one is wrong.

use serde_json::{Map, Value};

use crate::trace::TraceError;

type Result<T> = std::result::Result<T, TraceError>;

fn wrong(name: &str, problem: &str) -> TraceError {
    TraceError::Structure {
        problem: format!("'{name}' {problem}"),
    }
}

pub(crate) fn field<'a>(value: &'a Value, name: &str) -> Result<&'a Value> {
    value.get(name).ok_or_else(|| wrong(name, "is missing"))
}

/// A field that harnesses leave out, or fill with `null`, `false` or something empty, when there is
/// nothing to say.
pub(crate) fn optional<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.get(name).filter(|v| match v {
        Value::Null | Value::Bool(false) => false,
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        Value::Bool(true) | Value::Number(_) => true,
    })
}

pub(crate) fn text<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    let text = field(value, name)?.as_str();
    text.ok_or_else(|| wrong(name, "is not text"))
}

pub(crate) fn list<'a>(value: &'a Value, name: &str) -> Result<&'a [Value]> {
    let items = field(value, name)?.as_array();
    items
        .map(Vec::as_slice)
        .ok_or_else(|| wrong(name, "is not a list"))
}

/// A list that can be left out.
pub(crate) fn optional_list<'a>(value: &'a Value, name: &str) -> Result<&'a [Value]> {
    optional(value, name).map_or(Ok(&[]), |_| list(value, name))
}

pub(crate) fn object<'a>(value: &'a Value, name: &str) -> Result<&'a Map<String, Value>> {
    let fields = field(value, name)?.as_object();
    fields.ok_or_else(|| wrong(name, "is not an object"))
}

/// The text at a JSON pointer such as `/info/version`, unless it is empty or something else.
pub(crate) fn text_at(value: &Value, place: &str) -> Option<String> {
    let text = value.pointer(place)?.as_str()?;
    (!text.is_empty()).then(|| text.to_owned())
}

pub(crate) fn number_at(value: &Value, place: &str) -> Option<f64> {
    value.pointer(place)?.as_f64()
}

/// The text of a message, which is either plain or split into parts.
pub(crate) fn message_text(message: &Value) -> Result<String> {
    match optional(message, "content") {
        None => Ok(String::new()),
        Some(Value::String(content)) => Ok(content.clone()),
        Some(_) => {
            let parts = list(message, "content")?.iter();
            let with_text = parts.filter(|part| optional(part, "text").is_some());
            let texts: Result<Vec<&str>> = with_text.map(|part| text(part, "text")).collect();
            Ok(texts?.join("\n"))
        }
    }
}
