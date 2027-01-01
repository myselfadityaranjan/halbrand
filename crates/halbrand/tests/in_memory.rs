//! What can be said about a folder of traces without writing a study.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use halbrand::demo::{write_traces, DEFAULT_SEED};
use halbrand::{
    check_traces, diff, CheckReport, DiffAnswer, DiffOptions, DiffReport, Error, ImportOptions,
    Selection, Study,
};
use halbrand_check::diff::Unfair;
use serde_json::{json, Value};
use tempfile::tempdir;

/// Every file below a folder, with what it holds.
fn everything(folder: &Path) -> BTreeSet<(PathBuf, Vec<u8>)> {
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(everything(&path));
        } else {
            found.insert((path.clone(), fs::read(&path).unwrap()));
        }
    }
    found
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// Checks traces the long way.
fn imported(traces: &Path, study: &Path) -> CheckReport {
    let (study, _) = Study::import(traces, study, &ImportOptions::default()).unwrap();
    study.check().unwrap()
}

#[test]
fn traces_are_checked_as_if_they_were_imported_first() {
    let folder = tempdir().unwrap();
    let traces = folder.path().join("traces");
    write_traces(DEFAULT_SEED, &traces).unwrap();
    // One run has no trace, one was cut short, one did nothing, and one had another harness version.
    let quick = traces.join("editor/quick");
    let mut files: Vec<PathBuf> = fs::read_dir(&quick)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    files.sort();
    fs::remove_file(&files[0]).unwrap();
    let cut_short = fs::read_to_string(&files[1]).unwrap();
    fs::write(&files[1], cut_short.replace("completed", "failed")).unwrap();
    let nothing = fs::read_to_string(&files[2]).unwrap();
    fs::write(&files[2], nothing.lines().last().unwrap()).unwrap();
    let other = fs::read_to_string(&files[3]).unwrap();
    let version = "\"harness_version\":\"2\",\"status\"";
    fs::write(&files[3], other.replace("\"status\"", version)).unwrap();

    let before = everything(folder.path());
    let options = ImportOptions::default();
    let (check, import) = check_traces(&traces, &options, &Selection::default(), &|_| ()).unwrap();
    assert_eq!(everything(folder.path()), before);

    let long_way = imported(&traces, &folder.path().join("s.hb"));
    assert_eq!(check, long_way);
    assert_eq!(check.found.without_actions, 1);
    // Nothing says that the run without a trace failed.
    let [lost] = &check.found.lost_runs[..] else {
        panic!("{:?}", check.found.lost_runs)
    };
    assert_eq!((&*lost.agent, &*lost.harness), ("quick", "editor"));
    assert_eq!(
        (lost.failed, lost.missing, lost.runs),
        (1, 1, files.len() - 1)
    );
    let warnings = check.found.warnings();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings.iter().all(|w| check.warnings.contains(w)));
    assert!(check.warnings[0].starts_with("editor did not run in the same version"));
    assert_eq!(import.unreadable.len(), 1);

    // Some of the agents are like a folder that holds no others.
    let some = Selection {
        agents: names(&["quick", "twin-a"]),
        harnesses: Vec::new(),
    };
    let (some, _) = check_traces(&traces, &options, &some, &|_| ()).unwrap();
    for harness in ["editor", "terminal"] {
        for agent in ["careful", "twin-b"] {
            fs::remove_dir_all(traces.join(harness).join(agent)).unwrap();
        }
    }
    assert_eq!(some, imported(&traces, &folder.path().join("two.hb")));
}

/// A mini-swe-agent trace of some commands. `name` makes it differ from others.
fn mini(name: &str, version: Option<&str>, commands: &[&str]) -> String {
    let replies = commands.iter().map(
        |command| json!({ "role": "assistant", "content": format!("```bash\n{command}\n```") }),
    );
    let replies: Vec<Value> = replies.collect();
    let info = json!({
        "exit_status": "Submitted",
        "submission": "",
        "mini_version": version,
        "model_stats": { "api_calls": commands.len(), "instance_cost": 0.0 },
    });
    json!({ "name": name, "info": info, "messages": replies }).to_string()
}

/// `careful` and `quick` ran in the editor and the terminal, and `lone` only in the shell. `careful`
/// was there as well.
fn uneven(folder: &Path) {
    let places = [
        ("editor", "careful"),
        ("editor", "quick"),
        ("terminal", "careful"),
        ("terminal", "quick"),
        ("shell", "careful"),
        ("shell", "lone"),
    ];
    for (harness, agent) in places {
        // Nobody else ran the last two tasks of `lone`.
        let tasks = if agent == "lone" { 4..12 } else { 0..10 };
        for task in tasks {
            let name = format!("{harness}/{agent}/{task:02}.json");
            let commands: &[&str] = match agent {
                "careful" => &["cat a.py", "pytest", "cat b.py"],
                _ if task % 3 == 0 => &["sed -i s/a/b/ a.py"],
                _ => &["sed -i s/a/b/ a.py", "pytest"],
            };
            let version = (agent != "lone").then_some(if agent == "quick" { "2" } else { "1" });
            let content = match name.as_str() {
                "terminal/quick/03.json" => "{".to_owned(),
                // Two files that hold the same.
                "editor/quick/04.json" | "shell/lone/04.json" => mini("copy", version, commands),
                "shell/careful/04.json" => {
                    mini("copy", Some("2"), &["sed -i s/a/b/ a.py", "pytest"])
                }
                _ => mini(&name, version, commands),
            };
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
    }
}

/// Every choice from a list, from none of it to all.
fn choices(all: &[&str]) -> Vec<Vec<String>> {
    let is_in = |choice: usize, i: usize| choice >> i & 1 == 1;
    let choose = |choice| {
        let chosen = all.iter().enumerate().filter(|(i, _)| is_in(choice, *i));
        chosen.map(|(_, name)| (*name).to_owned()).collect()
    };
    (0..1 << all.len()).map(choose).collect()
}

#[test]
fn any_part_of_a_folder_is_checked_like_that_part_of_its_study() {
    let folder = tempdir().unwrap();
    let traces = folder.path().join("traces");
    uneven(&traces);
    let options = ImportOptions::default();
    let (study, report) = Study::import(&traces, folder.path().join("s.hb"), &options).unwrap();
    assert!(report.warnings.len() > 3, "{:?}", report.warnings);
    let check = |agents: &[String], harnesses: &[String]| {
        let only = Selection {
            agents: agents.to_vec(),
            harnesses: harnesses.to_vec(),
        };
        let of_study = study
            .check_some(&only, &|_| ())
            .map_err(|error| error.to_string());
        let of_traces = check_traces(&traces, &options, &only, &|_| ());
        let of_traces = of_traces.map(|(check, _)| check).map_err(|e| e.to_string());
        assert_eq!(of_traces, of_study, "{only:?}");
        of_study
    };
    let mut refused = BTreeSet::new();
    for agents in choices(&["careful", "quick", "lone"]) {
        for harnesses in choices(&["editor", "terminal", "shell"]) {
            refused.extend(check(&agents, &harnesses).err());
        }
    }
    let nowhere = |agent: &str, places: &str| {
        format!(
            "the agent '{agent}' has no run in the chosen harnesses, only in {places}; choose others"
        )
    };
    let expected = [
        "a check needs at least two agents".to_owned(),
        nowhere("lone", "shell"),
        nowhere("quick", "editor and terminal"),
    ];
    assert_eq!(refused, BTreeSet::from(expected));

    // Nobody asked about `lone`, and it did not run there.
    let both = check(&[], &names(&["editor", "terminal"])).unwrap();
    let compared = both.found.comparisons.iter();
    let compared: Vec<_> = compared.map(|c| c.agents.clone()).collect();
    assert_eq!(compared, [["careful", "quick"]]);
}

#[test]
fn a_warning_takes_no_row_from_the_tables() {
    let folder = tempdir().unwrap();
    let traces = folder.path().join("traces");
    write_traces(DEFAULT_SEED, &traces).unwrap();
    let options = ImportOptions::default();
    let (mut check, _) = check_traces(&traces, &options, &Selection::default(), &|_| ()).unwrap();
    let without = check.to_string();
    // It is long enough to have left some out already.
    assert!(
        without.contains(" more, listed in the JSON report"),
        "{without}"
    );
    check.warnings = vec!["Something is odd.".to_owned(); 9];
    let warnings = "\nWarning: Something is odd.\n".repeat(9);
    assert_eq!(check.to_string(), without + &warnings);
}

#[test]
fn some_agents_of_a_study_can_be_checked_without_changing_its_report() {
    let folder = tempdir().unwrap();
    let traces = folder.path().join("traces");
    write_traces(DEFAULT_SEED, &traces).unwrap();
    let options = ImportOptions::default();
    let (study, _) = Study::import(&traces, folder.path().join("s.hb"), &options).unwrap();

    let some = |agents: &[&str], harnesses: &[&str]| Selection {
        agents: names(agents),
        harnesses: names(harnesses),
    };
    let twins = some(&["twin-a", "twin-b"], &[]);
    let check = study.check_some(&twins, &|_| ()).unwrap();
    assert_eq!(
        check,
        check_traces(&traces, &options, &twins, &|_| ()).unwrap().0
    );
    assert_eq!(check.found.comparisons.len(), 1);
    assert!(study.bundle().read_report("check.json").is_err());
    // Someone has seen how the agents act on every task.
    assert!(study.bundle().manifest().unwrap().checked_before_split);

    let whole = study.check().unwrap();
    study.check_some(&some(&[], &["editor"]), &|_| ()).unwrap();
    let stored = study.bundle().read_report("check.json").unwrap();
    let stored: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(stored, serde_json::to_value(&whole).unwrap());

    for (wrong, problem) in [
        (
            some(&["twin-a", "twin-c"], &[]),
            "no run has the agent 'twin-c'; choose among careful, quick, twin-a and twin-b",
        ),
        (
            some(&[], &["shell"]),
            "no run has the harness 'shell'; choose among editor and terminal",
        ),
        (
            some(&[], &["a\nb"]),
            "no run has the harness 'a\\nb'; choose among editor and terminal",
        ),
    ] {
        for error in [
            study.check_some(&wrong, &|_| ()).unwrap_err(),
            check_traces(&traces, &options, &wrong, &|_| ()).unwrap_err(),
        ] {
            assert_eq!(error.to_string(), problem);
        }
    }
}

/// How one run went, as a line for its end.
#[derive(Clone)]
struct Run {
    agent: &'static str,
    task: usize,
    actions: &'static [&'static str],
    end: Value,
}

fn run(agent: &'static str, task: usize, solved: bool) -> Run {
    Run {
        agent,
        task,
        actions: if task.is_multiple_of(2) {
            &["read", "edit", "test"]
        } else {
            &["read", "read", "edit"]
        },
        end: json!({ "status": "completed", "solved": solved, "cost_usd": 0.5 }),
    }
}

/// Writes runs in the format of Halbrand itself.
fn write(path: &Path, runs: &[Run]) {
    let mut lines = String::new();
    for run in runs {
        let line = |more: Value| {
            let mut line = json!({
                "harness": "mini",
                "agent": run.agent,
                "task": format!("task-{}", run.task),
            });
            let fields = line.as_object_mut().unwrap();
            fields.extend(more.as_object().unwrap().clone());
            line.to_string() + "\n"
        };
        for action in run.actions {
            lines += &line(json!({ "action": action }));
        }
        if !run.end.is_null() {
            lines += &line(run.end.clone());
        }
    }
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, lines).unwrap();
}

/// 60 tasks. The old version solves all of them, and the new one fails in every third.
fn versions() -> [Vec<Run>; 2] {
    [
        (0..60).map(|task| run("v1", task, true)).collect(),
        (0..60).map(|task| run("v2", task, task % 3 > 0)).collect(),
    ]
}

fn between(old: &Path, new: &Path, options: &DiffOptions) -> DiffReport {
    diff(old, new, options, &|_| ()).unwrap()
}

/// The two agents to compare.
fn agents(old: &str, new: &str) -> DiffOptions {
    DiffOptions {
        agents: Some([old.to_owned(), new.to_owned()]),
        ..DiffOptions::default()
    }
}

#[test]
fn traces_and_studies_are_compared_alike() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let [old, mut new] = versions();
    // A task that only the old version has, and a run without a readable end.
    new.pop();
    new[0].end = json!({ "status": "failed", "reason": "the machine stopped" });
    write(&at("old/runs.jsonl"), &old);
    write(&at("new/runs.jsonl"), &new);
    let traces = between(&at("old"), &at("new"), &DiffOptions::default());
    assert_eq!(traces.found.answer(), DiffAnswer::Worse);
    assert_eq!((traces.found.old.runs, traces.found.new.runs), (60, 59));
    let results = &traces.found.comparison.as_ref().unwrap().results;
    let worse: Vec<&str> = results.worse.iter().map(|task| &*task.task).collect();
    assert!(
        worse.contains(&"task-0") && worse.contains(&"task-3"),
        "{worse:?}"
    );
    let [warning] = &traces.warnings[..] else {
        panic!("{:?}", traces.warnings)
    };
    assert_eq!(
        warning,
        "1 run of the new version cannot be used, because the trace cannot be read or something \
         other than the agent ended the run. Such a run counts as failed, unless its score is \
         known."
    );

    // The same runs in one study, where the missing one is a run that failed.
    write(&at("both/runs.jsonl"), &[old, new].concat());
    let options = ImportOptions::default();
    Study::import(at("both"), at("both.hb"), &options).unwrap();
    let before = everything(folder.path());
    let both = agents("v1", "v2");
    for (from, to) in [
        ("both.hb", "both.hb"),
        ("both", "both.hb"),
        ("both.hb", "new"),
    ] {
        let same = between(&at(from), &at(to), &both);
        assert_eq!(same.found, traces.found, "{from} and {to}");
    }
    assert_eq!(everything(folder.path()), before);
}

#[test]
fn a_folder_gives_the_same_warnings_as_its_study() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let [mut old, mut new] = versions();
    // Nobody knows how these runs ended.
    for run in old.iter_mut().chain(&mut new[10..12]) {
        run.end = Value::Null;
    }
    // These have no trace that can be read, and one of them has a score all the same.
    for run in &mut new[..3] {
        run.end = json!({ "status": "failed", "reason": "the machine stopped" });
    }
    new[2].end["score"] = 1.0.into();
    write(&at("old/runs.jsonl"), &old);
    write(&at("new/runs.jsonl"), &new);
    write(&at("both/runs.jsonl"), &[old, new].concat());
    Study::import(at("both"), at("both.hb"), &ImportOptions::default()).unwrap();
    let ends = |runs: usize| {
        format!(
            "Some traces do not say how their run ended, so all of these runs count as complete: \
             {runs} in mini. Take out those that the machine or the model's service cut short."
        )
    };
    let unreadable = |which: &str| {
        format!(
            "3 runs of the {which} version cannot be used, because the trace cannot be read or \
             something other than the agent ended the run. Such a run counts as failed, unless its \
             score is known."
        )
    };
    for place in ["both.hb", "both"] {
        for (options, which) in [(agents("v1", "v2"), "new"), (agents("v2", "v1"), "old")] {
            let report = between(&at(place), &at(place), &options);
            assert_eq!(report.warnings, [ends(62), unreadable(which)], "{place}");
        }
    }
    // A folder with one agent is too little for a study, but not for this.
    let apart = between(&at("old"), &at("new"), &DiffOptions::default());
    assert_eq!(apart.warnings, [ends(60), ends(2), unreadable("new")]);
}

/// Everything that can be odd about runs, but only in those of `third`.
fn third_is_odd() -> Vec<Run> {
    let [old, new] = versions();
    let mut runs = [old, new].concat();
    let third = (0..60).map(|task| {
        let mut run = run("third", task, true);
        match task {
            // Another version of the harness, and a trace that cannot be read.
            0..20 => run.end["harness_version"] = "2".into(),
            20 => run.end = json!({ "status": "failed", "reason": "the machine stopped" }),
            // Nobody knows how these ended.
            21..40 => run.end = Value::Null,
            _ => {}
        }
        run
    });
    runs.extend(third);
    runs
}

#[test]
fn warnings_are_only_about_the_agents_that_are_compared() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    write(&at("all/runs.jsonl"), &third_is_odd());
    let options = ImportOptions::default();
    let (study, report) = Study::import(at("all"), at("all.hb"), &options).unwrap();
    assert!(report.warnings.len() >= 2, "{:?}", report.warnings);

    for (old, new) in [
        ("all", "all"),
        ("all.hb", "all.hb"),
        ("all", "all.hb"),
        ("all.hb", "all"),
    ] {
        let report = between(&at(old), &at(new), &agents("v1", "v2"));
        assert_eq!(report.warnings, [""; 0], "{old} and {new}");
    }
    let odd = |place: &str| between(&at(place), &at(place), &agents("v1", "third")).warnings;
    assert_eq!(odd("all"), odd("all.hb"));
    assert_eq!(odd("all").len(), report.warnings.len() + 1);

    let some = Selection {
        agents: names(&["v1", "v2"]),
        harnesses: Vec::new(),
    };
    let warnings = study.check_some(&some, &|_| ()).unwrap().warnings;
    assert_eq!(warnings, [""; 0]);
    let (check, _) = check_traces(at("all"), &options, &some, &|_| ()).unwrap();
    assert_eq!(check.warnings, [""; 0]);
}

#[test]
fn a_folder_can_be_written_in_two_ways() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    write(&at("all/runs.jsonl"), &third_is_odd());
    fs::write(at("all/notes.txt"), "to do").unwrap();
    let both = agents("v1", "third");
    let report = between(&at("all"), &at("all"), &both);
    let ignored = |warning: &&String| warning.contains("1 file in ");
    assert_eq!(report.warnings.iter().filter(ignored).count(), 1);
    let versions = |warning: &String| warning.starts_with("mini did not run in the same version");
    assert!(report.warnings.iter().any(versions), "{report}");
    assert_eq!(between(&at("all"), &at("all/../all"), &both), report);
}

#[test]
fn a_check_of_one_agent_is_refused_alike_for_traces_and_studies() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let [old, new] = versions();
    write(&at("old/runs.jsonl"), &old);
    write(&at("both/runs.jsonl"), &[old, new].concat());
    let options = ImportOptions::default();
    let (study, _) = Study::import(at("both"), at("both.hb"), &options).unwrap();
    let one = Selection {
        agents: names(&["v1"]),
        harnesses: Vec::new(),
    };
    for error in [
        study.check_some(&one, &|_| ()).unwrap_err(),
        check_traces(at("both"), &options, &one, &|_| ()).unwrap_err(),
        check_traces(at("old"), &options, &Selection::default(), &|_| ()).unwrap_err(),
    ] {
        assert_eq!(error.to_string(), "a check needs at least two agents");
    }
}

#[test]
fn a_cost_below_zero_is_not_known() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    for (agent, cost) in [("v1", 0.5), ("v2", 0.25)] {
        for task in 0..12 {
            // A cost below zero stands for one that the harness does not know.
            let cost = if task == 0 { -1.0 } else { cost };
            let trace = json!({
                "trajectory_format": "mini-swe-agent-1",
                "info": { "exit_status": "Submitted", "model_stats": { "instance_cost": cost } },
                "messages": [{ "role": "assistant", "content": "```bash\nls\n```" }],
            });
            let file = at("both").join(format!("mini/{agent}/task-{task}.json"));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, trace.to_string()).unwrap();
        }
    }
    Study::import(at("both"), at("both.hb"), &ImportOptions::default()).unwrap();
    for place in ["both", "both.hb"] {
        let report = between(&at(place), &at(place), &agents("v1", "v2"));
        let cost = report.found.comparison.unwrap().cost.unwrap();
        assert_eq!((cost.old, cost.new, cost.tasks), (0.5, 0.25, 11), "{place}");
    }
}

#[test]
fn a_folder_of_traces_may_hold_a_manifest_of_another_program() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let [old, new] = versions();
    write(&at("old/runs.jsonl"), &old);
    write(&at("new/runs.jsonl"), &new);
    fs::write(at("new/manifest.json"), r#"{"name": "web-app"}"#).unwrap();
    let report = between(&at("old"), &at("new"), &DiffOptions::default());
    assert_eq!(report.found.answer(), DiffAnswer::Worse);
    let ignored = format!(
        "1 file in {} was ignored, because it is not a trace or does not fit the layout: \
         manifest.json.",
        at("new").display()
    );
    assert_eq!(report.warnings, std::slice::from_ref(&ignored));
    let same = between(&at("new"), &at("new"), &DiffOptions::default());
    assert_eq!(same.warnings, [ignored]);

    // A study does not need a name that says so.
    write(&at("both/runs.jsonl"), &[old, new].concat());
    Study::import(at("both"), at("study"), &ImportOptions::default()).unwrap();
    let report = between(&at("study"), &at("study"), &agents("v1", "v2"));
    assert_eq!(report.found.answer(), DiffAnswer::Worse);
}

#[test]
fn a_file_can_have_a_name_that_no_run_could_have() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let odd = "runs of (last) week ".repeat(5) + ".jsonl";
    let [old, new] = versions();
    write(&at("old").join(&odd), &old);
    write(&at("new").join(&odd), &new);
    let report = between(&at("old"), &at("new"), &DiffOptions::default());
    assert_eq!(report.found.answer(), DiffAnswer::Worse);
}

#[test]
fn one_agent_must_be_chosen_on_each_side() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let [old, new] = versions();
    write(&at("both/runs.jsonl"), &[old, new].concat());
    let error = |options: &DiffOptions| {
        let error = diff(at("both"), at("both"), options, &|_| ()).unwrap_err();
        error.to_string()
    };
    assert_eq!(
        error(&DiffOptions::default()),
        "the old version holds runs of several agents (v1 and v2); choose one"
    );
    assert_eq!(
        error(&agents("v1", "v3")),
        "no run has the agent 'v3'; choose among v1 and v2"
    );
}

#[test]
fn tasks_kept_for_a_sealed_test_are_not_compared() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let [old, new] = versions();
    write(&at("both/runs.jsonl"), &[old, new].concat());
    let options = ImportOptions::default();
    let (study, _) = Study::import(at("both"), at("s.hb"), &options).unwrap();
    study.plan().unwrap();
    let kept = study.check().unwrap().found.tasks_held_back;
    assert!(kept > 5);
    // It does not matter which of the two sides keeps them.
    for (old, new) in [("s.hb", "s.hb"), ("s.hb", "both"), ("both", "s.hb")] {
        let report = between(&at(old), &at(new), &agents("v1", "v2"));
        assert_eq!(report.found.old.tasks, 60 - kept);
        assert_eq!(report.found.new.tasks, 60 - kept);
        let expected = format!("{kept} tasks are kept for a sealed test and not compared.");
        assert_eq!(report.warnings, [expected]);
    }
}

#[test]
fn whether_a_task_was_solved_is_not_compared_with_a_score() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let [old, mut new] = versions();
    for run in &mut new {
        run.end = json!({ "status": "completed", "score": 0.5 });
    }
    write(&at("old/runs.jsonl"), &old);
    write(&at("new/runs.jsonl"), &new);
    let report = between(&at("old"), &at("new"), &DiffOptions::default());
    let text = report.to_string();
    assert!(
        text.contains("There are no scores for both versions"),
        "{text}"
    );
}

#[test]
fn withdrawn_runs_and_runs_that_lost_events_are_not_used() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let [old, new] = versions();
    write(&at("both/runs.jsonl"), &[old, new].concat());
    let options = ImportOptions::default();
    let (study, _) = Study::import(at("both"), at("s.hb"), &options).unwrap();
    study.withdraw("task-1/mini/v2", "asked").unwrap();
    let mut assignments = study.bundle().tables().unwrap().assignments;
    let lost = assignments
        .iter_mut()
        .find(|a| a.trial_id == "task-2/mini/v2");
    lost.unwrap().dropped_events = 3;
    study.bundle().write_assignments(&assignments).unwrap();

    let report = between(&at("s.hb"), &at("s.hb"), &agents("v1", "v2"));
    let version = &report.found.new;
    assert_eq!((version.runs, version.crashed), (59, 0));
    // The run ended well and has a result, but what is left of its events is not all it did.
    assert_eq!(version.without_actions, 1);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn the_settings_reach_the_comparison() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let [old, new] = versions();
    write(&at("old/runs.jsonl"), &old);
    write(&at("new/runs.jsonl"), &new[..20]);
    let answer = |change: fn(&mut DiffOptions)| {
        let mut options = DiffOptions::default();
        change(&mut options);
        diff(at("old"), at("new"), &options, &|_| ()).map(|report| report.found.comparison)
    };
    let refused = answer(|_| ()).unwrap().unwrap_err();
    assert!(
        matches!(refused, Unfair::DifferentTasks { .. }),
        "{refused:?}"
    );
    let partial = answer(|o| o.partial = true).unwrap().unwrap();
    assert!(partial.partial && partial.results.margin == 0.05);
    let wide = answer(|o| (o.partial, o.margin) = (true, 0.5)).unwrap();
    assert_eq!(wide.unwrap().results.margin, 0.5);
    let error = answer(|o| o.scores = Some([2.0, 3.0])).unwrap_err();
    assert!(
        error.to_string().contains("scores go from 2 to 3"),
        "{error}"
    );

    let stopped = DiffOptions::default();
    stopped.import.stop.stop();
    let error = diff(at("old"), at("new"), &stopped, &|_| ()).unwrap_err();
    assert!(matches!(error, Error::Stopped), "{error}");
}

/// A run that crashed counts as failed, but one score must not hide the results of all others.
#[test]
fn a_comparison_of_versions_uses_the_kind_of_result_that_more_runs_have() {
    let folder = tempdir().unwrap();
    for (version, solved) in [("old", 1), ("new", 3)] {
        let mut lines = String::new();
        for task in 0..40 {
            let mut run = json!({
                "harness": "h", "agent": "a", "task": format!("t{task}"),
                "status": "completed", "solved": task % solved == 0,
            });
            if (version, task) == ("new", 0) {
                run["score"] = json!(1.0);
            }
            lines += &format!("{run}\n");
        }
        fs::write(folder.path().join(format!("{version}.jsonl")), lines).unwrap();
    }
    let file = |version: &str| folder.path().join(format!("{version}.jsonl"));
    let report = diff(file("old"), file("new"), &DiffOptions::default(), &|_| ()).unwrap();
    assert_eq!(report.found.answer(), DiffAnswer::Worse);
    let warning = "Of 80 runs with a result, 1 recorded a score and 80 whether they solved their \
                   task. The two cannot be compared with each other, so only the latter is \
                   compared.";
    assert_eq!(report.warnings, [warning]);
}
