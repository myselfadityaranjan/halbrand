//! Folders of traces, with everything that goes wrong in real ones.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use halbrand_anor::parse_study_toml;
use halbrand_traces::{
    plan_study, read_folder, Failure, Found, Import, ImportError, Layout, CUTOFFS,
};
use proptest::prelude::*;
use serde_json::json;
use tempfile::TempDir;

/// A mini-swe-agent trace of one `ls`.
fn trace() -> String {
    json!({"messages": [{"role": "assistant", "content": "```bash\nls\n```"}]}).to_string()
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
                write(
                    root.path(),
                    &format!("{harness}/{agent}/{task}.json"),
                    trace(),
                );
            }
        }
    }
    root
}

fn read(root: &TempDir) -> Result<Found, ImportError> {
    read_folder(root.path(), &Layout::default())
}

fn plan(root: &TempDir, layout: &str) -> Result<Import, ImportError> {
    let found = read_folder(root.path(), &layout.parse()?)?;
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
    let nowhere = read_folder(&root.path().join("nowhere"), &Layout::default());
    assert!(matches!(nowhere, Err(ImportError::NoFolder { .. })));
    assert!(matches!(read(&root), Err(ImportError::NoFiles { .. })));
    write(root.path(), "deep/er/h1/a/t1.json", trace());
    assert!(problem(plan(&root, "{harness}/{agent}/{task}.json"))
        .contains("for example deep/er/h1/a/t1.json"));

    let root = TempDir::new().unwrap();
    write(root.path(), "job/trial/result.json", "{}");
    let text = problem(plan(&root, "{harness}/{agent}/{task}.json"));
    assert!(
        text.contains("1 files") && text.contains("--layout harbor"),
        "{text}"
    );

    write(root.path(), "job/trial/result.json", "[");
    let text = problem(plan(&root, "{harness}/{agent}/{task}.json"));
    assert!(
        text.contains("(1 times) was job/trial: not valid JSON"),
        "{text}"
    );
}

#[test]
fn harnesses_that_share_no_task_are_pointed_out() {
    let root = TempDir::new().unwrap();
    for agent in ["a", "b"] {
        write(root.path(), &format!("h1/{agent}/t1.traj.json"), trace());
        write(root.path(), &format!("h2/{agent}/t1.json"), trace());
    }
    let [warning] = &plan_default(&root).report.warnings[..] else {
        panic!("one warning")
    };
    assert!(warning.contains("t1.traj in h1 and t1 in h2"), "{warning}");
}

#[test]
fn versions_come_from_the_trace_or_the_path() {
    let root = folder();
    let newer = trace().replacen('{', r#"{"info": {"mini_version": "1.7.0"}, "#, 1);
    write(root.path(), "h1/a/t1.json", &newer);
    write(root.path(), "h1/a/t2.json", &newer);
    let report = plan_default(&root).report;
    assert_eq!(report.runs[0].versions.get("1.7.0"), Some(&2));
    let [warning] = &report.warnings[..] else {
        panic!("one warning")
    };
    assert!(warning.contains("1.7.0 (a); not recorded (b)"), "{warning}");
    // The path knows better, because someone wrote it there on purpose.
    let root = TempDir::new().unwrap();
    for agent in ["a", "b"] {
        write(root.path(), &format!("h-2.0/{agent}/t1.json"), &newer);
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
    for (n, agent) in ["a\u{1b}[31mred", "b\nc"].iter().enumerate() {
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
        text.contains(r"a\u{1b}[31mred") && text.contains(r"b\nc"),
        "{text}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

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
        let found = read_folder(root.path(), &Layout::Harbor).unwrap();
        prop_assert_eq!(found.runs.len() + found.nameless.len(), 2);
    }
}
