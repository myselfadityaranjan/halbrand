//! What later tests say about trials that left or joined the test set after the first one.

mod common;

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fs;
use std::slice::from_ref;

use common::{assignment, context, easy, events, label, run, study, Run, STUDY};
use halbrand::records::{SplitRole, TrialSplitRow, Trust};
use halbrand::{
    AuditOptions, Error, EstimatorName, EvaluationReport, FitOptions, Study, TestOptions,
};
use halbrand_bundle::for_tests::before_each_change;
use halbrand_hollin::{JointSuccess, LeftOutTrial};
use serde_json::Value;
use tempfile::{tempdir, TempDir};

const TREE: FitOptions = FitOptions {
    estimator: EstimatorName::WhiteTree,
    challenger: None,
    allow_negative_control: false,
};

/// A study with a trained model, and its splits as someone's own.
fn trained(runs: &[Run]) -> (TempDir, Study) {
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, runs);
    study.fit(&TREE).unwrap();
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

/// The JSON files of a study that name a trial.
fn files_with(study: &Study, trial: &str) -> Vec<String> {
    let files = common::files(study.bundle().root()).into_iter();
    let named =
        files.filter(|(_, bytes)| bytes.windows(trial.len()).any(|w| w == trial.as_bytes()));
    named.map(|(name, _)| name.replace('\\', "/")).collect()
}

#[test]
fn a_deletion_reaches_a_test_that_only_named_the_trial_as_left_out() {
    let (_folder, study) = trained(&easy(20));
    study.audit(&AuditOptions::default()).unwrap();
    let first = test(&study);
    let trial = &of(&study, SplitRole::Test, 1)[0];
    set_reason(&study, from_ref(trial), Some("looked odd"));
    study.plan().unwrap();
    test(&study);
    assert!(files_with(&study, trial).contains(&"report/evaluation.json".to_owned()));

    let withdrawn = study.withdraw(trial, "asked").unwrap().impact;
    let evaluation = "report/evaluation.json".to_owned();
    assert!(withdrawn.tainted_artifacts.contains(&evaluation));
    assert!(study.bundle().read_report("evaluation.json").is_err());
    let deleted = study.delete_withdrawn().unwrap();
    assert!(deleted.artifacts.contains(&evaluation));
    let kept = ["manifest.json", "withdrawal_ledger.json"];
    assert_eq!(files_with(&study, trial), kept);
    for file in kept {
        assert!(deleted.kept.iter().any(|said| said.starts_with(file)));
    }

    // The next test counts it as withdrawn, and its block still cannot pass.
    study.audit(&AuditOptions::default()).unwrap();
    let later = test(&study);
    assert_eq!(files_with(&study, trial), kept);
    assert_eq!(later.test_set.left_out, []);
    assert_eq!(later.test_set.excluded, 0);
    let known = &later.models[&EstimatorName::WhiteTree].scorecard.known;
    assert_eq!(known.withdrawn, 1);
    assert_eq!(
        blocks(&later).scheduled_blocks,
        blocks(&first).scheduled_blocks
    );
    assert_eq!(
        blocks(&later).passed_blocks,
        blocks(&first).passed_blocks - 1
    );
}

#[test]
fn a_trial_that_was_excluded_and_then_withdrawn_is_not_counted_as_excluded() {
    let (_folder, study) = trained(&easy(20));
    let trials = of(&study, SplitRole::Test, 2);
    set_reason(&study, &trials, Some("looked odd"));
    assert_eq!(test(&study).test_set.excluded, 2);
    study.withdraw(&trials[0], "asked").unwrap();
    let later = test(&study);
    assert_eq!(later.test_set.excluded, 1);
    assert_eq!(later.test_set.left_out, []);
    // It was never in the test, so it leaves no gap there.
    let known = &later.models[&EstimatorName::WhiteTree].scorecard.known;
    assert_eq!(known.withdrawn, 0);
    study.delete_withdrawn().unwrap();
    assert_eq!(test(&study).test_set.excluded, 1);
}

/// The first test after a withdrawal names only the trials that it had.
#[test]
fn a_trial_that_was_withdrawn_before_the_first_test_is_not_listed_in_it() {
    let (_folder, study) = trained(&easy(20));
    let trial = &of(&study, SplitRole::Test, 1)[0];
    study.withdraw(trial, "asked").unwrap();
    let first = test(&study);
    let manifest = study.bundle().manifest().unwrap();
    let listed = manifest.first_test_trials().unwrap();
    assert!(!listed.contains(trial));
    assert_eq!(
        listed.len(),
        of(&study, SplitRole::Test, 999).len() + of(&study, SplitRole::OutsiderTest, 999).len() - 1
    );
    let known = &first.models[&EstimatorName::WhiteTree].scorecard.known;
    assert_eq!(known.withdrawn, 1);
    assert_eq!(test(&study).test_set.left_out, []);
}

/// Does `change` when `step` has read all it needs, right before it stores its result.
fn just_before_storing<T>(
    study: &Study,
    change: impl FnOnce() + 'static,
    step: impl FnOnce() -> T,
) -> T {
    // The lock is the first thing that storing puts on the disk.
    fs::remove_file(study.bundle().root().join(".lock")).unwrap();
    let change = Cell::new(Some(change));
    before_each_change(
        move || change.take().into_iter().for_each(|change| change()),
        step,
    )
}

/// The log would name a model that nobody scored.
#[test]
fn a_test_of_a_model_that_was_trained_again_meanwhile_is_not_stored() {
    let (_folder, study) = trained(&easy(12));
    let bundle = study.bundle().clone();
    let model = bundle.read_model("white_tree").unwrap();
    let fit = bundle.read_report("fit.json").unwrap();
    let sources = bundle.ledger().unwrap();
    let sources = &sources.graph.get("model/white_tree").unwrap().parents;
    let sources: BTreeSet<String> = sources.iter().cloned().collect();
    type Change = Box<dyn FnOnce()>;
    let changes: [(&str, Change); 2] = [
        ("model", {
            let (bundle, sources) = (bundle.clone(), sources.clone());
            Box::new(move || {
                let model = model.clone() + "\n";
                bundle.write_model("white_tree", &model, &sources).unwrap();
            })
        }),
        ("fit.json", {
            let (bundle, sources) = (bundle.clone(), sources.clone());
            Box::new(move || {
                let fit = fit.clone() + "\n";
                bundle.write_report("fit.json", &fit, &sources).unwrap();
            })
        }),
    ];
    for (name, change) in changes {
        let tested = just_before_storing(&study, change, || study.test(&TestOptions::default()));
        let error = tested.unwrap_err();
        assert_eq!(
            error.to_string(),
            "the study was changed while this step ran, so nothing was stored; run the step again",
            "{name}"
        );
        assert!(bundle.manifest().unwrap().test_set_openings.is_empty());
        assert!(!bundle.has_report("evaluation.json").unwrap());
        study.fit(&TREE).unwrap();
    }
    // What the test does not go by may change.
    let other = bundle.clone();
    let change = move || {
        other
            .write_report("notes.json", "{}", &BTreeSet::new())
            .unwrap()
    };
    just_before_storing(&study, change, || test(&study));
    assert!(bundle.has_report("notes.json").unwrap());
    let opened = &bundle.manifest().unwrap().test_set_openings[0];
    assert_eq!(
        opened.models["white_tree"],
        bundle.manifest().unwrap().artifact_checksums["model/white_tree.json"]
    );
}

/// Takes the rows of a trial out of every table.
fn drop_rows(study: &Study, trial: &str) {
    let bundle = study.bundle();
    let mut tables = bundle.tables().unwrap();
    tables.assignments.retain(|row| row.trial_id != trial);
    tables.context.retain(|row| row.trial_id != trial);
    tables.labels.retain(|row| row.trial_id != trial);
    tables.splits.retain(|row| row.trial_id != trial);
    let left = tables.observations.trials().filter(|id| *id != trial);
    let events: Vec<_> = left
        .flat_map(|id| tables.observations.of_trial(id).unwrap())
        .collect();
    bundle.write_observations(&events).unwrap();
    bundle.write_assignments(&tables.assignments).unwrap();
    bundle.write_context(&tables.context).unwrap();
    bundle
        .write_labels(&tables.labels, Trust::default())
        .unwrap();
    bundle.write_splits(&tables.splits, None).unwrap();
}

#[test]
fn a_trial_of_the_first_test_cannot_vanish() {
    let (_folder, study) = trained(&easy(12));
    test(&study);
    let trial = &of(&study, SplitRole::Test, 1)[0];
    drop_rows(&study, trial);
    let bundle = study.bundle();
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

/// Nobody can be asked to put the rows of a withdrawn trial back.
#[test]
fn a_study_can_be_tested_again_after_the_rows_of_a_withdrawn_trial_are_gone() {
    let known = |report: &EvaluationReport| {
        let known = &report.models[&EstimatorName::WhiteTree].scorecard.known;
        (known.assigned, known.withdrawn)
    };
    for by_person in [false, true] {
        for (is_dropped_first, is_deleted) in [(true, false), (false, false), (false, true)] {
            let case = format!("{by_person}, {is_dropped_first}, {is_deleted}");
            let (_folder, study) = trained(&easy(20));
            let gone = of(&study, SplitRole::Test, if by_person { 2 } else { 1 });
            let mut trials = study.bundle().tables().unwrap().assignments;
            for row in trials.iter_mut().filter(|row| gone.contains(&row.trial_id)) {
                row.participant_id = Some("jane".into());
            }
            study.bundle().write_assignments(&trials).unwrap();
            let first = test(&study);
            let drop_all = || gone.iter().for_each(|trial| drop_rows(&study, trial));

            if is_dropped_first {
                drop_all();
            }
            let id = if by_person { "jane" } else { &gone[0] };
            study.withdraw(id, "asked").unwrap();
            if is_deleted {
                study.delete_withdrawn().unwrap();
            }
            let left = known(&first).0 - gone.len();
            if !is_dropped_first {
                let counted = test(&study);
                assert_eq!(known(&counted), (left, gone.len()), "{case}");
                assert_eq!(counted.warnings, first.warnings, "{case}");
                drop_all();
            }
            let warning = if by_person {
                "2 withdrawn trials of the first test have no row in assignments.parquet any more"
            } else {
                "1 withdrawn trial of the first test has no row in assignments.parquet any more"
            };
            for _ in 0..2 {
                let later = test(&study);
                assert_eq!(known(&later), (left, 0), "{case}");
                assert_eq!(later.test_set.left_out, [], "{case}");
                let last = later.warnings.last().unwrap();
                assert!(last.starts_with(warning), "{case}: {last}");
                let shown = study.report().unwrap().to_string();
                assert!(shown.contains(warning), "{case}: {shown}");
            }
        }
    }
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
