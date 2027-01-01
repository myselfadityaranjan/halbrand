//! The steps of a study, from its records to the final test.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use common::{
    assignment, context, easy, events, files, fill, label, replace, run, study, traces, Run, STUDY,
};
use halbrand::records::{
    Factor, ObservationRecord, OutcomeRecord, SourceGranularity, SplitRole, TerminalStatus, Trust,
};
use halbrand::{
    compare, AuditOptions, AuditReport, CheckScope, Error, EstimatorName, FitOptions,
    ImportOptions, NewStudy, Selection, Study, TestOptions, Verdict,
};
use halbrand_anor::sha256_hex;
use halbrand_bundle::BundleError;
use halbrand_check::Answer;
use halbrand_estel::audit::{Decision, EvidenceReport, ViewReport};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use tempfile::{tempdir, TempDir};

const TREE: FitOptions = FitOptions {
    estimator: EstimatorName::WhiteTree,
    challenger: None,
    allow_negative_control: false,
};

fn easy_study() -> (TempDir, Study) {
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &easy(30));
    (folder, study)
}

/// What a step stored must be what it returned, and say the same in words.
fn assert_stored<T: Serialize + DeserializeOwned + Display>(study: &Study, name: &str, report: &T) {
    let stored = study.bundle().read_report(name).unwrap();
    let json: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(json, serde_json::to_value(report).unwrap(), "{name}");
    let read: T = serde_json::from_str(&stored).unwrap();
    assert_same(&Some(read), report);
}

fn copy(from: &Path, to: &Path) {
    for (name, content) in files(from) {
        let file = to.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
}

fn assert_same<T: Serialize + Display>(found: &Option<T>, expected: &T) {
    let found = found.as_ref().unwrap();
    assert_eq!(
        serde_json::to_value(found).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
    assert_eq!(found.to_string(), expected.to_string());
}

#[test]
fn a_study_goes_from_its_records_to_the_final_test() {
    let (_folder, study) = easy_study();
    let changes = || study.bundle().manifest().unwrap().changes;

    let before = changes();
    let plan = study.plan().unwrap();
    assert_eq!(changes(), before + 1);
    assert_stored(&study, "plan.json", &plan);
    assert_eq!((plan.assigned_trials, plan.coverage.blocks), (300, 20));
    assert_eq!(plan.coverage.missing_count, 0);

    let check = study.check().unwrap();
    assert_eq!(changes(), before + 2);
    assert_stored(&study, "check.json", &check);
    assert_eq!(check.scope, CheckScope::DevelopmentTasks);
    let [pair] = &check.found.comparisons[..] else {
        panic!("{:?}", check.found.comparisons);
    };
    assert_eq!(pair.agents, ["A", "B"]);
    assert_eq!(check.warnings, Vec::<String>::new());

    let options = AuditOptions {
        target: Some(5),
        ..AuditOptions::default()
    };
    let audit = study.audit(&options).unwrap();
    assert_stored(&study, "audit.json", &audit);
    assert!(audit.answer().contains("is worth a test on fresh data"));
    let Decision::TestOnFreshData(best) = &audit.recommendation.decision else {
        panic!("{:?}", audit.recommendation);
    };
    assert_eq!(
        best.estimators,
        [
            "logistic",
            "residual_logistic",
            "single_feature",
            "white_tree"
        ]
    );

    let fit = study.fit(&TREE).unwrap();
    assert_stored(&study, "fit.json", &fit);
    assert_eq!(fit.models.len(), 1);
    assert!(study.bundle().read_model("white_tree").is_ok());

    let test = study.test(&TestOptions::default()).unwrap();
    assert_stored(&study, "evaluation.json", &test);
    assert_eq!(test.test_set.times_opened, 1);
    let again = study.test(&TestOptions::default()).unwrap();
    assert_eq!(again.test_set.times_opened, 2);

    let report = study.report().unwrap();
    assert_eq!(report.name, "s.hb");
    assert_eq!(report.withheld, Vec::<String>::new());
    assert_same(&report.plan, &study.plan().unwrap());
    assert_same(&report.check, &check);
    assert_same(&report.audit, &audit);
    assert_same(&report.fit, &fit);
    assert_same(&report.evaluation, &again);
    let page = report.to_string();
    for line in [
        "- Coverage Status: `crossed` (missing slots: `0`)",
        "- Claim tested: `model_family`",
    ] {
        assert!(page.lines().any(|found| found == line), "{page}");
    }
}

/// Its tasks are grouped by a number, and the splits and models hold the text of that number.
#[test]
fn a_study_from_the_time_when_the_steps_were_in_python_can_go_on() {
    let old = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/bundles/steps-in-python"
    );
    let folder = tempdir().unwrap();
    let path = folder.path().join("s.hb");
    copy(Path::new(old), &path);
    let study = Study::open(&path);
    let splits = study.bundle().tables().unwrap().splits;

    let test = study.test(&TestOptions::default()).unwrap();
    assert_eq!(test.test_set.times_opened, 2);
    study.plan().unwrap();
    study.check().unwrap();
    study.audit(&AuditOptions::default()).unwrap();
    assert!(study.report().unwrap().evaluation.is_some());
    study.fit(&FitOptions::default()).unwrap();
    study.test(&TestOptions::default()).unwrap();
    assert_eq!(study.bundle().tables().unwrap().splits, splits);
}

#[test]
fn a_step_that_needs_the_splits_plans_first() {
    let (_folder, study) = easy_study();
    study.audit(&AuditOptions::default()).unwrap();
    let report = study.report().unwrap();
    assert!(report.plan.is_some());
    assert_eq!(study.bundle().tables().unwrap().splits.len(), 300);
}

#[test]
fn a_plan_that_fails_leaves_nothing_behind() {
    let runs = easy(30);
    let folder = tempdir().unwrap();
    let path = folder.path().join("s.hb");
    let study = Study::create(&path, STUDY, NewStudy::default()).unwrap();
    let bundle = study.bundle();
    let assignments: Vec<_> = runs.iter().map(assignment).collect();
    bundle.write_assignments(&assignments).unwrap();
    let observations: Vec<_> = runs.iter().flat_map(events).collect();
    bundle.write_observations(&observations).unwrap();
    let contexts: Vec<_> = runs.iter().map(context).collect();
    bundle.write_context(&contexts).unwrap();

    // Without labels no step has an answer, however often someone asks.
    let before = files(&path);
    for _ in 0..2 {
        let plan = study.plan().unwrap_err().to_string();
        assert!(plan.contains("label"), "{plan}");
        let audit = study.audit(&AuditOptions::default()).unwrap_err();
        assert_eq!(audit.to_string(), plan);
        assert_eq!(files(&path), before);
    }

    // Once they are there, the study is the same as one that had them from the start.
    let labels: Vec<_> = runs.iter().map(label).collect();
    bundle.write_labels(&labels, Trust::default()).unwrap();
    let (_other, whole) = easy_study();
    assert_same(&Some(study.plan().unwrap()), &whole.plan().unwrap());
}

#[test]
fn a_plan_points_out_labels_that_someone_was_not_sure_of() {
    let (_folder, study) = easy_study();
    let warning = |study: &Study| {
        let warnings = study.plan().unwrap().warnings;
        warnings
            .into_iter()
            .find(|text| text.contains("confidence"))
    };
    assert_eq!(warning(&study), None);

    let mut labels: Vec<_> = easy(30).iter().map(label).collect();
    labels[0].confidence = 0.99;
    let bundle = study.bundle();
    bundle.write_labels(&labels, Trust::default()).unwrap();
    assert_eq!(
        warning(&study).unwrap(),
        "1 of 300 labels have a confidence below 1, and count as much as the others"
    );
}

#[test]
fn tasks_that_are_added_after_a_plan_count_too() {
    let (_folder, study) = easy_study();
    study.plan().unwrap();
    let tasks = |study: &Study| study.check().unwrap().found.comparisons[0].tasks;
    assert_eq!(tasks(&study), 20);

    fill(&study, &easy(90));
    let error = study.check().unwrap_err().to_string();
    assert!(error.contains("600 trials"), "{error}");
    assert!(error.contains("plan"), "{error}");
    assert_eq!(study.plan().unwrap().coverage.blocks, 60);
    assert_eq!(tasks(&study), 60);
}

#[test]
fn no_task_can_be_added_after_the_test() {
    let (_folder, study) = easy_study();
    study.fit(&TREE).unwrap();
    fill(&study, &easy(31));
    assert_eq!(study.plan().unwrap().coverage.blocks, 21);
    study.fit(&TREE).unwrap();
    study.test(&TestOptions::default()).unwrap();
    fill(&study, &easy(32));
    let error = study.plan().unwrap_err().to_string();
    assert!(
        error.contains("added after the test set was opened"),
        "{error}"
    );
}

#[test]
fn a_run_without_events_is_pointed_out() {
    let mut runs = easy(30);
    let folder = tempdir().unwrap();
    // One run of every task, so that some of them are in the part that an audit sees.
    let silent = runs
        .iter_mut()
        .filter(|r| (r.agent, r.harness) == ("A", "X"));
    silent.for_each(|run| run.actions.clear());
    let study = study(&folder.path().join("s.hb"), STUDY, &runs);
    let warns = |warnings: &[String], runs: usize| {
        let start = format!("{runs} completed trials");
        let about = |text: &&String| text.starts_with(&start) && text.contains("no events");
        warnings.iter().filter(about).count() == 1
    };
    let plan = study.plan().unwrap();
    assert!(warns(&plan.warnings, 30), "{:?}", plan.warnings);
    let audit = study.audit(&AuditOptions::default()).unwrap();
    // It does not look at the ten tasks that are kept for calibration and the test.
    assert!(warns(&audit.warnings, 20), "{:?}", audit.warnings);
}

#[test]
fn a_check_does_not_count_a_withdrawn_run() {
    let mut runs = easy(30);
    let folder = tempdir().unwrap();
    let whole = study(&folder.path().join("whole.hb"), STUDY, &runs);
    let gone = runs.remove(0);
    let without = study(&folder.path().join("without.hb"), STUDY, &runs);
    let expected = without.check().unwrap();
    assert_ne!(whole.check().unwrap(), expected);
    whole.withdraw(&gone.id(), "asked").unwrap();
    assert_eq!(whole.check().unwrap(), expected);
}

#[test]
fn a_test_of_an_older_model_is_not_shown() {
    let (_folder, study) = easy_study();
    study.fit(&TREE).unwrap();
    study.test(&TestOptions::default()).unwrap();
    assert!(study.report().unwrap().evaluation.is_some());

    // With the names of the two agents swapped, the same steps make another model.
    let swapped = easy(30).into_iter().map(|mut run| {
        run.actions = match run.agent {
            "A" => vec!["open", "read"],
            "B" => vec!["read", "open"],
            _ => run.actions,
        };
        run
    });
    let observations: Vec<_> = swapped.flat_map(|run| events(&run)).collect();
    study.bundle().write_observations(&observations).unwrap();
    study.fit(&TREE).unwrap();
    let report = study.report().unwrap();
    assert!(report.evaluation.is_none());
    let [withheld] = &report.withheld[..] else {
        panic!("{:?}", report.withheld);
    };
    assert!(withheld.contains("evaluation"), "{withheld}");
    study.test(&TestOptions::default()).unwrap();
    assert!(study.report().unwrap().evaluation.is_some());
}

#[test]
fn every_step_takes_a_large_seed() {
    for seed in [u64::from(u32::MAX) + 1, i64::MAX as u64] {
        let folder = tempdir().unwrap();
        let toml = STUDY.replace("version = 1", &format!("version = 1\nseed = {seed}"));
        let study = study(&folder.path().join("s.hb"), &toml, &easy(30));
        study.plan().unwrap();
        study.check().unwrap();
        study.audit(&AuditOptions::default()).unwrap();
        study.fit(&TREE).unwrap();
        study.test(&TestOptions::default()).unwrap();
        let page = study.report().unwrap().to_string();
        assert!(page.contains(&format!("Seed: `{seed}`")), "{page}");
    }
}

/// Some steps would also fail for another reason in the last two studies.
#[test]
fn every_step_stops_when_it_is_asked_to_and_stores_nothing() {
    let (_folder, trained) = easy_study();
    trained.plan().unwrap();
    trained.fit(&TREE).unwrap();
    let (_folder, never_trained) = easy_study();
    let folder = tempdir().unwrap();
    let without_runs = Study::create(folder.path().join("s.hb"), STUDY, NewStudy::default());
    let studies = [
        ("trained", trained),
        ("never trained", never_trained),
        ("without runs", without_runs.unwrap()),
    ];
    type Step = fn(&Study) -> Result<(), Error>;
    let steps: [(&str, Step); 8] = [
        ("plan", |s| s.plan().map(drop)),
        ("check", |s| s.check().map(drop)),
        ("audit", |s| s.audit(&AuditOptions::default()).map(drop)),
        ("fit", |s| s.fit(&TREE).map(drop)),
        ("report", |s| s.report().map(drop)),
        ("test", |s| s.test(&TestOptions::default()).map(drop)),
        ("withdraw", |s| s.withdraw("t0/A/X", "asked").map(drop)),
        ("delete", |s| s.delete_withdrawn().map(drop)),
    ];
    for (kind, study) in studies {
        let root = study.bundle().root().to_owned();
        let before = files(&root);
        for (name, step) in steps {
            let study = Study::open(&root);
            study.stop_signal().stop();
            let error = step(&study).unwrap_err();
            assert!(matches!(error, Error::Stopped), "{name}, {kind}: {error}");
            assert_eq!(files(&root), before, "{name}, {kind}");
        }
    }
}

#[test]
fn a_step_that_waits_for_another_program_can_be_stopped() {
    let (_folder, study) = easy_study();
    let root = study.bundle().root().to_owned();
    let before = files(&root);
    type Step = fn(&Study) -> Result<(), Error>;
    let steps: [Step; 3] = [
        |s| s.plan().map(drop),
        |s| s.check().map(drop),
        |s| s.withdraw("t0/A/X", "asked").map(drop),
    ];
    for step in steps {
        let study = Study::open(&root);
        let lock = fs::File::create(root.join(".lock")).unwrap();
        lock.lock().unwrap();
        let error = thread::scope(|scope| {
            let running = scope.spawn(|| step(&study));
            thread::sleep(Duration::from_millis(300));
            study.stop_signal().stop();
            let clock = Instant::now();
            while !running.is_finished() && clock.elapsed() < Duration::from_secs(10) {
                thread::sleep(Duration::from_millis(10));
            }
            drop(lock);
            running.join().unwrap().unwrap_err()
        });
        assert!(matches!(error, Error::Stopped), "{error}");
        assert_eq!(files(&root), before);
    }
}

#[test]
fn a_program_can_hear_that_a_step_has_to_wait() {
    let (_folder, study) = easy_study();
    let root = study.bundle().root().to_owned();
    let (sender, heard) = channel();
    let study = study.on_wait(move |text| sender.send(text.to_owned()).unwrap());
    let lock = fs::File::create(root.join(".lock")).unwrap();
    lock.lock().unwrap();
    thread::scope(|scope| {
        let step = scope.spawn(|| study.plan());
        let said = heard.recv_timeout(Duration::from_secs(60)).unwrap();
        let root = root.display();
        let expected = format!("another program is changing {root}; waiting until it is done");
        drop(lock);
        assert_eq!(said, expected);
        step.join().unwrap().unwrap();
    });
}

#[test]
fn a_report_that_is_stopped_halfway_does_not_leave_out_the_test() {
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &easy(200));
    study.fit(&TREE).unwrap();
    study.test(&TestOptions::default()).unwrap();
    let clock = Instant::now();
    let whole = study.report().unwrap();
    let takes = clock.elapsed();
    assert!(whole.evaluation.is_some());
    let mut stopped = 0;
    for part in 0..20 {
        let study = Study::open(study.bundle().root());
        let signal = study.stop_signal();
        let timer = thread::spawn(move || {
            thread::sleep(takes * part / 20);
            signal.stop();
        });
        match study.report() {
            Err(Error::Stopped) => stopped += 1,
            Err(other) => panic!("{other}"),
            Ok(report) => assert_eq!(report, whole),
        }
        timer.join().unwrap();
    }
    assert!(stopped > 0);
}

#[test]
fn a_training_can_be_stopped_long_before_it_is_done() {
    let folder = tempdir().unwrap();
    let root = folder.path().join("s.hb");
    // To train a model of 26 agents for each pair of 52 actions takes about twenty times as long as
    // all the rest.
    const NAMES: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let names: Vec<&str> = NAMES.split_terminator("").skip(1).collect();
    let quoted = |names: &[&str]| format!("[\"{}\"]", names.join("\", \""));
    let toml = STUDY
        .replace("800", "8000")
        .replace(r#"["A", "B"]"#, &quoted(&names[..26]))
        .replace(r#"["read", "open", "wait"]"#, &quoted(&names));
    let mut runs = Vec::new();
    for i in 0..520 {
        let actions = (0..80).map(|j| names[(j * j + i * j + i * i) % names.len()]);
        let actions: Vec<_> = actions.collect();
        let harness = ["X", "Y"][i / 26 % 2];
        runs.push(run(
            format!("t{}", i / 52),
            names[i % 26],
            harness,
            &actions,
        ));
    }
    study(&root, &toml, &runs);
    let options = |estimator| FitOptions {
        estimator,
        challenger: None,
        allow_negative_control: false,
    };
    // The majority is known at once, so this is the time for all but the training.
    let clock = Instant::now();
    let quick = options(EstimatorName::Majority);
    Study::open(&root).fit(&quick).unwrap();
    let before = clock.elapsed();
    let models = files(&root.join("model"));

    let study = Study::open(&root);
    thread::scope(|scope| {
        let training = scope.spawn(|| study.fit(&options(EstimatorName::SingleFeature)));
        thread::sleep(2 * before);
        study.stop_signal().stop();
        let clock = Instant::now();
        let error = training.join().unwrap().unwrap_err();
        assert!(matches!(error, Error::Stopped), "{error}");
        assert!(clock.elapsed() < 8 * before);
    });
    assert_eq!(files(&root.join("model")), models);
}

#[test]
fn every_step_that_plans_can_be_stopped_while_it_does() {
    let folder = tempdir().unwrap();
    let root = folder.path().join("s.hb");
    let runs = easy(120);
    let study = study(&root, STUDY, &runs);
    let mut contexts: Vec<_> = runs.iter().map(context).collect();
    for (i, context) in contexts.iter_mut().enumerate() {
        // A plan looks at every pair of these, which takes longer than all the rest.
        let factors = (2..52).map(|n| (format!("field {n}"), Some(Factor::Flag(i / n % 2 == 0))));
        context.factors.extend(factors);
    }
    study.bundle().write_context(&contexts).unwrap();
    study.fit(&TREE).unwrap();
    type Step = fn(&Study) -> Result<(), Error>;
    let steps: [(&str, Step); 4] = [
        ("plan", |s| s.plan().map(drop)),
        ("audit", |s| s.audit(&AuditOptions::default()).map(drop)),
        ("fit", |s| s.fit(&TREE).map(drop)),
        ("test", |s| s.test(&TestOptions::default()).map(drop)),
    ];
    for (name, step) in steps {
        let ends_soon = |_| {
            let clock = Instant::now();
            step(&study).unwrap();
            let whole = clock.elapsed();
            let next = Study::open(&root);
            thread::scope(|scope| {
                let running = scope.spawn(|| step(&next));
                thread::sleep(whole / 3);
                next.stop_signal().stop();
                let clock = Instant::now();
                let is_stopped = matches!(running.join().unwrap(), Err(Error::Stopped));
                is_stopped && clock.elapsed() < whole / 8
            })
        };
        // Another program can slow down one of the two, so one good try is enough.
        assert!((0..5).any(ends_soon), "{name}");
    }
}

#[test]
fn a_test_that_is_stopped_changes_nothing() {
    let folder = tempdir().unwrap();
    let root = folder.path().join("s.hb");
    let study = study(&root, STUDY, &easy(200));
    study.fit(&TREE).unwrap();
    let clock = Instant::now();
    study.test(&TestOptions::default()).unwrap();
    let whole = clock.elapsed();
    let state = |study: &Study| {
        let openings = study.bundle().manifest().unwrap().test_set_openings.len();
        let report = study.bundle().read_report("evaluation.json").unwrap();
        (openings, report)
    };

    let mut stopped = 0;
    for part in 0..40 {
        let before = state(&study);
        let next = Study::open(&root);
        let signal = next.stop_signal();
        let watcher = thread::spawn(move || {
            thread::sleep(whole * part / 40);
            signal.stop();
        });
        match next.test(&TestOptions::default()) {
            Err(Error::Stopped) => {
                assert_eq!(state(&study), before);
                stopped += 1;
            }
            Err(other) => panic!("{other}"),
            Ok(_) => assert_eq!(state(&study).0, before.0 + 1),
        }
        watcher.join().unwrap();
    }
    assert!(stopped > 0);
}

#[test]
fn a_check_says_how_far_it_is_and_leaves_no_trace_if_it_is_stopped_there() {
    let folder = tempdir().unwrap();
    let root = folder.path().join("s.hb");
    let study = study(&root, STUDY, &easy(40));
    let before = files(&root);
    // At 100, only its report is not stored yet.
    for stop_at in [1, 50, 99, 100] {
        let stopped = Study::open(&root);
        let signal = stopped.stop_signal();
        let stop = |percent| {
            if percent >= stop_at {
                signal.stop();
            }
        };
        let error = stopped.check_some(&Selection::default(), &stop);
        assert!(matches!(error, Err(Error::Stopped)), "{stop_at}: {error:?}");
        assert_eq!(files(&root), before, "{stop_at}");
    }

    let last = AtomicU8::new(0);
    let heard = |percent| assert!(last.swap(percent, Ordering::Relaxed) < percent);
    let report = study.check_some(&Selection::default(), &heard).unwrap();
    assert_eq!(last.into_inner(), 100);
    assert_stored(&study, "check.json", &report);
}

#[test]
fn a_check_sees_the_test_tasks_only_before_the_split() {
    let (_folder, study) = easy_study();
    let all = study.check().unwrap();
    assert_eq!(
        (all.scope, all.found.tasks_held_back),
        (CheckScope::AllTasks, 0)
    );
    let plan = study.plan().unwrap();
    let warned = |warning: &String| warning.contains("`check` ran before the tasks were split");
    assert!(plan.warnings.iter().any(warned));
    // Whoever reads only the results of the models must know it too.
    let fit = study.fit(&TREE).unwrap();
    assert!(fit.warnings.iter().any(warned));
    let test = study.test(&TestOptions::default()).unwrap();
    assert!(test.warnings.iter().any(warned));
    let some = study.check().unwrap();
    assert_eq!(some.scope, CheckScope::DevelopmentTasks);
    assert_eq!(some.found.tasks_held_back, 10);
}

#[test]
fn a_check_does_not_read_an_order_out_of_a_summary() {
    let (_folder, study) = easy_study();
    let runs = |study: &Study| study.check().unwrap().found.comparisons[0].runs;
    assert_eq!(runs(&study), 120);
    let mut contexts: Vec<_> = easy(30).iter().map(context).collect();
    for record in &mut contexts {
        if ["t0", "t1"].contains(&&*record.task_lineage) {
            record.source_granularity = SourceGranularity::SummaryOnly;
        }
    }
    study.bundle().write_context(&contexts).unwrap();
    assert_eq!(runs(&study), 112);
}

#[test]
fn a_check_counts_related_tasks_once_if_the_study_names_their_groups() {
    let counted = |toml: &str, size: usize| {
        let folder = tempdir().unwrap();
        let study = study(&folder.path().join("s.hb"), toml, &easy(30));
        let contexts = easy(30).into_iter().map(|run| {
            let mut context = context(&run);
            let task: usize = run.task[1..].parse().unwrap();
            let group = Some(Factor::Whole((task / size) as i64));
            context.factors.insert("group".to_owned(), group);
            context
        });
        let contexts: Vec<_> = contexts.collect();
        study.bundle().write_context(&contexts).unwrap();
        let report = study.check().unwrap();
        let tasks: Vec<usize> = report.found.comparisons.iter().map(|c| c.tasks).collect();
        (report.found.tasks, report.found.tasks_in_groups, tasks)
    };
    // The name of a field means nothing by itself.
    assert_eq!(counted(STUDY, 3), (30, None, vec![30]));
    let named = format!("group_by = [\"group\"]\n{STUDY}");
    assert_eq!(counted(&named, 3), (10, Some(30), vec![10]));
    // The study says that no two tasks are related. That is not the same as saying nothing.
    assert_eq!(counted(&named, 1), (30, Some(30), vec![30]));
}

#[test]
fn a_check_says_which_recordings_look_incomplete() {
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &easy(30));
    assert_eq!(study.check().unwrap().warnings, [] as [String; 0]);
    // One run starts with its second event, and one has none.
    let runs = easy(30);
    let late = events(&runs[0]).into_iter().skip(1);
    let others = runs[2..].iter().flat_map(events);
    let records: Vec<_> = late.chain(others).collect();
    study.bundle().write_observations(&records).unwrap();
    let warnings = study.check().unwrap().warnings;
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings
            .iter()
            .all(|w| w.starts_with("1 completed trial has")),
        "{warnings:?}"
    );
    // The same words as in the plan.
    let plan = study.plan().unwrap().warnings;
    let planned = |text: &String| plan.iter().any(|w| w.contains(text.as_str()));
    assert!(warnings.iter().all(planned), "{plan:?}");
}

#[test]
fn a_check_without_usable_runs_says_what_is_wrong_with_them() {
    let numbered_from_1 = |harnesses: &[&str]| {
        let folder = tempdir().unwrap();
        let study = study(&folder.path().join("s.hb"), STUDY, &easy(30));
        let runs = easy(30);
        let events = runs.iter().flat_map(|run| {
            let first = u64::from(harnesses.contains(&run.harness));
            let events = events(run).into_iter();
            events.map(move |event| ObservationRecord {
                seq: event.seq + first,
                ..event
            })
        });
        let events: Vec<_> = events.collect();
        study.bundle().write_observations(&events).unwrap();
        study.check()
    };
    let advice = "number the events of each stream from 0";
    let error = numbered_from_1(&["X", "Y"]).unwrap_err().to_string();
    assert!(
        error.starts_with("there are no runs to check: 120 completed trials have events that do"),
        "{error}"
    );
    assert!(error.contains(advice), "{error}");
    let report = numbered_from_1(&["Y"]).unwrap();
    let screen = report.to_string();
    let words: Vec<&str> = screen.split_whitespace().collect();
    assert!(words.join(" ").contains(advice), "{screen}");
}

#[test]
fn one_incomplete_recording_does_not_explain_why_no_run_can_be_used() {
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &easy(30));
    let runs = easy(30);
    // All others only start to act after the last cutoff.
    let late = runs[1..].iter().flat_map(events);
    let late = late.map(|event| ObservationRecord {
        occurred_ms: 5000 + event.occurred_ms,
        available_ms: 5000 + event.available_ms,
        ..event
    });
    study
        .bundle()
        .write_observations(&late.collect::<Vec<_>>())
        .unwrap();
    assert_eq!(
        study.check().unwrap_err().to_string(),
        "no completed run can be checked; most often, the run has no action in the first 800 ms, \
         counted from its start"
    );
}

/// The results can come from elsewhere, such as a table of a benchmark.
#[test]
fn a_run_that_only_lacks_its_trace_has_not_failed() {
    let folder = traces(30);
    let traces = folder.path().join("traces");
    for task in 0..12 {
        fs::remove_file(traces.join(format!("one/alpha/t{task}.json"))).unwrap();
    }
    let options = ImportOptions::default();
    let (study, _) = Study::import(&traces, folder.path().join("s.hb"), &options).unwrap();
    let missing = &study.check().unwrap().found.lost_runs[0];
    assert_eq!((missing.runs, missing.failed, missing.missing), (18, 0, 12));

    let planned = study.bundle().tables().unwrap().assignments;
    let outcomes = planned.into_iter().map(|run| OutcomeRecord {
        trial_id: run.trial_id,
        score: None,
        solved: Some(true),
        cost_usd: None,
    });
    let outcomes: Vec<_> = outcomes.collect();
    study.bundle().write_outcomes(&outcomes).unwrap();
    let report = study.check().unwrap();
    assert_eq!(report.found.scores[0].tasks, 30);
    assert_eq!(report.found.lost_runs, []);
    assert!(
        !report.warnings.iter().any(|w| w.contains("Failed")),
        "{:?}",
        report.warnings
    );
}

#[test]
fn a_check_of_events_with_the_time_of_a_clock_says_so() {
    let runs = scored(|run, solved| run.solved = Some(solved));
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &runs);
    let events = runs.iter().flat_map(|run| {
        events(run).into_iter().map(|event| ObservationRecord {
            occurred_ms: 1_790_000_000_000 + event.occurred_ms,
            available_ms: 1_790_000_000_000 + event.available_ms,
            ..event
        })
    });
    let events: Vec<_> = events.collect();
    study.bundle().write_observations(&events).unwrap();
    let why = "the run has no action in the first 800 ms, counted from its start";
    // The scores can be compared all the same.
    let report = study.check().unwrap();
    assert_eq!(report.found.why_without_actions.as_deref(), Some(why));
    assert!(
        report.found.comparisons[0].verdict == Verdict::NoRuns && !report.found.scores.is_empty()
    );
    study.bundle().write_outcomes(&[]).unwrap();
    assert_eq!(
        study.check().unwrap_err().to_string(),
        format!("no completed run can be checked; most often, {why}")
    );
}

#[test]
fn a_check_of_some_agents_counts_only_their_own_tasks() {
    let mut runs = Vec::new();
    for task in 0..60 {
        // The two pairs have no task in common.
        let pair = if task < 30 { ["A", "B"] } else { ["C", "D"] };
        for (agent, actions) in pair.into_iter().zip([["read", "open"], ["open", "read"]]) {
            for harness in ["X", "Y"] {
                runs.push(run(format!("t{task}"), agent, harness, &actions));
            }
        }
    }
    let toml = STUDY.replace(r#"["A", "B"]"#, r#"["A", "B", "C", "D"]"#);
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), &toml, &runs);
    study.plan().unwrap();
    let kept = |agents: &[&str]| {
        let splits = study.bundle().tables().unwrap().splits;
        let kept = splits.iter().filter(|split| {
            let is_kept = matches!(split.role, SplitRole::Calibration | SplitRole::Test);
            is_kept && agents.iter().any(|agent| split.trial_id.contains(agent))
        });
        kept.map(|split| &split.group_id)
            .collect::<BTreeSet<_>>()
            .len()
    };
    let checked = |agents: &[&str]| {
        let only = Selection {
            agents: agents.iter().map(|agent| (*agent).to_owned()).collect(),
            harnesses: Vec::new(),
        };
        study
            .check_some(&only, &|_| ())
            .unwrap()
            .found
            .tasks_held_back
    };
    let [first, second] = [["A", "B"], ["C", "D"]].map(|pair| kept(&pair));
    assert!(first > 0 && second > 0 && first + second < 30);
    assert_eq!(checked(&["A", "B"]), first);
    assert_eq!(checked(&["C", "D"]), second);
    assert_eq!(checked(&[]), first + second);

    // Someone left a task out of the splits, so it is not kept for anything.
    let mut splits = study.bundle().tables().unwrap().splits;
    let test = splits.iter().find(|split| split.role == SplitRole::Test);
    let left_out = test.unwrap().group_id.clone();
    for split in splits.iter_mut().filter(|s| s.group_id == left_out) {
        split.excluded_reason = Some("the task was changed".to_owned());
    }
    study.bundle().write_splits(&splits, None).unwrap();
    assert_eq!(checked(&[]), first + second - 1);
}

#[test]
fn an_agent_that_never_ran_is_not_left_out_with_a_harness() {
    let runs: Vec<Run> = easy(20).into_iter().filter(|run| !run.outsider).collect();
    let toml = STUDY.replace(r#"["A", "B"]"#, r#"["A", "B", "C"]"#);
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), &toml, &runs);
    for harnesses in [&[][..], &["X"], &["X", "Y"]] {
        let only = Selection {
            agents: Vec::new(),
            harnesses: harnesses.iter().map(|name| (*name).to_owned()).collect(),
        };
        let found = study.check_some(&only, &|_| ()).unwrap().found;
        let pairs: BTreeSet<String> = found
            .comparisons
            .iter()
            .map(|c| c.agents.concat())
            .collect();
        let expected = ["AB", "AC", "BC"].map(str::to_owned);
        assert_eq!(pairs, BTreeSet::from(expected), "{harnesses:?}");
        assert_eq!(found.answer(), Answer::CannotTell);
    }
}

/// Four tasks in five are solved by A in X, and one in five by everyone else.
fn scored(score: impl Fn(&mut Run, bool)) -> Vec<Run> {
    let mut runs = Vec::new();
    for task in 0..100 {
        for (agent, harness) in [("A", "X"), ("A", "Y"), ("B", "X"), ("B", "Y")] {
            let mut run = run(format!("t{task}"), agent, harness, &["read", "open"]);
            let good = if (agent, harness) == ("A", "X") { 4 } else { 1 };
            score(&mut run, task % 5 < good);
            runs.push(run);
        }
    }
    runs
}

/// The mean scores that a check of these runs compares, and its warnings.
fn compared(runs: &[Run]) -> (Vec<[[f64; 2]; 2]>, Vec<String>) {
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, runs);
    let check = study.check().unwrap();
    let scores = check.found.scores.iter();
    let means = scores.map(|s| s.means.each_ref().map(|m| m.each_ref().map(|e| e.value)));
    (means.collect(), check.warnings)
}

#[test]
fn a_check_compares_the_scores_in_the_outcomes_table() {
    let solved = compared(&scored(|run, solved| run.solved = Some(solved)));
    assert_eq!(solved, (vec![[[0.8, 0.2], [0.2, 0.2]]], vec![]));
    // A score says more than whether the task was solved. The two are never mixed.
    let both = scored(|run, solved| {
        run.solved = Some(solved);
        run.score = Some(if solved { 1.0 } else { 0.5 });
    });
    assert_eq!(compared(&both), (vec![[[0.9, 0.6], [0.6, 0.6]]], vec![]));
    assert_eq!(compared(&scored(|_, _| {})), (vec![], vec![]));
}

#[test]
fn a_check_says_which_results_it_left_out() {
    let warning = |scores, solved, used| {
        format!(
            "Of 400 runs with a result, {scores} recorded a score and {solved} whether they \
             solved their task. The two cannot be compared with each other, so only the \
             {used}"
        )
    };
    // One score does not hide the results of all other runs.
    let mut runs = scored(|run, solved| run.solved = Some(solved));
    runs[0].score = Some(0.5);
    let (means, warnings) = compared(&runs);
    assert_eq!(means, [[[0.8, 0.2], [0.2, 0.2]]]);
    assert_eq!(warnings, [warning(1, 400, "latter is compared.")]);

    let by_harness = scored(|run, solved| match run.harness {
        "X" => run.score = Some(f64::from(u8::from(solved))),
        _ => run.solved = Some(solved),
    });
    let (means, warnings) = compared(&by_harness);
    assert_eq!(means, [] as [[[f64; 2]; 2]; 0]);
    let left_out = "scores are compared. That leaves out 200 of the runs.";
    assert_eq!(warnings[1..], [warning(200, 200, left_out)]);
    let unusable =
        "Some completed runs have no usable score, although other runs of the same task \
                    have one: 100 of 100 of A in Y and 100 of 100 of B in Y.";
    assert!(warnings[0].starts_with(unusable), "{warnings:?}");
}

/// An agent that often ran out of time did worse. A run that says nothing about its agent has no
/// score.
#[test]
fn a_score_counts_however_its_run_ended() {
    let mut runs = scored(|run, _| run.score = Some(1.0));
    let of_b_in_y = |run: &&mut Run| (run.agent, run.harness) == ("B", "Y");
    for (i, run) in runs.iter_mut().filter(of_b_in_y).enumerate() {
        (run.status, run.score) = match i % 4 {
            0 => (TerminalStatus::TimedOut, Some(0.0)),
            1 => (TerminalStatus::Failed, Some(0.0)),
            _ => (TerminalStatus::Completed, Some(1.0)),
        };
    }
    let warning =
        "Failed and incomplete runs are left out, except for known scores: 50 of 100 of B \
                   in Y. If the agent or the harness made them fail, the answers may be wrong.";
    let warnings = vec![warning.to_owned()];
    let expected = (vec![[[1.0, 1.0], [1.0, 0.5]]], warnings.clone());
    assert_eq!(compared(&runs), expected);
    for run in &mut runs {
        let has_ended = run.status == TerminalStatus::Completed;
        run.score = run.score.filter(|_| has_ended);
    }
    let expected = (vec![[[1.0, 1.0], [1.0, 1.0]]], warnings);
    assert_eq!(compared(&runs), expected);
}

#[test]
fn a_check_names_the_versions_of_each_harness() {
    let runs = easy(30);
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &runs);
    let contexts = runs.iter().map(|run| {
        let mut context = context(run);
        if run.harness == "X" {
            let version = Factor::Text("1.2".to_owned());
            let versions = [("harness_version".to_owned(), Some(version))];
            context.factors = versions.into_iter().collect();
        }
        context
    });
    let contexts: Vec<_> = contexts.collect();
    study.bundle().write_context(&contexts).unwrap();
    let versions = study.check().unwrap().found.versions;
    let of = |version: Option<&str>| {
        let versions = BTreeSet::from([version.map(str::to_owned)]);
        let agents = ["A", "B"].map(|agent| (agent.to_owned(), versions.clone()));
        BTreeMap::from(agents)
    };
    let expected = [
        ("X".to_owned(), of(Some("1.2"))),
        ("Y".to_owned(), of(None)),
    ];
    assert_eq!(versions, BTreeMap::from(expected));
}

/// This character shows the text after it from right to left.
#[test]
fn a_name_cannot_change_what_a_screen_shows() {
    let mut runs = easy(30);
    for run in &mut runs {
        run.score = Some(1.0);
    }
    let folder = tempdir().unwrap();
    let toml = STUDY.replace("\"A\"", "\"A\\u202e\"");
    let study = study(&folder.path().join("s.hb"), &toml, &runs);
    let hidden = |name: &str, of: &str| match name == of {
        true => format!("{name}\u{202e}"),
        false => name.to_owned(),
    };
    let labels = runs.iter().map(|run| {
        let mut label = label(run);
        label.target = hidden(&label.target, "A");
        label
    });
    let bundle = study.bundle();
    let labels: Vec<_> = labels.collect();
    bundle.write_labels(&labels, Trust::default()).unwrap();
    let contexts = runs.iter().map(|run| {
        let mut context = context(run);
        context.runner = hidden(&context.runner, "X");
        // The harness now gives A away, so the plan warns about it.
        context.platform = format!("{}\u{202e}", run.agent == "A");
        context
    });
    bundle.write_context(&contexts.collect::<Vec<_>>()).unwrap();

    let check = study.check().unwrap().to_string();
    for name in [
        r"A\u{202e} vs B",
        r"X\u{202e}, Y",
        r"recorded for X\u{202e}",
    ] {
        assert!(check.contains(name), "{name}: {check}");
    }
    let screens = [
        check,
        study.plan().unwrap().to_string(),
        study.audit(&AuditOptions::default()).unwrap().to_string(),
        study.fit(&TREE).unwrap().to_string(),
        study.test(&TestOptions::default()).unwrap().to_string(),
        study.report().unwrap().to_string(),
    ];
    for screen in screens {
        assert!(!screen.contains('\u{202e}'), "{screen}");
    }
}

#[test]
fn the_page_about_a_study_says_what_the_check_found() {
    let folder = tempdir().unwrap();
    let runs = scored(|run, solved| run.solved = Some(solved));
    let study = study(&folder.path().join("s.hb"), STUDY, &runs);
    study.check().unwrap();
    let page = study.report().unwrap().to_string();
    let lines: Vec<&str> = page.lines().collect();
    assert_eq!(lines[0], "# Halbrand Study Report (`s.hb`)");
    assert_eq!(lines[1], "- Scope: `research_only` | Seed: `111`");
    assert_eq!(
        lines[3..],
        [
            "- Harness check, `A` vs `B`: In their first 800 ms, these agents act too much alike to tell apart.",
            "- Scores of `A` vs `B` in `X` and `Y`: The gap between the scores of these agents changes with the harness.",
        ]
    );
}

/// The label can be a name that nobody else may see, so the error only says where it is.
#[test]
fn a_label_that_contradicts_the_plan_is_an_error_in_every_step() {
    let (_folder, study) = easy_study();
    study.fit(&TREE).unwrap();
    let labels = study.bundle().tables().unwrap().labels;
    let unlisted = "is not in candidates; list it there or plan the trial as an outsider";
    let listed = "is in candidates, but the trial is planned as an outsider";
    let cases = [("t3/B/X", "SECRET", unlisted), ("t4/D/X", "B", listed)];
    for (trial, target, problem) in cases {
        let mut labels = labels.clone();
        let row = labels.iter().position(|l| l.trial_id == trial).unwrap();
        labels[row].target = target.to_owned();
        study
            .bundle()
            .write_labels(&labels, Trust::default())
            .unwrap();
        let errors = [
            study.plan().map(|_| ()),
            study.check().map(|_| ()),
            study.audit(&AuditOptions::default()).map(|_| ()),
            study.fit(&TREE).map(|_| ()),
            study.test(&TestOptions::default()).map(|_| ()),
        ];
        for error in errors {
            let expected = format!(
                "labels.parquet, row {}: target {problem} (trial '{trial}')",
                row + 1
            );
            assert_eq!(error.unwrap_err().to_string(), expected);
        }
    }
}

#[test]
fn withdrawn_trials_are_left_out_of_every_step() {
    let (_folder, study) = easy_study();
    study.fit(&TREE).unwrap();
    study.test(&TestOptions::default()).unwrap();
    study.check().unwrap();
    let splits = study.bundle().tables().unwrap().splits;
    let fitted = splits
        .iter()
        .find(|s| s.role == SplitRole::Fit && s.trial_id.contains("/A/"));
    let gone = &fitted.unwrap().trial_id;
    let impact = study
        .withdraw(gone, "the participant asked")
        .unwrap()
        .impact;
    assert_eq!(impact.record_id, *gone);

    let report = study.report().unwrap();
    assert!(report.fit.is_none() && report.evaluation.is_none() && report.check.is_none());
    assert!(report
        .withheld
        .contains(&"report/fit.json was made from withdrawn records; run that step again".into()));
    let error = study.test(&TestOptions::default()).unwrap_err().to_string();
    assert!(error.contains("was withdrawn; run fit again"), "{error}");

    let plan = study.plan().unwrap();
    assert_eq!(plan.withdrawn_trials, 1);
    study.fit(&TREE).unwrap();
    let shaping = [
        SplitRole::Fit,
        SplitRole::Calibration,
        SplitRole::OutsiderCalibration,
    ];
    let splits = study.bundle().tables().unwrap().splits.into_iter();
    let splits = splits.filter(|s| s.excluded_reason.is_none() && s.trial_id != *gone);
    let shaping = splits.filter(|s| shaping.contains(&s.role));
    let shaping: BTreeSet<String> = shaping.map(|s| s.trial_id).collect();
    let ledger = study.bundle().ledger().unwrap();
    let parents = &ledger.graph.get("model/white_tree").unwrap().parents;
    assert_eq!(parents.iter().cloned().collect::<BTreeSet<_>>(), shaping);
    study.test(&TestOptions::default()).unwrap();
    study.check().unwrap();

    let deleted = study.delete_withdrawn().unwrap();
    assert_eq!(deleted.trials, 1);
    let tables = study.bundle().tables().unwrap();
    assert!(tables.observations.trials().all(|trial| trial != gone));
}

/// Whichever trial is withdrawn, everything that looked at it falls, and nothing else.
#[test]
fn a_withdrawn_trial_takes_down_every_result_that_looked_at_it() {
    use SplitRole::*;
    let (_folder, study) = easy_study();
    study.fit(&TREE).unwrap();
    study.check().unwrap();
    study.audit(&AuditOptions::default()).unwrap();
    study.test(&TestOptions::default()).unwrap();

    let model = [Fit, Calibration, OutsiderCalibration];
    let all = [
        Fit,
        Selection,
        Calibration,
        OutsiderDev,
        OutsiderCalibration,
        Test,
        OutsiderTest,
    ];
    let looked_at = [
        ("model/white_tree", &model[..]),
        ("report/audit.json", &[Fit, Selection, OutsiderDev]),
        ("report/check.json", &[Fit, Selection]),
        (
            "report/evaluation.json",
            &[&model[..], &[Test, OutsiderTest]].concat(),
        ),
        ("report/fit.json", &all[..5]),
        ("report/plan.json", &all),
    ];
    let mut splits = study.bundle().tables().unwrap().splits;
    splits.retain(|split| split.excluded_reason.is_none());
    for role in all {
        let trials: Vec<&str> = splits
            .iter()
            .filter(|s| s.role == role)
            .map(|s| s.trial_id.as_str())
            .collect();
        for trial in [
            trials[0],
            trials[trials.len() / 2],
            trials[trials.len() - 1],
        ] {
            let folder = tempdir().unwrap();
            copy(study.bundle().root(), folder.path());
            let study = Study::open(folder.path());
            let impact = study.withdraw(trial, "asked").unwrap().impact;
            let expected = looked_at.iter().filter(|(_, roles)| roles.contains(&role));
            let expected: BTreeSet<&str> = expected.map(|(name, _)| *name).collect();
            let fallen: BTreeSet<&str> = impact.tainted_artifacts.iter().map(|a| &**a).collect();
            assert_eq!(fallen, expected, "{trial} in {role:?}");
            if expected.contains("report/evaluation.json") {
                assert!(study.report().unwrap().evaluation.is_none());
            }
        }
    }
}

#[test]
fn a_model_that_was_made_from_a_withdrawn_trial_is_never_used() {
    let (_folder, study) = easy_study();
    study.fit(&TREE).unwrap();
    let bundle = study.bundle();
    let model = bundle.read_model("white_tree").unwrap();
    let ledger = bundle.ledger().unwrap();
    let parents = ledger
        .graph
        .get("model/white_tree")
        .unwrap()
        .parents
        .clone();
    study.withdraw(&parents[0], "asked").unwrap();
    // Someone puts the model back and says again what it was made from.
    let parents: BTreeSet<String> = parents.into_iter().collect();
    bundle.write_model("white_tree", &model, &parents).unwrap();
    let error = study.test(&TestOptions::default()).unwrap_err().to_string();
    assert!(error.contains("was withdrawn; run fit again"), "{error}");
    assert_eq!(bundle.manifest().unwrap().test_set_openings, []);
}

#[test]
fn a_model_without_an_origin_is_not_tested() {
    let (_folder, study) = easy_study();
    study.fit(&TREE).unwrap();
    let bundle = study.bundle();
    let mut ledger = serde_json::to_value(bundle.ledger().unwrap()).unwrap();
    let nodes = ledger["graph"]["nodes"].as_object_mut().unwrap();
    nodes.remove("model/white_tree").unwrap();
    // Halbrand refuses to do this, but someone can edit the files.
    replace(bundle.root(), "withdrawal_ledger.json", &ledger.to_string());
    let refused = || {
        let error = study.test(&TestOptions::default()).unwrap_err();
        assert!(
            matches!(&error, Error::UnknownOrigin(name) if name == "white_tree"),
            "{error}"
        );
        assert_eq!(bundle.manifest().unwrap().test_set_openings, []);
    };
    refused();
    let model = bundle.read_model("white_tree").unwrap();
    bundle
        .write_model("white_tree", &model, &BTreeSet::new())
        .unwrap();
    refused();
}

#[test]
fn a_report_of_another_version_is_withheld_and_the_others_are_shown() {
    let (_folder, study) = easy_study();
    study.plan().unwrap();
    study.fit(&TREE).unwrap();
    let old = r#"{"scope": "older"}"#;
    let bundle = study.bundle();
    bundle
        .write_report("fit.json", old, &BTreeSet::new())
        .unwrap();
    let report = study.report().unwrap();
    assert!(report.plan.is_some() && report.fit.is_none());
    let expected = "report/fit.json was made by another version of Halbrand; run fit again";
    assert_eq!(report.withheld, [expected]);
    assert!(report
        .to_string()
        .contains(&format!("- Withheld: `{expected}`")));
    let error = study.test(&TestOptions::default()).unwrap_err();
    assert!(
        matches!(&error, Error::Outdated(text) if text.contains("run fit again")),
        "{error}"
    );
}

#[test]
fn a_study_knows_which_version_worked_out_each_result() {
    let (_folder, study) = easy_study();
    study.audit(&AuditOptions::default()).unwrap();
    study.fit(&TREE).unwrap();
    let manifest = study.bundle().manifest().unwrap();
    let files: Vec<&str> = manifest.written_by.keys().map(String::as_str).collect();
    let expected = [
        "model/white_tree.json",
        "report/audit.json",
        "report/fit.json",
        "report/plan.json",
    ];
    assert_eq!(files, expected);
    let current = env!("CARGO_PKG_VERSION");
    assert!(manifest.written_by.values().all(|v| v == current));
    let page = |study: &Study| study.report().unwrap().to_string();
    assert!(!page(&study).contains("is from Halbrand"));

    let make_old = |file: &str| {
        let mut manifest = study.bundle().manifest().unwrap();
        let old = "0.2.9".to_owned();
        manifest.written_by.insert(file.to_owned(), old);
        study.bundle().write_manifest(manifest).unwrap();
    };
    make_old("report/audit.json");
    let line = format!(
        "\n- The result of audit is from Halbrand `0.2.9`; run it again for that of {current}\n"
    );
    assert!(page(&study).contains(&line), "{}", page(&study));
    study.audit(&AuditOptions::default()).unwrap();
    assert!(!page(&study).contains("is from Halbrand"));

    // A result that is not shown needs no version. Files that are deleted leave none behind.
    make_old("report/fit.json");
    let splits = study.bundle().tables().unwrap().splits;
    let used = splits.iter().find(|row| row.role == SplitRole::Fit);
    study
        .bundle()
        .revoke(&used.unwrap().trial_id, "asked")
        .unwrap();
    assert!(!page(&study).contains("is from Halbrand"));
    study.bundle().delete_withdrawn().unwrap();
    let manifest = study.bundle().manifest().unwrap();
    assert!(manifest.written_by.is_empty());
}

#[test]
fn a_page_gives_a_warning_of_several_steps_once() {
    let mut runs = easy(30);
    runs.retain(|run| run.outsider || (run.agent == "A") == (run.harness == "X"));
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &runs);
    let plan = study.plan().unwrap().warnings;
    let audit = study.audit(&AuditOptions::default()).unwrap().warnings;
    let shared: Vec<&String> = plan.iter().filter(|text| audit.contains(text)).collect();
    assert!(!shared.is_empty(), "{plan:?} {audit:?}");
    let page = study.report().unwrap().to_string();
    for warning in shared {
        assert_eq!(page.matches(warning.as_str()).count(), 1, "{page}");
    }
}

#[test]
fn a_run_compared_with_itself_does_not_differ() {
    let (_folder, study) = easy_study();
    let root = study.bundle().root();
    let error = compare(root, root).unwrap_err();
    let run = root.display();
    assert_eq!(
        error.to_string(),
        format!("cannot compare {run}: it was not tested yet; run test on it first")
    );
    study.fit(&TREE).unwrap();
    study.test(&TestOptions::default()).unwrap();
    let same = compare(root, root).unwrap();
    assert_eq!(
        (same.disagreement_count, same.only_in_a, same.only_in_b),
        (0, 0, 0)
    );
    assert_eq!(same.run_a, root.display().to_string());

    study
        .fit(&FitOptions {
            estimator: EstimatorName::Majority,
            ..TREE
        })
        .unwrap();
    let error = compare(root, root).unwrap_err();
    assert!(
        matches!(&error, Error::Stale { run, .. } if *run == same.run_a),
        "{error}"
    );
}

#[test]
fn a_step_that_needs_another_one_names_it() {
    let (_folder, study) = easy_study();
    let error = study.test(&TestOptions::default()).unwrap_err();
    let expected = "report/fit.json has not been written yet; run fit first";
    assert_eq!(error.to_string(), expected);
    for (file, step) in [
        ("report/plan.json", "plan"),
        ("report/check.json", "check"),
        ("report/audit.json", "audit"),
        ("report/fit.json", "fit"),
        ("report/evaluation.json", "test"),
        ("model/white_tree.json", "fit"),
    ] {
        let missing = Error::from(BundleError::NotWritten(file.to_owned()));
        assert!(
            matches!(&missing, Error::StepFirst { step: named, .. } if *named == step),
            "{missing}"
        );
    }
    // No step writes these.
    for own in ["report/own.json", "model/own.json"] {
        let missing = Error::from(BundleError::NotWritten(own.to_owned()));
        assert_eq!(
            missing.to_string(),
            format!("{own} has not been written yet")
        );
    }
}

#[test]
fn an_error_says_which_setting_or_file_is_meant() {
    let (_folder, study) = easy_study();
    let none = AuditOptions {
        target: Some(0),
        ..AuditOptions::default()
    };
    let error = study.audit(&none).unwrap_err();
    assert!(matches!(&error, Error::Setting(_)), "{error}");
    assert!(error.to_string().contains("min_complete_blocks"), "{error}");

    let root = study.bundle().root().to_owned();
    fs::write(root.join("labels.parquet"), "x").unwrap();
    let error = study.check().unwrap_err();
    assert!(
        matches!(&error, Error::Study(BundleError::Changed(_))),
        "{error:?}"
    );
    assert!(error.to_string().contains("labels.parquet"), "{error}");
    fs::remove_file(root.join("labels.parquet")).unwrap();
    assert!(study
        .check()
        .unwrap_err()
        .to_string()
        .contains("labels.parquet"));

    let error = Study::open(root.join("nothing")).check().unwrap_err();
    assert!(
        matches!(&error, Error::Study(BundleError::NotAStudy(_))),
        "{error:?}"
    );
}

#[test]
fn actions_outside_the_vocabulary_are_an_error() {
    let folder = tempdir().unwrap();
    let toml = STUDY.replace(r#"["read", "open", "wait"]"#, r#"["jump"]"#);
    let study = study(&folder.path().join("s.hb"), &toml, &easy(30));
    let expected = "the action vocabulary (jump) matches none of the recorded events (wait, open, \
                    read); list the actions to count under [extract] vocabulary in study.toml";
    for error in [
        study.audit(&AuditOptions::default()).unwrap_err(),
        study.fit(&TREE).unwrap_err(),
    ] {
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn a_check_needs_runs_that_ended_normally() {
    let mut runs = easy(30);
    let of_b_in_y = |run: &&mut Run| (run.agent, run.harness) == ("B", "Y");
    for run in runs.iter_mut().filter(of_b_in_y) {
        run.status = TerminalStatus::TimedOut;
    }
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &runs);
    let verdict = &study.check().unwrap().found.comparisons[0].verdict;
    assert_eq!(*verdict, Verdict::OneHarness);
}

#[test]
fn runs_under_different_conditions_are_not_compared() {
    let (_folder, study) = easy_study();
    let tasks = |study: &Study| study.check().unwrap().found.comparisons[0].tasks;
    assert_eq!(tasks(&study), 30);
    let mut contexts: Vec<_> = easy(30).iter().map(context).collect();
    for record in contexts.iter_mut().filter(|c| c.trial_id.contains("/A/")) {
        record.condition = "low temperature".to_owned();
    }
    study.bundle().write_context(&contexts).unwrap();
    assert_eq!(tasks(&study), 0);
}

#[test]
fn an_audit_does_not_look_at_trials_that_are_kept_for_later() {
    let (_folder, study) = easy_study();
    let audit = study.audit(&AuditOptions::default()).unwrap();
    let splits = study.bundle().tables().unwrap().splits;
    let in_use = splits.iter().filter(|row| row.excluded_reason.is_none());
    let parts: Vec<SplitRole> = in_use.map(|row| row.role).collect();
    let count = |wanted: &[SplitRole]| parts.iter().filter(|role| wanted.contains(role)).count();
    let known = count(&[SplitRole::Fit, SplitRole::Selection]);
    let outsiders = count(&[SplitRole::OutsiderDev]);
    assert_eq!(
        (audit.dev_known_trials, audit.dev_outsider_trials),
        (known, outsiders)
    );
    assert!(outsiders > 0 && count(&[SplitRole::OutsiderCalibration]) > 0);
}

/// What an audit says about each view.
fn evidence(audit: &AuditReport) -> Vec<&EvidenceReport> {
    let views = audit.views.iter().map(|(name, view)| match view {
        ViewReport::Assessed(found) => &found.evidence,
        ViewReport::Unsupported { reason } => panic!("{name}: {reason}"),
    });
    views.collect()
}

#[test]
fn a_withdrawn_trial_leaves_its_task_incomplete_in_an_audit() {
    let (_folder, study) = easy_study();
    study.plan().unwrap();
    let splits = study.bundle().tables().unwrap().splits;
    let fitted = splits.into_iter().find(|s| s.role == SplitRole::Fit);
    let gone = fitted.unwrap().trial_id;
    study.withdraw(&gone, "asked").unwrap();
    let audit = study.audit(&AuditOptions::default()).unwrap();
    let why: Vec<&String> = evidence(&audit)[0]
        .incomplete_blocks
        .values()
        .flatten()
        .collect();
    assert_eq!(why, [&format!("withdrawn:{gone}")]);
    // The result was not made from it, so it can be used.
    assert_same(&study.report().unwrap().audit, &audit);
}

#[test]
fn an_audit_of_summaries_answers_for_the_views_that_need_no_order() {
    let toml = STUDY.replace(r#"["path_v1"]"#, r#"["counts_v1", "path_v1"]"#);
    let runs = easy(30);
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), &toml, &runs);
    let answered = |study: &Study| {
        let views = study.audit(&AuditOptions::default()).unwrap().views;
        let answers = views.into_iter().map(|(name, view)| match view {
            ViewReport::Assessed(_) => (name, String::new()),
            ViewReport::Unsupported { reason } => (name, reason),
        });
        answers.collect::<Vec<_>>()
    };
    let nothing = String::new();
    let expected = |path: &str| {
        let path = path.to_owned();
        [
            ("counts_v1@800".to_owned(), nothing.clone()),
            ("path_v1@800".to_owned(), path),
        ]
    };
    assert_eq!(answered(&study), expected(""));

    let mut contexts: Vec<_> = runs.iter().map(context).collect();
    for context in &mut contexts {
        context.source_granularity = SourceGranularity::SummaryOnly;
    }
    study.bundle().write_context(&contexts).unwrap();
    assert_eq!(
        answered(&study),
        expected("120 trials are summary_only (no event order)")
    );
}

#[test]
fn an_audit_says_which_actions_a_view_does_not_count() {
    let toml = STUDY
        .replace(r#"["path_v1"]"#, r#"["path_v1", "timing_v1"]"#)
        .replace(r#""read", "open", "wait""#, r#""read", "open""#);
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), &toml, &easy(30));
    let audit = study.audit(&AuditOptions::default()).unwrap();
    let [path, timing] = &evidence(&audit)[..] else {
        panic!("{:?}", audit.views);
    };
    let counted = path.vocabulary.as_ref().unwrap();
    assert_eq!(counted.unlisted_kinds, ["wait"]);
    assert_eq!(timing.vocabulary, None);

    // What a withdrawn trial did is not looked at.
    let splits = study.bundle().tables().unwrap().splits;
    let fitted = splits.into_iter().find(|s| s.role == SplitRole::Fit);
    study.withdraw(&fitted.unwrap().trial_id, "asked").unwrap();
    let audit = study.audit(&AuditOptions::default()).unwrap();
    let left = evidence(&audit)[0].vocabulary.as_ref().unwrap();
    assert_eq!(left.listed_events, counted.listed_events - 2);
}

#[test]
fn a_test_scores_only_the_model_that_was_asked_for() {
    let (_folder, study) = easy_study();
    let fit = study.fit(&FitOptions::default()).unwrap();
    assert_eq!(fit.models.len(), 2);
    for (name, model) in &fit.models {
        let file = study.bundle().read_model(name.as_str()).unwrap();
        assert_eq!(model.sha256, Some(sha256_hex(file.as_bytes())));
    }
    let model = Some(EstimatorName::WhiteTree);
    let test = study.test(&TestOptions { model }).unwrap();
    assert_eq!(
        test.models.into_keys().collect::<Vec<_>>(),
        [EstimatorName::WhiteTree]
    );
    let opened = study.bundle().manifest().unwrap().test_set_openings;
    assert_eq!(opened[0].models.keys().collect::<Vec<_>>(), ["white_tree"]);
}

#[test]
fn a_test_leaves_out_withdrawn_trials_and_falls_with_its_model() {
    let (_folder, study) = easy_study();
    study.fit(&TREE).unwrap();
    let splits = study.bundle().tables().unwrap().splits;
    let first = |role| splits.iter().find(|s| s.role == role).unwrap();
    let sealed = &first(SplitRole::Test).trial_id;
    study.withdraw(sealed, "asked").unwrap();
    let test = study.test(&TestOptions::default()).unwrap();
    let scored = &test.models[&EstimatorName::WhiteTree].known_predictions;
    let all = splits.iter().filter(|s| s.role == SplitRole::Test).count();
    assert_eq!(scored.len(), all - 1);
    assert!(scored.iter().all(|trial| trial.scored.trial_id != *sealed));

    // The test never read this trial, but the model did.
    let bundle = study.bundle();
    assert!(bundle.ensure_permitted("report/evaluation.json").is_ok());
    study
        .withdraw(&first(SplitRole::Fit).trial_id, "asked")
        .unwrap();
    assert!(bundle.ensure_permitted("report/evaluation.json").is_err());
}

/// Agents may do something new after the training, and that is a result as well.
#[test]
fn a_test_of_runs_whose_actions_nobody_listed_still_has_a_result() {
    let (_folder, study) = easy_study();
    study.fit(&TREE).unwrap();
    let splits = study.bundle().tables().unwrap().splits;
    let of = |role: SplitRole| splits.iter().filter(move |row| row.role == role);
    let tested = of(SplitRole::Test).chain(of(SplitRole::OutsiderTest));
    let tested: BTreeSet<&str> = tested.map(|row| row.trial_id.as_str()).collect();
    let mut runs = easy(30);
    for run in runs.iter_mut().filter(|run| tested.contains(&*run.id())) {
        run.actions = vec!["other"; 2];
    }
    let events: Vec<_> = runs.iter().flat_map(events).collect();
    study.bundle().write_observations(&events).unwrap();
    let test = study.test(&TestOptions::default()).unwrap();
    let known = &test.models[&EstimatorName::WhiteTree].scorecard.known;
    assert_eq!(known.assigned, of(SplitRole::Test).count());
}

#[test]
fn a_test_trial_without_a_part_stops_the_test_before_anyone_looks() {
    let (_folder, study) = easy_study();
    study.fit(&TREE).unwrap();
    let mut splits = study.bundle().tables().unwrap().splits;
    let sealed = splits.iter().position(|s| s.role == SplitRole::Test);
    let gone = splits.remove(sealed.unwrap());
    study.bundle().write_splits(&splits, None).unwrap();
    let error = study.test(&TestOptions::default()).unwrap_err().to_string();
    assert!(error.contains(&gone.trial_id), "{error}");
    assert_eq!(study.bundle().manifest().unwrap().test_set_openings, []);
}

#[test]
fn a_run_that_failed_counts_as_missing() {
    let folder = tempdir().unwrap();
    let mut runs = easy(30);
    runs[0].status = TerminalStatus::Failed;
    let plan = study(&folder.path().join("s.hb"), STUDY, &runs)
        .plan()
        .unwrap();
    let missing: usize = plan
        .parts
        .values()
        .filter_map(|part| part.missing_trials)
        .sum();
    assert_eq!(missing, 1);
}

#[test]
fn the_tables_of_a_study_can_come_in_any_order() {
    let runs = easy(30);
    let folder = tempdir().unwrap();
    let forward = study(&folder.path().join("a.hb"), STUDY, &runs);
    let backward = Study::create(folder.path().join("b.hb"), STUDY, NewStudy::default()).unwrap();
    let rows: Vec<&Run> = runs.iter().rev().collect();
    let bundle = backward.bundle();
    let labels: Vec<_> = rows.iter().map(|r| label(r)).collect();
    bundle.write_labels(&labels, Trust::default()).unwrap();
    let contexts: Vec<_> = rows.iter().map(|r| context(r)).collect();
    bundle.write_context(&contexts).unwrap();
    let observations: Vec<_> = rows.iter().flat_map(|r| events(r)).collect();
    bundle.write_observations(&observations).unwrap();
    let assignments: Vec<_> = rows.iter().map(|r| assignment(r)).collect();
    bundle.write_assignments(&assignments).unwrap();

    assert_eq!(forward.plan().unwrap(), backward.plan().unwrap());
    assert_eq!(forward.check().unwrap(), backward.check().unwrap());
    let (a, b) = (forward.fit(&TREE).unwrap(), backward.fit(&TREE).unwrap());
    assert_eq!(a, b);
}

#[cfg(unix)]
#[test]
fn a_study_that_cannot_be_changed_can_still_be_checked_and_audited() {
    use std::os::unix::fs::PermissionsExt;
    let (_folder, study) = easy_study();
    let root = study.bundle().root().to_owned();
    let allow = |mode| fs::set_permissions(&root, fs::Permissions::from_mode(mode)).unwrap();
    let before = files(&root);
    allow(0o555);
    if fs::write(root.join("probe"), "").is_ok() {
        return; // The administrator can write everywhere.
    }
    let check = study.check();
    let audit = study.audit(&AuditOptions::default());
    let plan = study.plan();
    let fit = study.fit(&TREE);
    allow(0o755);
    let warning = format!(
        "This report was not stored, because the study cannot be changed: {} is read-only.",
        root.display()
    );
    assert!(audit.unwrap().warnings.contains(&warning));
    assert_eq!(check.unwrap().warnings, [warning]);
    for error in [plan.unwrap_err(), fit.unwrap_err()] {
        assert!(
            matches!(&error, Error::Study(BundleError::Io { .. })),
            "{error:?}"
        );
    }
    assert_eq!(files(&root), before);
}

#[test]
fn outcomes_of_trials_that_a_check_may_not_see_do_not_count() {
    let folder = tempdir().unwrap();
    let study = study(
        &folder.path().join("s.hb"),
        STUDY,
        &scored(|run, solved| run.solved = Some(solved)),
    );
    study.plan().unwrap();
    // Every test trial has a score, and only a few of the others say whether they were solved.
    let tables = study.bundle().tables().unwrap();
    let is_sealed = |id: &str| {
        let mut splits = tables.splits.iter();
        splits.any(|split| split.trial_id == id && split.role == SplitRole::Test)
    };
    let (sealed, open): (Vec<_>, Vec<_>) = tables
        .outcomes
        .iter()
        .cloned()
        .partition(|outcome| is_sealed(&outcome.trial_id));
    let sealed = sealed.into_iter().map(|outcome| OutcomeRecord {
        score: Some(123.0),
        solved: None,
        ..outcome
    });
    let outcomes: Vec<_> = sealed.chain(open.into_iter().take(60)).collect();
    study.bundle().write_outcomes(&outcomes).unwrap();
    let check = study.check().unwrap();
    assert_eq!((check.found.scores.len(), check.warnings), (1, vec![]));
}
