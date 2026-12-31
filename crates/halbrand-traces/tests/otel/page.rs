//! `docs/opentelemetry.md` must list every program, every sign of a call and every reason for a
//! refusal that is in the code, and no other.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use regex::Regex;

const PAGE: &str = include_str!("../../../../docs/opentelemetry.md");
const NAMES: &str = include_str!("../../src/formats/otel/names.rs");
const ERRORS: &str = include_str!("../../src/trace.rs");
/// A text in the code of the reader with at least this many words is a reason or stands below.
const WORDS_OF_A_REASON: usize = 5;
const NO_REASONS: [&str; 2] = [
    "one that is no plain name",
    "Export the spans of OpenTelemetry as OTLP JSON, for example with the file exporter of the \
     collector",
];

/// The cells of the rows below this first line of a table.
fn table(head: &str) -> Vec<Vec<&'static str>> {
    let mut lines = PAGE.lines().skip_while(|line| *line != head);
    assert!(lines.next().is_some(), "there is no table {head}");
    let rows = lines.skip(1).take_while(|line| line.starts_with('|'));
    rows.map(|row| row.trim_matches(['|', ' ']).split(" | ").collect())
        .collect()
}

/// The texts in some code, with `...` for everything that is put into them.
fn texts(code: &str) -> Vec<String> {
    let lines = code.lines();
    let lines = lines.filter(|line| !line.trim_start().starts_with("//"));
    let code = lines.collect::<Vec<_>>().join("\n");
    // The character '"' starts no text.
    let text = Regex::new(r#"'(?:[^'\\]|\\.)'|"((?:[^"\\]|\\(?s:.))*)""#).unwrap();
    let line_end = Regex::new(r"\\\n\s*").unwrap();
    let hole = Regex::new(r"\{[^{}]*\}").unwrap();
    let texts = text.captures_iter(&code).filter_map(|text| text.get(1));
    texts
        .map(|text| {
            let text = line_end.replace_all(text.as_str(), "");
            hole.replace_all(&text, "...").into_owned()
        })
        .collect()
}

/// Everything that the reader can say about a file or a run that it refuses.
fn reasons() -> BTreeSet<String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/formats/otel");
    let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap());
    let files = files.filter(|file| file.file_name() != "names.rs");
    let code: Vec<String> = files
        .map(|file| fs::read_to_string(file.path()).unwrap())
        .collect();
    let code = code.join("\n");
    let mut reasons = BTreeSet::from_iter(texts(&code));
    reasons.retain(|text| text.split(' ').count() >= WORDS_OF_A_REASON);
    for text in NO_REASONS {
        assert!(reasons.remove(text), "this is not in the code: {text}");
    }

    let used = Regex::new(r"TraceError::(\w+)").unwrap();
    let used = used.captures_iter(&code).map(|error| error[1].to_owned());
    // The code for all formats refuses a run that an error ended.
    let used = used.chain(["CutShort".to_owned()]);
    for error in used.collect::<BTreeSet<_>>() {
        let of_error = Regex::new(&format!(r"\n    {error}(?: \{{|,)")).unwrap();
        let end = of_error.find(ERRORS).unwrap().start();
        let start = ERRORS[..end].rfind("#[error(").unwrap();
        let text = texts(&ERRORS[start..end]).remove(0);
        match text.strip_suffix(": ...") {
            // The reader says what comes after it.
            Some(start) => assert!(PAGE.contains(&format!("\"{start}\"")), "{start}"),
            None if text.starts_with("...") => {}
            None => assert!(reasons.insert(text), "{error} is there twice"),
        }
    }
    reasons
}

#[test]
fn every_reason_for_a_refusal_has_a_row() {
    let rows = table("| The import says | What happened | What to do |");
    let reasons = reasons();
    for reason in &reasons {
        let rows = rows.iter().filter(|row| reason.starts_with(row[0]));
        assert_eq!(rows.count(), 1, "rows for this reason: {reason}");
    }
    for row in rows {
        assert_eq!(row.len(), 3, "{row:?}");
        let is_used = reasons.iter().any(|reason| reason.starts_with(row[0]));
        assert!(is_used, "the import never says: {}", row[0]);
    }
}

/// The part of the names between this text and the end of the list or the value.
fn names(start: &str) -> &'static str {
    let (_, names) = NAMES.split_once(start).unwrap();
    names.split_once(';').unwrap().0
}

#[test]
fn every_program_has_a_row_with_its_version_and_its_signs_of_a_call() {
    let version = Regex::new(r#"(?m)^const (\w+): &str = "(.+)";"#).unwrap();
    let versions = version.captures_iter(NAMES);
    let versions: BTreeMap<String, String> = versions
        .map(|version| (version[1].to_owned(), version[2].to_owned()))
        .collect();
    let mut known: BTreeMap<&str, BTreeSet<String>> = versions
        .values()
        .map(|version| (&**version, BTreeSet::new()))
        .collect();
    let calls = [
        names("TOOL_CALLS: &[ToolCall] = &["),
        names("MCP_CALL: (Sign, &str) ="),
    ]
    .concat();
    let sign = r#"Sign::(\w+)\(\s*"([^"]+)"(?:,\s*"([^"]+)")?,?\s*\),\s*(\w+)"#;
    let signs = Regex::new(sign).unwrap();
    let signs: Vec<_> = signs.captures_iter(&calls).collect();
    assert_eq!(signs.len(), calls.matches("tool_call(").count());
    for sign in signs {
        let name = &sign[2];
        let text = match (&sign[1], sign.get(3)) {
            ("Operation", None) => format!("`gen_ai.operation.name` = `{name}`"),
            ("Span", None) => format!("the name `{name}`"),
            ("Attribute", Some(value)) => format!("`{name}` = `{}`", value.as_str()),
            _ => panic!("say here how the page writes {}", &sign[0]),
        };
        known.get_mut(&*versions[&sign[4]]).unwrap().insert(text);
    }

    let sign = Regex::new("`[^`]+` = `[^`]+`|the name `[^`]+`").unwrap();
    let head =
        "| Program or library | A tool call is a span with | Are the arguments of a call recorded? |";
    let listed = table(head).into_iter().map(|row| {
        let program = row[0].split(", through ").next().unwrap();
        let signs = sign.find_iter(row[1]).map(|sign| sign.as_str().to_owned());
        (program, signs.collect())
    });
    assert_eq!(listed.collect::<BTreeMap<_, BTreeSet<_>>>(), known);
}

#[test]
fn every_name_of_a_conversation_is_listed() {
    let known = texts(names("CONVERSATION: &[Name] = &["));
    // Nothing else stands in quotes after it on this line.
    let (_, rest) = PAGE.split_once("Halbrand knows the attributes ").unwrap();
    let rest = rest.lines().next().unwrap();
    let listed = Regex::new("`([^`]+)`").unwrap();
    let listed = listed.captures_iter(rest).map(|name| name[1].to_owned());
    assert_eq!(listed.collect::<Vec<_>>(), known);
}
