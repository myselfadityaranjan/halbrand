//! What later tests say about trials that left or joined the test set after the first one.

mod common;

use std::fs;
use std::slice::from_ref;

use common::{assignment, context, easy, events, label, run, study, Run, STUDY};
use halbrand::records::{SplitRole, TrialSplitRow, Trust};
use halbrand::{Error, EstimatorName, EvaluationReport, FitOptions, Study, TestOptions};
use halbrand_hollin::{JointSuccess, LeftOutTrial};
use serde_json::Value;
use tempfile::{tempdir, TempDir};

/// A study with a trained model, and its splits as someone's own.
fn trained(runs: &[Run]) -> (TempDir, Study) {
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, runs);
    let options = FitOptions {
        estimator: EstimatorName::WhiteTree,
        challenger: None,
        ..FitOptions::default()
    };
    study.fit(&options).unwrap();
    let splits = splits(&study);
    study.bundle().write_splits(&splits, None).unwrap();
    (folder, study)
}

fn splits(study: &Study) -> Vec<TrialSplitRow> {
    study.bundle().tables().unwrap().splits
}

fn set_reason(study: &Study, trials: &[String], reason: Option<&str>) {
    let mut rows = splits(study);
    for row in rows.iter_mut().filter(|row| trials.contains(&row.trial_id)) {
        row.excluded_reason = reason.map(str::to_owned);
    }
    study.bundle().write_splits(&rows, None).unwrap();
}

/// The first test trials with this role.
fn of(study: &Study, role: SplitRole, count: usize) -> Vec<String> {
    let rows = splits(study).into_iter();
    let rows = rows.filter(|row| row.role == role && row.excluded_reason.is_none());
    rows.map(|row| row.trial_id).take(count).collect()
}

fn test(study: &Study) -> EvaluationReport {
    study.test(&TestOptions::default()).unwrap()
}

fn blocks(report: &EvaluationReport) -> &JointSuccess {
    let result = &report.models[&EstimatorName::WhiteTree];
    &result.scorecard.joint_task_success
}

#[test]
fn a_test_trial_that_is_left_out_after_the_first_test_is_named_from_then_on() {
    let (_folder, study) = trained(&easy(20));
    let first = test(&study);
    let block = &blocks(&first).blocks[0];
    let trial = &format!("{block}/A/X");
    assert_eq!(first.test_set.excluded, 0);
    assert_eq!(first.warnings.len(), 0, "{:?}", first.warnings);

    set_reason(&study, from_ref(trial), Some("looked odd"));
    study.plan().unwrap();
    for _ in 0..2 {
        let later = test(&study);
        assert_eq!(later.test_set.excluded, 1);
        let expected = LeftOutTrial {
            trial_id: trial.clone(),
            block_id: block.to_owned(),
            outsider: false,
        };
        assert_eq!(later.test_set.left_out, [expected]);
        assert_eq!(later.test_set.added, Vec::<String>::new());
        assert_eq!(
            blocks(&later).scheduled_blocks,
            blocks(&first).scheduled_blocks
        );
        assert_eq!(
            blocks(&later).passed_blocks,
            blocks(&first).passed_blocks - 1
        );
        assert!(!blocks(&later).blocks.contains(block));
        let warning = &later.warnings[0];
        let expected = format!("1 trial ({trial}) of the first test is left out of this one");
        assert!(warning.starts_with(&expected), "{warning}");
        let shown = study.report().unwrap().to_string();
        assert!(shown.contains(&expected), "{shown}");
    }

    // Whoever puts it back has the first test again.
    set_reason(&study, from_ref(trial), None);
    let again = test(&study);
    assert_eq!(again.test_set.left_out, []);
    assert_eq!(blocks(&again), blocks(&first));
}

/// For example to train in one harness and test in another.
#[test]
fn a_trial_that_was_left_out_before_the_first_test_is_counted_and_its_block_can_pass() {
    let (_folder, study) = trained(&easy(20));
    let in_test = splits(&study).into_iter().filter(|row| {
        [SplitRole::Test, SplitRole::OutsiderTest].contains(&row.role)
            && row.excluded_reason.is_none()
            && row.trial_id.ends_with("/Y")
    });
    let in_test: Vec<String> = in_test.map(|row| row.trial_id).collect();
    set_reason(&study, &in_test, Some("other harness"));
    let report = test(&study);
    assert_eq!(report.test_set.excluded, in_test.len());
    assert_eq!(report.test_set.left_out, []);
    assert!(blocks(&report).passed_blocks > 0);
    let counted = format!("The splits leave {} trials out of it.", in_test.len());
    assert!(report.to_string().contains(&counted), "{report}");
}

#[test]
fn a_trial_that_joins_after_the_first_test_is_named_from_then_on() {
    let (_folder, study) = trained(&easy(12));
    test(&study);
    let new = [
        run("t99", "A", "X", &["read", "open"]),
        run("t99", "B", "X", &["open", "read"]),
    ];
    let bundle = study.bundle();
    let mut tables = bundle.tables().unwrap();
    let mut seen: Vec<_> = easy(12).iter().flat_map(events).collect();
    for run in &new {
        tables.assignments.push(assignment(run));
        tables.context.push(context(run));
        tables.labels.push(label(run));
        tables.splits.push(TrialSplitRow {
            trial_id: run.id(),
            group_id: "t99".into(),
            role: SplitRole::Test,
            excluded_reason: None,
        });
        seen.extend(events(run));
    }
    bundle.write_assignments(&tables.assignments).unwrap();
    bundle.write_observations(&seen).unwrap();
    bundle.write_context(&tables.context).unwrap();
    bundle
        .write_labels(&tables.labels, Trust::default())
        .unwrap();
    bundle.write_splits(&tables.splits, None).unwrap();
    for _ in 0..2 {
        let later = test(&study);
        assert_eq!(later.test_set.added, ["t99/A/X", "t99/B/X"]);
        assert_eq!(later.test_set.left_out, []);
        let expected = "2 trials (t99/A/X, t99/B/X) joined after the first test";
        assert!(
            later.warnings[0].starts_with(expected),
            "{:?}",
            later.warnings
        );
    }
}

#[test]
fn a_withdrawn_test_trial_is_counted_as_withdrawn_and_not_as_left_out() {
    let (_folder, study) = trained(&easy(12));
    test(&study);
    let trial = &of(&study, SplitRole::Test, 1)[0];
    study.withdraw(trial, "asked").unwrap();
    let deleted = study.delete_withdrawn().unwrap();
    let kept = "manifest.json keeps the IDs of the trials that were in the first test";
    assert!(
        deleted.kept.contains(&kept.to_owned()),
        "{:?}",
        deleted.kept
    );
    let later = test(&study);
    assert_eq!(later.test_set.left_out, []);
    assert_eq!(later.test_set.excluded, 0);
    let known = &later.models[&EstimatorName::WhiteTree].scorecard.known;
    assert_eq!(known.withdrawn, 1);
}

#[test]
fn a_trial_of_the_first_test_cannot_vanish() {
    let (_folder, study) = trained(&easy(12));
    test(&study);
    let trial = &of(&study, SplitRole::Test, 1)[0];
    let bundle = study.bundle();
    let mut tables = bundle.tables().unwrap();
    tables.assignments.retain(|row| row.trial_id != *trial);
    tables.context.retain(|row| row.trial_id != *trial);
    tables.labels.retain(|row| row.trial_id != *trial);
    tables.splits.retain(|row| row.trial_id != *trial);
    let runs = easy(12);
    let left = runs.iter().filter(|run| run.id() != *trial);
    let left: Vec<_> = left.flat_map(events).collect();
    bundle.write_observations(&left).unwrap();
    bundle.write_assignments(&tables.assignments).unwrap();
    bundle.write_context(&tables.context).unwrap();
    bundle
        .write_labels(&tables.labels, Trust::default())
        .unwrap();
    bundle.write_splits(&tables.splits, None).unwrap();
    let before = common::files(bundle.root());
    let error = study.test(&TestOptions::default()).unwrap_err();
    assert!(matches!(error, Error::TestTrialsGone(_)), "{error}");
    assert_eq!(
        error.to_string(),
        format!(
            "assignments.parquet has no row any more for 1 trial ({trial}) of the first test; put \
             the rows back, and use excluded_reason in splits.parquet to leave a trial out"
        )
    );
    assert_eq!(common::files(bundle.root()), before);
}

#[test]
fn an_odd_name_in_the_list_of_the_first_test_is_shown_as_codes_and_not_in_full() {
    let (_folder, study) = trained(&easy(12));
    test(&study);
    let path = study.bundle().root().join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut refused = |trial: &str| {
        manifest["test_set_openings"][0]["trials"][0] = trial.into();
        fs::write(&path, manifest.to_string()).unwrap();
        study.test(&TestOptions::default()).unwrap_err().to_string()
    };
    let error = refused("odd\u{1b}[2J");
    assert!(error.contains(r"1 trial (odd\u{1b}[2J)"), "{error}");
    let error = refused(&"x".repeat(70_000));
    assert!(
        error.contains(&format!("({}...)", "x".repeat(256))),
        "{error}"
    );
}
