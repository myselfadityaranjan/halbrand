//! A program can be killed at any moment. A study is then as it was before the step or after it.

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use common::{easy, files, study, traces, Files, STUDY};
use halbrand::{AuditOptions, EstimatorName, FitOptions, ImportOptions, Study, TestOptions};
use halbrand_bundle::for_tests::before_each_change;
use tempfile::tempdir;

const TREE: FitOptions = FitOptions {
    estimator: EstimatorName::WhiteTree,
    challenger: None,
    allow_negative_control: false,
};

/// What a kill would leave in a folder at each moment of `work`, in order.
fn states_during(folder: &Path, work: impl FnOnce()) -> Vec<Files> {
    let states = Rc::new(RefCell::new(vec![files(folder)]));
    let (seen, place) = (Rc::clone(&states), folder.to_owned());
    before_each_change(move || seen.borrow_mut().push(files(&place)), work);
    let mut states = states.take();
    states.push(files(folder));
    states.dedup();
    states
}

fn lay_out(folder: &Path, files: &Files) {
    if folder.exists() {
        fs::remove_dir_all(folder).unwrap();
    }
    for (name, bytes) in files {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

/// What someone sees who opens the study.
fn seen(study: &Study) -> String {
    let report = study.report().unwrap();
    let ledger = study.bundle().ledger().unwrap();
    let tables = study.bundle().tables().unwrap();
    let events = tables.observations.trials().map(str::to_owned);
    let events: Vec<_> = events
        .map(|trial| tables.observations.of_trial(&trial).unwrap())
        .collect();
    let models = ["white_tree", "logistic"].map(|name| study.bundle().read_model(name).ok());
    format!(
        "{report:?} {ledger:?} {:?} {:?} {:?} {:?} {:?} {events:?} {models:?}",
        tables.assignments, tables.context, tables.labels, tables.splits, tables.outcomes
    )
}

#[test]
fn a_step_that_is_killed_has_done_everything_or_nothing() {
    let folder = tempdir().unwrap();
    let root = folder.path().join("s.hb");
    let mut runs = easy(12);
    for (score, run) in runs.iter_mut().enumerate() {
        run.score = Some(score as f64);
    }
    let study = study(&root, STUDY, &runs);
    let test_trial = |study: &Study| {
        let test = study.report().unwrap().evaluation.unwrap();
        let result = &test.models[&EstimatorName::WhiteTree];
        result.known_predictions[0].scored.trial_id.clone()
    };
    type Step<'a> = (&'a str, &'a dyn Fn(&Study));
    let steps: [Step; 9] = [
        ("plan", &|study| drop(study.plan().unwrap())),
        ("check", &|study| drop(study.check().unwrap())),
        ("audit", &|study| {
            study.audit(&AuditOptions::default()).unwrap();
        }),
        ("fit", &|study| drop(study.fit(&TREE).unwrap())),
        ("test", &|study| {
            study.test(&TestOptions::default()).unwrap();
        }),
        ("fit both", &|study| {
            study.fit(&FitOptions::default()).unwrap();
        }),
        ("test again", &|study| {
            study.test(&TestOptions::default()).unwrap();
        }),
        ("withdraw", &|study| {
            study.withdraw(&test_trial(study), "asked").unwrap();
        }),
        ("delete", &|study| drop(study.delete_withdrawn().unwrap())),
    ];
    for (name, step) in steps {
        let (before, seen_before) = (files(&root), seen(&study));
        let states = states_during(&root, || step(&study));
        let (after, seen_after) = (files(&root), seen(&study));
        assert_ne!(seen_before, seen_after, "{name}");
        assert!(states.len() > 5, "{name}: {}", states.len());

        let mut is_done = false;
        for (at, state) in states.iter().enumerate() {
            lay_out(&root, state);
            let found = seen(&study);
            // There is one moment at which the whole step becomes real.
            is_done |= found == seen_after;
            let expected = if is_done { &seen_after } else { &seen_before };
            assert!(
                found == *expected,
                "{name}, stopped at {at} of {}",
                states.len()
            );
            // Any later change removes what was left.
            let manifest = study.bundle().manifest().unwrap();
            study.bundle().write_manifest(manifest).unwrap();
            let expected = if is_done { &after } else { &before };
            assert!(files(&root) == *expected, "{name}, tidied up after {at}");
        }
        assert!(is_done, "{name}");
    }
}

#[test]
fn an_import_that_is_killed_leaves_no_study_and_does_not_stop_the_next_one() {
    let traces = traces(1);
    let folder = tempdir().unwrap();
    let import = |folder: &Path| {
        let options = ImportOptions::default();
        Study::import(traces.path().join("traces"), folder.join("s.hb"), &options).unwrap()
    };
    let states = states_during(folder.path(), || drop(import(folder.path())));
    let (done, stopped) = states.split_last().unwrap();
    assert!(stopped.len() > 20, "{}", stopped.len());
    assert!(done.keys().all(|name| name.starts_with("s.hb/")));
    let tables = |files: &Files| -> Files {
        let tables = files.iter().filter(|(name, _)| name.ends_with(".parquet"));
        tables
            .map(|(name, bytes)| (name.clone(), bytes.clone()))
            .collect()
    };
    for state in stopped {
        assert!(!state.keys().any(|name| name.starts_with("s.hb/")));
        let place = tempdir().unwrap();
        lay_out(&place.path().join("here"), state);
        import(&place.path().join("here"));
        let now = files(&place.path().join("here"));
        assert_eq!(tables(&now), tables(done));
        assert_eq!(Vec::from_iter(now.keys()), Vec::from_iter(done.keys()));
    }
}
