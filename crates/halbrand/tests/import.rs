//! Studies made from folders of traces.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use common::{files, trace, traces, write};
use halbrand::records::LabelSource::SelfDeclared;
use halbrand::records::{Factor, OutcomeRecord, TerminalStatus};
use halbrand::{check_traces, diff, Answer, DiffOptions, Error, ImportOptions, Selection, Study};
use halbrand_bundle::BundleError;
use halbrand_check::ScoreVerdict;
use halbrand_traces::ImportError;
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};

fn import(folder: &TempDir, options: &ImportOptions) -> Result<Study, Error> {
    let traces = folder.path().join("traces");
    Study::import(traces, folder.path().join("s.hb"), options).map(|(study, _)| study)
}

fn names(folder: &Path) -> BTreeSet<String> {
    let entries = fs::read_dir(folder).unwrap();
    entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn an_import_keeps_every_run_and_what_it_found() {
    let folder = traces(3);
    fs::remove_file(folder.path().join("traces/two/beta/t2.json")).unwrap();
    let path = folder.path().join("s.hb");
    let from = folder.path().join("traces");
    let (study, report) = Study::import(from, &path, &ImportOptions::default()).unwrap();
    assert_eq!(
        names(folder.path()),
        ["s.hb".into(), "traces".into()].into()
    );

    let tables = study.bundle().tables().unwrap();
    let failed: Vec<&str> = tables
        .assignments
        .iter()
        .filter(|a| a.terminal_status == TerminalStatus::Failed)
        .map(|a| a.trial_id.as_str())
        .collect();
    assert_eq!(
        (tables.assignments.len(), failed),
        (12, vec!["t2/two/beta"])
    );
    let events = tables.observations.of_trial("t0/one/beta").unwrap();
    let kinds: Vec<(&str, i64)> = events
        .iter()
        .map(|e| (e.event_kind.as_str(), e.available_ms))
        .collect();
    assert_eq!(kinds, [("test", 1), ("read", 2)]);
    // The name of a folder is no proof of who ran.
    let sources = tables.labels.iter().map(|label| label.source);
    assert!(sources.clone().count() == 12 && sources.into_iter().all(|s| s == SelfDeclared));
    assert_eq!(tables.outcomes, []);

    let stored = study.bundle().read_report("import.json").unwrap();
    let stored: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(stored, serde_json::to_value(&report).unwrap());
    let with = study.bundle().manifest().unwrap().imported_with.unwrap();
    assert_eq!(with.halbrand, env!("CARGO_PKG_VERSION"));
    assert_eq!(with.layout, "{harness}/{agent}/{task}.json");
    assert_eq!(with.tools, BTreeMap::new());
}

#[test]
fn an_import_stores_how_the_runs_ended() {
    let folder = traces(2);
    // Some harnesses write -1 for a cost that they do not know.
    for (task, cost) in [("t0", 0.25), ("t1", -1.0)] {
        let info = json!({
            "exit_status": "LimitsExceeded",
            "model_stats": { "instance_cost": cost },
        });
        let text = trace(task, &["ls"], info).to_string();
        write(
            folder.path(),
            &format!("traces/one/alpha/{task}.json"),
            &text,
        );
    }
    let study = import(&folder, &ImportOptions::default()).unwrap();
    let expected = OutcomeRecord {
        cost_usd: Some(0.25),
        ..OutcomeRecord::new("t0/one/alpha")
    };
    assert_eq!(study.bundle().tables().unwrap().outcomes, [expected]);
}

/// The result of a Harbor trial, which says the harness, the agent, the task and the reward.
fn harbor(root: &Path, harness: &str, agent: &str, task: usize, reward: f64, error: Value) {
    let name = format!("{harness}-{agent}-{task}");
    let result = json!({
        "trial_name": name,
        "task_name": format!("t{task}"),
        "agent_info": { "name": harness, "version": "1", "model_info": { "name": agent } },
        "verifier_result": { "rewards": { "reward": reward } },
        "exception_info": error,
    });
    write(
        root,
        &format!("traces/job/{name}/result.json"),
        &result.to_string(),
    );
    let call =
        json!([{ "tool_call_id": "1", "function_name": "bash", "arguments": { "command": "ls" } }]);
    let log = json!({
        "schema_version": "ATIF-v1.7",
        "session_id": name,
        "agent": { "name": harness, "version": "1" },
        "steps": [{ "step_id": 1, "source": "agent", "message": "", "tool_calls": call }],
    });
    write(
        root,
        &format!("traces/job/{name}/agent/trajectory.json"),
        &log.to_string(),
    );
}

fn from_harbor() -> ImportOptions {
    ImportOptions {
        layout: "harbor".parse().unwrap(),
        tools: "[claude-code]\nbash = { shell = \"command\" }\n"
            .parse()
            .unwrap(),
        ..ImportOptions::default()
    }
}

#[test]
fn the_rewards_of_harbor_reach_the_check() {
    let folder = tempdir().unwrap();
    for task in 0..60 {
        for (harness, agent) in [
            ("mini-swe-agent", "alpha"),
            ("mini-swe-agent", "beta"),
            ("claude-code", "alpha"),
            ("claude-code", "beta"),
        ] {
            let good = (harness, agent) == ("claude-code", "beta") || task % 3 == 0;
            harbor(
                folder.path(),
                harness,
                agent,
                task,
                f64::from(u8::from(good)),
                Value::Null,
            );
        }
    }
    let study = import(&folder, &from_harbor()).unwrap();
    let check = study.check().unwrap();
    let [scores] = &check.found.scores[..] else {
        panic!("{:?}", check.found.scores)
    };
    assert_eq!(scores.harnesses, ["claude-code", "mini-swe-agent"]);
    let mean = |harness: usize, agent: usize| scores.means[harness][agent].value;
    assert_eq!((mean(0, 1), mean(1, 0)), (1.0, mean(1, 1)));
    assert!((mean(0, 0) - 1.0 / 3.0).abs() < 1e-12);

    let with = study.bundle().manifest().unwrap().imported_with.unwrap();
    assert_eq!(with.layout, "harbor");
    let rules = json!({ "claude-code": { "bash": { "shell": "command" } } });
    assert_eq!(serde_json::to_value(with.tools).unwrap(), rules);
}

#[test]
fn a_failed_attempt_only_counts_for_what_the_scores_could_be() {
    let check = |fails: bool| {
        let folder = tempdir().unwrap();
        let mut lines = String::new();
        for (harness, agent, task) in (0..160).map(|i| (i % 2, i / 2 % 2, i / 4)) {
            let mut add = |run: u32, status: &str, score: f64| {
                let line = json!({
                    "harness": format!("h{harness}"), "agent": format!("a{agent}"),
                    "task": format!("t{task}"), "run": run, "status": status, "score": score,
                });
                lines += &format!("{line}\n");
            };
            if fails && (harness, agent, task % 2) == (0, 0, 0) {
                add(1, "failed", 0.0);
            }
            add(2, "completed", 1.0);
        }
        write(folder.path(), "traces/runs.jsonl", &lines);
        let study = import(&folder, &ImportOptions::default()).unwrap();
        study.check().unwrap().found.scores
    };
    let (with, without) = (&check(true)[0], &check(false)[0]);
    let means: Vec<f64> = with.means.iter().flatten().map(|m| m.value).collect();
    assert_eq!(means, [1.0; 4]);
    assert_eq!((&with.means, with.change), (&without.means, without.change));
    // If half of the runs on every second task were as bad as can be, the mean would be 0.75. It is
    // the highest already.
    assert_eq!(without.change_with_lost_runs, [without.change; 2]);
    let [lowest, highest] = with.change_with_lost_runs;
    assert!((lowest.value + 0.25).abs() < 1e-9);
    assert_eq!(highest, with.change);
    use ScoreVerdict::{Holds, MissingScores};
    assert_eq!((with.verdict, without.verdict), (MissingScores, Holds));
}

#[test]
fn two_versions_of_a_harness_are_compared_like_two_harnesses_in_any_order_of_the_lines() {
    let lines = |as_versions: bool| -> Vec<String> {
        let runs = (0..240).map(|i| (i % 2, i / 2 % 2, i / 4 % 2, i / 8));
        let lines = runs.map(|(place, agent, repeat, task)| {
            let harness = match as_versions {
                true => json!({ "harness": "h", "harness_version": place.to_string() }),
                false => json!({ "harness": format!("h {place}") }),
            };
            let line = |more: Value| {
                let mut line = json!({
                    "agent": format!("a{agent}"), "task": format!("t{task}"),
                    "run": place * 2 + repeat,
                });
                for fields in [&harness, &more] {
                    let fields = fields.as_object().unwrap().clone();
                    line.as_object_mut().unwrap().extend(fields);
                }
                format!("{line}\n")
            };
            let is_first = place == agent;
            let actions = if is_first {
                ["read", "search"]
            } else {
                ["test", "run"]
            };
            let steps = actions.map(|action| line(json!({ "action": action })));
            // The first agent loses a few runs in the second place.
            let is_lost = (place, agent, repeat, task % 6) == (1, 0, 0, 0);
            let end = match is_lost {
                true => json!({ "status": "failed" }),
                false => json!({ "status": "completed", "score": u8::from(is_first) }),
            };
            steps.concat() + &line(end)
        });
        lines.collect()
    };
    let check = |lines: String| {
        let folder = tempdir().unwrap();
        write(folder.path(), "traces/runs.jsonl", &lines);
        let study = import(&folder, &ImportOptions::default()).unwrap();
        study.check().unwrap().found
    };
    let versions = lines(true);
    let found = check(versions.concat());
    let scores = &found.scores[0];
    assert_eq!(scores.harnesses, ["h 0", "h 1"]);
    assert_eq!(scores.verdict, ScoreVerdict::ChangesWithHarness);
    assert_ne!(scores.change_with_lost_runs[0], scores.change);
    assert_eq!(found.comparisons[0].steps[0].drop.value, 1.0);
    let harnesses = check(lines(false).concat());
    assert_eq!(harnesses.scores, found.scores);
    assert_eq!(harnesses.comparisons[0].steps, found.comparisons[0].steps);
    let shuffled = (0..240).map(|i| &*versions[i * 77 % 240]);
    assert_eq!(check(shuffled.collect()), found);
}

/// The lines of one run, which did the same as all others.
fn run(place: [&str; 2], agent: &str, task: usize, run: usize, score: f64) -> String {
    let [harness, version] = place;
    let line = |more: [&str; 2], score: Option<f64>| {
        let mut line = json!({
            "harness": harness, "harness_version": version, "agent": agent, "run": run,
            "task": format!("t{task}"), "score": score,
        });
        line[more[0]] = more[1].into();
        format!("{line}\n")
    };
    line(["action", "read"], None) + &line(["status", "completed"], Some(score))
}

fn a_and_b() -> Selection {
    Selection {
        agents: ["a", "b"].map(String::from).into(),
        ..Selection::default()
    }
}

#[test]
fn an_answer_does_not_depend_on_which_repeat_comes_first() {
    // Each run once more, after `x` was updated. In `y`, `a` never solved a task the second time.
    let verdicts = |names_in_y: [usize; 2]| {
        let runs = (0..160).map(|i| (["a", "b"][i % 2], i / 2 % 2, i / 4));
        let lines = runs.map(|(agent, round, task)| {
            let in_y = f64::from(agent == "b" || round == 0);
            run(["x", ["1", "2"][round]], agent, task, round, 1.0)
                + &run(["y", "1"], agent, task, names_in_y[round], in_y)
        });
        let folder = tempdir().unwrap();
        write(
            folder.path(),
            "traces/runs.jsonl",
            &lines.collect::<String>(),
        );
        let study = import(&folder, &ImportOptions::default()).unwrap();
        let scores = study.check().unwrap().found.scores.into_iter();
        let changes = scores.filter(|s| s.verdict == ScoreVerdict::ChangesWithHarness);
        changes.map(|s| s.harnesses).collect::<Vec<_>>()
    };
    let second = ["x 2", "y"].map(String::from);
    let first = ["x 1", "y"].map(String::from);
    let all = ["x", "y"].map(String::from);
    assert_eq!(verdicts([0, 1]), [second, all.clone()]);
    assert_eq!(verdicts([1, 0]), [first, all]);
}

#[test]
fn failed_attempts_count_whatever_a_third_agent_did() {
    // In `x`, the first attempt of `a` failed on every fifth task. `c` ran each task twice.
    let mut lines = String::new();
    for (task, harness) in (0..100).flat_map(|task| [(task, "x"), (task, "y")]) {
        let place = [harness, "1"];
        let score = f64::from(task % 4 != 0);
        if (harness, task % 5) == ("x", 0) {
            let failed = json!({
                "harness": "x", "harness_version": "1", "agent": "a", "run": 0,
                "task": format!("t{task}"), "status": "failed",
            });
            lines += &format!("{failed}\n");
        }
        for (agent, name) in [("a", 1), ("b", 1), ("c", 1), ("c", 2)] {
            lines += &run(place, agent, task, name, score);
        }
    }
    let found = |lines: &str, only: Selection| {
        let folder = tempdir().unwrap();
        write(folder.path(), "traces/runs.jsonl", lines);
        let study = import(&folder, &ImportOptions::default()).unwrap();
        study.check_some(&only, &|_| ()).unwrap().found
    };
    let with_c = found(&lines, a_and_b());
    assert_eq!(with_c.scores[0].verdict, ScoreVerdict::MissingScores);
    let [lost] = &with_c.lost_runs[..] else {
        panic!("{:?}", with_c.lost_runs);
    };
    assert_eq!([lost.failed, lost.unscored, lost.missing], [20, 0, 0]);
    let of_all = found(&lines, Selection::default()).lost_runs;
    assert_eq!(of_all, with_c.lost_runs);
    let without_c = lines
        .lines()
        .filter(|line| !line.contains(r#""agent":"c""#));
    let without_c: Vec<&str> = without_c.collect();
    assert_eq!(found(&without_c.join("\n"), a_and_b()), with_c);
}

#[test]
fn an_update_of_a_harness_leaves_a_complete_study_complete() {
    // Each agent ran each task twice in `x` and in `y`. Only `b` did not use the update of `x`.
    let imported = |agents: &[&str]| {
        let mut lines = String::new();
        for (task, round, agent) in
            (0..160).flat_map(|i| agents.iter().map(move |a| (i / 2, i % 2, a)))
        {
            let version = if *agent == "b" {
                "1"
            } else {
                ["1", "2"][round]
            };
            lines += &run(["x", version], agent, task, round, 1.0);
            lines += &run(["y", "1"], agent, task, round, 1.0);
        }
        let folder = tempdir().unwrap();
        write(folder.path(), "traces/runs.jsonl", &lines);
        let study = import(&folder, &ImportOptions::default()).unwrap();
        (folder, study)
    };
    let (_folder, study) = imported(&["a", "b", "c"]);
    let found = study.check().unwrap().found;
    assert_eq!(found.lost_runs, []);
    assert!(found
        .scores
        .iter()
        .all(|s| s.verdict == ScoreVerdict::Holds));
    let without_c = imported(&["a", "b"]).1.check().unwrap().found;
    assert_eq!(
        study.check_some(&a_and_b(), &|_| ()).unwrap().found,
        without_c
    );
    assert_eq!(study.plan().unwrap().coverage.missing_count, 0);
}

#[test]
fn tasks_of_one_group_count_as_related() {
    let folder = tempdir().unwrap();
    for task in 0..60 {
        for (agent, command) in [("alpha", "cat a.py"), ("beta", "pytest")] {
            for harness in ["one", "two"] {
                let name = format!("traces/{harness}/{agent}/repo{}/{task}.json", task % 20);
                let info = json!({ "exit_status": "LimitsExceeded" });
                let text = trace(&name, &[command, "ls"], info).to_string();
                write(folder.path(), &name, &text);
            }
        }
    }
    fs::remove_file(folder.path().join("traces/two/beta/repo3/3.json")).unwrap();
    let options = ImportOptions {
        layout: "{harness}/{agent}/{group}/{task}.json".parse().unwrap(),
        ..ImportOptions::default()
    };
    let study = import(&folder, &options).unwrap();
    let tables = study.bundle().tables().unwrap();
    assert_eq!(tables.context.len(), 240);
    for record in &tables.context {
        let (group, _) = record.trial_id.split_once('/').unwrap();
        let expected = [("group".to_owned(), Some(Factor::Text(group.to_owned())))];
        assert_eq!(record.factors, expected.into());
        assert!(record.task_lineage.starts_with(&format!("{group}/")));
    }

    let found = study.check().unwrap().found;
    assert_eq!((found.tasks, found.tasks_in_groups), (20, Some(60)));
    let pairs = &found.comparisons;
    assert!(
        !pairs.is_empty() && pairs.iter().all(|pair| pair.tasks == 20),
        "{pairs:?}"
    );
    study.plan().unwrap();
    let mut roles: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in &study.bundle().tables().unwrap().splits {
        let (group, _) = row.trial_id.split_once('/').unwrap();
        let of_group = roles.entry(group.to_owned()).or_default();
        of_group.insert(format!("{:?}", row.role));
    }
    assert_eq!(roles.len(), 20);
    assert!(roles.values().all(|roles| roles.len() == 1), "{roles:?}");
}

#[test]
fn names_that_no_record_can_hold_are_shortened() {
    let folder = tempdir().unwrap();
    let long = "x".repeat(300);
    for agent in ["a", "b"] {
        for (task, group) in [
            (format!("{long}1"), format!("{long}1")),
            (format!("{long}2"), format!("{long}2")),
            ("two\nlines".to_owned(), "two\nlines".to_owned()),
        ] {
            let run = json!({
                "harness": "h", "agent": agent, "task": task, "group": group,
                "harness_version": long, "action": "read",
            });
            let file = format!(
                "traces/{agent}{}.jsonl",
                task.len() + usize::from(task.ends_with('2'))
            );
            write(folder.path(), &file, &run.to_string());
        }
    }
    let study = import(&folder, &ImportOptions::default()).unwrap();
    let context = study.bundle().tables().unwrap().context;
    let mut groups = BTreeSet::new();
    for record in &context {
        let Some(Some(Factor::Text(group))) = record.factors.get("group") else {
            panic!("{record:?}")
        };
        let Some(Some(Factor::Text(version))) = record.factors.get("harness_version") else {
            panic!("{record:?}")
        };
        assert_eq!(version.len(), 128);
        assert!(version.starts_with(&"x".repeat(115)));
        groups.insert((group.clone(), record.task_lineage.clone()));
    }
    let lengths: Vec<_> = groups.iter().map(|(a, b)| (a.len(), b.len())).collect();
    assert_eq!(lengths, [(22, 32), (128, 256), (128, 256)]);
    assert!(groups.first().unwrap().0.starts_with("two lines-"));
}

#[test]
fn the_reward_of_a_run_that_failed_for_outside_reasons_does_not_count() {
    let folder = tempdir().unwrap();
    let error = |name: &str, valid: bool| json!({ "exception_type": name, "policy": { "has_valid_reward": valid } });
    for task in 0..40 {
        for harness in ["mini-swe-agent", "claude-code"] {
            harbor(folder.path(), harness, "alpha", task, 1.0, Value::Null);
        }
        harbor(folder.path(), "claude-code", "beta", task, 1.0, Value::Null);
        let (reward, error) = match task {
            0..15 => (0.0, error("ApiConnectionError", false)),
            // The agent had finished, but nobody could say how well.
            15 => (0.0, error("VerifierTimeoutError", false)),
            16 => (0.5, error("AgentTimeoutError", true)),
            _ => (1.0, Value::Null),
        };
        harbor(folder.path(), "mini-swe-agent", "beta", task, reward, error);
    }
    // This run has a result, but nobody can tell what its agent did.
    let log = "traces/job/mini-swe-agent-beta-17/agent/trajectory.json";
    write(folder.path(), log, "{}");

    let study = import(&folder, &from_harbor()).unwrap();
    let outcomes = study.bundle().tables().unwrap().outcomes;
    let score = |task: usize| {
        let id = format!("t{task}/mini-swe-agent/beta");
        let mut outcomes = outcomes.iter();
        outcomes.find(|o| o.trial_id == id).and_then(|o| o.score)
    };
    assert_eq!(
        [0, 14, 15, 16, 17].map(score),
        [None, None, None, Some(0.5), Some(1.0)]
    );

    let check = study.check().unwrap();
    let [scores] = &check.found.scores[..] else {
        panic!("{:?}", check.found.scores)
    };
    assert_eq!(scores.harnesses, ["claude-code", "mini-swe-agent"]);
    // Tasks 0 to 15 have no result that could be compared.
    assert_eq!(scores.tasks, 24);
    assert_eq!(scores.gaps[0].value, 0.0);
    assert!((scores.gaps[1].value - 0.5 / 24.0).abs() < 1e-12);
    assert_ne!(check.found.answer(), Answer::Yes);
}

/// The log of a run can be broken although its result says a reward. The agent earned that reward,
/// even if it has a better run of the same task.
#[test]
fn a_graded_run_without_a_log_counts_in_a_folder_and_in_its_study() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let trial = |agent: &str, task: usize, reward: f64| {
        harbor(
            folder.path(),
            "claude-code",
            agent,
            task,
            reward,
            Value::Null,
        );
        at(&format!("traces/job/claude-code-{agent}-{task}"))
    };
    fs::create_dir_all(at("traces/first")).unwrap();
    for task in 0..40 {
        trial("v1", task, 1.0);
        if task < 20 {
            let attempt = trial("v2", task, 0.0);
            fs::write(attempt.join("agent/trajectory.json"), "{}").unwrap();
            fs::rename(attempt, at(&format!("traces/first/{task}"))).unwrap();
        }
        trial("v2", task, 1.0);
    }
    import(&folder, &from_harbor()).unwrap();
    let options = DiffOptions {
        agents: Some(["v1", "v2"].map(String::from)),
        import: from_harbor(),
        ..DiffOptions::default()
    };
    let compare = |path| diff(at(path), at(path), &options, &|_| ()).unwrap().found;
    let found = compare("traces");
    assert_eq!((found.new.runs, found.new.crashed), (60, 0));
    assert_eq!(found, compare("s.hb"));
    let results = &found.comparison.as_ref().unwrap().results;
    assert_eq!((results.old, results.new), (1.0, 0.75));
}

/// An agent that often runs out of time in one harness is not as good there, even if the harness
/// never wrote a log of such runs.
#[test]
fn runs_that_ran_out_of_time_count_with_their_reward() {
    let folder = tempdir().unwrap();
    for (task, run) in (0..200).map(|i| (i / 5, i % 5)) {
        for (harness, agent) in [
            ("claude-code", "alpha"),
            ("claude-code", "beta"),
            ("opencode", "alpha"),
            ("opencode", "beta"),
        ] {
            let is_late = (harness, agent) == ("opencode", "beta") && run > 0;
            let error = json!({
                "exception_type": "AgentTimeoutError",
                "policy": { "has_valid_reward": true },
            });
            let error = if is_late { error } else { Value::Null };
            let reward = f64::from(u8::from(!is_late));
            harbor(folder.path(), harness, agent, task, reward, error);
            let trial = folder
                .path()
                .join(format!("traces/job/{harness}-{agent}-{task}"));
            if is_late {
                fs::remove_dir_all(trial.join("agent")).unwrap();
            }
            fs::rename(&trial, trial.with_extension(run.to_string())).unwrap();
        }
    }
    let study = import(&folder, &from_harbor()).unwrap();
    let scores = study.check().unwrap().found.scores;
    let means: Vec<f64> = scores[0].means.iter().flatten().map(|m| m.value).collect();
    let expected = [1.0, 1.0, 1.0, 0.2];
    let is_near = |(mean, expected): (&f64, f64)| (mean - expected).abs() < 1e-9;
    assert!(means.iter().zip(expected).all(is_near), "{means:?}");
    assert_eq!(scores[0].verdict.answer(), Answer::Yes);
}

#[test]
fn a_check_repeats_what_the_import_warned_about() {
    let folder = traces(3);
    let from = folder.path().join("traces/one/alpha/t0.json");
    fs::copy(from, folder.path().join("traces/one/alpha/t1.json")).unwrap();
    let study = import(&folder, &ImportOptions::default()).unwrap();
    let check = study.check().unwrap();
    let [warning] = &check.warnings[..] else {
        panic!("{:?}", check.warnings)
    };
    assert!(
        warning.starts_with("1 trace holds exactly the same as another one"),
        "{warning}"
    );
    let printed = check.to_string();
    let printed: Vec<&str> = printed.split_whitespace().collect();
    let printed = printed.join(" ");
    assert!(
        printed.ends_with(&format!("Warning: {warning}")),
        "{printed}"
    );

    study.withdraw("t2/one/beta", "asked").unwrap();
    let check = study.check().unwrap();
    let gone = "The import gave 1 warning about the traces. The text is no longer available, \
                because some of the trials were withdrawn.";
    assert_eq!(check.warnings, [gone, ONE_IS_MISSING]);
    study.delete_withdrawn().unwrap();
    assert_eq!(study.check().unwrap().warnings, [gone, ONE_IS_MISSING]);
}

/// What a check says once a run of `beta` is withdrawn.
const ONE_IS_MISSING: &str =
    "Some runs are missing: 1 of 3 of beta in one. The agent ran the same \
                              tasks more often in another harness or version, and another agent did \
                              in this one. If that has to do with how good the runs were, the \
                              answers may be wrong.";

#[test]
fn a_check_has_no_warnings_after_an_import_without_any() {
    let folder = traces(3);
    let study = import(&folder, &ImportOptions::default()).unwrap();
    assert_eq!(study.check().unwrap().warnings, [""; 0]);
    study.withdraw("t2/one/beta", "asked").unwrap();
    assert_eq!(study.check().unwrap().warnings, [ONE_IS_MISSING]);
}

#[test]
fn a_check_says_that_it_cannot_read_the_report_of_the_import() {
    let folder = traces(3);
    let study = import(&folder, &ImportOptions::default()).unwrap();
    let report = r#"{"tasks": 3}"#;
    let bundle = study.bundle();
    bundle
        .write_report("import.json", report, &[].into())
        .unwrap();
    let warnings = study.check().unwrap().warnings;
    let [warning] = &warnings[..] else {
        panic!("{warnings:?}")
    };
    let expected = "Halbrand cannot tell what the import warned about, because it cannot read \
                    report/import.json: missing field";
    assert!(warning.starts_with(expected), "{warning}");
}

#[test]
fn a_check_says_how_many_repeats_nothing_could_be_compared_with() {
    let folder = tempdir().unwrap();
    for (agent, command, runs) in [("alpha", "cat a.py", 5), ("beta", "pytest", 1)] {
        for (harness, task) in ["one", "two"]
            .iter()
            .flat_map(|h| (0..12).map(move |t| (h, t)))
        {
            for run in 1..=runs {
                let name = format!("traces/{harness}/{agent}/t{task}/{run}.json");
                let ended = json!({ "exit_status": "LimitsExceeded" });
                let trace = trace(&name, &[command, "ls"], ended);
                write(folder.path(), &name, &trace.to_string());
            }
        }
    }
    let options = ImportOptions {
        layout: "{harness}/{agent}/{task}/{run}.json".parse().unwrap(),
        ..ImportOptions::default()
    };
    let check = import(&folder, &options).unwrap().check().unwrap();
    let found = &check.found.comparisons[0];
    assert_eq!((found.runs, found.runs_left_out), (48, [96, 0]));
    let text = check.to_string();
    assert!(
        text.contains("left out: 96 of alpha in alpha vs beta (one, two)."),
        "{text}"
    );
}

#[test]
fn a_stopped_import_leaves_nothing_behind() {
    let folder = traces(3);
    let options = ImportOptions::default();
    options.stop.stop();
    let error = import(&folder, &options).unwrap_err();
    assert!(matches!(error, Error::Stopped), "{error}");
    assert_eq!(names(folder.path()), ["traces".into()].into());
}

#[test]
fn a_call_that_is_stopped_before_it_begins_names_no_other_problem() {
    let folder = tempdir().unwrap();
    let nowhere = folder.path().join("nowhere");
    let import = ImportOptions::default();
    import.stop.stop();
    let versions = DiffOptions {
        import: import.clone(),
        ..DiffOptions::default()
    };
    let errors = [
        Study::import(&nowhere, "", &import).unwrap_err(),
        check_traces(&nowhere, &import, &Selection::default(), &|_| ()).unwrap_err(),
        diff(&nowhere, &nowhere, &versions, &|_| ()).unwrap_err(),
    ];
    for error in errors {
        assert!(matches!(error, Error::Stopped), "{error}");
    }
}

#[test]
fn stopping_one_study_does_not_stop_the_others_that_were_imported_alike() {
    let folder = traces(3);
    let at = |name: &str| folder.path().join(name);
    let options = ImportOptions {
        cutoffs: vec![1],
        ..ImportOptions::default()
    };
    let import = |name: &str| Study::import(at("traces"), at(name), &options);
    let (stopped, other) = (import("a.hb").unwrap().0, import("b.hb").unwrap().0);
    let clone = stopped.clone();
    stopped.stop_signal().stop();
    for study in [&stopped, &clone] {
        assert!(matches!(study.plan(), Err(Error::Stopped)));
    }
    other.plan().unwrap();
    import("c.hb").unwrap();
    let copy = ImportOptions {
        cutoffs: vec![2],
        ..options.clone()
    };
    check_traces(at("traces"), &copy, &Selection::default(), &|_| ()).unwrap();
    let versions = DiffOptions {
        agents: Some(["alpha".into(), "beta".into()]),
        import: copy,
        ..DiffOptions::default()
    };
    diff(at("traces"), at("traces"), &versions, &|_| ()).unwrap();
}

#[test]
fn stopping_the_options_also_stops_the_study_that_was_imported_with_them() {
    let folder = traces(3);
    let options = ImportOptions::default();
    let study = import(&folder, &options).unwrap();
    study.plan().unwrap();
    options.stop.stop();
    assert!(matches!(study.plan(), Err(Error::Stopped)));
    let written = study.bundle().write_outcomes(&[]);
    assert!(matches!(written, Err(BundleError::Stopped)));
}

#[test]
fn a_stop_reaches_what_is_still_used_although_the_study_in_between_is_gone() {
    let folder = traces(3);
    let at = |name: &str| folder.path().join(name);
    let top = ImportOptions::default();
    let (between, _) = Study::import(at("traces"), at("a.hb"), &top).unwrap();
    let below = ImportOptions {
        stop: between.stop_signal(),
        ..ImportOptions::default()
    };
    let (study, _) = Study::import(at("traces"), at("b.hb"), &below).unwrap();
    let bundle = between.bundle().clone();
    drop((between, below));
    study.plan().unwrap();
    bundle.write_outcomes(&[]).unwrap();
    top.stop.stop();
    assert!(matches!(study.plan(), Err(Error::Stopped)));
    let written = bundle.write_outcomes(&[]);
    assert!(matches!(written, Err(BundleError::Stopped)));
}

#[test]
fn a_failed_import_leaves_nothing_behind() {
    let folder = traces(1);
    let bad = json!({ "messages": [{ "role": "assistant", "tool_calls": [
        { "function": { "name": "fly", "arguments": "{}" } }
    ] }] });
    write(folder.path(), "traces/one/alpha/t0.json", &bad.to_string());
    let error = import(&folder, &ImportOptions::default()).unwrap_err();
    assert!(
        matches!(&error, Error::Import(ImportError::UnknownTools(_))),
        "{error}"
    );
    assert!(error.to_string().contains("fly"), "{error}");
    assert_eq!(names(folder.path()), ["traces".into()].into());
}

#[test]
fn an_import_waits_for_nobody_and_removes_what_a_killed_one_left() {
    let folder = traces(3);
    let left = folder.path().join(".s.hb.unfinished");
    write(&left, "study/study.toml", "half");
    let lock = fs::File::create(left.join("lock")).unwrap();
    lock.lock().unwrap();
    let error = import(&folder, &ImportOptions::default())
        .unwrap_err()
        .to_string();
    assert!(error.starts_with("another import is writing"), "{error}");
    assert!(
        error.ends_with("s.hb; wait for it, or choose another path"),
        "{error}"
    );
    assert!(left.join("study/study.toml").exists());

    drop(lock);
    let study = import(&folder, &ImportOptions::default()).unwrap();
    assert_eq!(
        names(folder.path()),
        ["s.hb".into(), "traces".into()].into()
    );
    study.plan().unwrap();
}

/// The version is only extra information, so an odd one must not stop the import.
#[test]
fn an_odd_harness_version_does_not_stop_an_import() {
    let folder = traces(2);
    for (name, version) in [
        ("one/alpha/t0", " 1.4.0\nbuilt today\n".to_owned()),
        ("one/beta/t0", "\n".to_owned()),
        ("one/alpha/t1", "v".repeat(300)),
        ("one/beta/t1", "1\u{1b}[2J".to_owned()),
    ] {
        let name = format!("traces/{name}.json");
        let info = json!({ "exit_status": "Submitted", "mini_version": version });
        let trace = trace(&name, &["cat a.py", "ls"], info);
        write(folder.path(), &name, &trace.to_string());
    }
    let study = import(&folder, &ImportOptions::default()).unwrap();
    let context = study.bundle().tables().unwrap().context;
    let versions: Vec<Option<Factor>> = context
        .into_iter()
        .filter(|record| record.runner == "one")
        .map(|mut record| record.factors.remove("harness_version").flatten())
        .collect();
    let text = |text: &str| Some(Factor::Text(text.to_owned()));
    assert_eq!(
        versions,
        [
            text("1.4.0 built today-486daccbc339"),
            None,
            text(&format!("{}-f394ee6ce702", "v".repeat(115))),
            text("1 [2J-0ea024dfcbb5"),
        ]
    );
}

#[cfg(unix)]
#[test]
fn an_agent_whose_name_no_study_can_hold_stops_the_import_and_is_named() {
    let folder = traces(2);
    for harness in ["one", "two"] {
        let harness = folder.path().join("traces").join(harness);
        fs::rename(harness.join("alpha"), harness.join("al\npha")).unwrap();
    }
    let error = import(&folder, &ImportOptions::default()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "an agent cannot be named 'al\\npha', because a name is one line of at most 256 characters, \
         some of them visible. Correct it in the traces"
    );
    assert!(!folder.path().join("s.hb").exists());
}

#[test]
fn an_import_never_writes_over_anything() {
    // It says so before it reads the traces, which can take long. Here there are none.
    let folder = tempdir().unwrap();
    write(folder.path(), "s.hb/notes.txt", "mine");
    let error = import(&folder, &ImportOptions::default()).unwrap_err();
    assert!(
        matches!(&error, Error::Study(BundleError::NotEmpty(_))),
        "{error:?}"
    );
    assert_eq!(
        names(&folder.path().join("s.hb")),
        ["notes.txt".into()].into()
    );
}

/// Imports into a path that names a folder in a way of its own.
fn import_to(folder: &TempDir, out: &Path) -> Result<Study, Error> {
    let traces = folder.path().join("traces");
    Study::import(traces, out, &ImportOptions::default()).map(|(study, _)| study)
}

#[test]
fn an_import_fills_an_empty_folder() {
    let folder = traces(3);
    let (new, empty) = (folder.path().join("new"), folder.path().join("empty"));
    fs::create_dir(&empty).unwrap();
    import_to(&folder, &new).unwrap();
    import_to(&folder, &empty).unwrap();
    let (made, filled) = (files(&new), files(&empty));
    assert!(made.keys().eq(filled.keys()) && made.contains_key("report/import.json"));
    let expected = ["empty", "new", "traces"].map(String::from);
    assert_eq!(names(folder.path()), expected.into());
}

#[cfg(unix)]
#[test]
fn an_import_fills_the_folder_that_a_link_points_to() {
    use std::os::unix::fs::{symlink, MetadataExt};

    let folder = traces(3);
    let (real, link) = (folder.path().join("far/real"), folder.path().join("link"));
    symlink(&real, &link).unwrap();
    let error = import_to(&folder, &link).unwrap_err().to_string();
    assert!(
        error.ends_with(
            "link is a link to a folder that does not exist; create that folder, or choose \
             another path"
        ),
        "{error}"
    );

    fs::create_dir_all(&real).unwrap();
    let before = fs::metadata(&real).unwrap().ino();
    import_to(&folder, &link).unwrap().plan().unwrap();
    assert!(link.is_symlink() && real.join("manifest.json").exists());
    // A shell that is in the folder must not lose it.
    assert_eq!(fs::metadata(&real).unwrap().ino(), before);
    assert_eq!(names(&folder.path().join("far")), ["real".into()].into());
}

#[test]
fn the_path_of_a_new_study_can_be_written_in_several_ways() {
    let folder = traces(1);
    let import = |out: &str| {
        let out = match out {
            "" => out.into(),
            _ => folder.path().join(out),
        };
        let options = ImportOptions::default();
        Study::import(folder.path().join("traces"), out, &options).map(|(study, _)| study)
    };
    for (out, plain) in [("a.hb/", "a.hb"), ("b.hb/.", "b.hb"), ("./c.hb//.", "c.hb")] {
        let study = import(out).unwrap();
        assert_eq!(study.bundle().root(), folder.path().join(plain));
        study.plan().unwrap();
    }
    for (out, problem) in [
        (
            "",
            "out is empty; give the folder of the new study, such as study.hb",
        ),
        ("no/..", "no/.. does not end in the name of a folder"),
    ] {
        let error = import(out).unwrap_err().to_string();
        assert!(error.ends_with(problem), "{error}");
    }
    let expected = ["a.hb", "b.hb", "c.hb", "traces"].map(String::from);
    assert_eq!(names(folder.path()), expected.into());
}

/// Someone may be working in it, or have linked to it.
#[cfg(unix)]
#[test]
fn an_import_fills_an_empty_folder_and_does_not_replace_it() {
    use std::os::unix::fs::MetadataExt;
    let folder = traces(1);
    let out = folder.path().join("s.hb");
    fs::create_dir(&out).unwrap();
    let before = fs::File::open(&out).unwrap();
    let study = import(&folder, &ImportOptions::default()).unwrap();
    study.plan().unwrap();
    let expected = ["s.hb", "traces"].map(String::from);
    assert_eq!(names(folder.path()), expected.into());
    let after = fs::metadata(&out).unwrap();
    assert_eq!(before.metadata().unwrap().ino(), after.ino());
}

#[test]
fn the_same_traces_always_make_the_same_study() {
    let study = |folder: &TempDir| {
        let study = import(folder, &ImportOptions::default()).unwrap();
        let mut found = files(study.bundle().root());
        found.remove("manifest.json");
        found
    };
    assert_eq!(study(&traces(5)), study(&traces(5)));
}
