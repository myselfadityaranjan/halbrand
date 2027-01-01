//! Reads the spans in OTLP JSON.

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::names::{
    Form, InEvent, Name, Sign, ToolCall, ARGUMENTS, ARGUMENTS_IN_EVENT, CUT, ENTITY, ERROR,
    ERROR_IN_EVENT, HANDOFF, INSTANCE, OF_MCP, OF_MODEL_CALLS, OPERATION, PACKED, SERVICE, TOOL,
    TOOL_IN_SPAN,
};
use crate::fields::{optional, optional_list, text};
use crate::json::parse_json;
use crate::tools::UNNAMED;
use crate::trace::TraceError;

/// How many lists and objects inside each other are read: what packs the arguments, the arguments
/// and a list in one of them. No rule looks deeper.
const DEEPEST_ARGUMENT: usize = 3;
/// The status of a span that ended with an error, as a number and as its name.
const FAILED: (u8, &str) = (2, "STATUS_CODE_ERROR");
/// The kind of a span that a server wrote.
const SERVER: (u8, &str) = (2, "SPAN_KIND_SERVER");
/// The flag of a span whose parent is known to be in another program.
const REMOTE_PARENT: u64 = 0x200;

/// One step of a program that somebody traced.
pub(super) struct Span<'a> {
    pub trace: u128,
    pub id: u64,
    pub parent: Option<u64>,
    /// Whether another program asked for this, so that the parent can be missing.
    pub is_from_outside: bool,
    pub name: &'a str,
    /// In nanoseconds since 1970.
    pub start: Option<u64>,
    pub end: Option<u64>,
    /// Whether a server wrote the span, about something that another program asked for.
    pub is_of_server: bool,
    /// Whether the program left out attributes, because there were too many.
    pub has_lost_attributes: bool,
    has_failed: bool,
    attributes: &'a [Value],
    events: &'a [Value],
    /// The name of the program that the span comes from.
    pub service: Option<&'a str>,
    /// The number of that program.
    pub program: usize,
    /// The library that wrote the span.
    pub written_by: Option<&'a str>,
    /// Interned number of `written_by` so cross-span library comparisons are O(1).
    pub library: usize,
    /// Whether that library records what a client or a server of MCP does.
    pub is_from_mcp: bool,
}

/// The number of each program, by its name and by what tells its instances apart.
pub(super) type Programs<'a> = HashMap<[Option<&'a str>; 3], usize>;
/// The interned number of each instrumentation library scope name.
pub(super) type Libraries<'a> = HashMap<Option<&'a str>, usize>;

/// Reads all spans of one export, which is a file or a line of it.
pub(super) fn read_spans<'a>(
    export: &'a Value,
    programs: &mut Programs<'a>,
    libraries: &mut Libraries<'a>,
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
            let written_by = written_by.filter(|name| !name.is_empty());
            let lib_number = libraries.len();
            let library = *libraries.entry(written_by).or_insert(lib_number);
            let is_from_mcp = written_by.is_some_and(|name| name.contains(OF_MCP));
            for span in optional_list(of_scope, "spans")? {
                let has_parent = match span.get("parentSpanId") {
                    None | Some(Value::Null) => false,
                    Some(parent) => parent != "" && parent != "0000000000000000",
                };
                let parent = match has_parent {
                    true => Some(id(span, "parentSpanId", 16)? as u64),
                    false => None,
                };
                let flags = span.get("flags").and_then(Value::as_u64).unwrap_or(0);
                let is_of_server = is_one(span.get("kind"), SERVER);
                spans.push(Span {
                    trace: id(span, "traceId", 32)?,
                    id: id(span, "spanId", 16)? as u64,
                    parent,
                    is_from_outside: is_of_server || flags & REMOTE_PARENT != 0,
                    name: span.get("name").and_then(Value::as_str).unwrap_or_default(),
                    start: above_zero(span, "startTimeUnixNano"),
                    end: above_zero(span, "endTimeUnixNano"),
                    is_of_server,
                    has_lost_attributes: optional(span, "droppedAttributesCount")
                        .is_some_and(|count| *count != 0 && count != "0"),
                    has_failed: is_one(span.pointer("/status/code"), FAILED),
                    attributes: optional_list(span, "attributes")?,
                    events: optional_list(span, "events")?,
                    service,
                    program: *program,
                    written_by,
                    library,
                    is_from_mcp,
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
            Sign::AttributeStart(name, start) => self
                .text(name)
                .is_some_and(|value| value.starts_with(start)),
            Sign::Span(name) => self.name == name,
            Sign::SpanStart(start) => self.name.starts_with(start),
            Sign::SpanEnd(end) => self.name.ends_with(end),
        }
    }

    pub fn shows_any(&self, signs: &[(Sign, &str)]) -> bool {
        signs.iter().any(|(sign, _)| self.shows(*sign))
    }

    /// Whether the span has an attribute that only a question to a model has.
    pub fn is_of_model(&self) -> bool {
        let mut names = self
            .attributes
            .iter()
            .filter_map(|a| a.get("key")?.as_str());
        names.any(|name| name.starts_with(OF_MODEL_CALLS.0))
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
        let handoff = || self.name.contains(HANDOFF.0).then_some(HANDOFF.0);
        named.or_else(of_span).or_else(in_span).or_else(handoff)
    }

    /// The error that the span ended with. It is empty if the span does not name it.
    pub fn error(&self) -> Option<&'a str> {
        let unnamed = || {
            self.has_failed
                .then(|| self.exception().unwrap_or_default())
        };
        self.text(ERROR).or_else(unnamed)
    }

    /// The last exception that the span recorded, also if it does not count as failed.
    pub fn exception(&self) -> Option<&'a str> {
        self.in_events(ERROR_IN_EVENT).last().and_then(as_text)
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
        let only = |name: &str, text: &str| Map::from_iter([(name.to_owned(), text.into())]);
        let all = || object(plain(value, DEEPEST_ARGUMENT)).map(|all| self.unpacked(all));
        match form {
            Form::All => all(),
            Form::AllOrText => all().or_else(|| as_text(value).map(|text| only(UNNAMED, text))),
            Form::One(argument, longest) => {
                let text = as_text(value).filter(|text| text.chars().count() < longest)?;
                Some(only(argument, text))
            }
        }
    }

    /// The arguments themselves, if the library packs them into another object.
    fn unpacked(&self, all: Map<String, Value>) -> Map<String, Value> {
        let mut packed = PACKED.iter();
        let places = packed.find(|(library, ..)| self.written_by == Some(library));
        let all = Value::Object(all);
        let mut places = places.into_iter().flat_map(|(_, places, _)| *places);
        let inside = places.find_map(|place| object(all.pointer(place)?.clone()));
        inside.or_else(|| object(all)).unwrap_or_default()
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
