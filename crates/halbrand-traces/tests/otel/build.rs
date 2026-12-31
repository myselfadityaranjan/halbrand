//! Makes spans for tests.

use serde_json::{json, Map, Value};

fn value(value: &Value) -> Value {
    match value {
        Value::Bool(_) => json!({ "boolValue": value }),
        Value::Number(number) => json!({"intValue": number.to_string()}),
        Value::Array(values) => {
            let values: Vec<Value> = values.iter().map(self::value).collect();
            json!({"arrayValue": {"values": values}})
        }
        Value::Object(fields) => json!({"kvlistValue": {"values": attributes(fields)}}),
        _ => json!({ "stringValue": value }),
    }
}

fn attributes(fields: &Map<String, Value>) -> Vec<Value> {
    let fields = fields.iter();
    fields
        .map(|(name, of)| json!({"key": name, "value": value(of)}))
        .collect()
}

/// A span of the trace 1 that lasts from one second to another. Its parent is 0 if it has none.
pub fn span(id: u64, parent: u64, name: &str, (start, end): (u64, u64), fields: Value) -> Value {
    let time = |second: u64| (1_798_624_800_000_000_000 + second * 1_000_000_000).to_string();
    json!({
        "traceId": format!("{:032x}", 1),
        "spanId": format!("{id:016x}"),
        "parentSpanId": if parent == 0 { String::new() } else { format!("{parent:016x}") },
        "name": name,
        "startTimeUnixNano": time(start),
        "endTimeUnixNano": time(end),
        "attributes": attributes(fields.as_object().unwrap()),
    })
}

pub fn agent(id: u64, parent: u64, times: (u64, u64)) -> Value {
    named(id, parent, times, "coder")
}

/// An agent with another name.
pub fn named(id: u64, parent: u64, times: (u64, u64), name: &str) -> Value {
    let fields = json!({"gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": name});
    span(id, parent, &format!("invoke_agent {name}"), times, fields)
}

pub fn call(id: u64, parent: u64, times: (u64, u64), tool: &str, more: Value) -> Value {
    let mut fields = json!({"gen_ai.operation.name": "execute_tool", "gen_ai.tool.name": tool});
    let more = more.as_object().unwrap().clone();
    fields.as_object_mut().unwrap().extend(more);
    span(id, parent, &format!("execute_tool {tool}"), times, fields)
}

/// The same span in another trace.
pub fn in_trace(mut span: Value, trace: u64) -> Value {
    span["traceId"] = format!("{trace:032x}").into();
    span
}

pub fn with(mut span: Value, name: &str, value: impl Into<Value>) -> Value {
    span[name] = value.into();
    span
}

/// The same span with one more attribute.
pub fn and(mut span: Value, name: &str, text: &str) -> Value {
    let attribute = json!({"key": name, "value": {"stringValue": text}});
    span["attributes"].as_array_mut().unwrap().push(attribute);
    span
}

/// The same spans with this library as their author.
pub fn written_by(library: &str, spans: &[Value]) -> String {
    of_program(json!({"service.name": "app"}), library, spans)
}

/// The same spans from one instance of a program, which has one clock.
pub fn of_instance(id: &str, spans: &[Value]) -> String {
    of_program(json!({"service.instance.id": id}), "", spans)
}

/// The same spans from a program that says this about itself.
pub fn of_program(program: Value, library: &str, spans: &[Value]) -> String {
    let scope = json!({"scope": {"name": library}, "spans": spans});
    let resource = json!({"attributes": attributes(program.as_object().unwrap())});
    json!({"resourceSpans": [{"resource": resource, "scopeSpans": [scope]}]}).to_string()
}

pub fn export(spans: &[Value]) -> String {
    json!({"resourceSpans": [{"scopeSpans": [{"spans": spans}]}]}).to_string()
}
