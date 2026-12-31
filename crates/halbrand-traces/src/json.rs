//! JSON as harnesses really write it.

use serde::de::IgnoredAny;
use serde_json::Value;

use crate::trace::TraceError;

/// How many lists and objects inside each other are kept. No format needs more than ten.
const DEEPEST: usize = 100;

/// From this size on, a text is checked before its values are made. If it is damaged, they would
/// fill the memory for nothing.
const LARGE: usize = 1 << 24;

/// Parses JSON as Python writes it. `NaN` and lists or objects more than 100 levels deep become
/// `null`. `Infinity` and numbers that are too large for a double become a list with their text,
/// which nobody takes for a number, a name or nothing. Halves of a character in `\u` escapes become
/// the replacement character. Returns `None` for anything else that is not JSON.
#[must_use]
pub(crate) fn parse_json(text: &str) -> Option<Value> {
    if text.len() < LARGE || is_json(text) {
        if let Ok(value) = serde_json::from_str(text) {
            return Some(value);
        }
    }
    let text = standard_json(text);
    // This also checks the parts that are left out below, because it can go to any depth.
    if !is_json(&text) {
        return None;
    }
    let value = serde_json::from_str(&text);
    value
        .or_else(|_| serde_json::from_str(&shallow(&text)))
        .ok()
}

/// Whether a text is JSON, whatever its values are. This needs no memory.
fn is_json(text: &str) -> bool {
    serde_json::from_str::<IgnoredAny>(text).is_ok()
}

/// Parses one line of a file. The number of the line is only for the error.
pub(crate) fn parse_line(line: usize, text: &str) -> Result<(usize, Value), TraceError> {
    let value = parse_json(text).ok_or(TraceError::LineNotJson { line })?;
    Ok((line, value))
}

/// Parses JSON lines, with their numbers from `first` on. Empty lines are skipped.
pub(crate) fn parse_lines(
    text: &str,
    first: usize,
) -> impl Iterator<Item = Result<(usize, Value), TraceError>> + '_ {
    let lines = text.lines().enumerate();
    let lines = lines.filter(|(_, line)| !line.trim().is_empty());
    lines.map(move |(at, line)| parse_line(first + at, line))
}

/// How the text in a file is written, as a mark at its start says. Without one it is UTF-8.
enum Encoding {
    Utf8,
    Utf16(fn([u8; 2]) -> u16),
}

impl Encoding {
    /// The encoding of these bytes, and the bytes after the mark.
    fn of(bytes: &[u8]) -> (Self, &[u8]) {
        match bytes {
            [0xEF, 0xBB, 0xBF, text @ ..] => (Self::Utf8, text),
            [0xFF, 0xFE, text @ ..] => (Self::Utf16(u16::from_le_bytes), text),
            [0xFE, 0xFF, text @ ..] => (Self::Utf16(u16::from_be_bytes), text),
            text => (Self::Utf8, text),
        }
    }
}

/// Whether a file that starts with these bytes is text in UTF-16.
pub(crate) fn is_utf16(start: &[u8]) -> bool {
    matches!(Encoding::of(start).0, Encoding::Utf16(_))
}

/// The text in a file, or `None` if it is something else.
pub(crate) fn decode(bytes: Vec<u8>) -> Option<String> {
    match Encoding::of(&bytes) {
        (Encoding::Utf8, text) if text.len() == bytes.len() => String::from_utf8(bytes).ok(),
        (Encoding::Utf8, text) => std::str::from_utf8(text).ok().map(str::to_owned),
        (Encoding::Utf16(unit), text) => {
            let (pairs, half) = text.as_chunks::<2>();
            let units = char::decode_utf16(pairs.iter().copied().map(unit));
            units
                .collect::<Result<_, _>>()
                .ok()
                .filter(|_| half.is_empty())
        }
    }
}

/// The text at the start of a file, which can stop in the middle of a character.
pub(crate) fn decode_start(bytes: &[u8]) -> String {
    match Encoding::of(bytes) {
        (Encoding::Utf8, text) => String::from_utf8_lossy(text).into_owned(),
        (Encoding::Utf16(unit), text) => {
            let units = text.as_chunks::<2>().0.iter().copied().map(unit);
            let letters = char::decode_utf16(units);
            letters
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
    }
}

fn standard_json(text: &str) -> String {
    let starts = |c: char| matches!(c, '"' | 'N' | 'I' | '-') || c.is_ascii_digit();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(starts) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(string) = rest.strip_prefix('"') {
            out.push('"');
            rest = copy_string(string, &mut out);
        } else if let Some(after) = rest.strip_prefix("NaN") {
            out.push_str("null");
            rest = after;
        } else {
            let (number, after) = rest.split_at(end_of_number(rest));
            if is_too_large(number) {
                out.extend(["[\"", number, "\"]"]);
            } else {
                out.push_str(number);
            }
            rest = after;
        }
    }
    out + rest
}

const INFINITE: [&str; 2] = ["Infinity", "-Infinity"];

/// Where the number at the start of a text ends. A letter that starts none counts by itself.
fn end_of_number(text: &str) -> usize {
    if let Some(word) = INFINITE.iter().find(|word| text.starts_with(**word)) {
        return word.len();
    }
    let in_number = |c: char| matches!(c, '-' | '+' | '.' | 'e' | 'E') || c.is_ascii_digit();
    let end = text[1..].find(|c| !in_number(c));
    end.map_or(text.len(), |end| end + 1)
}

/// Whether no double can hold this number, as with `Infinity` or `1e999`.
fn is_too_large(number: &str) -> bool {
    INFINITE.contains(&number) || number.parse().is_ok_and(f64::is_infinite) && is_json(number)
}

/// Puts `null` in the place of everything that lies too deep. The text must be JSON.
fn shallow(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    let mut rest = text;
    while let Some(at) = rest.find(['"', '[', '{', ']', '}']) {
        let is_kept = depth <= DEEPEST;
        if is_kept {
            out.push_str(&rest[..at]);
        }
        let (found, after) = rest[at..].split_at(1);
        rest = after;
        match found {
            "\"" => {
                let mut string = String::new();
                rest = copy_string(rest, &mut string);
                if is_kept {
                    out.push('"');
                    out.push_str(&string);
                }
            }
            "[" | "{" => {
                depth += 1;
                if depth <= DEEPEST {
                    out.push_str(found);
                } else if is_kept {
                    out.push_str("null");
                }
            }
            _ => {
                depth -= 1;
                if is_kept {
                    out.push_str(found);
                }
            }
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
            Some(json!({"a": null, "b": [["-Infinity"], ["Infinity"], -1], "c": "NaN -Infinity"}))
        );
        assert_eq!(
            parse_json(r#"["\ud83d", "\ud83d\ude00", "\\ud83d", "é\ude00\"x", NaN]"#),
            Some(json!(["\u{fffd}", "😀", "\\ud83d", "é\u{fffd}\"x", null]))
        );
    }

    #[test]
    fn numbers_that_no_double_holds_are_not_taken_for_other_values() {
        let digits = "9".repeat(400);
        let text = format!(
            r#"{{"a": 1e999, "b": -1E+999, "c": {digits}, "d": -{digits}.5, "e": 1e308, "f": "1e999"}}"#
        );
        assert_eq!(
            parse_json(&text),
            Some(json!({
                "a": ["1e999"], "b": ["-1E+999"], "c": [digits], "d": [format!("-{digits}.5")],
                "e": 1e308, "f": "1e999",
            }))
        );
        assert_eq!(parse_json("1e999"), Some(json!(["1e999"])));
        for text in [
            "01e999", "+1e999", "1e999.5", ".1e999", "1e999e1", "[1e999", "1e999 1",
        ] {
            assert_eq!(parse_json(text), None, "{text}");
        }
    }

    /// Lists in each other, with a name and a text on each level.
    fn nested(levels: usize) -> String {
        let start = r#"{"a": ["]}", "#.repeat(levels);
        format!("{start}1{}", "]}".repeat(levels))
    }

    #[test]
    fn what_lies_too_deep_is_left_out_and_the_rest_is_kept() {
        for levels in [1, 50, 51, 60, 63, 64, 65, 1000, 100_000] {
            let text = format!(
                r#"{{"before": 1, "deep": {}, "after": [2]}}"#,
                nested(levels)
            );
            let value = parse_json(&text).unwrap();
            assert_eq!(
                (&value["before"], &value["after"]),
                (&json!(1), &json!([2]))
            );
            let mut inner = &value["deep"];
            let mut depth = 0;
            while let Some(next) = inner.pointer("/a/1") {
                assert_eq!(inner["a"][0], "]}");
                (inner, depth) = (next, depth + 1);
            }
            // The parser goes a little deeper by itself.
            let end = if levels <= 63 {
                json!(1)
            } else {
                json!({"a": null})
            };
            assert_eq!(*inner, end, "{levels}");
            assert_eq!(depth, if levels <= 63 { levels } else { 49 }, "{levels}");
        }
    }

    #[test]
    fn mistakes_in_what_lies_too_deep_are_found() {
        let deep = |inside: &str| "[".repeat(200) + inside + &"]".repeat(200);
        assert!(parse_json(&deep("[1, 1e999, NaN]")).is_some());
        for inside in ["[1,]", "}", "]", "[", "[1 2]", "nul", "\"a", "{1: 2}", "[}"] {
            assert_eq!(parse_json(&deep(inside)), None, "{inside}");
        }
        assert_eq!(parse_json(&"[".repeat(200_000)), None);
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
