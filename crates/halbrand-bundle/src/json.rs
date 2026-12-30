//! JSON laid out as Python's `json.dumps(..., sort_keys=True)` does it, so that a file looks the
//! same whichever language wrote it.

use std::fmt::Write as _;

use serde::Serialize;
use serde_json::Value;

/// A whole file: indented by two spaces, with a line break at the end.
pub fn file(content: &impl Serialize) -> serde_json::Result<String> {
    let mut out = String::new();
    write(&mut out, &serde_json::to_value(content)?, Some(0));
    out.push('\n');
    Ok(out)
}

/// A value on one line.
pub fn line(content: &impl Serialize) -> serde_json::Result<String> {
    let mut out = String::new();
    write(&mut out, &serde_json::to_value(content)?, None);
    Ok(out)
}

/// `depth` is `None` if everything goes on one line.
fn write(out: &mut String, value: &Value, depth: Option<usize>) {
    let deeper = depth.map(|depth| depth + 1);
    match value {
        Value::Array(items) if !items.is_empty() => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                separate(out, i, deeper);
                write(out, item, deeper);
            }
            break_line(out, depth);
            out.push(']');
        }
        Value::Object(fields) if !fields.is_empty() => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_unstable_by_key(|(name, _)| *name);
            out.push('{');
            for (i, (name, field)) in fields.into_iter().enumerate() {
                separate(out, i, deeper);
                write_text(out, name);
                out.push_str(": ");
                write(out, field, deeper);
            }
            break_line(out, depth);
            out.push('}');
        }
        Value::String(text) => write_text(out, text),
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.is_f64() => write_float(out, float),
            _ => push(out, format_args!("{number}")),
        },
        Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => {
            push(out, format_args!("{value}"));
        }
    }
}

fn separate(out: &mut String, before: usize, depth: Option<usize>) {
    if before > 0 {
        out.push_str(if depth.is_some() { "," } else { ", " });
    }
    break_line(out, depth);
}

fn break_line(out: &mut String, depth: Option<usize>) {
    if let Some(depth) = depth {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    }
}

fn write_text(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    push(out, format_args!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
}

/// A number as Python shows it.
pub(crate) fn float(number: f64) -> String {
    let mut out = String::new();
    write_float(&mut out, number);
    out
}

/// The shortest text that reads back as the same number, with an exponent where Python has one.
fn write_float(out: &mut String, float: f64) {
    // Two texts can be equally short and equally close. serde_json then picks the one that Python
    // picks, and `format!` the other one.
    let text = Value::from(float).to_string();
    let scientific = format!("{float:e}");
    let power = scientific.split_once('e').map(|(_, power)| power.parse());
    let Some(Ok(power @ (..-4 | 16..))) = power else {
        return out.push_str(&text);
    };
    let digits = text.split('e').next().unwrap_or_default().replace('.', "");
    let digits = digits.trim_start_matches(['-', '0']);
    let mut digits = digits.trim_end_matches('0').chars();
    out.extend((float < 0.0).then_some('-'));
    out.extend(digits.next());
    out.extend((!digits.as_str().is_empty()).then_some('.'));
    out.push_str(digits.as_str());
    let sign = if power < 0 { '-' } else { '+' };
    let power = i32::unsigned_abs(power);
    push(out, format_args!("e{sign}{power:02}"));
}

fn push(out: &mut String, text: std::fmt::Arguments) {
    // Writing to a string cannot fail.
    let _ = out.write_fmt(text);
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::{file, line};

    /// The expected texts were written by Python 3.12.
    #[test]
    fn the_layout_is_that_of_python() {
        let value =
            json!({"b": [1, {"z": [], "a": {}}], "a": "é\n\"\\\u{7f}🙂", "c": null, "B": true});
        assert_eq!(
            line(&value).unwrap(),
            r#"{"B": true, "a": "\u00e9\n\"\\\u007f\ud83d\ude42", "b": [1, {"a": {}, "z": []}], "c": null}"#
        );
        assert_eq!(
            line(&json!("\r\t\u{8}\u{c}\u{b}\0")).unwrap(),
            r#""\r\t\b\f\u000b\u0000""#
        );
        assert_eq!(
            file(&json!({"b": [1, {"a": {}}], "a": []})).unwrap(),
            "{\n  \"a\": [],\n  \"b\": [\n    1,\n    {\n      \"a\": {}\n    }\n  ]\n}\n"
        );
    }

    #[test]
    fn numbers_look_as_in_python() {
        let numbers = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (0.1, "0.1"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (1.5e-7, "1.5e-07"),
            (123_456_789_012_345.6, "123456789012345.6"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1.25e22, "1.25e+22"),
            (5e-324, "5e-324"),
            (-2.5e-5, "-2.5e-05"),
            (-3e300, "-3e+300"),
            (f64::MAX, "1.7976931348623157e+308"),
            // Two texts are equally close to each of these.
            (0.586_158_752_441_406_3, "0.5861587524414062"),
            (30.689_956_665_039_063, "30.689956665039062"),
            (0.503_456_115_722_656_3, "0.5034561157226562"),
            (41.0 * 2f64.powi(-22), "9.775161743164062e-06"),
            // Only one of the two reads back as this number.
            (2f64.powi(-24), "5.960464477539063e-08"),
        ];
        for (number, text) in numbers {
            assert_eq!(line(&number).unwrap(), text);
        }
        assert_eq!(line(&u64::MAX).unwrap(), "18446744073709551615");
        assert_eq!(line(&Value::from(-7)).unwrap(), "-7");
    }
}
