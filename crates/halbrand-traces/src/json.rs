//! JSON as harnesses really write it.

use serde_json::Value;

/// Parses JSON, including two things that Python writes although the standard forbids them: the
/// numbers `NaN` and `Infinity`, which become `null`, and halves of a character in `\u` escapes,
/// which become the replacement character. Returns `None` for anything else that is not JSON.
#[must_use]
pub fn parse_json(text: &str) -> Option<Value> {
    serde_json::from_str(text)
        .or_else(|_| serde_json::from_str(&standard_json(text)))
        .ok()
}

fn standard_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['"', 'N', 'I', '-']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let bare = ["NaN", "Infinity", "-Infinity"];
        if let Some(string) = rest.strip_prefix('"') {
            out.push('"');
            rest = copy_string(string, &mut out);
        } else if let Some(after) = bare.iter().find_map(|word| rest.strip_prefix(word)) {
            out.push_str("null");
            rest = after;
        } else {
            out.push_str(&rest[..1]);
            rest = &rest[1..];
        }
    }
    out + rest
}

/// Copies the rest of a string, up to its closing quote, and returns what follows it.
fn copy_string<'a>(text: &'a str, out: &mut String) -> &'a str {
    let mut rest = text;
    while let Some(at) = rest.find(['"', '\\']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix('"') {
            out.push('"');
            return after;
        }
        let length = match (unit(rest), rest.get(6..).and_then(unit)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => 12,
            (Some(0xD800..=0xDFFF), _) => {
                out.push_str("\\ufffd");
                rest = &rest[6..];
                continue;
            }
            _ => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
        };
        out.push_str(&rest[..length]);
        rest = &rest[length..];
    }
    out.push_str(rest);
    ""
}

/// The number in the `\u` escape that `text` starts with.
fn unit(text: &str) -> Option<u16> {
    u16::from_str_radix(text.strip_prefix("\\u")?.get(..4)?, 16).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::parse_json;

    #[test]
    fn what_python_writes_can_be_read() {
        assert_eq!(
            parse_json(r#"{"a": NaN, "b": [-Infinity, Infinity, -1], "c": "NaN -Infinity"}"#),
            Some(json!({"a": null, "b": [null, null, -1], "c": "NaN -Infinity"}))
        );
        assert_eq!(
            parse_json(r#"["\ud83d", "\ud83d\ude00", "\\ud83d", "é\ude00\"x", NaN]"#),
            Some(json!(["\u{fffd}", "😀", "\\ud83d", "é\u{fffd}\"x", null]))
        );
    }

    #[test]
    fn broken_files_are_refused() {
        for text in [
            "",
            "{",
            "[1,]",
            "{\"a\": Nan}",
            "\"\\ud83d",
            "\"\\",
            "[NaN",
            "-",
        ] {
            assert_eq!(parse_json(text), None, "{text}");
        }
    }
}
