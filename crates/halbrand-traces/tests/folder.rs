//! Folders of traces, with everything that goes wrong in real ones.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use halbrand_anor::parse_study_toml;
use halbrand_traces::{
    describe, plan_study, read_folder, read_folder_until, Action, Failure, Found, Import,
    ImportError, Known, Layout, Report, ToolMap, Trial, CUTOFFS,
};
use proptest::prelude::*;
use serde_json::json;
use tempfile::TempDir;

/// A mini-swe-agent trace of some commands.
fn trace_of(commands: &[&str]) -> String {
    let replies = commands
        .iter()
        .map(|command| json!({"role": "assistant", "content": format!("```bash\n{command}\n```")}));
    let replies: Vec<_> = replies.collect();
    let info = json!({"exit_status": "LimitsExceeded"});
    let format = "mini-swe-agent-1";
    json!({"info": info, "messages": replies, "trajectory_format": format}).to_string()
}

fn trace() -> String {
    trace_of(&["ls"])
}

/// The same action in a file that is no copy of another one.
fn numbered(run: &str) -> String {
    trace().replacen('{', &format!("{{\"run\": \"{run}\", "), 1)
}

fn write(root: &Path, name: &str, content: impl AsRef<[u8]>) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// Two agents in two harnesses on two tasks.
fn folder() -> TempDir {
    let root = TempDir::new().unwrap();
    for harness in ["h1", "h2"] {
        for agent in ["a", "b"] {
            for task in ["t1", "t2"] {
                let run = format!("{harness}/{agent}/{task}");
                write(root.path(), &format!("{run}.json"), numbered(&run));
            }
        }
    }
    root
}

fn read(root: &TempDir) -> Result<Found, ImportError> {
    read_folder(root.path(), &Layout::default(), &ToolMap::default())
}

fn plan(root: &TempDir, layout: &str) -> Result<Import, ImportError> {
    let found = read_folder(root.path(), &layout.parse()?, &ToolMap::default())?;
    plan_study(&found, &BTreeSet::new(), &CUTOFFS)
}

fn plan_default(root: &TempDir) -> Import {
    plan(root, "{harness}/{agent}/{task}.json").unwrap()
}

fn problem(result: Result<Import, ImportError>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn every_agent_is_expected_on_every_task_in_each_harness_it_used() {
    let root = folder();
    fs::remove_file(root.path().join("h2/b/t2.json")).unwrap();
    fs::remove_dir_all(root.path().join("h1/b")).unwrap();
    let import = plan_default(&root);
    let failed: Vec<_> = import
        .trials
        .iter()
        .filter(|t| t.failed.is_some())
        .collect();
    assert_eq!(import.trials.len(), 6);
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].trial_id, "t2/h2/b");
    assert_eq!(failed[0].failed, Some(Failure::NoTrace));
}

#[test]
fn hidden_files_are_skipped() {
    let root = folder();
    write(root.path(), "h1/a/._t1.json", b"\x00\x05\x16\x07");
    write(root.path(), ".git/a/t9.json", trace());
    let found = read(&root).unwrap();
    assert_eq!(found.runs.len(), 8);
    assert!(found.ignored.is_empty());
}

#[test]
fn text_can_be_utf_8_with_a_mark_or_utf_16() {
    let root = folder();
    let marked = [b"\xEF\xBB\xBF", trace().as_bytes()].concat();
    let units: Vec<u16> = format!("\u{FEFF}{}", trace()).encode_utf16().collect();
    let little: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    let big: Vec<u8> = units.iter().flat_map(|unit| unit.to_be_bytes()).collect();
    write(root.path(), "h1/a/t1.json", marked);
    write(root.path(), "h1/a/t2.json", &little);
    write(root.path(), "h1/b/t1.json", big);
    write(root.path(), "h1/b/t2.json", &little[..little.len() - 1]);
    write(root.path(), "h2/a/t1.json", b"\xFF{}");
    let found = read(&root).unwrap();
    let failed = found
        .runs
        .iter()
        .filter_map(|run| run.trace.as_ref().err().zip(Some(&run.file)));
    let not_text = &"it is not text in UTF-8 or UTF-16".to_owned();
    assert_eq!(
        failed.collect::<Vec<_>>(),
        [
            (not_text, &"h1/b/t2.json".to_owned()),
            (not_text, &"h2/a/t1.json".to_owned())
        ]
    );
}

#[test]
fn a_deeply_nested_file_is_one_failed_run() {
    let root = folder();
    write(root.path(), "h1/a/t1.json", "[".repeat(200_000));
    let import = plan_default(&root);
    let [unreadable] = &import.report.unreadable[..] else {
        panic!("{:?}", import.report.unreadable)
    };
    assert_eq!(unreadable.reason, "not valid JSON");
    assert_eq!(unreadable.examples, ["h1/a/t1.json"]);
}

#[cfg(unix)]
#[test]
fn links_are_followed_and_broken_ones_count_as_failed_runs() {
    use std::os::unix::fs::symlink;

    let root = folder();
    let elsewhere = TempDir::new().unwrap();
    fs::rename(root.path().join("h1"), elsewhere.path().join("h1")).unwrap();
    symlink(elsewhere.path().join("h1"), root.path().join("h1")).unwrap();
    symlink(root.path(), root.path().join("h2/loop")).unwrap();
    symlink("nowhere", root.path().join("h2/a/t3.json")).unwrap();
    symlink("nowhere", root.path().join("notes")).unwrap();
    let found = read(&root).unwrap();
    assert_eq!(found.runs.len(), 9);
    assert_eq!(found.ignored, ["notes"]);
    let broken = found.runs.iter().find(|run| run.trace.is_err()).unwrap();
    assert_eq!(broken.task, "t3");
    let reason = broken.trace.as_ref().unwrap_err();
    assert!(
        reason.starts_with("the file could not be opened"),
        "{reason}"
    );
}

#[test]
#[cfg(unix)]
fn a_link_to_another_run_is_not_a_second_run() {
    use std::os::unix::fs::symlink;

    let root = folder();
    symlink("h1", root.path().join("a-newer-name-of-h1")).unwrap();
    let found = read(&root).unwrap();
    assert_eq!(found.runs.len(), 8);
    assert!(found.runs.iter().all(|run| run.harness.starts_with('h')));
    let report = plan_default(&root).report;
    let [note] = &report.notes[..] else {
        panic!("one note: {:?}", report.notes)
    };
    assert!(
        note.starts_with("4 files are links to others")
            && note.contains("a-newer-name-of-h1/a/t1.json"),
        "{note}"
    );
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    // A link counts if it is the only one that says which run it is.
    let named = TempDir::new().unwrap();
    for agent in ["a", "b"] {
        let raw = format!("raw/{agent}.txt");
        write(named.path(), &raw, numbered(agent));
        fs::create_dir_all(named.path().join("h").join(agent)).unwrap();
        let link = named.path().join("h").join(agent).join("t.json");
        symlink(named.path().join(raw), link).unwrap();
    }
    let found = read(&named).unwrap();
    assert_eq!((found.runs.len(), found.linked.len()), (2, 0));
}

#[test]
#[cfg(unix)]
fn a_link_to_a_harbor_job_is_not_a_second_run() {
    use std::os::unix::fs::symlink;

    let root = TempDir::new().unwrap();
    let log = include_str!("fixtures/atif_v1.json");
    for (name, model) in [("1", "a"), ("2", "b")] {
        harbor_trial(root.path(), name, model, json!({}));
        let path = format!("job/{name}/agent/trajectory.json");
        write(
            root.path(),
            &path,
            format!("{log}{}", "\n".repeat(name.len())),
        );
    }
    symlink("job", root.path().join("latest")).unwrap();
    let import = plan(&root, "harbor").unwrap();
    assert_eq!(import.trials.len(), 2);
    let notes = import.report.notes.join("\n");
    assert!(notes.contains("2 files are links to others"), "{notes}");
}

#[test]
fn runs_that_failed_in_the_same_way_are_no_copies() {
    let root = folder();
    let cut_short = numbered("same").replace("LimitsExceeded", "RateLimitError");
    for run in ["h1/a/t1", "h1/b/t1"] {
        write(root.path(), &format!("{run}.json"), &cut_short);
    }
    let found = read(&root).unwrap();
    let failed: Vec<_> = found.runs.iter().filter(|run| run.trace.is_err()).collect();
    assert_eq!(failed.len(), 2);
    assert_eq!(failed[0].content_sha256, failed[1].content_sha256);
    let warnings = plan_default(&root).report.warnings.join("\n");
    assert!(!warnings.contains("exactly the same"), "{warnings}");
}

#[test]
fn copies_of_a_trace_are_pointed_out() {
    let root = folder();
    assert!(plan_default(&root).report.warnings.is_empty());
    for run in ["h1/a/t1", "h1/b/t1", "h2/a/t2"] {
        write(root.path(), &format!("{run}.json"), numbered("same"));
    }
    let warnings = plan_default(&root).report.warnings;
    let [warning] = &warnings[..] else {
        panic!("one warning: {warnings:?}")
    };
    assert!(
        warning.starts_with("2 traces hold exactly the same as another one, for example")
            && warning.contains("h1/a/t1.json and h1/b/t1.json"),
        "{warning}"
    );
}

#[test]
fn a_reader_that_nobody_waits_for_stops() {
    let root = folder();
    let stop = std::sync::atomic::AtomicBool::new(true);
    for layout in ["{harness}/{agent}/{task}.json", "harbor"] {
        let layout = layout.parse().unwrap();
        let found = read_folder_until(root.path(), &layout, &ToolMap::default(), &stop);
        assert_eq!(found, Err(ImportError::Stopped));
    }
}

#[test]
fn names_that_only_look_different_stop_the_import() {
    for (other, message) in [
        ("h2/A", "the agents 'A' and 'a' differ only"),
        ("H2 /b", "the harnesses 'H2 ' and 'h2' differ only"),
    ] {
        let root = TempDir::new().unwrap();
        for cell in ["h1/a", "h1/b", "h2/b", other] {
            write(root.path(), &format!("{cell}/t1.json"), trace());
        }
        // Some file systems treat the two names as one.
        if fs::read_dir(root.path()).unwrap().count() + 1 < 3 {
            continue;
        }
        let found = plan(&root, "{harness}/{agent}/{task}.json");
        assert!(problem(found).contains(message));
    }
}

#[test]
fn one_name_can_be_spelled_with_different_characters() {
    let root = TempDir::new().unwrap();
    for cell in ["h1/b\u{e9}t", "h1/x", "h2/be\u{301}t", "h2/x"] {
        write(root.path(), &format!("{cell}/t1.json"), trace());
    }
    let import = plan_default(&root);
    let agents: BTreeSet<_> = import.trials.iter().map(|t| t.agent.as_str()).collect();
    assert_eq!(agents, BTreeSet::from(["b\u{e9}t", "x"]));

    // Two spellings of one task are two runs of it.
    let spellings = ["\u{e9}", "e\u{301}"];
    let root = TempDir::new().unwrap();
    let lines = spellings.map(|task| {
        json!({"harness": "h", "agent": "a", "task": task, "action": "read"}).to_string()
    });
    write(root.path(), "runs.jsonl", lines.join("\n"));
    let refused = problem(plan(&root, "{harness}/{agent}/{task}.json"));
    let expected = "there are two runs of \u{e9} by a in h";
    assert!(refused.starts_with(expected), "{refused}");

    let root = TempDir::new().unwrap();
    for (n, task) in spellings.iter().enumerate() {
        let name = n.to_string();
        harbor_trial(root.path(), &name, "a", json!({"task_name": task}));
        let log = include_str!("fixtures/atif_v1.json");
        write(root.path(), &format!("job/{n}/agent/trajectory.json"), log);
    }
    let found = read_folder(root.path(), &Layout::Harbor, &ToolMap::default()).unwrap();
    let second = Some("2".to_owned());
    assert_eq!(
        repeats(&found, "\u{e9}"),
        [("a".to_owned(), None), ("a".to_owned(), second)]
    );

    // The path, the file and the user's rules can each spell a name in another way.
    let root = TempDir::new().unwrap();
    write(
        root.path(),
        "h/a/e\u{301}.json",
        named("\u{e9}", "example/a"),
    );
    let look = chat("look_at", &json!({}));
    write(root.path(), "e\u{301}/a/t1.json", look);
    let tools = "[\"\u{e9}\"]\nlook_at = \"read\"".parse().unwrap();
    let found = read_folder(root.path(), &Layout::default(), &tools).unwrap();
    let names: Vec<_> = found.runs.iter().map(|r| (&*r.harness, &*r.task)).collect();
    assert_eq!(names, [("\u{e9}", "t1"), ("h", "\u{e9}")]);
    assert!(found.tools().tools.iter().all(|tool| !tool.is_unknown()));
}

#[test]
fn any_agent_name_makes_a_valid_study() {
    let root = TempDir::new().unwrap();
    for agent in ["\u{1f917} 'beta' v2", "alpha"] {
        write(root.path(), &format!("h1/{agent}/t1.json"), trace());
    }
    let import = plan_default(&root);
    let study = parse_study_toml(&import.study_toml).unwrap();
    assert_eq!(study.candidates, ["alpha", "\u{1f917} 'beta' v2"]);
    assert_eq!(study.primary, "order_v1@20");
}

#[test]
fn a_layout_without_repeats_refuses_a_second_run() {
    let root = folder();
    let layout = "{harness}/{agent}/*/{task}.json";
    for run in ["r1", "r2"] {
        write(root.path(), &format!("h1/a/{run}/t1.json"), trace());
        write(root.path(), &format!("h1/b/{run}/t1.json"), trace());
    }
    assert!(problem(plan(&root, layout)).contains("two runs of t1 by a in h1, and h1/a/r2/t1.json"));
    let import = plan(&root, &layout.replace('*', "{run}")).unwrap();
    let ids: Vec<_> = import.trials.iter().map(|t| t.trial_id.as_str()).collect();
    assert_eq!(
        ids,
        ["t1/h1/a/r1", "t1/h1/a/r2", "t1/h1/b/r1", "t1/h1/b/r2"]
    );
}

#[test]
fn nothing_usable_says_what_was_found_instead() {
    let root = TempDir::new().unwrap();
    let nowhere = root.path().join("nowhere");
    let nowhere = read_folder(&nowhere, &Layout::default(), &ToolMap::default());
    assert!(matches!(nowhere, Err(ImportError::NoFolder { .. })));
    assert!(matches!(read(&root), Err(ImportError::NoFiles { .. })));
    write(root.path(), "deep/er/h1/a/t1.json", trace());
    assert!(problem(plan(&root, "{harness}/{agent}/{task}.json"))
        .contains("for example deep/er/h1/a/t1.json"));

    let root = TempDir::new().unwrap();
    write(root.path(), "job/trial/result.json", "{}");
    let text = problem(plan(&root, "{harness}/{agent}/{task}.json"));
    assert!(
        text.starts_with("1 file in ") && text.contains("the layout 'harbor'"),
        "{text}"
    );

    write(root.path(), "job/trial/result.json", "[");
    let text = problem(plan(&root, "{harness}/{agent}/{task}.json"));
    assert!(
        text.contains("(1 of 1) was job/trial: not valid JSON"),
        "{text}"
    );
}

#[test]
fn one_of_something_is_worded_as_one() {
    let said = |count: usize| {
        let root = TempDir::new().unwrap();
        for agent in ["a", "b"] {
            harbor_trial(root.path(), agent, agent, json!({}));
            let log = include_str!("fixtures/atif_v1.json").replace("shop", agent);
            write(
                root.path(),
                &format!("job/{agent}/agent/trajectory.json"),
                log,
            );
        }
        for i in 0..count {
            let cut_off = json!({"trial_name": "cut"}).to_string();
            write(root.path(), &format!("job/cut{i}/config.json"), cut_off);
            write(root.path(), &format!("notes{i}.txt"), "x");
            write(root.path(), &format!("trace{i}.json"), trace());
            write(root.path(), &format!("bad{i}.json"), "{");
            write(root.path(), &format!("logs{i}.gz"), b"\x1F\x8B");
        }
        let report = plan(&root, "harbor").unwrap().report.to_string();
        let parts = report.split("\n\n").skip(1);
        // The report is as wide as a screen.
        let parts = parts.map(|part| part.replace('\n', " "));
        let firsts = parts.map(|part| part.split(". ").next().unwrap().to_owned());
        firsts.take(5).collect::<Vec<_>>()
    };
    assert_eq!(
        said(1),
        [
            "Ignored 1 file in which Halbrand finds no run: notes0.txt",
            "Warning: 1 Harbor trial has no usable result.json, so it is not in the study, because \
             nothing says what ran, for example job/cut0/config.json.",
            "Warning: 1 file with traces does not fit the layout harbor, so it is not in the \
             study, for example trace0.json",
            "Warning: 1 packed file is not in the study, for example logs0.gz",
            "Warning: 1 file cannot be read, so it is not in the study",
        ]
    );
    assert_eq!(
        said(2),
        [
            "Ignored 2 files in which Halbrand finds no run: notes0.txt, notes1.txt",
            "Warning: 2 Harbor trials have no usable result.json, so they are not in the study, \
             because nothing says what ran, for example job/cut0/config.json.",
            "Warning: 2 files with traces do not fit the layout harbor, so they are not in the \
             study, for example trace0.json",
            "Warning: 2 packed files are not in the study, for example logs0.gz",
            "Warning: 2 files cannot be read, so they are not in the study",
        ]
    );
}

#[test]
fn harnesses_that_share_no_task_are_pointed_out() {
    let root = TempDir::new().unwrap();
    for agent in ["a", "b"] {
        let runs = ["h1", "h2"].map(|harness| numbered(&format!("{harness}/{agent}")));
        write(root.path(), &format!("h1/{agent}/t1.traj.json"), &runs[0]);
        write(root.path(), &format!("h2/{agent}/t1.json"), &runs[1]);
    }
    assert_eq!(
        plan_default(&root).report.warnings,
        [
            "No task was run in more than one harness, so the harnesses cannot be compared: for \
             example t1.traj in h1 and t1 in h2. If these are the same task, change the layout \
             (--layout on the command line) so that they get the same name."
        ]
    );
}

#[test]
fn different_numbers_of_repeats_are_pointed_out() {
    let root = TempDir::new().unwrap();
    for run in [
        "a/1/t1", "a/2/t1", "a/1/t2", "b/1/t1", "b/2/t1", "c/1/t1", "d/1/t1", "d/1/t2",
    ] {
        write(root.path(), &format!("h/{run}.json"), numbered(run));
    }
    // An attempt that was made again is no other number of runs.
    write(root.path(), "h/d/2/t1.json", "broken");
    let import = plan(&root, "{harness}/{agent}/{run}/{task}.json").unwrap();
    // Tasks without a run are in the table already.
    assert_eq!(
        import.report.warnings,
        ["h/a has 1 run of some tasks and 2 of others."]
    );
}

#[test]
fn versions_come_from_the_trace_or_the_path() {
    let root = folder();
    let version = r#""mini_version": "1.7.0", "exit_status""#;
    let newer = |run: &str| numbered(run).replacen(r#""exit_status""#, version, 1);
    for task in ["t1", "t2"] {
        write(root.path(), &format!("h1/a/{task}.json"), newer(task));
    }
    let report = plan_default(&root).report;
    assert_eq!(report.runs[0].versions.get("1.7.0"), Some(&2));
    let [warning] = &report.warnings[..] else {
        panic!("one warning")
    };
    assert!(warning.contains("1.7.0 (a); not recorded (b)"), "{warning}");
    // A run that left nothing says no version either, and that is no reason to warn.
    for task in ["t1", "t2"] {
        write(root.path(), &format!("h1/b/{task}.json"), newer(task));
    }
    write(root.path(), "h1/b/t2.json", "broken");
    let warnings = plan_default(&root).report.warnings.join("\n");
    assert!(!warnings.contains("same version"), "{warnings}");
    // The path knows better, because someone wrote it there on purpose.
    let root = TempDir::new().unwrap();
    for agent in ["a", "b"] {
        write(root.path(), &format!("h-2.0/{agent}/t1.json"), newer(agent));
    }
    let trials = plan(&root, "{harness}-{version}/{agent}/{task}.json")
        .unwrap()
        .trials;
    let versions = trials
        .iter()
        .map(|t| (t.harness.as_str(), t.harness_version.as_deref()));
    assert!(versions.eq([("h", Some("2.0")); 2]));
}

#[test]
fn names_cannot_change_what_the_terminal_shows() {
    let root = TempDir::new().unwrap();
    let mut trials = Vec::new();
    for (n, agent) in ["a\u{202e}red", "b\u{200b}c"].iter().enumerate() {
        let info = json!({"name": "mini-swe-agent", "model_info": {"name": agent}});
        let result = json!({"trial_name": "x", "task_name": "t", "agent_info": info});
        write(
            root.path(),
            &format!("j/{n}/result.json"),
            result.to_string(),
        );
        let call = json!({"function_name": "bash", "arguments": {"command": "ls"}});
        let log = json!({
            "schema_version": "ATIF-v1.7",
            "agent": {"name": "mini-swe-agent"},
            "steps": [{"source": "agent", "tool_calls": [call]}],
        });
        write(
            root.path(),
            &format!("j/{n}/agent/trajectory.json"),
            log.to_string(),
        );
        trials.push(*agent);
    }
    let text = plan(&root, "harbor").unwrap().report.to_string();
    assert!(
        text.contains(r"a\u{202e}red") && text.contains(r"b\u{200b}c"),
        "{text}"
    );
}

/// No label could have such a name, so the study could not be written.
#[test]
fn an_agent_whose_name_is_not_one_short_line_is_refused() {
    let refused = |name: &str| {
        let root = TempDir::new().unwrap();
        for (n, agent) in ["a", name].iter().enumerate() {
            let line = json!({"harness": "h", "agent": agent, "task": "t", "action": "read"});
            write(root.path(), &format!("{n}.jsonl"), line.to_string());
        }
        plan(&root, "*.jsonl").err().map(|e| e.to_string())
    };
    let expected = |name: &str| {
        Some(format!(
            "an agent cannot be named '{name}', because a name is one line of at most 256 \
             characters, some of them visible. Correct it in the traces"
        ))
    };
    assert_eq!(refused("b\nc"), expected(r"b\nc"));
    assert_eq!(refused("a\u{1b}[31mred"), expected(r"a\u{1b}[31mred"));
    let long = refused(&"b".repeat(257)).unwrap();
    assert!(
        long.starts_with("an agent cannot be named 'bbb") && long.len() < 250,
        "{long}"
    );
    assert_eq!(refused("\u{200b}"), expected(r"\u{200b}"));
    assert_eq!(refused(&"b".repeat(256)), None);
}

/// Any character in the name of a tool can be written back into the file of the user.
#[test]
fn a_tool_whose_name_has_a_line_break_can_be_explained() {
    let root = folder();
    for agent in ["a", "b"] {
        let text = chat("read\nfile", &json!({}));
        write(root.path(), &format!("mine/{agent}/t1.json"), text);
    }
    let list = read(&root).unwrap().tools().to_string();
    let line = r#""read\u000Afile" = "?"  # 2 calls in 2 runs"#;
    assert!(list.ends_with(line), "{list}");
    let tools = list.replace("\"?\"", "\"read\"").parse().unwrap();
    let found = read_folder(root.path(), &Layout::default(), &tools).unwrap();
    assert!(plan_study(&found, &BTreeSet::new(), &CUTOFFS).is_ok());
}

fn chat(tool: &str, arguments: &serde_json::Value) -> String {
    let call = json!({"function": {"name": tool, "arguments": arguments.to_string()}});
    json!([{"role": "assistant", "tool_calls": [call]}]).to_string()
}

#[test]
fn an_unknown_tool_stops_the_import_and_is_asked_for() {
    let root = folder();
    for agent in ["a", "b"] {
        let text = chat("look_at", &json!({"where": "/secret"}));
        write(root.path(), &format!("mine/{agent}/t1.json"), text);
    }
    let asked = problem(plan(&root, "{harness}/{agent}/{task}.json"));
    let lines = "[mine]\nlook_at = \"?\"  # 2 calls in 2 runs, with where\n";
    assert!(asked.contains(lines), "{asked}");
    // The list has the known tools too.
    let list = read(&root).unwrap().tools().to_string();
    let known = "[h1]\nbash = { shell = \"command\" }  # 4 calls in 4 runs\n\n[h2]\n";
    assert!(list.starts_with(known), "{list}");
    assert!(list.ends_with(lines.trim_end()), "{list}");

    let tools: ToolMap = list.replace("\"?\"", "\"read\"").parse().unwrap();
    let found = read_folder(root.path(), &Layout::default(), &tools).unwrap();
    let import = plan_study(&found, &BTreeSet::new(), &CUTOFFS).unwrap();
    let text = import.report.to_string();
    assert!(
        text.contains("Your own rules say what these tools do"),
        "{text}"
    );
    assert!(text.contains("mine: look_at = \"read\""), "{text}");
    let tool = import.report.tools.iter().find(|t| t.tool == "look_at");
    let tool = tool.unwrap();
    assert_eq!((tool.calls, tool.runs), (2, 2));
    assert_eq!(tool.known, Known::FromUser("\"read\"".into()));
}

/// A trace with one call of the tool `poke` in each format. One accent is written as two characters.
fn pokes() -> Vec<(&'static str, String)> {
    let nothing = json!({});
    let call = json!({"id": "1", "function": {"name": "poke", "arguments": "{}"}});
    let part = json!({"type": "tool_use", "id": "1", "name": "poke", "input": nothing});
    let said = json!({"role": "assistant", "tool_calls": [call]});
    let agent = json!({"name": "cafe\u{301}", "model_name": "m", "model": {"name": "m"}});
    let meta = json!({"schema_version": "ATIF-v2.0", "document_type": "trajectories"});
    let action = json!({"name": "poke", "action_id": "1", "arguments": nothing});
    let step = json!({"step": 1, "source": "agent", "actions": [action]});
    let lines = |lines: &[serde_json::Value]| {
        let lines: Vec<String> = lines.iter().map(ToString::to_string).collect();
        lines.join("\n")
    };
    let event = json!({"kind": "ActionEvent", "tool_name": "poke", "action": {"kind": "x"}});
    let inspect = |solver: Option<&str>| {
        let call = json!({"id": "1", "function": "poke", "arguments": nothing});
        let sample = json!({"id": 1, "messages": [{"role": "assistant", "tool_calls": [call]}]});
        json!({"eval": {"task": "t", "model": "m", "solver": solver}, "samples": [sample]})
    };
    let harbor_call = json!({"function_name": "poke", "arguments": nothing});
    let harbor_step = json!({"source": "agent", "tool_calls": [harbor_call]});
    let span = json!({"traceId": "a".repeat(32), "spanId": "a".repeat(16), "name": "poke",
    "startTimeUnixNano": "1", "endTimeUnixNano": "2", "parentSpanId": "b".repeat(16),
    "attributes": [
        {"key": "codex.tool.phase", "value": {"stringValue": "dispatch"}}
    ]});
    let turn = json!({"traceId": "a".repeat(32), "spanId": "b".repeat(16),
        "name": "session_task.turn", "startTimeUnixNano": "1", "endTimeUnixNano": "2"});
    vec![
        (
            "own",
            json!({"harness": "cafe\u{301}", "agent": "AGENT", "task": "t", "tool": "poke"}).to_string(),
        ),
        ("inspect", inspect(None).to_string()),
        ("solver", inspect(Some("react/cafe\u{301}")).to_string()),
        (
            "atif_v1",
            json!({"schema_version": "ATIF-v1.7", "agent": agent, "steps": [harbor_step]})
                .to_string(),
        ),
        (
            "atif_v2",
            lines(&[
                json!({"type": "meta", "meta": meta}),
                json!({"type": "trajectory", "trajectory_id": "x", "trajectory": {"agent": agent}}),
                json!({"type": "step", "trajectory_id": "x", "step": step}),
            ]),
        ),
        ("messages", json!([said]).to_string()),
        ("events", json!([event]).to_string()),
        (
            "row",
            json!({"instance_id": "t", "metadata": {"llm": {"model": "m"}}, "history": [event]})
                .to_string(),
        ),
        (
            "swe",
            json!({"trajectory": [{"action": "poke x", "response": "x"}], "info": {}}).to_string(),
        ),
        (
            "swe_calls",
            json!({"trajectory": [{"action": "", "response": "x"}], "history": [said]}).to_string(),
        ),
        (
            "claude",
            json!({"type": "assistant", "sessionId": "s", "message": {"model": "m", "content": [part]}})
                .to_string(),
        ),
        (
            "codex",
            lines(&[
                json!({"type": "session_meta", "payload": {}}),
                json!({"type": "response_item", "payload": {"type": "poke_call"}}),
            ]),
        ),
        ("otel", json!({"resourceSpans": [{"scopeSpans": [{"spans": [span, turn]}]}]}).to_string()),
    ]
}

#[test]
fn the_printed_list_of_tools_can_be_filled_in_for_every_format() {
    for (format, text) in pokes() {
        let root = TempDir::new().unwrap();
        for agent in ["a", "b"] {
            let text = text.replace("AGENT", agent);
            write(root.path(), &format!("cafe\u{301}/{agent}/t.jsonl"), text);
        }
        let task = match format {
            "inspect" | "solver" => "*",
            _ => "{task}",
        };
        // The path names the harness, or only the file does. Not every format says it.
        let named_by = ["{harness}", "*"];
        let is_silent = matches!(format, "messages" | "otel");
        for harness in &named_by[..if is_silent { 1 } else { 2 }] {
            let layout: Layout = format!("{harness}/{{agent}}/{task}.jsonl").parse().unwrap();
            let read = |tools: &ToolMap| {
                let found = read_folder(root.path(), &layout, tools);
                found.unwrap_or_else(|problem| panic!("{format}: {problem}"))
            };
            let list = read(&ToolMap::default()).tools();
            assert_eq!(list.tools.len(), 1, "{format}");
            assert!(list.tools[0].is_unknown(), "{format}");
            let filled_in = list.to_string().replace("\"?\"", "\"read\"");
            let found = read(&filled_in.parse().unwrap());
            assert_eq!(found.unused_sections, [""; 0], "{format}");
            assert_eq!(found.runs.len(), 2, "{format}");
            for run in &found.runs {
                let actions = run.trace.as_ref().unwrap();
                assert_eq!(actions.shared, [(1, Action::Read)], "{format}: {filled_in}");
            }
        }
    }
}

#[test]
fn sections_that_fit_no_harness_are_pointed_out() {
    let root = folder();
    let read = |tools: &str| {
        let tools = tools.parse().unwrap();
        read_folder(root.path(), &Layout::default(), &tools).unwrap()
    };
    let import = |tools: &str| plan_study(&read(tools), &BTreeSet::new(), &CUTOFFS);
    let wrong = "[h1]\nbash = 'read'\n[h3]\nbash = 'read'\n['a\\nb']\nbash = 'read'";
    assert_eq!(
        import(&wrong.replace('\'', "\"")).unwrap().report.warnings,
        ["The tools file has rules for a\nb, h3, but no harness in these traces has such a name, \
          so they were not used."]
    );
    let list = read(&wrong.replace('\'', "\"")).tools().to_string();
    let end = "\n\n# Not used, because no harness here has this name: \"a\\u000Ab\", h3";
    assert!(list.ends_with(end), "{list}");
    assert!(list.parse::<ToolMap>().is_ok(), "{list}");
    // These are the name in the path, a name for the tools of another harness, that harness, the
    // name that the file stands for, and any harness.
    for used in [
        "[h1]\nbash = 'read'",
        "h1 = 'x'\n[x]\nbash = 'read'",
        "h1 = 'opencode'\n[opencode]\nbash = 'read'",
        "[mini-swe-agent]\nbash = 'read'",
        "['*']\nbash = 'read'",
    ] {
        assert_eq!(import(used).unwrap().report.warnings, [""; 0], "{used}");
    }
    // Such a mistake is often why a tool is still unknown.
    for agent in ["a", "b"] {
        write(
            root.path(),
            &format!("mine/{agent}/t1.json"),
            chat("poke", &json!({})),
        );
    }
    let asked = import("[mien]\npoke = 'read'").unwrap_err().to_string();
    let lines = "[mine]\npoke = \"?\"  # 2 calls in 2 runs\n\n\
                 # Not used, because no harness here has this name: mien\n";
    assert!(asked.contains(lines), "{asked}");
}

#[test]
fn a_harness_without_a_readable_trace_has_its_section_too() {
    let root = folder();
    write(root.path(), "h3/a/t1.json", "{");
    let tools = "[h3]\nbash = 'read'".parse().unwrap();
    let found = read_folder(root.path(), &Layout::default(), &tools).unwrap();
    assert_eq!(found.unused_sections, [""; 0]);
}

#[test]
fn agents_or_tasks_that_are_new_in_every_run_stop_the_import() {
    let runs = |agents: usize, tasks: usize, of: &dyn Fn(usize, usize) -> bool| {
        let all = (0..agents).flat_map(|agent| (0..tasks).map(move |task| (agent, task)));
        let lines = all
            .filter(|(agent, task)| of(*agent, *task))
            .map(|(agent, task)| {
                json!({"harness": "h", "agent": format!("a{agent}"), "task": format!("t{task}"),
                   "action": "read"})
                .to_string()
            });
        let root = TempDir::new().unwrap();
        write(root.path(), "runs.jsonl", Vec::from_iter(lines).join("\n"));
        plan(&root, "{harness}.jsonl").map(|import| import.trials.len())
    };
    assert_eq!(
        runs(1000, 1000, &|agent, task| agent == task)
            .unwrap_err()
            .to_string(),
        "there are only 1000 runs for 1000 agents (counted in each harness) and 1000 tasks, so \
         almost no two agents ran the same task. Most likely the name of the agent or of the task \
         is another one in every run, for example because it holds a number or a date. Give the \
         same agent and the same task the same name everywhere"
    );
    // One run in twenty is enough, and one in twenty-one is not.
    assert_eq!(runs(20, 20, &|agent, task| agent == task), Ok(400));
    assert!(runs(21, 21, &|agent, task| agent == task).is_err());
}

#[test]
fn calls_that_do_not_say_what_they_do_are_pointed_out() {
    let root = folder();
    let calls = |arguments: &[&str]| {
        let calls = arguments.iter().map(|name| {
            let arguments = json!({*name: "ls"}).to_string();
            json!({"function": {"name": "execute_bash", "arguments": arguments}})
        });
        let calls: Vec<_> = calls.collect();
        json!([{"role": "assistant", "tool_calls": calls}]).to_string()
    };
    write(root.path(), "s/a/t1.json", calls(&["command"; 11]));
    let report = plan_default(&root).report;
    assert_eq!(report.notes, [""; 0]);
    write(
        root.path(),
        "s/a/t2.json",
        calls(&["command", "cmd", "command", "cmd"]),
    );
    let import = plan_default(&root);
    assert_eq!(
        import.report.notes,
        ["Some calls lack the argument that says what they do, so they count as 'other': 2 of 15 \
          calls of execute_bash in s, with cmd."]
    );
    let tool = import.report.tools.iter().find(|t| t.harness == "s");
    assert_eq!(tool.unwrap().incomplete, 2);
    let list = read(&root).unwrap().tools().to_string();
    let end = "  # 15 calls in 2 runs; 2 without what it asks for, with cmd";
    assert!(list.ends_with(end), "{list}");
}

#[test]
fn the_report_says_how_much_could_not_be_told() {
    let root = folder();
    write(
        root.path(),
        "h1/a/t1.json",
        trace_of(&["frob x", "ls", "ls", "ls"]),
    );
    let report = plan_default(&root).report;
    let [first, ..] = &report.runs[..] else {
        panic!("no runs")
    };
    assert_eq!((first.steps, first.other_steps), (5, 1));
    assert_eq!((first.commands, first.unclear_commands), (5, 1));
    assert_eq!(first.unknown_programs, [("frob".to_owned(), 1)].into());
    let text = report.to_string();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    for expected in [
        " 1 of 11 shell commands (9.1%) starts a program that Halbrand does not know, such as \
         frob. That program does not count.",
        " Warning: 20.0% of the steps of a in h1 count as 'other'",
        " Warning: 20.0% of the shell commands of a in h1 start a program that Halbrand does \
         not know, such as frob.",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    // One of nine is more than a tenth. One of ten is not, and neither is one of eleven.
    for (known, warnings) in [(7, 2), (8, 0), (9, 0)] {
        let texts: Vec<&str> = std::iter::repeat_n("ls", known).chain(["frob x"]).collect();
        write(root.path(), "h1/a/t1.json", trace_of(&texts));
        assert_eq!(plan_default(&root).report.warnings.len(), warnings);
    }
}

#[test]
fn the_first_runs_of_a_task_form_one_block_and_the_second_ones_another() {
    let root = TempDir::new().unwrap();
    for (agent, repeats) in [
        ("a", &["r1", "r2", "r3"][..]),
        ("b", &["r2"]),
        ("c", &["r1", "r2"]),
    ] {
        for repeat in repeats {
            write(root.path(), &format!("h/{agent}/{repeat}/t1.json"), trace());
        }
    }
    write(root.path(), "h/a/r1/t2.json", trace());
    let import = plan(&root, "{harness}/{agent}/{run}/{task}.json").unwrap();
    let blocks: Vec<_> = import
        .trials
        .iter()
        .map(|t| (&*t.trial_id, &*t.block_id, &*t.task, t.failed))
        .collect();
    let missing = Some(Failure::NoTrace);
    assert_eq!(
        blocks,
        [
            ("t1/h/a/r1", "t1", "t1", None),
            ("t1/h/a/r2", "t1/2", "t1", None),
            ("t1/h/a/r3", "t1/3", "t1", None),
            ("t1/h/b/r2", "t1", "t1", None),
            ("t1/h/c/r1", "t1", "t1", None),
            ("t1/h/c/r2", "t1/2", "t1", None),
            ("t2/h/a/r1", "t2", "t2", None),
            ("t2/h/b", "t2", "t2", missing),
            ("t2/h/c", "t2", "t2", missing),
        ]
    );
}

/// Runs of one task by some agents, each as a row of usable (`+`) and failed (`-`) attempts.
fn attempts(agents: &[&str]) -> TempDir {
    let root = TempDir::new().unwrap();
    for (agent, attempts) in ('a'..).zip(agents) {
        for (at, attempt) in attempts.chars().enumerate() {
            let run = format!("h/{agent}/{at}/t");
            let content = if attempt == '+' {
                numbered(&run)
            } else {
                "cut".into()
            };
            write(root.path(), &format!("{run}.json"), content);
        }
    }
    root
}

/// For each attempt of each agent, the repeat of the task that it belongs to.
fn places(import: &Import) -> Vec<String> {
    let mut places: Vec<String> = Vec::new();
    let mut last = "";
    for trial in &import.trials {
        if trial.agent != last {
            places.push(String::new());
            last = &trial.agent;
        }
        let number = trial.block_id.strip_prefix("t/").unwrap_or("1");
        places.last_mut().unwrap().push_str(number);
    }
    places
}

#[test]
fn a_failed_attempt_does_not_take_the_place_of_a_good_one() {
    let place = |agents: &[&str]| {
        let import = plan(&attempts(agents), "{harness}/{agent}/{run}/{task}.json").unwrap();
        (places(&import), import.report)
    };
    // The first attempt failed and was made again, so all agents have a good first run.
    let (places, report) = place(&["-+", "+", "+"]);
    assert_eq!(places, ["11", "1", "1"]);
    assert_eq!(
        report.notes,
        [
            "1 failed run has a usable run of the same agent and task to count instead, for example \
             h/a/0/t.json."
        ]
    );
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    // One of three planned repeats failed, and nothing took its place.
    assert_eq!(place(&["+-+", "+++"]).0, ["132", "123"]);
    // No attempt was good, so the agent still lacks its only run.
    let (places, report) = place(&["--", "+"]);
    assert_eq!(places, ["11", "1"]);
    assert!(report.notes.is_empty(), "{:?}", report.notes);
}

#[test]
fn repeats_count_in_the_order_of_their_names_whatever_their_version() {
    // Each run as its agent, its name and the number of its block.
    let runs = [
        ("a", "9", "1"),
        ("a", "10", "2"),
        ("b", "1", "1"),
        ("b", "2", "2"),
    ];
    let expected = runs.map(|(agent, run, number)| (format!("{agent}/{run}"), number.to_owned()));
    let numbers = |lines: String| {
        let root = TempDir::new().unwrap();
        write(root.path(), "runs.jsonl", lines);
        let import = plan(&root, "{harness}/{agent}/{task}").unwrap();
        let trials = import.trials.iter().map(|trial| {
            let run = trial.trial_id.strip_prefix("t/h/").unwrap().to_owned();
            let number = trial.block_id.strip_prefix("t/").unwrap_or("1").to_owned();
            (run, number)
        });
        trials.collect::<BTreeSet<_>>()
    };
    for versions in [
        ["1", "1", "1", "1"],
        ["1", "2", "1", "2"],
        ["2", "1", "1", "1"],
    ] {
        let lines = runs.iter().zip(versions).map(|((agent, run, _), version)| {
            let status = if *run == "2" { "failed" } else { "completed" };
            let run = json!({
                "harness": "h", "agent": agent, "task": "t", "run": run, "status": status,
                "harness_version": version,
            });
            format!("{run}\n")
        });
        assert_eq!(numbers(lines.clone().collect()), expected.clone().into());
        assert_eq!(numbers(lines.rev().collect()), expected.clone().into());
    }
}

/// One run in the format of Halbrand, which failed or was usable.
fn scored(agent: &str, run: usize, status: &str, score: f64) -> String {
    let run = json!({
        "harness": "mini-swe-agent", "agent": agent, "task": "t", "run": run,
        "status": status, "score": score, "solved": score > 0.0, "cost_usd": 0.5,
    });
    format!("{run}\n")
}

#[test]
fn the_score_of_a_failed_attempt_does_not_count() {
    let root = TempDir::new().unwrap();
    let runs = [
        scored("a", 1, "failed", 0.0),
        scored("a", 2, "completed", 1.0),
        // The failed attempt is the second one here, and another agent has a second run too.
        scored("b", 1, "completed", 1.0),
        scored("b", 2, "failed", 0.0),
        scored("c", 1, "completed", 1.0),
        scored("c", 2, "completed", 0.0),
        // Something other than the agent ended its only run, so nothing says how good it is.
        scored("d", 1, "failed", 0.0),
    ];
    write(root.path(), "runs.jsonl", runs.concat());
    let import = plan(&root, "{harness}/{agent}/{task}").unwrap();
    let outcomes = import.trials.iter().map(|trial| {
        let outcome = trial.outcome.unwrap();
        assert_eq!(outcome.cost_usd, Some(0.5));
        assert_eq!(outcome.solved, outcome.score.map(|score| score > 0.0));
        (&*trial.agent, trial.failed.is_some(), outcome.score)
    });
    assert_eq!(
        Vec::from_iter(outcomes),
        [
            ("a", true, None),
            ("a", false, Some(1.0)),
            ("b", false, Some(1.0)),
            ("b", true, None),
            ("c", false, Some(1.0)),
            ("c", false, Some(0.0)),
            ("d", true, None),
        ]
    );
}

/// Imports three trials of one task with their rewards. The first two are of the same agent.
fn scores(trials: [(f64, serde_json::Value, Option<&str>); 3]) -> (Vec<Option<f64>>, Vec<bool>) {
    let root = TempDir::new().unwrap();
    for (number, (reward, mut more, log)) in trials.into_iter().enumerate() {
        more["verifier_result"] = json!({"rewards": {"reward": reward}});
        let agent = if number < 2 { "a" } else { "b" };
        harbor_trial(root.path(), &number.to_string(), agent, more);
        if let Some(log) = log {
            write(
                root.path(),
                &format!("job/{number}/agent/trajectory.json"),
                log,
            );
        }
    }
    let import = plan(&root, "harbor").unwrap();
    let of_trial = |trial: &Trial| (trial.outcome.and_then(|o| o.score), trial.failed.is_none());
    import.trials.iter().map(of_trial).unzip()
}

fn error(name: &str, has_valid_reward: Option<bool>) -> serde_json::Value {
    let mut error = json!({"exception_type": name});
    if let Some(valid) = has_valid_reward {
        error["policy"] = json!({"has_valid_reward": valid});
    }
    json!({"exception_info": error})
}

/// Harbor grades a run even if its agent ran out of time, and a lost log changes nothing about the
/// grade.
#[test]
fn a_graded_run_keeps_its_score_whatever_happened_to_its_log() {
    let log = include_str!("fixtures/atif_v1.json");
    let mut idle: serde_json::Value = serde_json::from_str(log).unwrap();
    idle["steps"].as_array_mut().unwrap().truncate(1);
    let idle = idle.to_string();
    let timeout = || error("AgentTimeoutError", Some(true));
    let cases = [
        ("ran out of time", timeout(), Some(log), Some(0.0)),
        ("no log", timeout(), None, Some(0.0)),
        ("cut log", timeout(), Some(&log[..99]), Some(0.0)),
        ("no error, no log", json!({}), None, Some(0.0)),
        ("no error, idle", json!({}), Some(&*idle), Some(0.0)),
        ("unknown log", json!({}), Some("{\"a\": 1}"), Some(0.0)),
        (
            "outage",
            error("EnvironmentStartTimeoutError", None),
            None,
            None,
        ),
        (
            "outage of the model",
            error("ApiRateLimitError", Some(false)),
            Some(log),
            None,
        ),
    ];
    for (case, more, of_run, expected) in cases {
        let good = || (1.0, json!({}), Some(log));
        let (found, _) = scores([good(), (0.0, more, of_run), good()]);
        assert_eq!(found, [Some(1.0), expected, Some(1.0)], "{case}");
    }
}

#[test]
fn an_older_harbor_does_not_say_which_errors_are_those_of_the_agent() {
    let log = include_str!("fixtures/atif_v1.json");
    let good = || (1.0, json!({}), Some(log));
    let is_of_agent = |more| {
        let (found, usable) = scores([good(), (0.0, more, Some(log)), good()]);
        assert_eq!(found, [Some(1.0), usable[1].then_some(0.0), Some(1.0)]);
        usable[1]
    };
    for name in [
        "AgentSafetyRefusalError",
        "AgentTimeoutError",
        "ContentPolicyViolationError",
        "ContextLengthExceededError",
        "ContextWindowExceededError",
        "NonZeroAgentExitCodeError",
        "OutputLengthExceededError",
        "OutputTokenExceededError",
    ] {
        assert!(is_of_agent(error(name, None)), "{name}");
        // What Harbor says counts more than the name.
        assert!(!is_of_agent(error(name, Some(false))), "{name}");
    }
    for name in [
        "ApiRateLimitError",
        "RuntimeError",
        "AgentSetupTimeoutError",
    ] {
        assert!(!is_of_agent(error(name, None)), "{name}");
        assert!(is_of_agent(error(name, Some(true))), "{name}");
    }
}

#[test]
fn a_graded_run_without_its_log_says_how_good_the_agent_was() {
    let log = include_str!("fixtures/atif_v1.json");
    let outage = error("ApiRateLimitError", Some(false));
    let (found, usable) = scores([
        (1.0, json!({}), None),
        (0.0, outage, Some(log)),
        (1.0, json!({}), Some(log)),
    ]);
    assert_eq!(usable, [false, false, true]);
    assert_eq!(found, [Some(1.0), None, Some(1.0)]);
}

/// A newer mini-swe-agent trace, which names its task and its model.
fn named(task: &str, model: &str) -> String {
    json!({
        "trajectory_format": "mini-swe-agent-1.1",
        "instance_id": task,
        "info": {
            "exit_status": "Submitted",
            "config": {"model": {"model_name": model}},
            "model_stats": {"instance_cost": 0.5},
        },
        "messages": [{"role": "assistant", "extra": {"actions": [{"command": "ls"}]}}],
    })
    .to_string()
}

#[test]
fn runs_that_do_not_say_how_they_ended_are_counted() {
    let root = TempDir::new().unwrap();
    let list = json!([{"role": "assistant", "content": "", "tool_calls":
        [{"function": {"name": "execute_bash", "arguments": {"command": "ls"}}}]}]);
    let unfinished = trace().replace("LimitsExceeded", "");
    let own = |agent, more: serde_json::Value| {
        let mut line = json!({"harness": "own", "agent": agent, "task": "t1"});
        let more = more.as_object().unwrap().clone();
        line.as_object_mut().unwrap().extend(more);
        line.to_string()
    };
    for agent in ["a", "b"] {
        write(
            root.path(),
            &format!("list/{agent}/t1.json"),
            list.to_string(),
        );
        write(root.path(), &format!("mini/{agent}/t1.json"), trace());
    }
    write(root.path(), "mini/b/t1.json", unfinished);
    // What cannot be read has failed anyway.
    write(root.path(), "list/b/t1.json", "broken");
    let steps = ["a", "b"].map(|agent| own(agent, json!({"action": "read"})));
    let ended = own("b", json!({"status": "completed"}));
    write(
        root.path(),
        "own.jsonl",
        [&steps[..], &[ended]].concat().join("\n"),
    );
    assert_eq!(
        plan_default(&root).report.warnings,
        [
            "Some traces do not say how their run ended, so all of these runs count as complete: \
             1 in list, 1 in mini, 1 in own. Take out those that the machine or the model's \
             service cut short."
        ]
    );
}

#[test]
fn a_folder_of_harbor_says_how_its_runs_ended() {
    let root = TempDir::new().unwrap();
    for (name, model) in [("1", "a"), ("2", "b")] {
        harbor_trial(root.path(), name, model, json!({}));
        let log = include_str!("fixtures/atif_v1.json");
        write(
            root.path(),
            &format!("job/{name}/agent/trajectory.json"),
            log,
        );
        write(root.path(), &format!("logs/h/{model}/t1.json"), log);
    }
    let warnings = |folder: &str, layout: &str| {
        let folder = root.path().join(folder);
        let found = read_folder(&folder, &layout.parse().unwrap(), &ToolMap::default());
        let import = plan_study(&found.unwrap(), &BTreeSet::new(), &CUTOFFS).unwrap();
        import.report.warnings.join("\n")
    };
    let trials = warnings("job", "harbor");
    assert!(!trials.contains("count as complete"), "{trials}");
    let alone = warnings("logs", "{harness}/{agent}/{task}.json");
    assert!(alone.contains("count as complete: 2 in h."), "{alone}");
}

#[test]
fn what_the_path_does_not_say_comes_from_the_file() {
    let root = TempDir::new().unwrap();
    for (n, model) in ["x/one", "x/two"].iter().enumerate() {
        write(root.path(), &format!("{n}.json"), named("t1", model));
    }
    let import = plan(&root, "*.json").unwrap();
    let ids: Vec<_> = import.trials.iter().map(|t| &*t.trial_id).collect();
    assert_eq!(ids, ["t1/mini-swe-agent/x/one", "t1/mini-swe-agent/x/two"]);
    assert_eq!(import.trials[0].outcome.unwrap().cost_usd, Some(0.5));
    let text = import.report.to_string();
    assert!(
        text.contains("named after the models in the files"),
        "{text}"
    );
    // The path is what a person wrote, so it counts first.
    let import = plan(&root, "{agent}.json").unwrap();
    assert_eq!(import.trials[0].agent, "0");
    assert!(import.report.notes.is_empty());
}

#[test]
fn what_neither_the_path_nor_the_file_says_stops_the_import() {
    let root = folder();
    assert_eq!(
        problem(plan(&root, "{harness}/*/{task}.json")),
        "the layout must say where {agent} is in the path, because h1/a/t1.json does not say it"
    );
    let text = include_str!("fixtures/swe_agent.traj");
    write(root.path(), "s/x/t1.traj", text);
    let refused = problem(plan(&root, "{harness}/*/*.traj"));
    assert!(refused.contains("where {agent} and {task} is"), "{refused}");
    assert!(
        refused.contains("the model example/model-a, which is known to be wrong"),
        "{refused}"
    );
    write(root.path(), "one.json", "[");
    assert_eq!(
        problem(plan(&root, "*.json")),
        "one.json cannot be read, and nothing else says which runs it holds: not valid JSON. Correct \
         it, or move it out of the folder if it holds no runs"
    );
}

#[test]
fn different_runs_never_get_the_same_id() {
    let line = |harness: &str, agent: &str, task: &str, run: Option<u32>| {
        json!({"harness": harness, "agent": agent, "task": task, "run": run, "action": "read"})
            .to_string()
    };
    let lines = [
        line("h", "a", "t", None),
        // The second run of one task, and the first run of another task or another agent.
        line("h", "a", "t", Some(2)),
        line("h", "a", "t/2", None),
        line("h", "a/2", "t", None),
        // Two harnesses whose names end where those of their agents begin.
        line("h/x", "y", "t", None),
        line("h", "x/y", "t", None),
    ];
    let root = TempDir::new().unwrap();
    write(root.path(), "runs.jsonl", lines.join("\n"));
    let trials = plan(&root, "{harness}/{agent}/{task}").unwrap().trials;
    let ids: BTreeSet<_> = trials.iter().map(|t| &*t.trial_id).collect();
    assert_eq!(ids.len(), trials.len());
    let block = |id: &str| &trials.iter().find(|t| t.trial_id == id).unwrap().block_id;
    // Names that nothing else looks like stay as they are.
    assert_eq!(block("t/h/a"), "t");
    let alike = ["t/h/a/2", "t/h/x/y", "t/2/h/a/2"];
    assert_eq!(alike.map(|id| ids.contains(id)), [false, false, true]);
    let tasks_of = trials.iter().map(|t| (&t.block_id, &t.task));
    let blocks: BTreeSet<_> = tasks_of.collect();
    let names: BTreeSet<_> = trials.iter().map(|t| &t.block_id).collect();
    assert_eq!((names.len(), blocks.len()), (3, 3));
}

#[test]
fn a_path_and_a_file_that_name_different_tasks_stop_the_import() {
    let root = TempDir::new().unwrap();
    for agent in ["one", "two"] {
        write(
            root.path(),
            &format!("h/{agent}/t1.json"),
            named("t1", agent),
        );
    }
    assert_eq!(plan_default(&root).report.warnings, [""; 0]);
    write(root.path(), "h/two/t1.json", named("t2", "two"));
    assert_eq!(
        problem(plan(&root, "{harness}/{agent}/{task}.json")),
        "the path of h/two/t1.json names the task t1, but the file says that it is t2. Correct the \
         name, or write * instead of {task} in the layout to use what the files say"
    );
    let import = plan(&root, "{harness}/{agent}/*.json").unwrap();
    assert_eq!(import.report.tasks, 2);
}

#[test]
fn a_model_that_does_not_fit_the_name_of_the_agent_is_pointed_out() {
    let root = TempDir::new().unwrap();
    for (agent, model) in [
        ("opus-4.5", "x/Opus-4-5-2026"),
        ("gpt-5-high", "x/gpt-5"),
        ("mine", "x/gpt"),
    ] {
        write(
            root.path(),
            &format!("h/{agent}/t1.json"),
            named("t1", model),
        );
    }
    assert_eq!(
        plan_default(&root).report.warnings,
        ["The traces of mine in h name the model x/gpt. Make sure that they belong to this agent."]
    );
    // One wrong file among many is enough.
    write(root.path(), "h/mine/t1.json", named("t1", "a/mine"));
    write(root.path(), "h/mine/t2.json", named("t2", "x/gpt"));
    let warnings = plan_default(&root).report.warnings.join("\n");
    assert!(
        warnings.contains("mine in h name the model x/gpt"),
        "{warnings}"
    );
}

/// Warnings about some agents are those of a folder that holds no others.
#[test]
fn warnings_can_be_about_some_of_the_agents() {
    let root = TempDir::new().unwrap();
    let put = |place: &str, content: String| write(root.path(), &format!("{place}.json"), content);
    for harness in ["h1", "h2"] {
        for task in ["t1", "t2", "t3"] {
            for (agent, version) in [("calm", "1"), ("newer", "2")] {
                let place = format!("{harness}/{version}/{agent}/1/{task}");
                put(&place, numbered(&place));
            }
        }
    }
    put("h1/1/odd/1/t1", trace_of(&["frob a", "frob b"]));
    put("h1/1/odd/1/t2", trace_of(&["frob a", "frob b"]));
    put("h1/3/odd/2/t1", trace().replace("LimitsExceeded", ""));
    put("h1/1/odd/1/t3", named("t3", "x/gpt"));
    let found = |chosen: &[&str]| {
        let layout = "{harness}/{version}/{agent}/{run}/{task}.json"
            .parse()
            .unwrap();
        // It has a section that nothing uses, which is worth a warning whoever is chosen.
        let tools = "[h3]\nbash = \"read\"".parse().unwrap();
        let mut found = read_folder(root.path(), &layout, &tools).unwrap();
        found.runs.retain(|run| chosen.contains(&&*run.agent));
        describe(&found).unwrap()
    };
    let agents = ["calm", "newer", "odd"];
    let all = found(&agents);
    for (chosen, count) in [
        (&agents[..0], 1),
        (&agents[..1], 1),
        (&agents[1..2], 1),
        // Both harnesses ran in two versions.
        (&agents[..2], 3),
        // The version, a copy, another model, uneven repeats, an unknown end, unclear steps and
        // unknown programs.
        (&agents[2..], 8),
        (&agents[1..], 8),
        (&agents[..], 9),
    ] {
        let warnings = all.warnings_about(|cell| chosen.contains(&&*cell.agent));
        assert_eq!(warnings.len(), count, "{chosen:?}: {warnings:#?}");
        if !chosen.is_empty() {
            assert_eq!(warnings, found(chosen).warnings, "{chosen:?}");
        }
    }
}

/// Studies imported by an earlier version do not hold everything that the warnings are made of.
#[test]
fn the_warnings_of_an_earlier_version_are_repeated_as_they_are() {
    let root = TempDir::new().unwrap();
    for (agent, version, command) in [
        ("a", Some("1"), "ls"),
        ("b", Some("2"), "frob"),
        ("c", None, "ls"),
    ] {
        // An empty status does not say how the run ended.
        let status = if version.is_some() { "" } else { "Submitted" };
        let trace = trace_of(&[command]).replace("LimitsExceeded", status);
        let trace = trace.replacen('{', &format!("{{\"run\": \"{agent}\", "), 1);
        let version = version.map_or(String::new(), |v| format!(r#""mini_version": "{v}", "#));
        let trace = trace.replacen(r#""exit_status""#, &format!(r#"{version}"exit_status""#), 1);
        write(root.path(), &format!("h/{agent}/t1.json"), trace);
    }
    let now = plan_default(&root).report;
    let starts = |warnings: &[String]| -> Vec<String> {
        let start = |w: &String| w.chars().take(52).collect();
        warnings.iter().map(start).collect()
    };
    let expected = [
        "h did not run in the same version for every run: 1 (",
        "Some traces do not say how their run ended, so all o",
        "100.0% of the steps of b in h count as 'other', so l",
        "100.0% of the shell commands of b in h start a progr",
    ];
    assert_eq!(starts(&now.warnings), expected);
    assert!(now.warnings[0].contains(": 1 (a); 2 (b); not recorded (c)."));
    assert_eq!(
        starts(&now.warnings_about(|cell| cell.agent == "a")),
        expected[1..2]
    );

    for field in ["unknown_versions", "unknown_ends"] {
        let mut earlier = serde_json::to_value(&now).unwrap();
        for cell in earlier["runs"].as_array_mut().unwrap() {
            cell.as_object_mut().unwrap().remove(field).unwrap();
        }
        let earlier: Report = serde_json::from_value(earlier).unwrap();
        assert_eq!(earlier.warnings_about(|_| true), now.warnings, "{field}");
        assert_eq!(
            earlier.warnings_about(|cell| cell.agent == "a"),
            now.warnings,
            "{field}"
        );
    }
}

/// Two runs in the format of Halbrand.
fn own() -> String {
    let line =
        |agent: &str| json!({"harness": "o", "agent": agent, "task": "t1", "action": "read"});
    format!("{}\n{}\n", line("a"), line("b"))
}

#[test]
fn files_in_the_format_of_halbrand_name_their_runs_themselves() {
    let root = folder();
    write(root.path(), "anywhere/else.jsonl", own());
    write(root.path(), "notes.jsonl", "{\"harness\": 1}\n");
    let found = read(&root).unwrap();
    assert_eq!(found.ignored, ["notes.jsonl"]);
    assert_eq!(found.runs.len(), 10);
    let import = plan_default(&root);
    assert!(import.trials.iter().any(|t| t.trial_id == "t1/o/a"));
    // One file can be a whole study.
    let file = root.path().join("anywhere/else.jsonl");
    let found = read_folder(&file, &Layout::default(), &ToolMap::default()).unwrap();
    assert_eq!(found.runs.len(), 2);
    assert_eq!(found.runs[0].file, "else.jsonl");
    // A mistake in it cannot be one failed run, because nothing says which one.
    write(root.path(), "anywhere/else.jsonl", own() + "{");
    let refused = problem(plan(&root, "{harness}/{agent}/{task}.json"));
    assert!(refused.contains("line 3 is not valid JSON"), "{refused}");
}

#[test]
fn a_mistake_in_the_first_line_does_not_hide_a_file() {
    let root = folder();
    let refused = |content: &str| {
        write(root.path(), "more/two.jsonl", content);
        problem(plan(&root, "{harness}/{agent}/{task}.json"))
    };
    let start = "more/two.jsonl cannot be read, and nothing else says which runs it holds: ";
    for (content, line) in [
        (own().replacen(':', "", 1), 1),
        (format!("\n\n{{\n{{\n{}", own()), 3),
    ] {
        let expected = format!("{start}line {line} is not valid JSON. Correct it, or ");
        let refused = refused(&content);
        assert!(refused.starts_with(&expected), "{refused}");
    }
    // A wrong or missing name is one too.
    let renamed = refused(&own().replacen("agent", "agnet", 1));
    assert!(renamed.contains("there is no field 'agnet'"), "{renamed}");
    let nameless = refused("{\"agent\": \"a\", \"task\": \"t1\", \"action\": \"read\"}");
    assert!(
        nameless.contains("line 1: 'harness' is missing"),
        "{nameless}"
    );
    // Neither is another object, wherever the first good line is.
    let comment = refused(&format!("{{\"comment\": \"mine\"}}\n{}", own()));
    assert!(
        comment.contains("line 1: there is no field 'comment'"),
        "{comment}"
    );
    let tenth = refused(&format!("{}{}", "{}\n".repeat(9), own()));
    assert!(tenth.contains("line 1: 'harness' is missing"), "{tenth}");
    // Lines can be longer than what is read of a file at first.
    let step = json!({"comment": "x".repeat(300_000), "agent": "a", "task": "t", "tool": "edit"});
    let long = refused(&format!("{step}\n{}", own()));
    assert!(
        long.contains("line 1: there is no field 'comment'"),
        "{long}"
    );
}

/// `>` in Windows PowerShell 5 writes UTF-16.
#[test]
fn files_in_the_format_of_halbrand_can_be_utf_16() {
    let root = folder();
    let units = |text: String| {
        format!("\u{FEFF}{text}")
            .encode_utf16()
            .collect::<Vec<u16>>()
    };
    let text = own().replace("\"o\"", "\"ö\"");
    let little = units(text.replace("ö", "ö1"))
        .into_iter()
        .flat_map(u16::to_le_bytes);
    let big = units(text.replace("ö", "ö2"))
        .into_iter()
        .flat_map(u16::to_be_bytes);
    write(root.path(), "little.jsonl", little.collect::<Vec<u8>>());
    write(root.path(), "big.jsonl", big.collect::<Vec<u8>>());
    write(
        root.path(),
        "marked.jsonl",
        format!("\u{FEFF}{}", text.replace("ö", "ö3")),
    );
    let found = read(&root).unwrap();
    assert!(found.ignored.is_empty(), "{:?}", found.ignored);
    let own = found.runs.iter().filter(|run| run.harness.starts_with('ö'));
    let own: BTreeSet<&str> = own.map(|run| &*run.harness).collect();
    assert_eq!(own, BTreeSet::from(["ö1", "ö2", "ö3"]));
}

/// Someone can add fields that have the names of our own format.
#[test]
fn a_row_of_openhands_is_known_by_its_history() {
    let root = folder();
    let call = json!({"function": {"name": "execute_bash", "arguments": {"command": "ls"}}});
    let more = [
        json!({"agent": "x", "status": "done"}),
        json!({"harness": "h", "agent": "x", "status": "done"}),
        json!({"harness": "h", "agent": "x", "task": "y", "status": "done"}),
    ];
    for more in more {
        let rows = ["a", "b"].map(|model| {
            let mut row = more.clone();
            row["instance_id"] = json!("t1");
            row["metadata"] = json!({"llm": {"model": model}});
            row["history"] = json!([{"role": "assistant", "tool_calls": [call]}]);
            row.to_string()
        });
        write(root.path(), "output.jsonl", rows.join("\n"));
        assert_eq!(read(&root).unwrap().outside.traces, ["output.jsonl"]);
        let runs = plan(&root, "*.jsonl").unwrap().report.runs;
        let runs = runs.iter().map(|c| (&*c.harness, &*c.agent, c.traces));
        let expected = [("openhands", "a", 1), ("openhands", "b", 1)];
        assert_eq!(runs.collect::<Vec<_>>(), expected, "{more}");
    }
}

/// A damaged history is one failed run, and not a file of another kind.
#[test]
fn a_wrong_first_row_does_not_hide_an_openhands_file() {
    let root = TempDir::new().unwrap();
    let call = json!({"function": {"name": "execute_bash", "arguments": {"command": "ls"}}});
    let row = |task: &str, model: &str, history: serde_json::Value| {
        json!({
            "instance_id": task,
            "metadata": {"llm": {"model": model}},
            "history": history,
        })
        .to_string()
    };
    let good = json!([{"role": "assistant", "tool_calls": [call]}]);
    let rows = [
        row("t1", "a", json!(7)),
        row("t2", "a", good.clone()),
        row("t1", "b", good.clone()),
        row("t2", "b", good),
    ];
    write(root.path(), "output.jsonl", rows.join("\n"));
    let report = plan(&root, "*.jsonl").unwrap().report;
    let cells: Vec<_> = report
        .runs
        .iter()
        .map(|c| (&*c.agent, c.traces, c.unreadable))
        .collect();
    assert_eq!(cells, [("a", 1, 1), ("b", 2, 0)]);
    let reason = &report.unreadable[0].reason;
    assert_eq!(
        reason,
        "it has an unexpected structure: 'history' is not a list"
    );

    // A line that is no row at all stops the import.
    write(
        root.path(),
        "output.jsonl",
        format!("{{}}\n{}", rows.join("\n")),
    );
    let refused = problem(plan(&root, "*.jsonl"));
    assert!(refused.contains("{agent} and {task}"), "{refused}");
}

#[test]
fn files_that_only_look_like_the_format_of_halbrand_are_ignored() {
    let root = folder();
    for (name, line) in [
        (
            "log.jsonl",
            json!({"agent": "a", "action": "start", "ts": 5}),
        ),
        (
            "results.jsonl",
            json!({"task": "t", "status": "resolved", "tokens": 5}),
        ),
    ] {
        write(root.path(), name, line.to_string());
    }
    let report = plan_default(&root).report;
    let ignored = ["log.jsonl", "results.jsonl"];
    assert_eq!(report.ignored_examples, ignored);
    assert_eq!((report.tasks, report.warnings), (2, vec![]));
}

/// The runs of one task in a study, as (agent, repeat).
fn repeats(found: &Found, task: &str) -> Vec<(String, Option<String>)> {
    let runs = found.runs.iter().filter(|run| run.task == task);
    runs.map(|run| (run.agent.clone(), run.repeat.clone()))
        .collect()
}

#[test]
fn a_path_can_number_files_that_hold_repeats_themselves() {
    for (ending, log, task) in [
        ("json", include_str!("fixtures/inspect.json"), "shop/shop-7"),
        (
            "jsonl",
            include_str!("fixtures/openhands_rows.jsonl"),
            "shop-7",
        ),
    ] {
        let root = TempDir::new().unwrap();
        for name in ["1-x", "2-x", "2-y"] {
            let log = log.replace("model-a", if name == "2-y" { "model-b" } else { "model-a" });
            write(root.path(), &format!("{name}.{ending}"), log);
        }
        let read = |layout: &str| {
            let layout = format!("{layout}.{ending}").parse().unwrap();
            read_folder(root.path(), &layout, &ToolMap::default())
        };
        let refused = read("*").unwrap_err().to_string();
        assert!(
            refused.contains("say with {run} in the layout"),
            "{refused}"
        );
        let refused = read("*-{run}").map(|found| repeats(&found, task));
        let refused = refused.unwrap_err().to_string();
        assert!(refused.contains("same in both paths"), "{refused}");
        let run = |model: &str, repeat: &str| (format!("example/{model}"), Some(repeat.to_owned()));
        assert_eq!(
            repeats(&read("{run}-*").unwrap(), task),
            [
                run("model-a", "1"),
                run("model-a", "1/2"),
                run("model-a", "2"),
                run("model-a", "2/2"),
                run("model-b", "2"),
                run("model-b", "2/2"),
            ]
        );
    }
}

#[test]
fn two_files_of_halbrand_with_the_same_run_say_where_to_number_it() {
    let root = TempDir::new().unwrap();
    write(root.path(), "1.jsonl", own());
    write(root.path(), "2.jsonl", own());
    for layout in ["*.jsonl", "{run}.jsonl"] {
        let refused = problem(plan(&root, layout));
        let end =
            "2.jsonl is the second. If they are repeats, tell them apart with 'run' in their \
                   lines";
        assert!(refused.ends_with(end), "{refused}");
    }
}

/// A session of Claude Code.
fn session(run: &str) -> String {
    let call = json!({"type": "tool_use", "id": "1", "name": "Bash", "input": {"command": "ls"}});
    let message = json!({"model": "m", "content": [call]});
    json!({"type": "assistant", "sessionId": run, "message": message}).to_string()
}

#[test]
fn traces_that_do_not_fit_the_layout_are_named_as_such() {
    let root = folder();
    write(root.path(), "h3/a/t1.jsonl", session("1"));
    write(root.path(), "h3/a/costs.jsonl", "{\"usd\": 1}\n");
    write(root.path(), "h3/a/notes.txt", "[2026-01-01] {\"usd\": 1}\n");
    let report = plan_default(&root).report;
    assert_eq!(
        report.ignored_examples,
        ["h3/a/costs.jsonl", "h3/a/notes.txt"]
    );
    assert_eq!(
        report.warnings,
        [
            "1 file with traces does not fit the layout {harness}/{agent}/{task}.json, so it is \
             not in the study, for example h3/a/t1.jsonl. The layout {harness}/{agent}/{task}.json* \
             fits it too."
        ]
    );
    write(root.path(), "h3/a/t2.jsonl", session("2"));
    let warning =
        "2 files with traces do not fit the layout {harness}/{agent}/{task}.json, so they \
                   are not in the study, for example h3/a/t1.jsonl. The layout \
                   {harness}/{agent}/{task}.json* fits them too.";
    assert_eq!(plan_default(&root).report.warnings, [warning]);
    let import = plan(&root, "{harness}/{agent}/{task}.json*").unwrap();
    let traces = import.report.runs.iter().map(|cell| cell.traces);
    assert_eq!(traces.sum::<usize>(), 10);

    // No small change of the layout fits this one.
    write(root.path(), "deep/h3/a/t1.json", numbered("deep"));
    let warnings = plan_default(&root).report.warnings.join("\n");
    assert!(
        warnings.contains("3 files with traces do not"),
        "{warnings}"
    );
    assert!(
        warnings.contains("or move them out of the folder."),
        "{warnings}"
    );
}

#[test]
fn a_trace_outside_the_layout_is_known_by_what_it_holds() {
    let outside = |name: &str, content: &[u8]| {
        let root = folder();
        write(root.path(), name, content);
        let found = read(&root).unwrap();
        let runs = found.runs.iter().map(|run| run.file.clone()).collect();
        let named = [
            runs,
            found.outside.traces,
            found.outside.packed,
            found.ignored,
            found
                .outside
                .damaged
                .into_iter()
                .map(|(file, _)| file)
                .collect(),
        ];
        let places: Vec<usize> = (0..5)
            .filter(|place| named[*place].iter().any(|file| file == name))
            .collect();
        assert_eq!(places.len(), 1, "{name}: {named:?}");
        places[0]
    };
    let (run, trace, packed, ignored, damaged) = (0, 1, 2, 3, 4);
    let of_run = numbered("1");
    for ending in ["", ".txt", ".log", ".JSON", ".json.bak"] {
        assert_eq!(outside(&format!("x/t{ending}"), of_run.as_bytes()), trace);
    }
    let text = ["\n[\n", &of_run, "]"].concat();
    assert_eq!(outside("x/t.txt", text.as_bytes()), ignored);
    let list = json!([{"role": "assistant", "tool_calls": [
        {"function": {"name": "bash", "arguments": "{}"}}
    ]}]);
    assert_eq!(outside("x/t.txt", format!("\n {list:#}").as_bytes()), trace);

    // A run that was cut short, or whose actions are hidden, is still a run.
    for status in ["RateLimitError", "AuthenticationError"] {
        let cut = of_run.replace("LimitsExceeded", status);
        assert_ne!(cut, of_run);
        assert_eq!(outside("x/t.json", cut.as_bytes()), trace, "{status}");
    }
    let newer = r#"{"trajectory_format": "mini-swe-agent-9", "messages": []}"#;
    assert_eq!(outside("x/t.json", newer.as_bytes()), trace);

    // These say which run they are, and others with the same content do not end like that.
    let own = own();
    assert_eq!(outside("x/t.JSONL", own.as_bytes()), run);
    assert_eq!(outside("x/t.txt", own.as_bytes()), trace);

    let gzip = b"\x1F\x8B\x08";
    assert_eq!(outside("x/t.json.gz", gzip), packed);
    assert_eq!(outside("x/t.traj.GZ", gzip), packed);
    // What a packed file holds does not show in its name.
    for name in ["x/t.tar.gz", "x/t.json", "x/t"] {
        assert_eq!(outside(name, gzip), packed, "{name}");
    }
    for start in [&b"\x28\xB5\x2F\xFD\x04"[..], b"\xFD7zXZ\0\0", b"BZh91AY"] {
        assert_eq!(outside("x/t", start), packed, "{start:?}");
    }
    assert_eq!(outside("x/t.zip", b"PK\x03\x04"), damaged);

    assert_eq!(outside("x/t.json", br#"{"usd": 1}"#), ignored);
    for name in ["x/t.json", "x/t.txt"] {
        let cut = &of_run.as_bytes()[..of_run.len() - 1];
        assert_eq!(outside(name, cut), damaged, "{name}");
    }
    let blank = " ".repeat(1 << 16);
    assert_eq!(outside("x/t.json", (blank + &of_run).as_bytes()), trace);
    let headed = format!("# exported\n{}", session("1"));
    assert_eq!(outside("x/t.jsonl", headed.as_bytes()), damaged);
    let typo = own.replace("action", "acton");
    assert_eq!(outside("x/t.ndjson", typo.as_bytes()), damaged);
    let hidden = r#"{"messages": [{"role": "assistant", "tool_calls": [{}]}]}"#;
    assert_eq!(outside("x/t.json", hidden.as_bytes()), damaged);
    let talk = br#"[{"role": "user", "content": "Hi"}, {"role": "assistant", "content": "Hi"}]"#;
    assert_eq!(outside("x/t.json", talk), ignored);
    assert_eq!(outside("x/t.txt", b""), ignored);
}

#[test]
fn a_packed_file_has_to_be_unpacked_first() {
    let root = folder();
    write(root.path(), "x/t1.json.gz", b"\x1F\x8B\x08");
    let one = "1 packed file is not in the study, for example x/t1.json.gz. Unpack what holds \
               traces first.";
    assert_eq!(plan_default(&root).report.warnings, [one]);
    write(root.path(), "x/t2.json.gz", b"\x1F\x8B\x08");
    let two = "2 packed files are not in the study, for example x/t1.json.gz. Unpack what holds \
               traces first.";
    assert_eq!(plan_default(&root).report.warnings, [two]);
    write(root.path(), "h1/a/t1.json", b"\x1F\x8B\x08");
    let import = plan_default(&root);
    let [unreadable] = &import.report.unreadable[..] else {
        panic!("one reason")
    };
    assert_eq!(unreadable.reason, "it is packed. Unpack it first");
}

#[test]
fn a_damaged_trace_outside_the_layout_is_named_with_its_problem() {
    let root = folder();
    write(root.path(), "x/t1.jsonl", session("1") + "\n{");
    let one = "1 file cannot be read, so it is not in the study. It may hold damaged traces, for \
               example x/t1.jsonl: line 2 is not valid JSON.";
    assert_eq!(plan_default(&root).report.warnings, [one]);
    write(root.path(), "x/t2.json", "{");
    let two = "2 files cannot be read, so they are not in the study. They may hold damaged \
               traces, for example x/t1.jsonl: line 2 is not valid JSON.";
    assert_eq!(plan_default(&root).report.warnings, [two]);
}

#[cfg(unix)]
#[test]
fn a_link_to_a_run_is_no_trace_outside_the_layout() {
    let root = folder();
    fs::create_dir(root.path().join("best")).unwrap();
    std::os::unix::fs::symlink("../h1/a/t1.json", root.path().join("best/run.json")).unwrap();
    let found = read(&root).unwrap();
    assert!(found.outside.traces.is_empty(), "{:?}", found.outside);
    assert_eq!(found.runs.len(), 8);
}

#[test]
fn nothing_that_fits_says_which_layout_would() {
    let root = TempDir::new().unwrap();
    write(root.path(), "h/a/t1.jsonl", session("1"));
    let refused = problem(plan(&root, "{harness}/{agent}/{task}.json"));
    let hint = "h/a/t1.jsonl is a trace, and the layout '{harness}/{agent}/{task}.json*' fits it";
    assert!(refused.ends_with(hint), "{refused}");
}

/// Two agents on the tasks 1 and 2 of one repository and on task 2 of another one.
fn grouped() -> TempDir {
    let root = TempDir::new().unwrap();
    for agent in ["a", "b"] {
        for task in ["django/1", "django/2", "flask/2"] {
            let run = format!("h/{agent}/{task}");
            write(root.path(), &format!("{run}.json"), numbered(&run));
        }
    }
    root
}

const GROUPED: &str = "{harness}/{agent}/{group}/{task}.json";

#[test]
fn tasks_can_belong_to_groups() {
    let root = grouped();
    fs::remove_file(root.path().join("h/b/django/2.json")).unwrap();
    write(root.path(), "h/b/flask/2.json", "broken");
    let import = plan(&root, GROUPED).unwrap();
    let trials: Vec<_> = import
        .trials
        .iter()
        .map(|t| {
            (
                &*t.trial_id,
                &*t.block_id,
                &*t.task,
                t.group.as_deref(),
                t.failed,
            )
        })
        .collect();
    let (django, flask) = (Some("django"), Some("flask"));
    assert_eq!(
        trials,
        [
            ("django/1/h/a", "django/1", "django/1", django, None),
            ("django/1/h/b", "django/1", "django/1", django, None),
            ("django/2/h/a", "django/2", "django/2", django, None),
            (
                "django/2/h/b",
                "django/2",
                "django/2",
                django,
                Some(Failure::NoTrace)
            ),
            ("flask/2/h/a", "flask/2", "flask/2", flask, None),
            (
                "flask/2/h/b",
                "flask/2",
                "flask/2",
                flask,
                Some(Failure::UnreadableTrace)
            ),
        ]
    );
    let study = parse_study_toml(&import.study_toml).unwrap();
    assert_eq!(study.group_by, ["group"]);
    assert_eq!(import.report.tasks, 3);
    let note = "Groups of related tasks: 2. The tasks of one group count as related. Tasks of two \
                groups are different ones even if they have the same name, such as 2 in django and \
                in flask.";
    assert_eq!(import.report.notes, [note]);
}

#[test]
fn tasks_without_groups_are_not_related() {
    let import = plan_default(&folder());
    let study = parse_study_toml(&import.study_toml).unwrap();
    assert!(study.group_by.is_empty() && !import.study_toml.contains("group_by"));
    assert!(import.trials.iter().all(|trial| trial.group.is_none()));
    assert!(import.report.notes.is_empty(), "{:?}", import.report.notes);
}

#[test]
fn the_name_of_a_task_can_start_with_its_group() {
    let root = TempDir::new().unwrap();
    for agent in ["a", "b"] {
        for task in ["scikit-learn__scikit-learn-10", "django__django-7"] {
            let run = format!("h/{agent}/{task}");
            write(root.path(), &format!("{run}.json"), numbered(&run));
        }
    }
    // Some files say the whole name.
    let whole = trace().replacen('{', "{\"instance_id\": \"django__django-7\", ", 1);
    write(root.path(), "h/a/django__django-7.json", &whole);
    let import = plan(&root, "{harness}/{agent}/{group}__{task}.json").unwrap();
    let blocks: BTreeSet<_> = import.trials.iter().map(|t| &*t.block_id).collect();
    let expected = ["django/django-7", "scikit-learn/scikit-learn-10"];
    assert_eq!(blocks, expected.into());
    assert_eq!(import.report.warnings, [""; 0]);
    let note = "Groups of related tasks: 2. The tasks of one group count as related.";
    assert_eq!(import.report.notes, [note]);
}

#[test]
fn a_file_can_say_the_group_in_the_name_of_its_task() {
    for (in_file, fits) in [
        ("django__7", true),
        ("django/7", true),
        ("django7", true),
        ("7", true),
        ("django", false),
        ("flask__7", false),
        ("django__17", false),
        ("django_x_7", false),
        ("django__7a", false),
    ] {
        let root = TempDir::new().unwrap();
        for agent in ["a", "b"] {
            let name = format!("{{\"instance_id\": \"{in_file}\", ");
            let text = numbered(agent).replacen('{', &name, 1);
            write(root.path(), &format!("h/{agent}/django/7.json"), text);
        }
        match plan(&root, GROUPED) {
            Ok(import) => assert!(fits && import.trials[0].task == "django/7", "{in_file}"),
            Err(ImportError::OtherTask { in_file: said, .. }) => {
                assert!(!fits && said == in_file, "{in_file}");
            }
            Err(problem) => panic!("{in_file}: {problem}"),
        }
    }
}

#[test]
fn a_group_that_can_be_split_off_in_several_ways_is_pointed_out() {
    let root = TempDir::new().unwrap();
    for agent in ["a", "b"] {
        let run = format!("h/{agent}/scikit-learn-10");
        write(root.path(), &format!("{run}.json"), numbered(&run));
    }
    let import = plan(&root, "{harness}/{agent}/{group}-{task}.json").unwrap();
    let warning = "h/a/scikit-learn-10.json was read as the harness 'h', the agent 'a' and the \
                   task 'scikit-learn/10'.";
    let [warned] = &import.report.warnings[..] else {
        panic!("{:?}", import.report.warnings)
    };
    assert!(warned.contains(warning), "{warned}");
}

#[test]
fn a_run_without_a_group_among_others_is_refused() {
    let root = grouped();
    let own = |group: serde_json::Value| json!({"harness": "k", "agent": "a", "task": "1", "group": group, "action": "read"});
    write(root.path(), "own.jsonl", own(json!(null)).to_string());
    assert_eq!(
        problem(plan(&root, GROUPED)),
        "the run of 1 by a in h (in h/a/django/1.json) names the group of its task, but the run of \
         1 by a in k (in own.jsonl) does not. Name the group of every run or of none. A task that \
         is related to no other one is a group of its own"
    );
    write(root.path(), "own.jsonl", own(json!("Django")).to_string());
    let refused = problem(plan(&root, GROUPED));
    assert!(
        refused.starts_with("the groups 'Django' and 'django' differ only in"),
        "{refused}"
    );
    write(root.path(), "own.jsonl", own(json!("django")).to_string());
    let import = plan(&root, GROUPED).unwrap();
    let ran = import
        .trials
        .iter()
        .filter(|trial| trial.block_id == "django/1");
    let ran: Vec<_> = ran.map(|t| (&*t.harness, &*t.agent)).collect();
    assert_eq!(ran, [("h", "a"), ("h", "b"), ("k", "a")]);
}

#[test]
fn a_group_that_looks_the_same_is_the_same() {
    let root = TempDir::new().unwrap();
    // The letter is one character, or an e with an accent.
    for (agent, group) in [("a", "caf\u{e9}"), ("b", "cafe\u{301}")] {
        let run = json!({
            "harness": "h", "agent": agent, "task": "1", "group": group, "action": "read",
        });
        write(root.path(), &format!("{agent}.jsonl"), run.to_string());
    }
    let import = plan_default(&root);
    assert_eq!((import.report.tasks, import.trials.len()), (1, 2));
}

#[test]
fn a_path_that_can_be_split_in_several_ways_is_pointed_out() {
    let root = TempDir::new().unwrap();
    for agent in ["gpt-5", "opus"] {
        let run = format!("mini-{agent}/t1.json");
        write(root.path(), &run, numbered(&run));
    }
    let warnings = plan(&root, "{harness}-{agent}/{task}.json")
        .unwrap()
        .report
        .warnings;
    let warning = "The layout can split 1 path into names in more than one way. For example, \
                   mini-gpt-5/t1.json was read as the harness 'mini-gpt', the agent '5' and the \
                   task 't1'. If that is wrong, ";
    assert!(
        warnings.iter().any(|w| w.starts_with(warning)),
        "{warnings:?}"
    );
    let clear = plan(&root, "mini-{agent}/{task}.json")
        .unwrap()
        .report
        .warnings;
    assert!(!clear.join("").contains("can split"), "{clear:?}");
    // What a file says about its own runs does not depend on its path.
    let own = TempDir::new().unwrap();
    write(own.path(), "a-b-c/runs.jsonl", self::own());
    let found = plan(&own, "{harness}-{agent}/{task}.jsonl").unwrap();
    assert!(!found.report.warnings.join("").contains("can split"));
}

#[test]
fn one_model_from_two_services_is_pointed_out() {
    let root = TempDir::new().unwrap();
    for (file, model) in [
        ("h1/1", "openai/GPT-5"),
        ("h2/1", "proxy/openai/gpt-5"),
        ("h2/2", "x/b"),
    ] {
        write(root.path(), &format!("{file}.json"), named("t1", model));
    }
    let warnings = plan(&root, "{harness}/*.json").unwrap().report.warnings;
    let warning = "The agents openai/GPT-5 and proxy/openai/gpt-5 seem to be the same model from \
                   different services, but they count as different agents. If they are the same, \
                   give them one name with {agent} in the layout.";
    assert!(warnings.iter().any(|w| w == warning), "{warnings:?}");
    assert_eq!(
        warnings.join("").matches("seem to be").count(),
        1,
        "{warnings:?}"
    );
}

#[test]
fn a_file_that_names_its_runs_needs_no_names_in_the_layout() {
    let inspect = include_str!("fixtures/inspect.json");
    let rows = include_str!("fixtures/openhands_rows.jsonl");
    for (name, log, layout) in [
        ("output.jsonl", rows, "*.jsonl"),
        ("logs.old/a.json", inspect, "*/*.json"),
    ] {
        let root = TempDir::new().unwrap();
        write(root.path(), "README.md", "about these runs");
        write(root.path(), name, log);
        let refused = problem(plan(&root, "{harness}/{agent}/{task}.json"));
        let hint = format!(". {name} names its runs itself, so the layout '{layout}' is enough");
        assert!(refused.contains(&hint), "{refused}");
        let layout = layout.parse().unwrap();
        let found = read_folder(root.path(), &layout, &ToolMap::default()).unwrap();
        assert_eq!(found.runs.len(), 4);
    }
    // Other files can have the names that the layout asks for.
    let root = TempDir::new().unwrap();
    write(root.path(), "h/a/t.json", "{}");
    write(root.path(), "output.jsonl", rows);
    let refused = problem(plan(&root, "{harness}/{agent}/{task}.json"));
    let hint = ". output.jsonl names its runs itself, so the layout '*.jsonl' is enough";
    assert!(refused.contains(hint), "{refused}");
    // This one does not name its task.
    let root = TempDir::new().unwrap();
    write(root.path(), "a.json", trace());
    let refused = problem(plan(&root, "{harness}/{agent}/{task}.json"));
    assert!(refused.ends_with("the agent and the task"), "{refused}");
}

#[test]
fn a_tool_must_be_known_in_every_run() {
    for (first, second) in [("a", "b"), ("b", "a")] {
        let root = TempDir::new().unwrap();
        let line =
            |agent: &str| json!({"harness": "o", "agent": agent, "task": "t", "tool": "poke"});
        let mut told = line(first);
        told["action"] = json!("edit");
        write(
            root.path(),
            "all.jsonl",
            format!("{told}\n{}\n", line(second)),
        );
        let asked = problem(plan(&root, "{harness}/{agent}/{task}.json"));
        assert!(
            asked.contains("poke = \"?\"  # 2 calls in 2 runs"),
            "{asked}"
        );
    }
}

#[test]
fn a_folder_of_openhands_events_is_one_trace() {
    let root = TempDir::new().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/openhands_events");
    for agent in ["a", "b"] {
        for file in fs::read_dir(&fixtures).unwrap() {
            let file = file.unwrap();
            let name = file.file_name().into_string().unwrap();
            let content = fs::read(file.path()).unwrap();
            write(
                root.path(),
                &format!("oh/{agent}/t1/events/{name}"),
                content,
            );
        }
        write(root.path(), &format!("oh/{agent}/t1/base_state.json"), "{}");
    }
    let import = plan(&root, "{harness}/{agent}/{task}/events").unwrap();
    let actions: Vec<_> = import.trials[0]
        .actions
        .iter()
        .map(|(_, a)| a.as_str())
        .collect();
    assert_eq!(actions, ["read", "edit", "test"]);
    assert_eq!((import.trials.len(), import.report.ignored_files), (2, 2));

    // Both agents have the same events. One more makes a difference.
    let copied = |import: &Import| {
        let mut warnings = import.report.warnings.iter();
        warnings.any(|text| text.starts_with("1 trace holds exactly the same as another one"))
    };
    assert!(copied(&import), "{:?}", import.report.warnings);
    let reply = json!({"kind": "MessageEvent", "source": "agent"}).to_string();
    write(root.path(), "oh/b/t1/events/event-00010-x.json", reply);
    let import = plan(&root, "{harness}/{agent}/{task}/events").unwrap();
    assert!(!copied(&import), "{:?}", import.report.warnings);
}

/// The numbers in the names say the order, also when there are more digits.
#[test]
fn a_missing_or_doubled_event_makes_an_openhands_run_unreadable() {
    let root = TempDir::new().unwrap();
    let event = |command: &str| {
        let arguments = json!({"command": command}).to_string();
        let call = json!({"arguments": arguments});
        json!({"kind": "ActionEvent", "tool_name": "terminal", "action": {"kind": "x"}, "tool_call": call})
            .to_string()
    };
    let write = |name: &str, content: &str| {
        write(
            root.path(),
            &format!("oh/a/t/events/event-{name}.json"),
            content,
        );
    };
    for number in 0..12 {
        write(&format!("{number}-x"), &event("ls"));
    }
    write("12-x", &event("rg x"));
    let read = || {
        read_folder(
            root.path(),
            &"{harness}/{agent}/{task}/events".parse().unwrap(),
            &ToolMap::default(),
        )
    };
    let run = read().unwrap().runs.remove(0);
    let actions = run.trace.unwrap().shared;
    let last = actions.last().unwrap();
    assert_eq!((actions.len(), last.1.as_str()), (13, "search"));
    let reason = || match read() {
        Err(ImportError::NoneReadable { reason, .. }) => reason,
        other => panic!("{other:?}"),
    };
    write("5-y", &event("pytest"));
    assert_eq!(reason(), "oh/a: two of its files hold the event 5");
    fs::remove_file(root.path().join("oh/a/t/events/event-5-x.json")).unwrap();
    fs::remove_file(root.path().join("oh/a/t/events/event-5-y.json")).unwrap();
    assert_eq!(reason(), "oh/a: its event 5 is missing");
    write("5-x", "{");
    assert_eq!(reason(), "oh/a: its event 5 is not valid JSON");
    fs::write(root.path().join("oh/a/t/events/event-5-x.json"), b"\xff").unwrap();
    let no_text = "oh/a: its event 5 cannot be read: it is not text in UTF-8 or UTF-16";
    assert_eq!(reason(), no_text);
}

#[cfg(unix)]
#[test]
fn a_run_with_events_of_its_own_is_no_link() {
    let root = TempDir::new().unwrap();
    let event = json!({"kind": "ActionEvent", "tool_name": "terminal", "tool_call":
        {"arguments": "{\"command\": \"ls\"}"}, "action": {"kind": "x"}});
    let link = |target: &str, name: &str| {
        let name = root.path().join(name);
        fs::create_dir_all(name.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(root.path().join(target), name).unwrap();
    };
    let first = "oh/b/t/events/event-0-x.json";
    for name in [
        first,
        "oh/b/t/events/event-1-x.json",
        "oh/c/t/events/event-1-x.json",
        "fork/events/event-1-x.json",
    ] {
        write(root.path(), name, event.to_string());
    }
    link(first, "oh/c/t/events/event-0-x.json");
    link(first, "fork/events/event-0-x.json");
    link("oh/b", "oh/a");
    link("oh/b/t", "latest");
    let layout = "{harness}/{agent}/{task}/events".parse().unwrap();
    let found = read_folder(root.path(), &layout, &ToolMap::default()).unwrap();
    let agents: Vec<&str> = found.runs.iter().map(|run| &*run.agent).collect();
    assert_eq!(agents, ["b", "c"]);
    assert_eq!(found.linked, ["oh/a/t/events"]);
    assert_eq!(found.outside.traces, ["fork/events"]);
}

#[test]
fn a_folder_of_packed_logs_needs_a_layout_without_names() {
    let root = TempDir::new().unwrap();
    // A ZIP file without parts.
    let empty = [&b"PK\x05\x06"[..], &[0; 18]].concat();
    write(root.path(), "logs/a.eval", &empty);
    let result = plan(&root, "logs/*.eval");
    let expected = "logs/a.eval cannot be read, and nothing else says which runs it holds: A ZIP \
                    file that is not a log of Inspect cannot be read. Unpack it first. ";
    let problem = problem(result);
    assert!(problem.starts_with(expected), "{problem}");
}

fn harbor_trial(root: &Path, name: &str, model: &str, more: serde_json::Value) {
    let info = json!({"name": "claude-code", "version": "2.1.0", "model_info": {"name": model}});
    let mut result = json!({"trial_name": name, "task_name": "t1", "agent_info": info});
    let fields = result.as_object_mut().unwrap();
    fields.extend(more.as_object().unwrap().clone());
    write(root, &format!("job/{name}/result.json"), result.to_string());
}

#[test]
fn harbor_trials_keep_their_reward_and_cost_and_can_have_the_newer_log() {
    let root = TempDir::new().unwrap();
    let ended = json!({
        "verifier_result": {"rewards": {"reward": 1.0}},
        "agent_result": {"cost_usd": 0.7},
    });
    harbor_trial(root.path(), "1", "a", ended);
    harbor_trial(root.path(), "2", "b", json!({"verifier_result": null}));
    harbor_trial(root.path(), "3", "b", json!({}));
    let old = include_str!("fixtures/atif_v1.json");
    let new = include_str!("fixtures/atif_v2.atif.jsonl");
    write(root.path(), "job/1/agent/trajectory.json", old);
    write(root.path(), "job/2/agent/trajectory.atif.jsonl", new);
    // Every trial has its settings beside its result, and only one that was cut off has no result.
    write(root.path(), "job/1/config.json", r#"{"trial_name": "1"}"#);
    // If both are there, the older one counts.
    write(
        root.path(),
        "job/3/agent/trajectory.json",
        format!("{old}\n"),
    );
    write(root.path(), "job/3/agent/trajectory.atif.jsonl", "broken");
    let import = plan(&root, "harbor").unwrap();
    let warnings = import.report.warnings.join("\n");
    assert!(!warnings.contains("result.json"), "{warnings}");
    let [first, second, third] = &import.trials[..] else {
        panic!("three trials")
    };
    assert_eq!(first.actions, second.actions);
    assert_eq!(first.actions, third.actions);
    assert_eq!(
        (&*third.trial_id, &*third.block_id),
        ("t1/claude-code/b/2", "t1/2")
    );
    let outcome = first.outcome.unwrap();
    assert_eq!((outcome.score, outcome.cost_usd), (Some(1.0), Some(0.7)));
    // The log knows the cost too.
    let outcome = second.outcome.unwrap();
    assert_eq!((outcome.score, outcome.cost_usd), (None, Some(0.6)));
    let plain = plan_default(&folder());
    assert!(plain.trials.iter().all(|trial| trial.outcome.is_none()));
}

#[test]
fn a_log_of_spans_in_a_trial_of_harbor_has_the_same_warnings_as_elsewhere() {
    let root = TempDir::new().unwrap();
    for (name, model) in [("1", "a"), ("2", "b")] {
        harbor_trial(root.path(), name, model, json!({}));
        let spans = include_str!("fixtures/otel_claude_code.jsonl");
        write(
            root.path(),
            &format!("job/{name}/agent/trajectory.json"),
            spans,
        );
    }
    let report = plan(&root, "harbor").unwrap().report;
    let left_out = "Tool calls in OpenTelemetry traces that a subagent made";
    let warnings = report.warnings.iter();
    let warnings = warnings.filter(|warning| warning.starts_with(left_out));
    assert_eq!(warnings.count(), 1, "{:?}", report.warnings);
}

#[test]
fn only_a_file_that_cannot_be_read_may_be_no_run_of_its_own() {
    let refused = |second: &str| {
        let root = TempDir::new().unwrap();
        write(root.path(), "h/a/1/t.json", trace());
        write(root.path(), "h/a/2/t.json", second);
        problem(plan(&root, "{harness}/{agent}/*/{task}.json"))
    };
    let unread = "h/a/2/t.json cannot be read, so it may be no run of its own";
    assert!(refused("{").contains(unread));
    // The file of a run that was cut short is still about a run.
    let cut_short = trace().replace("LimitsExceeded", "RateLimitError");
    let refused = refused(&cut_short);
    assert!(refused.contains("h/a/2/t.json is the second"), "{refused}");
    assert!(!refused.contains("cannot be read"), "{refused}");
}

#[test]
fn what_stands_beside_the_trials_of_harbor_is_read_or_named() {
    let root = TempDir::new().unwrap();
    let log = include_str!("fixtures/atif_v1.json");
    for (name, model) in [("1", "a"), ("2", "b")] {
        harbor_trial(root.path(), name, model, json!({}));
        write(
            root.path(),
            &format!("job/{name}/agent/trajectory.json"),
            log,
        );
        write(
            root.path(),
            &format!("job/{name}/agent/sessions/x.jsonl"),
            session(name),
        );
    }
    write(root.path(), "job/result.json", "{\"n_total_trials\": 2}");
    write(root.path(), "job/config.json", "{}");
    write(root.path(), "job/job.log", "started");
    // Everything has its place so far.
    let found = read_folder(root.path(), &Layout::Harbor, &ToolMap::default()).unwrap();
    assert_eq!(found.ignored, [""; 0]);
    assert_eq!(found.outside.traces, [""; 0]);

    let line = |agent: &str| {
        json!({"harness": "mine", "agent": agent, "task": "t1", "action": "read"}).to_string()
    };
    write(root.path(), "mine.jsonl", [line("a"), line("b")].join("\n"));
    write(root.path(), "notes.md", "# Notes");
    write(root.path(), "job/3/agent/trajectory.json", log);
    let import = plan(&root, "harbor").unwrap();
    let cells = import.report.runs.iter();
    let cells: Vec<_> = cells
        .map(|cell| (&*cell.harness, &*cell.agent, cell.traces))
        .collect();
    let expected = [
        ("claude-code", "a", 1),
        ("claude-code", "b", 1),
        ("mine", "a", 1),
        ("mine", "b", 1),
    ];
    assert_eq!(cells, expected);
    assert_eq!(import.report.ignored_examples, ["notes.md"]);
    let warning =
        "1 file with traces does not fit the layout harbor, so it is not in the study, for \
                   example job/3/agent/trajectory.json. Harbor writes a result.json for each \
                   trial, which says what ran. Import a trace without one by itself, with a \
                   layout that names the harness, the agent and the task.";
    assert!(
        import.report.warnings.contains(&warning.to_owned()),
        "{:?}",
        import.report.warnings
    );

    // A trial has the same names as a run in the other file.
    let same = line("a").replace("mine", "claude-code");
    write(root.path(), "mine.jsonl", same);
    let refused = problem(plan(&root, "harbor"));
    let expected =
        "there are two runs of t1 by a in claude-code, and mine.jsonl is the second. If \
                    they are repeats, tell them apart with 'run' in their lines";
    assert_eq!(refused, expected);
}

#[cfg(unix)]
#[test]
fn a_link_to_the_log_of_a_trial_is_no_other_trace() {
    let root = TempDir::new().unwrap();
    harbor_trial(root.path(), "1", "a", json!({}));
    let log = include_str!("fixtures/atif_v1.json");
    write(root.path(), "job/1/agent/trajectory.json", log);
    let link = |target: &str, name: &str| {
        std::os::unix::fs::symlink(target, root.path().join(name)).unwrap();
    };
    link("job/1/agent/trajectory.json", "best.json");
    link("job/1", "latest");
    let found = read_folder(root.path(), &Layout::Harbor, &ToolMap::default()).unwrap();
    assert_eq!(found.runs.len(), 1);
    assert!(found.outside.traces.is_empty(), "{:?}", found.outside);
    assert_eq!(found.ignored, [""; 0]);
}

#[test]
fn a_trial_of_harbor_can_be_imported_by_itself() {
    let root = TempDir::new().unwrap();
    harbor_trial(root.path(), "1", "a", json!({}));
    let trial = root.path().join("job/1");
    let log = include_str!("fixtures/atif_v1.json");
    write(&trial, "agent/trajectory.json", log);
    write(&trial, "agent/sessions/x.jsonl", session("1"));
    let found = read_folder(&trial, &Layout::Harbor, &ToolMap::default()).unwrap();
    assert_eq!(found.runs.len(), 1);
    assert_eq!(found.outside.traces, [""; 0]);
}

#[test]
fn a_folder_without_trials_is_no_job_of_harbor() {
    let root = TempDir::new().unwrap();
    write(root.path(), "h/a/t1.json", numbered("1"));
    let refused = problem(plan(&root, "harbor"));
    let end = "none of its folders has the result.json of a trial. h/a/t1.json is a trace, so say \
               in the layout (--layout on the command line) where its path names the harness, the \
               agent and the task";
    assert!(refused.ends_with(end), "{refused}");
}

#[test]
fn harbor_does_not_always_know_the_model_and_the_version() {
    let root = TempDir::new().unwrap();
    let nameless = json!({"agent_info": {"name": "x", "version": "", "model_info": {"name": ""}}});
    harbor_trial(root.path(), "1", "a", nameless);
    harbor_trial(root.path(), "2", "a", json!({}));
    let log = include_str!("fixtures/atif_v1.json");
    write(root.path(), "job/2/agent/trajectory.json", log);
    let found = read_folder(root.path(), &Layout::Harbor, &ToolMap::default()).unwrap();
    let runs = found.runs.iter();
    let named: Vec<_> = runs
        .map(|run| (&*run.agent, run.harness_version.as_deref()))
        .collect();
    assert_eq!(named, [("unknown", None), ("a", Some("2.1.0"))]);
}

#[test]
fn an_error_after_the_run_does_not_take_its_trace() {
    let root = TempDir::new().unwrap();
    let grading = [
        "AddTestsDirError",
        "DownloadVerifierDirError",
        "RewardFileEmptyError",
        "RewardFileNotFoundError",
        "VerifierOutputParseError",
        "VerifierTimeoutError",
    ];
    for error in grading.iter().chain(&["EnvironmentStartTimeoutError"]) {
        let more = json!({"exception_info": {"exception_type": error}});
        harbor_trial(root.path(), error, error, more);
        let log = include_str!("fixtures/atif_v1.json");
        write(
            root.path(),
            &format!("job/{error}/agent/trajectory.json"),
            log,
        );
    }
    let found = read_folder(root.path(), &Layout::Harbor, &ToolMap::default()).unwrap();
    for run in found.runs {
        let is_grading = grading.contains(&run.agent.as_str());
        assert_eq!(run.trace.is_ok(), is_grading, "{}", run.agent);
    }
}

#[test]
fn a_run_that_was_cut_short_has_a_cost_but_no_result() {
    let root = TempDir::new().unwrap();
    let line = |agent: &str, more: serde_json::Value| {
        let mut line = json!({"harness": "h", "agent": agent, "task": "t/1"});
        let fields = line.as_object_mut().unwrap();
        fields.extend(more.as_object().unwrap().clone());
        format!("{line}\n")
    };
    let end = |status| json!({"status": status, "score": 0, "solved": false, "cost_usd": 0.5});
    let runs = [
        line("a", end("completed")),
        line("b", json!({"action": "read"})),
        line("b", end("failed")),
    ];
    write(root.path(), "runs.jsonl", runs.concat());
    // This run was not cut short. Its trace only does not say what the agent did.
    let sample = json!({"id": 1, "messages": [], "scores": {"tests": {"value": "C"}}});
    let log = json!({"eval": {"task": "t", "model": "c"}, "samples": [sample]});
    write(root.path(), "h/c/log.json", log.to_string());
    let trials = plan(&root, "{harness}/{agent}/*.json").unwrap().trials;
    let outcomes = trials.iter().map(|trial| {
        let outcome = trial.outcome.unwrap();
        (outcome.score, outcome.solved, outcome.cost_usd)
    });
    let expected = [
        (Some(0.0), Some(false), Some(0.5)),
        (None, None, Some(0.5)),
        (Some(1.0), Some(true), None),
    ];
    assert_eq!(outcomes.collect::<Vec<_>>(), expected);
}

/// One part of a log of Terminus 2. It repeats what the parts before it hold.
fn part(copied: &[&str], own: &[&str], next: Option<&str>) -> String {
    let step = |command: &str, is_copied: bool| {
        let call = json!({"function_name": "Bash", "arguments": {"command": command}});
        json!({"source": "agent", "tool_calls": [call], "is_copied_context": is_copied})
    };
    let copied = copied.iter().map(|command| step(command, true));
    let steps: Vec<_> = copied.chain(own.iter().map(|c| step(c, false))).collect();
    json!({
        "schema_version": "ATIF-v1.7", "agent": {"name": "claude-code"}, "steps": steps,
        "final_metrics": {"total_cost_usd": steps.len()},
        "continued_trajectory_ref": next,
    })
    .to_string()
}

#[test]
fn a_harbor_log_can_go_on_in_other_files() {
    let root = TempDir::new().unwrap();
    harbor_trial(root.path(), "1", "a", json!({}));
    harbor_trial(root.path(), "2", "b", json!({}));
    let old = include_str!("fixtures/atif_v1.json");
    write(root.path(), "job/2/agent/trajectory.json", old);
    let write = |name: &str, content: &str| {
        write(root.path(), &format!("job/1/agent/{name}"), content);
    };
    let (second, third) = ("trajectory.cont-1.json", "trajectory.cont-2.json");
    write("trajectory.json", &part(&[], &["ls"], Some(second)));
    write(second, &part(&["ls"], &["rg x"], Some(third)));
    write(third, &part(&["ls", "rg x"], &["pytest"], None));
    let first = || plan(&root, "harbor").unwrap().trials.remove(0);
    let trial = first();
    let actions: Vec<_> = trial
        .actions
        .iter()
        .map(|(n, a)| (*n, a.as_str()))
        .collect();
    assert_eq!(actions, [(1, "read"), (2, "search"), (3, "test")]);
    // The last part has the cost of all.
    assert_eq!(trial.outcome.unwrap().cost_usd, Some(3.0));

    let reason = || {
        assert_eq!(first().failed, Some(Failure::UnreadableTrace));
        plan(&root, "harbor").unwrap().report.unreadable[0]
            .reason
            .clone()
    };
    let goes_on = |next: &str, problem: &str| format!("its log goes on in {next}, which {problem}");
    write(third, "{");
    assert_eq!(reason(), goes_on(third, "is not valid JSON"));
    write(third, r#"{"steps": 3}"#);
    let no_steps = "cannot be joined to it, because one of them has no steps";
    assert_eq!(reason(), goes_on(third, no_steps));
    write(third, &part(&[], &[], Some(second)));
    assert_eq!(reason(), goes_on(second, "was already part of it"));
    fs::remove_file(root.path().join("job/1/agent").join(third)).unwrap();
    assert_eq!(reason(), goes_on(third, "is missing"));
    // A name cannot lead to the files of another trial.
    let elsewhere = "../../2/agent/trajectory.json";
    write(second, &part(&[], &["ls"], Some(elsewhere)));
    assert_eq!(reason(), goes_on(elsewhere, "is missing"));
}

#[test]
fn harbor_logs_of_a_harness_without_rules_ask_for_them() {
    let root = TempDir::new().unwrap();
    for (n, model) in ["a", "b"].iter().enumerate() {
        harbor_trial(root.path(), &n.to_string(), model, json!({}));
        let log = include_str!("fixtures/atif_v1.json").replace("claude-code", "goose");
        write(root.path(), &format!("job/{n}/agent/trajectory.json"), log);
    }
    // The name in the result comes first, and Halbrand knows its tools.
    assert!(plan(&root, "harbor").is_ok());
    for n in ["0", "1"] {
        let path = root.path().join(format!("job/{n}/result.json"));
        let result = fs::read_to_string(&path)
            .unwrap()
            .replace("claude-code", "goose");
        fs::write(path, result).unwrap();
    }
    let asked = problem(plan(&root, "harbor"));
    assert!(
        asked.contains("[goose]\nBash = \"?\"  # 2 calls in 2 runs, with command\n"),
        "{asked}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// A task has as many repeats as the agent with the most good runs, whatever failed.
    #[test]
    fn good_runs_fill_the_repeats_of_a_task_in_order(
        agents in prop::collection::vec("[+-]{1,4}", 2..5)
            .prop_filter("a good run", |agents| agents.concat().contains('+')),
    ) {
        let agents: Vec<&str> = agents.iter().map(String::as_str).collect();
        let import = plan(&attempts(&agents), "{harness}/{agent}/{run}/{task}.json").unwrap();
        let good = |attempts: &str| attempts.matches('+').count();
        let repeats = agents.iter().map(|attempts| good(attempts)).max().unwrap();
        for (attempts, places) in agents.iter().zip(places(&import)) {
            let numbers = places.chars().map(|n| n.to_digit(10).unwrap() as usize);
            let placed: Vec<(char, usize)> = attempts.chars().zip(numbers).collect();
            let of_good = placed.iter().filter(|(attempt, _)| *attempt == '+');
            let of_good: Vec<usize> = of_good.map(|(_, number)| *number).collect();
            prop_assert_eq!(of_good, Vec::from_iter(1..=good(attempts)));
            let filled: BTreeSet<usize> = placed.iter().map(|(_, number)| *number).collect();
            prop_assert_eq!(filled, (1..=repeats.min(attempts.len())).collect());
        }
    }

    /// Whatever a trial's result holds, it is one run or one trial that nothing names.
    #[test]
    fn damaged_harbor_results_never_stop_the_import(
        field in prop::sample::select(vec![
            "/task_name", "/agent_info", "/agent_info/name", "/agent_info/version",
            "/agent_info/model_info", "/exception_info", "/exception_info/policy",
        ]),
        value in prop::sample::select(vec![json!(null), json!(7), json!([]), json!({}), json!("x")]),
    ) {
        let root = TempDir::new().unwrap();
        let info = json!({"name": "h", "version": "1", "model_info": {"name": "m"}});
        let good = json!({
            "trial_name": "x", "task_name": "t", "agent_info": info,
            "exception_info": {"exception_type": "E", "policy": {"has_valid_reward": true}},
        });
        let mut bad = good.clone();
        *bad.pointer_mut(field).unwrap() = value;
        write(root.path(), "j/1/result.json", bad.to_string());
        write(root.path(), "j/2/result.json", good.to_string());
        write(root.path(), "j/2/agent/trajectory.json", json!({
            "schema_version": "ATIF-v1", "agent": {"name": "opencode"},
            "steps": [{"source": "agent"}],
        }).to_string());
        let found = read_folder(root.path(), &Layout::Harbor, &ToolMap::default()).unwrap();
        prop_assert_eq!(found.runs.len() + found.nameless.len(), 2);
    }
}
