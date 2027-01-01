//! Files that are damaged, or made to break a reader. None may stop the program, or keep it busy.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use halbrand_math::assert_no_square;
use halbrand_traces::{plan_study, read_folder, Layout, ToolMap, CUTOFFS};
use proptest::prelude::*;
use proptest::sample::Index;
use serde_json::{json, Value};
use tempfile::TempDir;

macro_rules! fixtures {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_bytes!(concat!("fixtures/", $name)).as_slice())),*]
    };
}

/// A trace in each format.
const TRACES: [(&str, &[u8]); 16] = fixtures![
    "atif_v1.json",
    "atif_v2.atif.jsonl",
    "claude_code.jsonl",
    "codex.jsonl",
    "inspect.json",
    "mini_swe_agent_v1.json",
    "mini_swe_agent_v2.json",
    "openhands_rows.jsonl",
    "otel_claude_code.jsonl",
    "otel_convention.json",
    "real/crewai-openinference/subagent/spans.jsonl",
    "real/langgraph-official/subagent/spans.jsonl",
    "swe_agent.traj",
    "swe_agent_harbor.json",
    "swe_agent_typed.traj",
    "terminus_2.json",
];

const OWN: &str = r#"{"harness": "h", "agent": "a", "task": "t", "tool": "x", "arguments": {}}
{"harness": "h", "agent": "a", "task": "t", "step": 1, "time": 1e9, "action": "read"}
{"harness": "h", "agent": "b", "task": "t", "status": "completed", "score": 1}
"#;

const RESULT: &str = r#"{"trial_name": "1", "task_name": "t", "agent_info": {"name": "h", "version": "1",
"model_info": {"name": "a"}}, "verifier_result": {"rewards": {"reward": 1.0}},
"agent_result": {"cost_usd": 0.7}, "exception_info": null}"#;

fn write(root: &Path, name: &str, content: impl AsRef<[u8]>) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// Reads and plans the folder. Only what it does not do counts here.
fn import(root: &Path, layout: &str) {
    let start = Instant::now();
    let found = read_folder(root, &layout.parse().unwrap(), &ToolMap::default());
    match found.and_then(|found| plan_study(&found, &BTreeSet::new(), &CUTOFFS)) {
        Ok(import) => assert!(!import.trials.is_empty()),
        Err(problem) => assert!(!problem.to_string().is_empty()),
    }
    let took = start.elapsed();
    assert!(took < Duration::from_secs(20), "{took:?}");
}

/// Values that a parser or a reader can stumble over.
fn odd_values() -> Vec<String> {
    vec![
        "1e999".to_owned(),
        "-1e999".to_owned(),
        "9".repeat(400),
        "-0.0".to_owned(),
        "18446744073709551616".to_owned(),
        "NaN".to_owned(),
        "null".to_owned(),
        "true".to_owned(),
        "[]".to_owned(),
        "{}".to_owned(),
        "[[]]".to_owned(),
        "\"\"".to_owned(),
        "\"\\ud83d\"".to_owned(),
        "\"\\u0000\"".to_owned(),
        "\"\u{202e}\u{0}\"".to_owned(),
        "[".repeat(20_000) + &"]".repeat(20_000),
        "{\"a\":".repeat(5000) + "1" + &"}".repeat(5000),
        "[".repeat(20_000),
    ]
}

#[derive(Debug, Clone)]
enum Change {
    /// Puts something in the place of the value behind a `:`.
    Value(Index, String),
    Insert(Index, Vec<u8>),
    Remove(Index, usize),
    Repeat(Index, usize),
    Cut(Index),
}

fn change() -> impl Strategy<Value = Change> {
    let odd = || prop::sample::select(odd_values());
    prop_oneof![
        6 => (any::<Index>(), odd()).prop_map(|(at, value)| Change::Value(at, value)),
        1 => (any::<Index>(), prop::collection::vec(any::<u8>(), 1..4))
            .prop_map(|(at, bytes)| Change::Insert(at, bytes)),
        1 => (any::<Index>(), 1..200_usize).prop_map(|(at, count)| Change::Remove(at, count)),
        1 => (any::<Index>(), 1..200_usize).prop_map(|(at, count)| Change::Repeat(at, count)),
        1 => any::<Index>().prop_map(Change::Cut),
    ]
}

/// Where a value starts and ends that is no list and no object.
fn value_at(bytes: &[u8], at: &Index) -> Option<(usize, usize)> {
    let ends: Vec<usize> = (0..bytes.len()).filter(|i| bytes[*i] == b':').collect();
    let start = ends.get(at.index(ends.len().max(1)))? + 1;
    let end = bytes[start..]
        .iter()
        .position(|byte| b",}\n".contains(byte));
    Some((start, end.map_or(bytes.len(), |end| start + end)))
}

fn changed(mut bytes: Vec<u8>, changes: &[Change]) -> Vec<u8> {
    for change in changes {
        let place = |at: &Index| at.index(bytes.len() + 1);
        match change {
            Change::Value(at, value) => {
                if let Some((start, end)) = value_at(&bytes, at) {
                    bytes.splice(start..end, value.bytes());
                }
            }
            Change::Insert(at, new) => {
                let at = place(at);
                bytes.splice(at..at, new.iter().copied());
            }
            Change::Remove(at, count) => {
                let at = place(at);
                bytes.drain(at..bytes.len().min(at + count));
            }
            Change::Repeat(at, count) => {
                let at = place(at);
                let again = bytes[at..bytes.len().min(at + count)].to_vec();
                bytes.splice(at..at, again);
            }
            Change::Cut(at) => bytes.truncate(place(at)),
        }
    }
    bytes
}

/// The text in one of the encodings that programs write.
fn encoded(bytes: Vec<u8>, encoding: u8) -> Vec<u8> {
    let units = || {
        String::from_utf8_lossy(&bytes)
            .encode_utf16()
            .collect::<Vec<u16>>()
    };
    match encoding {
        0 => [b"\xEF\xBB\xBF", &*bytes].concat(),
        1 => [0xFEFF]
            .into_iter()
            .chain(units())
            .flat_map(u16::to_le_bytes)
            .collect(),
        2 => [0xFEFF]
            .into_iter()
            .chain(units())
            .flat_map(u16::to_be_bytes)
            .collect(),
        _ => bytes,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn damaged_traces_break_nothing(
        (name, trace) in prop::sample::select(TRACES.to_vec()),
        changes in prop::collection::vec(change(), 0..4),
        encoding in 0..12_u8,
    ) {
        let root = TempDir::new().unwrap();
        let ending = name.split_once('.').unwrap().1;
        write(root.path(), &format!("h/b/t.{ending}"), trace);
        let damaged = encoded(changed(trace.to_vec(), &changes), encoding);
        write(root.path(), &format!("h/a/t.{ending}"), damaged);
        import(root.path(), &format!("{{harness}}/{{agent}}/{{task}}.{ending}"));
        import(root.path(), "**");
    }

    #[test]
    fn damaged_lines_of_the_own_format_break_nothing(
        changes in prop::collection::vec(change(), 0..4),
        encoding in 0..12_u8,
    ) {
        let root = TempDir::new().unwrap();
        write(root.path(), "runs.jsonl", encoded(changed(OWN.into(), &changes), encoding));
        import(root.path(), "{harness}/{agent}/{task}.json");
    }

    #[test]
    fn damaged_trials_of_harbor_break_nothing(
        of_result in prop::collection::vec(change(), 0..3),
        of_log in prop::collection::vec(change(), 0..3),
        name in prop::sample::select(vec!["trajectory.json", "trajectory.atif.jsonl"]),
        next in prop::sample::select(vec!["trajectory.json", "more.json", "../result.json", "/"]),
    ) {
        let root = TempDir::new().unwrap();
        let mut log: Value = serde_json::from_slice(TRACES[0].1).unwrap();
        write(root.path(), "job/2/result.json", RESULT.replace("\"a\"", "\"b\""));
        write(root.path(), "job/2/agent/trajectory.json", log.to_string());
        write(root.path(), "job/1/agent/more.json", log.to_string());
        log["continued_trajectory_ref"] = json!(next);
        write(root.path(), "job/1/result.json", changed(RESULT.into(), &of_result));
        let log = if name.ends_with('l') { TRACES[1].1.to_vec() } else { log.to_string().into() };
        write(root.path(), &format!("job/1/agent/{name}"), changed(log, &of_log));
        import(root.path(), "harbor");
    }

    #[test]
    fn damaged_events_break_nothing(
        kinds in prop::collection::vec("(Message|Action|Observation)Event", 1..5),
        tools in prop::collection::vec("(terminal|file_editor)?", 5),
        changes in prop::collection::vec(change(), 0..3),
    ) {
        let root = TempDir::new().unwrap();
        for (number, kind) in kinds.iter().enumerate() {
            let event = json!({"kind": kind, "source": "agent", "tool_name": tools[number],
                               "tool_call": {"name": tools[number], "arguments": "{}"},
                               "llm_response_id": "1"});
            let bytes = match number {
                0 => changed(event.to_string().into(), &changes),
                _ => event.to_string().into(),
            };
            write(root.path(), &format!("h/a/t/events/event-{number}-x.json"), bytes);
        }
        import(root.path(), "{harness}/{agent}/{task}/events");
    }

    #[test]
    fn no_layout_breaks_the_search(
        layout in "(\\{(harness|agent|task|group|run|version|x)\\}|[*/._a{}-]|harbor){0,8}",
        paths in prop::collection::vec("([ab._-]{1,4}/){0,3}[ab]{1,3}\\.json", 1..4),
    ) {
        if let Ok(layout) = layout.parse::<Layout>() {
            let root = TempDir::new().unwrap();
            for path in paths {
                write(root.path(), &path, TRACES[5].1);
            }
            if let Err(problem) = read_folder(root.path(), &layout, &ToolMap::default()) {
                prop_assert!(!problem.to_string().is_empty());
            }
        }
    }

    #[test]
    fn no_text_breaks_the_rules_for_tools(
        lines in prop::collection::vec(
            prop::sample::select(vec![
                "[tools]", "[h]", "[\"h\"]", "[[h]]", "bash = \"shell\"", "x = \"edit\"",
                "x = \"read\"", "\"a*\" = \"ignore\"", "x = 1", "x = {}", "x = { by = \"command\" }",
                "x = { argument = \"a\", b = \"read\", other = \"edit\" }", "x = [[1e999]]", "=",
                "x = \"\"\"", "\u{0}", "a.b.c = \"run\"",
            ]),
            0..6,
        ),
        any in ".{0,20}",
    ) {
        for text in [lines.join("\n"), any] {
            if let Err(problem) = text.parse::<ToolMap>() {
                prop_assert!(!problem.to_string().is_empty());
            }
        }
    }
}

/// The calls of one run, whose program says as many things about itself, but not its name.
fn calls_of_one_program(n: usize) -> String {
    let trace = "1".repeat(32);
    let call = |id| {
        format!(
            "{{\"traceId\": \"{trace}\", \"spanId\": \"{id:016x}\", \"name\": \"ai.toolCall\", \
             \"startTimeUnixNano\": 1}}"
        )
    };
    let calls: Vec<String> = (1..=n).map(call).collect();
    format!(
        "{{\"resourceSpans\": [{{\"resource\": {{\"attributes\": [{}{{}}]}}, \"scopeSpans\": \
         [{{\"spans\": [{}]}}]}}]}}",
        "{\"key\": \"a\"},".repeat(n),
        calls.join(", ")
    )
}

#[test]
fn large_files_are_read_quickly() {
    let texts = |n: usize| {
        [
            "[".repeat(n),
            "{\"a\":".repeat(n),
            "[".repeat(n) + &"]".repeat(n),
            format!("[{}1]", "0,".repeat(n)),
            format!("[{}1]", "1e999,".repeat(n)),
            "9".repeat(n),
            "NaN".repeat(n),
            "N".repeat(n),
            "-".repeat(n),
            "\"\\ud83d".repeat(n),
            "\n".repeat(n),
            "{}\n".repeat(n),
            format!("{OWN}{}", "{\n".repeat(n)),
            format!(
                "{{\"messages\": [{}1]}}",
                "{\"role\": \"assistant\"},".repeat(n)
            ),
            format!("{{\"messages\": \"{}\"}}", "```bash\\n".repeat(n)),
            "\u{0}".repeat(n),
            "{\"resourceSpans\": []}\n".repeat(n),
            format!("{{\"resourceSpans\": [{}{{}}]}}", "{},".repeat(n)),
            calls_of_one_program(n / 4),
        ]
    };
    let folder = |text: &String| {
        let root = TempDir::new().unwrap();
        for name in ["h/a/t.json", "h/b/t.json", "runs.jsonl"] {
            write(root.path(), name, text);
        }
        root
    };
    for (few, many) in texts(6_250).iter().zip(&texts(100_000)) {
        let start: String = few.chars().take(30).collect();
        assert_no_square(&format!("{start:?}"), &folder(few), &folder(many), |root| {
            import(root.path(), "{harness}/{agent}/{task}.json");
        });
    }
}

/// The parser of TOML stops at deep nesting instead of running out of memory.
#[test]
fn deep_rules_for_tools_are_refused() {
    for text in [
        "x = ".to_owned() + &"[".repeat(100_000),
        format!("x = {}", "{a=".repeat(50_000)),
    ] {
        assert!(text.parse::<ToolMap>().is_err());
    }
}
