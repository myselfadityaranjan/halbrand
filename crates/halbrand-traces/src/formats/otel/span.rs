//! Reads the spans in OTLP JSON.

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::names::{
    Form, InEvent, Name, Sign, ToolCall, ARGUMENTS, ARGUMENTS_IN_EVENT, CUT, ENTITY, ERROR,
    ERROR_IN_EVENT, HANDOFF, INSTANCE, LONGEST_NAME, OF_MODEL_CALLS, OPERATION, PACKED, SERVICE,
    TOOL, TOOL_IN_SPAN,
};
use crate::fields::{optional, optional_list, text};
use crate::json::parse_json;
use crate::trace::TraceError;

/// How many lists and objects inside each other are read: what packs the arguments, the arguments
/// and a list in one of them. No rule looks deeper.
const DEEPEST_ARGUMENT: usize = 3;
/// The status of a span that ended with an error, as a number and as its name.
const FAILED: (u8, &str) = (2, "STATUS_CODE_ERROR");
/// The kinds of spans that a server and a client wrote.
const SERVER: (u8, &str) = (2, "SPAN_KIND_SERVER");
const CLIENT: (u8, &str) = (3, "SPAN_KIND_CLIENT");
/// The flag of a span whose parent is known to be in another program.
const REMOTE_PARENT: u64 = 0x200;

/// One step of a program that somebody traced.
pub(super) struct Span<'a> {
    pub trace: u128,
    pub id: u64,
    pub parent: Option<u64>,
    /// Whether the parent is known to be a span of another program.
    pub has_remote_parent: bool,
    pub name: &'a str,
    /// In nanoseconds since 1970.
    pub start: Option<u64>,
    pub end: Option<u64>,
    /// Whether a server wrote the span, about something that another program asked for.
    pub is_of_server: bool,
    /// Whether it is about something that the program asked a server for.
    pub is_of_client: bool,
    /// Whether the program left out attributes, because there were too many.
    pub has_lost_attributes: bool,
    has_failed: bool,
    attributes: &'a [Value],
    events: &'a [Value],
    /// The name of the program that the span comes from.
    pub service: Option<&'a str>,
    /// The number of that program, and whether it says which of its instances it is.
    pub program: usize,
    pub names_instance: bool,
    /// The library that wrote the span.
    pub written_by: Option<&'a str>,
}

/// The number of each program, by its name and by what tells its instances apart.
pub(super) type Programs<'a> = HashMap<[Option<&'a str>; 3], usize>;

/// Reads all spans of one export, which is a file or a line of it.
pub(super) fn read_spans<'a>(
    export: &'a Value,
    programs: &mut Programs<'a>,
    spans: &mut Vec<Span<'a>>,
) -> Result<(), TraceError> {
    for of_resource in optional_list(export, "resourceSpans")? {
        let resource = match of_resource.get("resource") {
            Some(resource) => optional_list(resource, "attributes")?,
            None => &[],
        };
        let [service, instance, host] =
            [SERVICE, INSTANCE[0], INSTANCE[1]].map(|name| find(resource, name).find_map(as_text));
        let number = programs.len();
        let program = programs.entry([service, instance, host]).or_insert(number);
        for of_scope in optional_list(of_resource, "scopeSpans")? {
            let written_by = of_scope.pointer("/scope/name").and_then(Value::as_str);
            let written_by = written_by.filter(|name| (1..=LONGEST_NAME).contains(&name.len()));
            for span in optional_list(of_scope, "spans")? {
                let has_parent = match span.get("parentSpanId") {
                    None | Some(Value::Null) => false,
                    Some(parent) => parent != "" && parent != "0000000000000000",
                };
                let parent = match has_parent {
                    true => Some(id(span, "parentSpanId", 16)? as u64),
                    false => None,
                };
                spans.push(Span {
                    trace: id(span, "traceId", 32)?,
                    id: id(span, "spanId", 16)? as u64,
                    parent,
                    has_remote_parent: span
                        .get("flags")
                        .and_then(Value::as_u64)
                        .is_some_and(|flags| flags & REMOTE_PARENT != 0),
                    name: span.get("name").and_then(Value::as_str).unwrap_or_default(),
                    start: above_zero(span, "startTimeUnixNano"),
                    end: above_zero(span, "endTimeUnixNano"),
                    is_of_server: is_one(span.get("kind"), SERVER),
                    is_of_client: is_one(span.get("kind"), CLIENT),
                    has_lost_attributes: optional(span, "droppedAttributesCount")
                        .is_some_and(|count| *count != 0 && count != "0"),
                    has_failed: is_one(span.pointer("/status/code"), FAILED),
                    attributes: optional_list(span, "attributes")?,
                    events: optional_list(span, "events")?,
                    service,
                    program: *program,
                    names_instance: instance.or(host).is_some(),
                    written_by,
                });
            }
        }
    }
    Ok(())
}

/// An id of so many hexadecimal digits.
fn id(span: &Value, name: &str, digits: usize) -> Result<u128, TraceError> {
    let id = text(span, name)?;
    let is_hex = id.len() == digits && id.bytes().all(|digit| digit.is_ascii_hexdigit());
    let id = is_hex.then(|| u128::from_str_radix(id, 16).ok()).flatten();
    id.filter(|id| *id > 0)
        .ok_or_else(|| TraceError::Structure {
            problem: format!("a '{name}' does not have {digits} hexadecimal digits"),
        })
}

/// A number, which can be text because not every program can hold a large one exactly. Zero stands
/// for one that is not known.
fn above_zero(span: &Value, name: &str) -> Option<u64> {
    let number = match span.get(name)? {
        Value::String(digits) => digits.parse().ok(),
        other => other.as_u64(),
    };
    number.filter(|number| *number > 0)
}

fn is_one(value: Option<&Value>, (number, name): (u8, &str)) -> bool {
    value.is_some_and(|value| *value == number || value == name)
}

/// The values of all attributes with this name. Different libraries can use one name for different
/// things.
fn find<'a: 'n, 'n>(
    attributes: &'a [Value],
    name: &'n str,
) -> impl Iterator<Item = &'a Value> + 'n {
    let named = attributes
        .iter()
        .filter(move |attribute| attribute.get("key").is_some_and(|key| key == name));
    named.filter_map(|attribute| attribute.get("value"))
}

fn as_text(value: &Value) -> Option<&str> {
    let text = value.get("stringValue")?.as_str()?;
    (!text.is_empty()).then_some(text)
}

/// A value of an attribute as the JSON that it stands for.
fn plain(value: &Value, levels: usize) -> Value {
    let Some((kind, content)) = value.as_object().and_then(|fields| fields.iter().next()) else {
        return Value::Null;
    };
    let values = || content.get("values").and_then(Value::as_array);
    match kind.as_str() {
        "stringValue" | "boolValue" | "intValue" | "doubleValue" => content.clone(),
        "arrayValue" if levels > 0 => {
            let values = values().into_iter().flatten();
            values.map(|value| plain(value, levels - 1)).collect()
        }
        "kvlistValue" if levels > 0 => {
            let fields = values().into_iter().flatten().filter_map(|field| {
                let name = field.get("key")?.as_str()?;
                let value = field.get("value").unwrap_or(&Value::Null);
                Some((name.to_owned(), plain(value, levels - 1)))
            });
            Value::Object(fields.collect())
        }
        _ => Value::Null,
    }
}

/// The fields of an object, or of a text that holds one.
fn object(value: Value) -> Option<Map<String, Value>> {
    match value {
        Value::Object(fields) => Some(fields),
        Value::String(text) => match parse_json(&text)? {
            Value::Object(fields) => Some(fields),
            _ => None,
        },
        _ => None,
    }
}

impl<'a> Span<'a> {
    fn attribute(&self, name: &str) -> Option<&'a Value> {
        find(self.attributes, name).next()
    }

    pub fn text(&self, name: &str) -> Option<&'a str> {
        find(self.attributes, name).find_map(as_text)
    }

    /// The first of these attributes that the span has, and its value.
    pub fn first(&self, names: &[Name]) -> Option<(&'static str, &'a str)> {
        let mut names = names.iter();
        names.find_map(|(name, _)| Some((*name, self.text(name)?)))
    }

    pub fn shows(&self, sign: Sign) -> bool {
        let operation = || self.text(OPERATION);
        match sign {
            Sign::Operation(value) => operation() == Some(value),
            Sign::OperationStart(start) => operation().is_some_and(|name| name.starts_with(start)),
            Sign::Attribute(name, value) => self.text(name) == Some(value),
            Sign::Span(name) => self.name == name,
            Sign::SpanLike(start, end) => self.name.starts_with(start) && self.name.ends_with(end),
        }
    }

    pub fn is_written_by(&self, libraries: &[Name]) -> bool {
        let mut names = libraries.iter().map(|(name, _)| *name);
        names.any(|name| self.written_by == Some(name))
    }

    /// Whether another program asked for this.
    pub fn is_from_outside(&self) -> bool {
        self.has_remote_parent || self.is_of_server
    }

    /// Whether the span has an attribute that only a question to a model has.
    pub fn is_of_model(&self) -> bool {
        let mut names = self
            .attributes
            .iter()
            .filter_map(|a| a.get("key")?.as_str());
        names.any(|name| {
            OF_MODEL_CALLS
                .iter()
                .any(|(start, _)| name.starts_with(start))
        })
    }

    /// The name of the tool that the span is a call of.
    pub fn tool(&self, call: &ToolCall) -> Option<&'a str> {
        let named = self.first(TOOL).map(|(_, tool)| tool);
        let named = named.or_else(|| self.text(ENTITY.0));
        let of_span =
            || Some(self.name).filter(|name| call.is_named_after_tool && !name.is_empty());
        let in_span = || {
            let mut words = TOOL_IN_SPAN.iter();
            let after = words.find_map(|(words, _)| Some(self.name.split_once(words)?.1));
            after?.split_whitespace().next()
        };
        let handoff = || self.name.starts_with(HANDOFF.0).then_some(HANDOFF.0);
        named.or_else(of_span).or_else(in_span).or_else(handoff)
    }

    /// The error that the span ended with. It is empty if the span does not name it.
    pub fn error(&self) -> Option<&'a str> {
        // The ones before the last did not end it.
        let in_event = || self.in_events(ERROR_IN_EVENT).last().and_then(as_text);
        let unnamed = || self.has_failed.then(|| in_event().unwrap_or_default());
        self.text(ERROR).or_else(unnamed)
    }

    /// The arguments of a call, unless they are not there, were cut or cannot be read.
    pub fn arguments(&self) -> Option<Map<String, Value>> {
        let mut known = ARGUMENTS.iter();
        let found = known.find_map(|(name, form, _)| Some((*name, *form, self.attribute(name)?)));
        let Some((name, form, value)) = found else {
            return self.arguments_in_event();
        };
        let mark = self.attribute(&format!("{name}{}", CUT.0));
        if mark.is_some_and(|mark| plain(mark, 0) != Value::Bool(false)) {
            return None;
        }
        match form {
            Form::All => {
                let arguments = object(plain(value, DEEPEST_ARGUMENT))?;
                unpacked(name, arguments)
            }
            Form::AllOrIn(field) => {
                let mut arguments = object(plain(value, DEEPEST_ARGUMENT))?;
                match arguments.len() {
                    1 if arguments.contains_key(field) => object(arguments.remove(field)?),
                    _ => Some(arguments),
                }
            }
            Form::One(argument, longest) => {
                let text = as_text(value).filter(|text| text.chars().count() < longest)?;
                Some(Map::from_iter([(argument.to_owned(), text.into())]))
            }
        }
    }

    fn arguments_in_event(&self) -> Option<Map<String, Value>> {
        let value = self.in_events(ARGUMENTS_IN_EVENT).next()?;
        object(plain(value, DEEPEST_ARGUMENT))
    }

    fn in_events(&self, (event, attribute, _): InEvent) -> impl Iterator<Item = &'a Value> {
        let events = self.events.iter();
        let events = events.filter(move |found| found.get("name").is_some_and(|n| n == event));
        events.filter_map(move |event| {
            let attributes = event.get("attributes")?.as_array()?;
            find(attributes, attribute).next()
        })
    }
}

/// The arguments themselves, if the attribute packs them into another object.
fn unpacked(attribute: &str, mut arguments: Map<String, Value>) -> Option<Map<String, Value>> {
    let mut packed = PACKED.iter();
    let fields = packed.find_map(|(name, mark, fields, _)| {
        (*name == attribute && arguments.contains_key(*mark)).then_some(*fields)
    });
    match fields {
        None => Some(arguments),
        Some(fields) => fields
            .iter()
            .find_map(|field| object(arguments.remove(*field)?)),
    }
}
