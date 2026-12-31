//! What an import makes of a folder with exports, and what it says about them.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use halbrand_traces::{
    describe, plan_study, read_folder, Found, Import, ImportError, ToolMap, CUTOFFS,
};
use serde_json::{json, Value};
use tempfile::TempDir;

use crate::build::{agent, call, export, in_trace, named, span, with, written_by};

const TOOLS: &str = "[\"*\"]\nread_file = \"read\"\nshell = { shell = \"command\" }";
const BY_TASK: &str = "{harness}/{agent}/{task}.jsonl";
const BY_FOLDER: &str = "{harness}/{agent}/{task}/*.jsonl";

fn write(root: &TempDir, name: &str, content: impl AsRef<[u8]>) {
    let path = root.path().join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn read(root: &Path, layout: &str) -> Result<Found, ImportError> {
    let tools: ToolMap = TOOLS.parse().unwrap();
    read_folder(root, &layout.parse().unwrap(), &tools)
}

fn plan(root: &TempDir, layout: &str) -> Result<Import, ImportError> {
    let found = read(root.path(), layout)?;
    plan_study(&found, &BTreeSet::new(), &CUTOFFS)
}

fn problem(root: &TempDir, layout: &str) -> String {
    plan(root, layout).unwrap_err().to_string()
}

/// One agent that reads a file as often as this, one time after the other.
fn run(calls: u64) -> Vec<Value> {
    let calls = (2..calls + 2).map(|id| call(id, 1, (id, id + 1), "read_file", arguments()));
    calls.chain([agent(1, 0, (0, 50))]).collect()
}

fn arguments() -> Value {
    json!({"gen_ai.tool.call.arguments": {"path": "a"}})
}

/// A study of two agents, the first of which has these files.
fn study(files: &[(&str, String)]) -> TempDir {
    let root = TempDir::new().unwrap();
    for (name, text) in files {
        write(&root, name, text);
    }
    write(&root, "h/b/t.jsonl", export(&run(3)));
    root
}

/// How many steps each run has.
fn steps(found: &Found) -> Vec<usize> {
    let runs = found.runs.iter().map(|run| run.trace.as_ref().unwrap());
    runs.map(|actions| actions.tools.len()).collect()
}

fn is_about_rules(note: &str) -> bool {
    note.starts_with("Your own rules say")
}

/// What the report says about the first agent, besides what it says about every such study.
fn remarks(files: &[(&str, String)]) -> Vec<String> {
    let mut report = plan(&study(files), BY_TASK).unwrap().report;
    report.warnings.extend(
        report
            .notes
            .into_iter()
            .filter(|note| !is_about_rules(note)),
    );
    report.warnings
}

#[test]
fn a_study_from_complete_exports_says_nothing_special() {
    assert_eq!(remarks(&[("h/a/t.jsonl", export(&run(2)))]), [""; 0]);
}

#[test]
fn names_that_the_layout_leaves_out_are_asked_for_with_what_the_file_says() {
    let root = TempDir::new().unwrap();
    let mut spans = run(1);
    let model = json!({"gen_ai.operation.name": "chat", "gen_ai.request.model": "m".repeat(70),
        "gen_ai.conversation.id": "c".repeat(70)});
    spans.push(span(9, 1, "chat m", (1, 2), model));
    write(&root, "traces.jsonl", written_by("l", &spans));
    let holds = format!(
        "gen_ai.agent.name 'coder', service.name 'app', gen_ai.conversation.id '{}...' and the \
         model '{}...'",
        "c".repeat(60),
        "m".repeat(60)
    );
    assert_eq!(
        problem(&root, "*.jsonl"),
        format!(
            "the layout must say where {{harness}}, {{agent}} and {{task}} is in the path, \
             because traces.jsonl does not say it. It holds {holds}. If some of these are the \
             names, put them into the path of the file"
        )
    );
    // The same if the file does not fit the layout at all.
    let asked = problem(&root, BY_TASK);
    let end = format!("traces.jsonl holds {holds}, some of which can be these names");
    assert!(
        asked.contains("Say in the layout (--layout on the command line) where the path names"),
        "{asked}"
    );
    assert!(asked.ends_with(&end), "{asked}");
    // Files that nothing tells apart are not read as one, so a damaged one changes nothing.
    write(&root, "z.jsonl", "{\"resourceSpans\": [\n{");
    assert!(problem(&root, "*.jsonl").contains(&holds));
    fs::remove_file(root.path().join("z.jsonl")).unwrap();
    // The agent is asked for too, although the file names a model.
    write(&root, "h/t.jsonl", export(&run(1)));
    let asked = problem(&root, "{harness}/{task}.jsonl");
    assert!(asked.contains("where {agent} is"), "{asked}");
    assert!(
        asked.contains("It holds gen_ai.agent.name 'coder'. If"),
        "{asked}"
    );
    // What it says is one visible line, whatever the trace holds.
    let odd = [
        named(1, 0, (0, 9), "a\n\u{202e}b"),
        call(2, 1, (1, 2), "read_file", arguments()),
    ];
    write(&root, "h/t.jsonl", export(&odd));
    let asked = problem(&root, "{harness}/{task}.jsonl");
    assert!(
        asked.contains(r"It holds gen_ai.agent.name 'a\n\u{202e}b'. If"),
        "{asked}"
    );
}

#[test]
fn an_export_that_was_split_into_files_is_read_as_a_whole() {
    let root = TempDir::new().unwrap();
    let mut spans = run(4);
    let last = spans.split_off(3);
    // The agent stands in the last file, and the calls in the wrong order before it.
    write(&root, "h/a/t/1.jsonl", export(&last));
    write(
        &root,
        "h/a/t/2.jsonl",
        format!("{}\n{}\n", export(&spans[2..]), export(&spans[..2])),
    );
    write(
        &root,
        "h/a/t/metrics.jsonl",
        "{\"resourceMetrics\": []}\n{\"resourceMetrics\": []}\n",
    );
    let pretty: Value = serde_json::from_str(&export(&run(2))).unwrap();
    write(
        &root,
        "h/b/t/1.jsonl",
        serde_json::to_string_pretty(&pretty).unwrap(),
    );
    let import = plan(&root, BY_FOLDER).unwrap();
    let steps: Vec<usize> = import.trials.iter().map(|t| t.actions.len()).collect();
    assert_eq!(steps, [4, 2]);
    assert_eq!(import.report.warnings, [""; 0]);
    assert_eq!(
        import.report.notes[..1],
        ["Lines with logs or metrics of OpenTelemetry that were skipped: 2."]
    );
    // Without their agent, the calls of one of these files would belong to nobody.
    let found = read(root.path(), "{harness}/{agent}/t/{task}.jsonl").unwrap();
    let steps = found.runs.iter().map(|run| run.trace.as_ref().ok());
    let steps: Vec<_> = steps.map(|run| run.map(|a| a.tools.len())).collect();
    assert_eq!(steps, [Some(1), None, None, Some(2)]);

    // Nothing was written to the last file yet, or to the first one.
    for name in ["h/a/t/3.jsonl", "h/a/t/0.jsonl", "h/b/t/2.jsonl"] {
        write(&root, name, "");
        let import = plan(&root, BY_FOLDER).unwrap();
        let steps: Vec<usize> = import.trials.iter().map(|t| t.actions.len()).collect();
        assert_eq!(steps, [4, 2], "{name}");
        assert_eq!(import.report.unreadable, []);
        // Both runs are split at the end, and neither is a copy of the other.
        assert_eq!(import.report.warnings, [""; 0], "{name}");
    }

    fs::remove_file(root.path().join("h/a/t/metrics.jsonl")).unwrap();
    write(&root, "h/a/t/2.jsonl", "{\"resourceSpans\": [\n{");
    let found = read(root.path(), BY_FOLDER).unwrap();
    assert_eq!(
        found.runs[0].trace.as_ref().unwrap_err(),
        "its part h/a/t/2.jsonl cannot be read: line 1 is not valid JSON"
    );
}

#[test]
fn a_session_that_mentions_an_export_is_no_export() {
    let session = |id: &str| {
        let input = json!({"file_path": "a.json", "content": {"resourceSpans": []}});
        let used = json!({"type": "tool_use", "id": id, "name": "Write", "input": input});
        let message = json!({"role": "assistant", "content": [used]});
        json!({"type": "assistant", "sessionId": id, "uuid": id, "message": message}).to_string()
    };
    let root = TempDir::new().unwrap();
    write(&root, "h/a/t/1.jsonl", session("x"));
    write(&root, "h/a/t/2.jsonl", session("y"));
    write(&root, "h/b/t/1.jsonl", session("z"));
    let refused = problem(&root, BY_FOLDER);
    assert!(
        refused.contains("there are two runs of t by a in h"),
        "{refused}"
    );
    let found = read(root.path(), "{harness}/{agent}/{task}/{run}.jsonl").unwrap();
    assert_eq!(steps(&found), [1, 1, 1]);
}

#[test]
fn parts_of_an_export_without_a_run_are_unreadable() {
    let root = TempDir::new().unwrap();
    write(&root, "h/a/t/1.jsonl", "{\"resourceSpans\": []}");
    write(&root, "h/a/t/2.jsonl", "{\"resourceLogs\": []}");
    // The key can stand on a line of its own.
    write(&root, "h/a/u/1.jsonl", "{\n \"resourceSpans\": [\n {}]}");
    write(&root, "h/a/u/2.jsonl", "{}\n{\"resourceMetrics\": []}");
    // Nothing writes such lists, but no file may vanish without a word.
    for name in ["h/a/v/1.jsonl", "h/a/v/2.jsonl"] {
        write(&root, name, "[[{\"resourceSpans\": []}]]");
    }
    write(&root, "h/b/t/1.jsonl", export(&run(1)));
    let found = read(root.path(), BY_FOLDER).unwrap();
    assert_eq!(found.runs.len(), 4);
    for run in &found.runs[..3] {
        let reason = run.trace.as_ref().unwrap_err();
        assert!(
            reason.starts_with("an OpenTelemetry file without spans cannot be read"),
            "{reason}"
        );
    }
}

#[test]
fn a_packed_part_of_an_export_is_named() {
    for packed in ["1", "2"] {
        let root = TempDir::new().unwrap();
        for name in ["h/a/t/1.jsonl", "h/a/t/2.jsonl", "h/b/t/1.jsonl"] {
            write(&root, name, export(&run(1)));
        }
        let packed = format!("h/a/t/{packed}.jsonl");
        write(&root, &packed, b"\x1F\x8B\x08");
        let found = read(root.path(), BY_FOLDER).unwrap();
        assert_eq!(found.runs.len(), 2);
        assert_eq!(
            found.runs[0].trace.as_ref().unwrap_err(),
            &format!("its part {packed} cannot be read: it is packed. Unpack it first")
        );
    }
}

#[test]
fn a_part_with_a_damaged_start_is_named_beside_the_second_run() {
    let good = export(&run(1));
    for (first, second, damaged, reason) in [
        (&good[4..], &good[..], "1", "not valid JSON"),
        (&good, &good[4..], "2", "not valid JSON"),
        (
            &good,
            &format!("some text\n{good}"),
            "2",
            "line 1 is not valid JSON",
        ),
    ] {
        let root = TempDir::new().unwrap();
        write(&root, "h/a/t/1.jsonl", first);
        write(&root, "h/a/t/2.jsonl", second);
        let refused = problem(&root, BY_FOLDER);
        let expected = format!(
            "h/a/t/2.jsonl is the second. If they are repeats, say with {{run}} in the layout \
             where the path numbers them. But h/a/t/{damaged}.jsonl cannot be read, so it may be \
             no run of its own: {reason}"
        );
        assert!(refused.ends_with(&expected), "{refused}");
    }
}

#[test]
fn a_part_can_be_a_list_or_text_in_utf_16() {
    let root = TempDir::new().unwrap();
    let spans = run(3);
    let list = format!("[\n{},\n{}]", export(&spans[..1]), export(&spans[1..2]));
    write(&root, "h/a/t/1.jsonl", list);
    let rest = format!("\u{feff}{}", export(&spans[2..]));
    let rest: Vec<u8> = rest.encode_utf16().flat_map(u16::to_le_bytes).collect();
    write(&root, "h/a/t/2.jsonl", rest);
    let found = read(root.path(), BY_FOLDER).unwrap();
    assert_eq!(steps(&found), [3]);
}

#[cfg(unix)]
#[test]
fn a_part_that_cannot_be_opened_is_named() {
    let root = TempDir::new().unwrap();
    write(&root, "h/a/t/1.jsonl", export(&run(1)));
    write(&root, "h/b/t/1.jsonl", export(&run(1)));
    std::os::unix::fs::symlink("nowhere", root.path().join("h/a/t/2.jsonl")).unwrap();
    let found = read(root.path(), BY_FOLDER).unwrap();
    assert_eq!(found.runs.len(), 2);
    assert_eq!(
        found.runs[0].trace.as_ref().unwrap_err(),
        "its part h/a/t/2.jsonl cannot be read: the file could not be opened (No such file or \
         directory)"
    );
}

/// Each part alone would be small enough. On a Mac and on Linux, the empty rest takes no space.
#[cfg(unix)]
#[test]
fn the_parts_of_an_export_have_the_limit_of_one_file() {
    let root = TempDir::new().unwrap();
    write(&root, "h/b/t/1.jsonl", export(&run(1)));
    for part in ["h/a/t/1.jsonl", "h/a/t/2.jsonl"] {
        write(&root, part, export(&run(1)));
        let mut file = fs::OpenOptions::new();
        let file = file.write(true).open(root.path().join(part)).unwrap();
        file.set_len(300 << 20).unwrap();
    }
    let found = read(root.path(), BY_FOLDER).unwrap();
    let refused = found.runs[0].trace.as_ref().unwrap_err();
    let reason = "it holds more in one piece than can be read at once";
    assert!(refused.starts_with(reason), "{refused}");
}

#[cfg(unix)]
#[test]
fn a_link_to_any_part_is_no_trace_outside_the_layout() {
    let root = TempDir::new().unwrap();
    let spans = run(2);
    write(&root, "h/a/t/1.jsonl", export(&spans[..1]));
    write(&root, "h/a/t/2.jsonl", export(&spans[1..]));
    std::os::unix::fs::symlink("h/a/t/2.jsonl", root.path().join("last.jsonl")).unwrap();
    let found = read(root.path(), BY_FOLDER).unwrap();
    assert_eq!(found.runs.len(), 1);
    assert_eq!(found.outside.traces, [""; 0]);
}

#[cfg(unix)]
#[test]
fn a_run_with_a_part_of_its_own_is_no_link() {
    let root = TempDir::new().unwrap();
    let mut spans = run(3);
    spans.rotate_right(1);
    write(&root, "h/a/t/1.jsonl", export(&spans[..2]));
    write(&root, "h/a/t/2.jsonl", export(&spans[2..]));
    write(&root, "h/b/t/1.jsonl", export(&run(5)));
    let other = run(4).into_iter().map(|span| in_trace(span, 2));
    let other = export(&Vec::from_iter(other));
    let link = |target: &str, name: &str| {
        let name = root.path().join(name);
        fs::create_dir_all(name.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(root.path().join(target), name).unwrap();
    };
    // Only the first part is a link, and then only the last one.
    link("h/a/t/1.jsonl", "h/a/first/1.jsonl");
    write(&root, "h/a/first/2.jsonl", &other);
    write(&root, "h/a/last/1.jsonl", &other);
    link("h/b/t/1.jsonl", "h/a/last/2.jsonl");
    // All of them are.
    link("h/a/t", "h/a/copy");
    link("h/b/t/1.jsonl", "h/a/single/1.jsonl");
    let found = read(root.path(), BY_FOLDER).unwrap();
    assert_eq!(found.linked, ["h/a/copy/1.jsonl", "h/a/single/1.jsonl"]);
    let tasks: Vec<_> = found
        .runs
        .iter()
        .map(|run| (&*run.agent, &*run.task))
        .collect();
    assert_eq!(
        tasks,
        [
            ("a", "first"),
            ("a", "first"),
            ("a", "last"),
            ("a", "last"),
            ("a", "t"),
            ("b", "t")
        ]
    );
    assert_eq!(steps(&found), [1, 4, 4, 5, 3, 5]);
}

#[test]
fn exports_outside_the_layout_are_named_if_they_can_hold_runs() {
    let root = study(&[("h/a/t.jsonl", export(&run(1)))]);
    let console = json!({"name": "x", "context": {"trace_id": "0x1"}, "start_time": "1"});
    let of_helper = json!({"tool_name": "Read", "agent_id": "1"});
    let of_helper = span(2, 0, "claude_code.tool", (1, 2), of_helper);
    let of_server = span(1, 0, "GET /", (1, 2), json!({}));
    for (name, text) in [
        ("logs.jsonl", "{\"resourceLogs\": []}\n".repeat(2)),
        ("metrics.jsonl", "{\"resourceMetrics\": []}".to_owned()),
        ("run.txt", export(&run(1))),
        ("helper.jsonl", export(&[of_helper])),
        ("console.json", format!("{console:#}\n{console:#}")),
        ("server.jsonl", export(&[of_server])),
        ("idle.jsonl", export(&[agent(1, 0, (0, 1))])),
    ] {
        write(&root, name, text);
    }
    let outside = read(root.path(), BY_TASK).unwrap();
    assert_eq!(outside.ignored, ["logs.jsonl", "metrics.jsonl"]);
    let outside = outside.outside;
    assert_eq!(outside.traces, ["run.txt"]);
    let damaged = outside.damaged.iter().map(|(name, _)| name);
    assert_eq!(
        Vec::from_iter(damaged),
        ["console.json", "helper.jsonl", "idle.jsonl", "server.jsonl"]
    );
}

#[test]
fn a_warning_about_some_agents_is_only_repeated_for_these() {
    let root = TempDir::new().unwrap();
    let invalid = json!({"pydantic_ai.tool.failure_stage": "validation"});
    let open = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 4), "read_file", json!({})),
        with(
            call(3, 1, (2, 3), "read_file", arguments()),
            "endTimeUnixNano",
            "0",
        ),
        call(4, 1, (5, 6), "read_file", invalid),
        call(5, 0, (10, 11), "shell", arguments()),
        span(6, 1, "x", (5, 6), json!({"gen_ai.operation.name": "do"})),
    ];
    let session = json!({"gen_ai.operation.name": "invoke_agent", "session.id": "s"});
    let part = |trace| {
        let spans = [
            span(1, 0, "invoke_agent", (trace, 9), session.clone()),
            call(2, 1, (trace, 9), "read_file", arguments()),
        ];
        written_by("one", &spans.map(|span| in_trace(span, trace)))
    };
    let without_agent = [
        call(2, 0, (1, 2), "read_file", arguments()),
        span(3, 0, "x", (0, 1), json!({"gen_ai.operation.name": "chat"})),
    ];
    write(&root, "h/bare/t.jsonl", written_by("one", &without_agent));
    write(&root, "h/calm/t.jsonl", written_by("one", &run(1)));
    write(&root, "h/open/t.jsonl", written_by("other", &open));
    write(&root, "h/parts/t.jsonl", [part(1), part(2)].join("\n"));
    let found = read(root.path(), BY_TASK).unwrap();
    let about = |agents: &[&str]| {
        let mut found = found.clone();
        found.runs.retain(|run| agents.contains(&&*run.agent));
        describe(&found).unwrap()
    };
    let agents = ["bare", "calm", "open", "parts"];
    let all = about(&agents);
    for (chosen, count) in [
        (&agents[1..2], 0),
        // How the run ended, and that no span says what belongs to it.
        (&agents[..2], 2),
        // The end that is missing, and one for each of the other five.
        (&agents[2..3], 6),
        // Two libraries as well.
        (&agents[1..3], 7),
        // The file with several runs.
        (&agents[3..], 1),
        (&agents[..], 10),
    ] {
        let warnings = all.warnings_about(|cell| chosen.contains(&&*cell.agent));
        assert_eq!(warnings.len(), count, "{chosen:?}: {warnings:#?}");
        assert_eq!(warnings, about(chosen).warnings, "{chosen:?}");
    }
}

#[test]
fn an_empty_file_is_left_out_only_beside_an_export() {
    let root = TempDir::new().unwrap();
    write(&root, "h/a/t/1.jsonl", "");
    write(&root, "h/a/t/2.jsonl", "");
    write(&root, "h/a/u/1.jsonl", export(&run(1)));
    let refused = problem(&root, BY_FOLDER);
    assert!(
        refused.contains("there are two runs of t by a in h"),
        "{refused}"
    );
    fs::remove_file(root.path().join("h/a/t/2.jsonl")).unwrap();
    let found = read(root.path(), BY_FOLDER).unwrap();
    let is_read: Vec<bool> = found.runs.iter().map(|run| run.trace.is_ok()).collect();
    assert_eq!(is_read, [false, true]);
}

#[test]
fn only_exports_with_the_same_names_are_read_together() {
    let root = TempDir::new().unwrap();
    write(&root, "h/a/t/1.jsonl", export(&run(1)));
    write(
        &root,
        "h/a/t/other.jsonl",
        "{\"role\": \"assistant\"}\n{\"role\": \"user\"}",
    );
    write(&root, "h/a/u/1.jsonl", export(&run(2)));
    let refused = problem(&root, BY_FOLDER);
    assert!(
        refused.contains("there are two runs of t by a in h"),
        "{refused}"
    );
    fs::remove_file(root.path().join("h/a/t/other.jsonl")).unwrap();
    let found = read(root.path(), BY_FOLDER).unwrap();
    assert_eq!(found.runs.len(), 2);
}

#[test]
fn the_runs_of_one_file_are_repeats() {
    let root = TempDir::new().unwrap();
    let conversation = |trace: u64, id: &str| {
        let more = json!({"gen_ai.operation.name": "invoke_agent", "session.id": id});
        let times = (trace * 10, trace * 10 + 5);
        let top = span(1, 0, "invoke_agent", times, more);
        let calls = [top, call(2, 1, times, "read_file", arguments())];
        export(&calls.map(|span| in_trace(span, trace)))
    };
    write(
        &root,
        "h/a/t.jsonl",
        [conversation(1, "x"), conversation(2, "y")].join("\n"),
    );
    write(&root, "h/b/t.jsonl", conversation(3, "z"));
    let import = plan(&root, BY_TASK).unwrap();
    let ids: Vec<&str> = import.trials.iter().map(|t| &*t.trial_id).collect();
    assert_eq!(ids, ["t/h/a", "t/h/a/2", "t/h/b"]);
    let several =
        "OpenTelemetry files with several runs: 1, for example h/a/t.jsonl. Each topmost \
                   span of an agent is a run, or each conversation without one, and the runs of a \
                   file count as repeats of the task that its path names.";
    assert_eq!(import.report.warnings, [several]);

    write(
        &root,
        "h/a/t.jsonl",
        [conversation(1, "x"), conversation(2, "x")].join("\n"),
    );
    let warnings = plan(&root, BY_TASK).unwrap().report.warnings;
    let parts = " In 1 of these files, runs belong to the same conversation, so they may be parts \
                 of one run.";
    assert_eq!(warnings, [format!("{several}{parts}")]);
    // The same conversation in two files does not make either of them one of these.
    write(
        &root,
        "h/a/u.jsonl",
        [conversation(4, "x"), conversation(5, "y")].join("\n"),
    );
    let warnings = plan(&root, BY_TASK).unwrap().report.warnings;
    let of_two = several.replace("runs: 1", "runs: 2");
    assert_eq!(warnings, [format!("{of_two}{parts}")]);
    fs::remove_file(root.path().join("h/a/u.jsonl")).unwrap();

    // The path can number the files as well.
    fs::rename(root.path().join("h/a"), root.path().join("h/a-1")).unwrap();
    let found = read(root.path(), "{harness}/{agent}-{run}/{task}.jsonl").unwrap();
    let repeats: Vec<_> = found.runs.iter().map(|run| run.repeat.as_deref()).collect();
    assert_eq!(repeats, [Some("1"), Some("1/2")]);
}

#[test]
fn what_the_spans_leave_open_is_in_the_report() {
    let with_calls = |calls: &[Value]| {
        let spans = [&[agent(1, 0, (0, 50))], calls].concat();
        remarks(&[("h/a/t.jsonl", export(&spans))])
    };
    let read_file = |id, times| call(id, 1, times, "read_file", arguments());
    let bare = call(2, 1, (1, 2), "read_file", json!({}));
    assert_eq!(
        with_calls(&[bare, read_file(3, (3, 4))]),
        [
            "Some tool calls in OpenTelemetry traces have no arguments that can be read: 1 of 5 in \
             h. Only the name of the tool says what these did. Many programs record arguments only \
             if a setting says so."
        ]
    );
    assert_eq!(
        with_calls(&[read_file(2, (1, 4)), read_file(3, (2, 3)), read_file(4, (5, 6))]),
        [
            "Some tool calls in OpenTelemetry traces ran at the same time as another one: 2 of 6 in \
             h. They count in the order in which they started, which may not be the order in which \
             the agent asked for them."
        ]
    );
    let nested = with(read_file(3, (2, 3)), "parentSpanId", "0000000000000002");
    let nested = with_calls(&[read_file(2, (1, 5)), nested]);
    // It is the same call once more, because it has the same name.
    assert_eq!(nested, [""; 0]);
    let invalid = json!({"pydantic_ai.tool.failure_stage": "validation"});
    assert_eq!(
        with_calls(&[
            read_file(2, (1, 2)),
            call(3, 1, (3, 4), "read_file", invalid)
        ]),
        [
            "Tool calls that the agent asked for but that never ran, because their arguments were \
             not valid: 1. They do not count as steps."
        ]
    );
    let of_nobody = with(read_file(3, (60, 61)), "parentSpanId", "");
    assert_eq!(
        with_calls(&[read_file(2, (1, 2)), of_nobody]),
        [
            "Tool calls in OpenTelemetry traces that stand below no agent: 1. They are left out. A \
             server or a gateway of MCP writes such calls if its spans are not linked to those of \
             the agent. A run that can have made one of them is not used."
        ]
    );
    let chat = json!({"gen_ai.operation.name": "chat"});
    let question = [
        with(span(1, 0, "POST", (0, 9), json!({})), "kind", 2),
        span(2, 1, "chat", (1, 2), chat),
    ];
    let questions = [2, 3].map(|trace| question.clone().map(|span| in_trace(span, trace)));
    assert_eq!(
        with_calls(&[&[read_file(2, (1, 2))], &questions.concat()[..]].concat()),
        [
            "OpenTelemetry traces, or parts of them, that are no runs because they hold \
             neither the span of an agent nor the call of a tool: 2. That can be a question that a \
             gateway passed on, the search for a title, or a run that ended before its first call."
        ]
    );
    let odd = |id, name: &str| span(id, 1, "x", (3, 4), json!({"gen_ai.operation.name": name}));
    assert_eq!(
        with_calls(&[read_file(2, (1, 2)), odd(3, "use_tool"), odd(4, "do"), odd(5, "do")]),
        [
            "Halbrand does not know these values of gen_ai.operation.name: do and use_tool. If one \
             of them is the call of a tool, that call is missing in the study. Please report it."
        ]
    );
    let hidden = with_calls(&[
        read_file(2, (1, 2)),
        odd(3, "use my tool"),
        odd(4, "\u{5de5}"),
    ]);
    let start =
        "Halbrand does not know these values of gen_ai.operation.name: one that is no plain \
                 name. If";
    assert!(hidden[0].starts_with(start), "{hidden:?}");
    let many = (0..30_000).map(|id| odd(id + 3, &format!("do{id:05}")));
    let many = with_calls(&Vec::from_iter(many.chain([read_file(2, (1, 2))])));
    let first = "gen_ai.operation.name: do00000, do00001, do00002, do00003, do00004 and 29995 more";
    assert!(many[0].contains(first), "{many:?}");
    assert!(many.iter().all(|warning| warning.len() < 1000));
}

#[test]
fn calls_of_subagents_are_in_a_warning_that_compares_the_harnesses() {
    let helper = |id, parent| {
        [
            agent(id, parent, (1, 2)),
            call(id + 1, id, (1, 2), "read_file", arguments()),
        ]
    };
    let helped = [&run(2)[..], &helper(10, 2), &helper(20, 3)].concat();
    // This agent only asked a model itself, so its run failed. It still lost a call.
    let question = json!({"gen_ai.operation.name": "chat"});
    let idle = [
        &[agent(1, 0, (0, 9)), span(7, 1, "x", (0, 1), question)],
        &helper(10, 1)[..],
    ];
    let idle = idle.concat();
    let root = study(&[
        ("h/a/t.jsonl", export(&helped)),
        ("h/a/u.jsonl", export(&idle)),
    ]);
    for path in ["i/a/t.jsonl", "i/b/t.jsonl"] {
        write(&root, path, export(&run(2)));
    }
    let report = plan(&root, BY_TASK).unwrap().report;
    let left_out = |shares: &str| {
        format!(
            "Tool calls in OpenTelemetry traces that a subagent made or that stand inside another \
             tool call are left out, and only the outermost call counts: {shares}. If one harness \
             loses more of its calls than another, the two can look different although the agents \
             did the same."
        )
    };
    assert!(report.warnings.contains(&left_out("3 of 8 in h")));
    write(&root, "i/a/t.jsonl", export(&helped));
    let report = plan(&root, BY_TASK).unwrap().report;
    let of_both = left_out("3 of 8 in h, 2 of 6 in i");
    assert!(report.warnings.contains(&of_both));
}

#[test]
fn calls_beside_agents_are_in_the_report_if_the_first_run_failed() {
    let spans = [
        span(1, 0, "task", (0, 50), json!({})),
        named(2, 1, (1, 5), "planner"),
        call(3, 1, (10, 11), "shell", arguments()),
        call(4, 1, (12, 13), "shell", arguments()),
        named(5, 1, (20, 30), "writer"),
        call(6, 5, (21, 22), "read_file", arguments()),
    ];
    let root = study(&[("h/a/t.jsonl", export(&spans))]);
    let report = plan(&root, BY_TASK).unwrap().report;
    let reasons: Vec<_> = report.unreadable.iter().map(|run| &run.reason).collect();
    assert_eq!(
        reasons,
        [
            "it holds no tool call of the agent itself, only 2 outside of any agent. These do not \
             count. A run needs the span of its agent (invoke_agent), or a question to a model \
             beside its calls"
        ]
    );
    let outside = "Tool calls in OpenTelemetry traces that stand below no agent: 2. They are left";
    let warnings = report.warnings.iter();
    let warnings = warnings.filter(|warning| warning.starts_with(outside));
    assert_eq!(warnings.count(), 1);
}

#[test]
fn unknown_operations_are_in_the_report_if_the_first_run_failed() {
    let odd = span(
        1,
        0,
        "x",
        (0, 1),
        json!({"gen_ai.operation.name": "use_tool"}),
    );
    let good = run(1).into_iter().map(|span| in_trace(span, 2));
    let spans: Vec<Value> = [odd].into_iter().chain(good).collect();
    let warnings = remarks(&[("h/a/t.jsonl", export(&spans))]);
    let start = "Halbrand does not know these values of gen_ai.operation.name: use_tool.";
    assert!(
        warnings.iter().any(|text| text.starts_with(start)),
        "{warnings:?}"
    );
}

#[test]
fn an_agent_that_ended_with_an_unknown_error_is_in_the_report() {
    let failed = with(agent(1, 0, (0, 50)), "status", json!({"code": 2}));
    let calls = call(2, 1, (1, 2), "read_file", arguments());
    assert_eq!(
        remarks(&[("h/a/t.jsonl", export(&[failed, calls]))]),
        [
            "Some traces do not say how their run ended, so all of these runs count as complete: 1 \
             in h. Take out those that the machine or the model's service cut short."
        ]
    );
}

#[test]
fn one_section_of_a_tools_file_holds_for_all_spans() {
    let root = TempDir::new().unwrap();
    let claude = |id, tool: &str| {
        let fields = json!({"tool_name": tool, "file_path": "a"});
        span(id, 1, "claude_code.tool", (id, id), fields)
    };
    let top = agent(1, 0, (0, 9));
    write(
        &root,
        "my/a/t.jsonl",
        export(&[top.clone(), claude(2, "Read"), claude(3, "buy")]),
    );
    write(
        &root,
        "my/b/t.jsonl",
        export(&[top, call(2, 1, (1, 2), "buy", arguments())]),
    );
    let actions = |tools: &str| {
        let tools: ToolMap = tools.parse().unwrap();
        let found = read_folder(root.path(), &BY_TASK.parse().unwrap(), &tools).unwrap();
        let actions = found.runs.iter().map(|run| {
            let shared = &run.trace.as_ref().unwrap().shared;
            shared
                .iter()
                .map(|(_, action)| action.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        });
        let actions: Vec<String> = actions.collect();
        (
            actions.join(", "),
            plan_study(&found, &BTreeSet::new(), &CUTOFFS).is_ok(),
        )
    };
    assert_eq!(actions(""), ("read, ".to_owned(), false));
    assert_eq!(
        actions("[otel]\nbuy = \"run\""),
        ("read run, run".to_owned(), true)
    );
    // The section of the program that wrote the spans counts first, and that of the harness more.
    let both = "[otel]\nbuy = \"run\"\n[claude-code]\nbuy = \"edit\"";
    assert_eq!(actions(both).0, "read edit, run");
    assert_eq!(
        actions(&format!("{both}\n[my]\nbuy = \"test\"")).0,
        "read test, test"
    );
}

#[test]
fn a_run_that_was_cut_short_is_left_out_of_the_warnings() {
    let fields = json!({"gen_ai.operation.name": "invoke_agent",
        "error.type": "openai.RateLimitError"});
    let spans = [
        span(1, 7, "invoke_agent", (0, 0), fields),
        call(2, 1, (1, 2), "read_file", json!({})),
        with(
            call(3, 1, (1, 2), "read_file", json!({})),
            "endTimeUnixNano",
            "0",
        ),
    ];
    let root = study(&[
        ("h/a/t.jsonl", export(&run(1))),
        ("h/a/u.jsonl", export(&spans)),
    ]);
    write(&root, "h/b/u.jsonl", export(&run(2)));
    let report = plan(&root, BY_TASK).unwrap().report;
    assert_eq!(report.warnings, [""; 0]);
    assert_eq!(report.unreadable.len(), 1);
}

#[test]
fn runs_that_may_be_incomplete_are_in_the_report() {
    let bought = |parent| call(2, parent, (1, 2), "read_file", arguments());
    let of = |spans: &[Value]| remarks(&[("h/a/t.jsonl", export(spans))]);
    let start = "Some runs from OpenTelemetry traces may be incomplete, for example h/a/t.jsonl:";
    let open = with(bought(1), "endTimeUnixNano", "0");
    let top = agent(1, 0, (0, 9));
    assert_eq!(
        of(&[top.clone(), open.clone()]),
        [format!("{start} 1 have a call without an end.")]
    );
    let below_lost = with(top, "parentSpanId", "0000000000000007");
    assert_eq!(
        of(&[below_lost, open]),
        [format!(
            "{start} 1 stand below a span that is missing, so nothing shows whether it was a crew \
             that started more agents, 1 have a call without an end."
        )]
    );
    // Nothing says when the run without an agent was over.
    let question = json!({"gen_ai.operation.name": "chat"});
    let warnings = of(&[bought(1), span(1, 0, "x", (0, 9), question)]);
    assert!(warnings[0].starts_with("Some traces do not say how their run ended"));
    assert_eq!(
        warnings[1..],
        [
            "OpenTelemetry traces without the span of an agent: 1, for example h/a/t.jsonl. All \
             tool calls in such a trace count as one run, or as one for each conversation in it. \
             If a trace holds several runs, name their conversations (gen_ai.conversation.id)."
        ]
    );
}

#[test]
fn a_run_that_its_spans_do_not_prove_stays_in_the_study_as_a_failed_one() {
    let open = with(agent(1, 0, (0, 9)), "endTimeUnixNano", "0");
    let spans = [open, call(2, 1, (1, 2), "read_file", arguments())];
    let root = study(&[
        ("h/a/t.jsonl", export(&run(1))),
        ("h/a/u.jsonl", export(&spans)),
    ]);
    write(&root, "h/b/u.jsonl", export(&run(2)));
    let report = plan(&root, BY_TASK).unwrap().report;
    let [unreadable] = &report.unreadable[..] else {
        panic!("{:?}", report.unreadable);
    };
    assert_eq!(
        unreadable.reason,
        "its spans do not show which tool calls the agent made: the span of its agent is missing \
         or has no end, so it was stopped or its last spans were not sent, and calls can be \
         missing. End the program so that all spans are sent, or write a span of the agent \
         (invoke_agent)"
    );
}

#[test]
fn harnesses_that_were_traced_by_different_libraries_are_pointed_out() {
    let warnings = |libraries: [&str; 3]| {
        let root = TempDir::new().unwrap();
        let paths = ["h/a/t.jsonl", "h/b/t.jsonl", "i/a/t.jsonl"];
        for (path, library) in paths.into_iter().zip(libraries) {
            let spans = [run(1), vec![span(9, 1, path, (1, 2), json!({}))]].concat();
            write(&root, path, written_by(library, &spans));
        }
        plan(&root, BY_TASK).unwrap().report.warnings
    };
    assert_eq!(warnings(["x", "x", "x"]), [""; 0]);
    // Nobody knows which one wrote these.
    assert_eq!(warnings(["x", "x", ""]), [""; 0]);
    assert_eq!(
        warnings(["x.y", "x.y", "z"]),
        [
            "The spans of these runs were written by different libraries: x.y (h) and z (i). Each \
             names and nests them in its own way, so a difference may come from the tracing and \
             not from the agents."
        ]
    );
    // Packages of JavaScript have such names, and nothing says that others are a single word.
    for (one, other) in [("@x/langchain", "@y/langchain"), ("my tracer", "my.tracer")] {
        let warnings = warnings([one, one, other]);
        let named = format!("different libraries: {one} (h) and {other} (i).");
        assert!(warnings[0].contains(&named), "{warnings:?}");
    }
}

#[test]
fn only_the_first_of_many_libraries_are_named() {
    let of_one_run = run(7).into_iter().enumerate();
    let of_one_run = of_one_run.map(|(at, span)| written_by(&format!("l{at}"), &[span]));
    let of_others = (1..8).map(|trace| {
        let spans = run(1).into_iter().map(|span| in_trace(span, trace));
        written_by(&format!("m{trace}"), &Vec::from_iter(spans))
    });
    let files = [
        ("h/a/t.jsonl", Vec::from_iter(of_one_run).join("\n")),
        ("h/a/u.jsonl", Vec::from_iter(of_others).join("\n")),
    ];
    let named =
        "l0, l1, l2, l3, l4 and 2 more (h), m1 (h), m2 (h), m3 (h), m4 (h) and 3 more. Each";
    let warnings = remarks(&files);
    assert!(
        warnings.iter().any(|text| text.contains(named)),
        "{warnings:?}"
    );
}

#[test]
fn a_shell_without_its_commands_is_asked_for() {
    let root = TempDir::new().unwrap();
    for agent_name in ["a", "b"] {
        let bash = json!({"tool_name": "Bash", "tool_use_id": "1"});
        let spans = [
            agent(1, 0, (0, 9)),
            span(2, 1, "claude_code.tool", (1, 2), bash),
        ];
        write(
            &root,
            &format!("my-claude/{agent_name}/t.jsonl"),
            export(&spans),
        );
    }
    let asked = problem(&root, BY_TASK);
    let line = "[my-claude]\nBash = \"?\"  # 2 calls in 2 runs; no call has what the rule { shell \
                = \"command\" } asks for";
    assert!(asked.contains(line), "{asked}");
}

#[test]
fn files_in_other_forms_are_failed_runs_that_say_what_to_do() {
    let mut binary = vec![0x0a, 0x9a, 0x01, 0x0a, 0x20, 0x0a, 0x1e, 0x0a, 0x0c];
    binary.extend(b"service.name\x12\x0e\x0a\x0cunknown_name\x12\x10\xff\xfe\x80\x0a");
    let mut prefixed = vec![0, 0, 0, binary.len() as u8];
    prefixed.extend(&binary);
    let root = study(&[("h/a/t.jsonl", export(&run(1)))]);
    write(&root, "h/a/u.jsonl", &binary);
    write(&root, "h/b/u.jsonl", &prefixed);
    write(&root, "h/a/v.jsonl", b"service.name\xff\xfe");
    write(&root, "h/b/v.jsonl", "{\"resourceLogs\": []}");
    let report = plan(&root, BY_TASK).unwrap().report;
    let reasons = report.unreadable.iter();
    let reasons: Vec<_> = reasons.map(|u| (&*u.agent, &*u.reason, u.traces)).collect();
    let is_binary = "OTLP in its binary form cannot be read. Export the spans of OpenTelemetry as \
                     OTLP JSON, for example with the file exporter of the collector";
    let is_empty = "an OpenTelemetry file without spans cannot be read. Export the traces as OTLP \
                    JSON, because logs and metrics do not say what an agent did in which order";
    assert_eq!(
        reasons,
        [
            ("a", is_binary, 1),
            ("a", "it is not text in UTF-8 or UTF-16", 1),
            ("b", is_binary, 1),
            ("b", is_empty, 1),
        ]
    );
}
