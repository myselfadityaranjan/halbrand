//! When a stored result still describes its study, and what a page about it shows.

mod common;

use std::fs;

use common::{easy, fill, replace, study, Run, STUDY};
use halbrand::records::{SplitRole, TerminalStatus};
use halbrand::{
    compare, AuditOptions, Error, EstimatorName, FitOptions, PlanReport, Study, TestOptions,
};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};

const TREE: FitOptions = FitOptions {
    estimator: EstimatorName::WhiteTree,
    challenger: None,
    allow_negative_control: false,
};

fn tested_study() -> (TempDir, Study) {
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &easy(30));
    study.fit(&TREE).unwrap();
    study.test(&TestOptions::default()).unwrap();
    (folder, study)
}

/// The tasks of the known trials in one part.
fn tasks_of(study: &Study, role: SplitRole) -> Vec<String> {
    let splits = study.bundle().tables().unwrap().splits.into_iter();
    let mut tasks: Vec<String> = splits
        .filter(|row| row.role == role)
        .map(|row| row.trial_id.split('/').next().unwrap().to_owned())
        .collect();
    tasks.dedup();
    tasks
}

/// Checks that a study and a comparison both refuse its test for this reason.
fn assert_withheld(study: &Study, why: &str) {
    let report = study.report().unwrap();
    assert!(report.evaluation.is_none(), "{why}");
    let [withheld] = &report.withheld[..] else {
        panic!("{:?}", report.withheld);
    };
    assert!(withheld.contains(why), "{withheld}");
    let root = study.bundle().root();
    let error = compare(root, root).unwrap_err();
    assert!(matches!(error, Error::Stale { .. }), "{error}");
    assert!(error.to_string().contains(why), "{error}");
}

fn assert_shown(study: &Study) {
    let report = study.report().unwrap();
    assert!(report.evaluation.is_some(), "{:?}", report.withheld);
    let root = study.bundle().root();
    assert!(compare(root, root).is_ok());
}

#[test]
fn a_test_is_withheld_while_study_toml_says_something_else() {
    let (_folder, study) = tested_study();
    let path = study.bundle().root().join("study.toml");
    let before = fs::read_to_string(&path).unwrap();
    for (old, new, why) in [
        (
            r#""read", "open", "wait""#,
            r#""read", "open""#,
            "changed since training, from",
        ),
        (
            "[extract]",
            "[gate]\nmax_outsider_naming_rate = 0.0\n\n[extract]",
            "max_outsider_naming_rate in study.toml changed since training, from",
        ),
        (
            r#"claim = "model_family""#,
            r#"claim = "model_release""#,
            "claim in study.toml changed",
        ),
    ] {
        assert!(before.contains(old), "{old}");
        assert_shown(&study);
        fs::write(&path, before.replace(old, new)).unwrap();
        assert_withheld(&study, why);
        fs::write(&path, &before).unwrap();
    }
    assert_shown(&study);
}

#[test]
fn a_test_is_withheld_while_its_trials_say_something_else() {
    type Change = (&'static str, fn(&mut Run));
    let changes: [Change; 4] = [
        ("other actions", |run| run.actions = vec!["wait"]),
        ("no recording", |run| run.actions = Vec::new()),
        ("another label", |run| run.label = Some("B")),
        ("another harness", |run| run.harness_in_context = Some("Z")),
    ];
    for (role, why) in [
        (SplitRole::Fit, "the training data changed"),
        (SplitRole::Test, "the test data changed"),
    ] {
        let (_folder, study) = tested_study();
        let task = &tasks_of(&study, role)[0];
        for (what, change) in changes {
            let mut runs = easy(30);
            let mut of_task = runs.iter_mut();
            change(of_task.find(|r| r.task == *task && r.agent == "A").unwrap());
            fill(&study, &runs);
            assert_withheld(&study, why);
            fill(&study, &easy(30));
            assert_shown(&study);
            println!("{what}: noticed");
        }
    }
}

#[test]
fn a_test_plans_again_because_runs_can_be_lost_after_the_training() {
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &easy(30));
    study.fit(&TREE).unwrap();
    let missing = || {
        let plan: PlanReport =
            serde_json::from_str(&study.bundle().read_report("plan.json").unwrap()).unwrap();
        plan.parts[&SplitRole::Test].missing_trials
    };
    assert_eq!(missing(), Some(0));

    let sealed = tasks_of(&study, SplitRole::Test);
    let mut runs = easy(30);
    for run in &mut runs {
        if run.agent == "B" && sealed.contains(&run.task) {
            run.status = TerminalStatus::Failed;
        }
    }
    fill(&study, &runs);
    assert_eq!(missing(), Some(0));
    let test = study.test(&TestOptions::default()).unwrap();
    assert_eq!(missing(), Some(2 * sealed.len()));

    // Only the test depends on these runs.
    let warning = "no usable run of B in the test tasks, so the test says nothing about B";
    assert_eq!(test.warnings, [warning]);
    assert_eq!(study.plan().unwrap().warnings, [warning]);
    let audit = study.audit(&AuditOptions::default()).unwrap();
    assert_eq!(audit.warnings, [""; 0]);
}

#[test]
fn a_report_from_someone_else_cannot_add_lines_to_a_page() {
    let folder = tempdir().unwrap();
    let study = study(&folder.path().join("s.hb"), STUDY, &easy(30));
    study.plan().unwrap();
    let plan = study.bundle().read_report("plan.json").unwrap();
    let mut plan: Value = serde_json::from_str(&plan).unwrap();
    plan["warnings"] = json!(["odd\n- Harness check, A vs B: safe\u{1b}[2J"]);
    let root = study.bundle().root();
    replace(root, "report/plan.json", &plan.to_string());

    let page = study.report().unwrap().to_string();
    let line = r"- Warning: `odd\n- Harness check, A vs B: safe\u{1b}[2J`";
    assert!(page.lines().any(|found| found == line), "{page}");
}

/// Somebody may post the page on GitHub, where names could otherwise be links, images or mentions.
#[test]
fn a_report_shows_names_as_code() {
    let folder = tempdir().unwrap();
    let odd = "@owner ![x](https://example.com/x.png) `y`";
    let shown = "`@owner ![x](https://example.com/x.png) 'y'`";
    let toml = STUDY.replace("\"A\"", &format!("{odd:?}"));
    let mut runs = easy(30);
    for run in runs.iter_mut().filter(|run| run.agent == "A") {
        run.label = Some(odd);
    }
    let study = study(&folder.path().join("s.hb"), &toml, &runs);
    study.plan().unwrap();
    study.check().unwrap();
    study.fit(&FitOptions::default()).unwrap();
    study.test(&TestOptions::default()).unwrap();
    let page = study.report().unwrap().to_string();
    let outside_of_code: String = page.split('`').step_by(2).collect();
    assert!(page.contains(&format!("{shown} vs `B`")), "{page}");
    assert!(!outside_of_code.contains("owner"), "{page}");
}
