//! From fit trials to a sealed test: selection, checks before the test, and warnings.

mod common;

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use common::{
    easy_study, fit_request, run, settings, test_request, trial, trials, A, B, BETWEEN, FIRST_LOOK,
};
use halbrand_anor::{LabelSource, PlannedRole, TerminalStatus};
use halbrand_hollin::{
    fit_models, fit_models_until, recording_digest, Design, EstimatorName, EvaluationReport,
    FitRequest, HollinError, LeftOutTrial, OutsiderAgent, SealedTest, SelectedBecause, Slices,
    TestRequest, TestSet, Trial, WithdrawnTrial,
};
use halbrand_westfold::{
    plan, CoverageStatus, Label, PlanReport, PlannedTrial,
    SplitRole::{
        Calibration, Fit, OutsiderCalibration, OutsiderDev, OutsiderTest, Selection, Test,
    },
    Step, StudyTables, Warning, WarningCode,
};
use serde_json::{json, Value};
use EstimatorName::{CellPurity, Logistic, Majority, WhiteTree};

fn two_models(study: &[Trial], first: EstimatorName, second: EstimatorName) -> FitRequest {
    FitRequest {
        challenger: Some(second),
        ..fit_request(study, first)
    }
}

/// A trained study, ready to be tested.
fn ready(study: &[Trial]) -> TestRequest {
    let (fit, models) = fit_models(fit_request(study, Logistic)).unwrap();
    test_request(study, fit, &models)
}

fn refusal(request: TestRequest) -> HollinError {
    match SealedTest::new(request) {
        Ok(_) => panic!("the test should have been refused"),
        Err(error) => error,
    }
}

#[test]
fn nothing_is_trained_after_it_should_stop() {
    let request = two_models(&easy_study(), Logistic, WhiteTree);
    let error = fit_models_until(request, &AtomicBool::new(true)).unwrap_err();
    assert_eq!(error, HollinError::Stopped);
}

// --- Selection ---------------------------------------------------------------------------------

#[test]
fn the_model_with_the_best_names_on_selection_trials_is_selected() {
    let study = easy_study();
    let (report, _) = fit_models(two_models(&study, Majority, WhiteTree)).unwrap();
    assert_eq!(report.selected_model, WhiteTree);
    assert_eq!(
        report.selected_because,
        Some(SelectedBecause::BestOnSelection)
    );
    let found = &report.selection[&WhiteTree];
    assert_eq!(
        (found.known_trials, found.correct, found.wrong, found.silent),
        (8, 8, 0, 0)
    );
    assert_eq!(report.selection[&Majority].silent, 8);
    let (_, tested) = run(&study, two_models(&study, Majority, WhiteTree)).unwrap();
    assert_eq!(tested.selected_model, WhiteTree);
}

#[test]
fn the_reason_for_a_selection_is_stated() {
    let study = easy_study();
    let because = |request| fit_models(request).unwrap().0.selected_because;
    assert_eq!(
        because(fit_request(&study, Logistic)),
        Some(SelectedBecause::OnlyModel)
    );
    let tied = two_models(&study, Logistic, WhiteTree);
    assert_eq!(because(tied), Some(SelectedBecause::Tied));
    let blind: Vec<Trial> = study
        .into_iter()
        .filter(|t| t.record.role != Selection)
        .collect();
    let without = two_models(&blind, Logistic, WhiteTree);
    assert_eq!(because(without), Some(SelectedBecause::NoSelectionTrials));
}

#[test]
fn outsiders_alone_do_not_select_a_model() {
    let mut study = easy_study();
    study.retain(|t| t.record.role != Selection);
    study.extend(trials(5, OutsiderDev, "O", &A));
    // Silence beats naming outsiders, but nobody saw whether either model names known agents.
    for (first, second) in [(Logistic, Majority), (Majority, Logistic)] {
        let (report, _) = fit_models(two_models(&study, first, second)).unwrap();
        assert_eq!(report.selected_model, first);
        let because = report.selected_because;
        assert_eq!(because, Some(SelectedBecause::NoSelectionTrials));
    }
}

#[test]
fn selection_trials_on_which_no_model_is_right_are_still_evidence() {
    let mut study = easy_study();
    let selection = study.iter_mut().filter(|t| t.record.role == Selection);
    selection.for_each(|t| t.view.values = BETWEEN.to_vec());
    let (report, _) = fit_models(two_models(&study, Logistic, Majority)).unwrap();
    assert_eq!(report.selection[&Logistic].correct, 0);
    assert_eq!(report.selected_because, Some(SelectedBecause::Tied));
}

#[test]
fn outsiders_named_in_development_are_counted_by_agent_and_warned_about() {
    let mut study = easy_study();
    study.extend(trials(10, OutsiderCalibration, "far", &BETWEEN));
    study.extend(trials(6, OutsiderDev, "like A", &A));
    study.extend(trials(4, OutsiderDev, "unlike any", &BETWEEN));
    let (report, _) = fit_models(fit_request(&study, Logistic)).unwrap();

    let found = &report.selection[&Logistic];
    assert_eq!(
        (found.wrong, found.outsiders_named, found.outsider_trials),
        (0, 6, 10)
    );
    let agent = |agent: &str, trials, named| OutsiderAgent {
        agent: Some(agent.to_string()),
        trials,
        named,
    };
    assert_eq!(
        found.outsider_agents,
        [agent("like A", 6, 6), agent("unlike any", 4, 0)]
    );
    assert_eq!(
        report.warnings,
        [
            "logistic gave a known agent's name in 6 of 10 trials by development outsiders, which \
             its gate had not seen. That is above the limit of 10%: like A in 6 of 6 trials"
        ]
    );
}

#[test]
fn an_outsider_that_is_always_named_is_not_hidden_by_others() {
    let warnings = |role| {
        let mut study = easy_study();
        study.extend(trials(4, role, "like A", &A));
        for i in 0..15 {
            study.extend(trials(4, role, &format!("unlike any {i}"), &BETWEEN));
        }
        let (fit, test) = run(&study, fit_request(&study, Logistic)).unwrap();
        [fit.warnings, test.warnings].concat()
    };
    let expected = |whom: &str| {
        format!(
            "logistic gave a known agent's name in 4 of 64 trials by {whom}. That is within the \
             limit of 10%, but some agents alone are above it: like A in 4 of 4 trials"
        )
    };
    assert_eq!(
        warnings(OutsiderCalibration),
        [expected("calibration outsiders")]
    );
    let unseen = "development outsiders, which its gate had not seen";
    assert_eq!(warnings(OutsiderDev), [expected(unseen)]);
    assert_eq!(warnings(OutsiderTest), [expected("test outsiders")]);
}

#[test]
fn an_outsider_named_as_often_as_the_limit_allows_is_no_warning() {
    let warnings = |named| {
        let mut study = easy_study();
        study.extend(trials(named, OutsiderDev, "O", &A));
        study.extend(trials(10 - named, OutsiderDev, "O", &BETWEEN));
        fit_models(fit_request(&study, Logistic))
            .unwrap()
            .0
            .warnings
    };
    assert!(warnings(1).is_empty());
    assert!(warnings(2)[0].ends_with("above the limit of 10%: O in 2 of 10 trials"));
}

/// The warnings about test outsiders, given how many trials of each agent look like A and how many
/// look like nobody.
fn warnings_about(outsiders: &[(usize, usize)]) -> Vec<String> {
    let mut study = easy_study();
    for (i, (like_a, unlike)) in outsiders.iter().enumerate() {
        let agent = format!("O{i}");
        study.extend(trials(*like_a, OutsiderTest, &agent, &A));
        study.extend(trials(*unlike, OutsiderTest, &agent, &BETWEEN));
    }
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    report.warnings
}

#[test]
fn one_name_among_a_few_trials_of_an_outsider_is_no_warning() {
    // 15 of 180 is within the limit, and three trials cannot show more about one agent.
    let mut outsiders = [(1, 2); 15].to_vec();
    outsiders.extend([(0, 3); 45]);
    assert!(warnings_about(&outsiders).is_empty());
    // Two names from the same agent are worth a look.
    outsiders[4] = (2, 1);
    assert_eq!(
        warnings_about(&outsiders),
        [
            "logistic gave a known agent's name in 16 of 180 trials by test outsiders. That is \
             within the limit of 10%, but some agents alone are above it: O4 in 2 of 3 trials"
        ]
    );
}

#[test]
fn a_warning_lists_the_worst_outsiders_and_counts_the_others() {
    let mut outsiders = [(1, 2); 6].to_vec();
    outsiders[2] = (4, 1);
    outsiders[4] = (3, 0);
    outsiders[5] = (6, 0);
    let expected = |others: &str| {
        format!(
            "logistic gave a known agent's name in {others}: O5 in 6 of 6 trials, O4 in 3 of 3 \
             trials, O2 in 4 of 5 trials"
        )
    };
    let start = "by test outsiders. That is above the limit of 10%";
    assert_eq!(
        warnings_about(&outsiders),
        [expected(&format!("16 of 23 trials {start}")) + " and 3 more agents"]
    );
    outsiders.drain(..2);
    let two_fewer = warnings_about(&outsiders).remove(0);
    assert!(two_fewer.ends_with("O0 in 4 of 5 trials and 1 more agent"));
    outsiders.remove(1);
    let three = warnings_about(&outsiders).remove(0);
    assert!(three.ends_with("O0 in 4 of 5 trials"));
}

#[test]
fn a_model_that_names_outsiders_loses_to_one_that_does_not() {
    let mut study = easy_study();
    // Features alone cannot tell these outsiders from A, but their exact key can.
    let mut near = trials(4, OutsiderDev, "O", &A);
    near.iter_mut()
        .for_each(|t| t.view.exact_key = Some("another key".to_string()));
    study.extend(near);
    let (report, _) = fit_models(two_models(&study, Logistic, CellPurity)).unwrap();
    assert_eq!(report.selection[&Logistic].outsiders_named, 4);
    assert_eq!(report.selected_model, CellPurity);
}

#[test]
fn a_model_with_more_right_names_loses_if_too_many_others_are_wrong() {
    let mut study = easy_study();
    // Logistic regression names all of these A. Cell purity never saw their key and stays silent.
    let mut new = trials(4, Selection, "A", &A);
    new.extend(trials(3, Selection, "B", &A));
    for trial in &mut new {
        trial.view.exact_key = Some("another key".to_string());
    }
    study.extend(new);
    let (report, _) = fit_models(two_models(&study, Logistic, CellPurity)).unwrap();
    let names = |model| {
        (
            report.selection[&model].correct,
            report.selection[&model].wrong,
        )
    };
    assert_eq!((names(Logistic), names(CellPurity)), ((12, 3), (8, 0)));
    assert_eq!(report.selected_model, CellPurity);
}

#[test]
fn too_few_outsiders_to_check_the_limit_are_warned_about() {
    let warnings = |count, limit| {
        let mut study = easy_study();
        study.extend(trials(count, OutsiderCalibration, "O", &BETWEEN));
        let mut request = fit_request(&study, Logistic);
        request.settings.gate.max_outsider_naming_rate = limit;
        fit_models(request).unwrap().0.warnings
    };
    assert_eq!(
        warnings(4, 0.10),
        ["4 calibration outsiders cannot check a limit of 10%: naming even one would exceed it, so \
          use at least 10"]
    );
    assert_eq!(
        warnings(3, 0.0),
        ["a limit of 0% was only checked on 3 calibration outsiders"]
    );
    assert_eq!(
        warnings(1, 0.0),
        ["a limit of 0% was only checked on 1 calibration outsider"]
    );
    // One of three is just above this limit.
    assert_eq!(
        warnings(3, 0.33333),
        [
            "3 calibration outsiders cannot check a limit of 33.3%: naming even one would exceed \
             it, so use at least 4"
        ]
    );
    assert!(warnings(10, 0.10).is_empty());
    assert!(warnings(0, 0.10).is_empty());
}

#[test]
fn missing_trials_are_warned_about_unless_the_study_is_a_negative_control() {
    let warnings = |missing, negative_control: bool| {
        let mut request = fit_request(&easy_study(), Logistic);
        request.design.missing_trials = missing;
        request.design.confounded = negative_control.then(|| "no runner is shared".to_owned());
        request.allow_negative_control = true;
        fit_models(request).unwrap().0.warnings
    };
    let missing = |what| {
        format!(
            "{what} missing from the development tasks, so agents are not compared under exactly \
             the same conditions"
        )
    };
    assert_eq!(warnings(1, false), [missing("1 planned trial is")]);
    assert_eq!(warnings(2, false), [missing("2 planned trials are")]);
    assert!(warnings(0, false).is_empty() && warnings(2, true).is_empty());
}

/// Two agents under runner X, of which only `shared` fit trials of B ran there.
fn with_shared_runner(shared: usize) -> Vec<Trial> {
    let mut study = easy_study();
    let b = |t: &&mut Trial| t.record.role == Fit && t.record.label.as_deref() == Some("B");
    for t in study.iter_mut().filter(b).skip(shared) {
        t.record.context.insert("runner".into(), "Y".into());
    }
    study
}

#[test]
fn agents_that_share_no_runner_only_train_a_negative_control() {
    let mut request = fit_request(&with_shared_runner(0), Logistic);
    let error = fit_models(request.clone()).unwrap_err();
    let why = "in the usable fit trials, A and B share no runner".to_owned();
    assert_eq!(error, HollinError::Confounded { why: why.clone() });

    request.allow_negative_control = true;
    let (report, models) = fit_models(request.clone()).unwrap();
    assert!(report.negative_control);
    assert_eq!(report.design_problems.len(), 1);
    assert_eq!(report.design_problems[0].text, why);
    assert!(report.warnings.contains(&why));
    let test = test_request(&with_shared_runner(0), report, &models);
    let tested = SealedTest::new(test).unwrap().run(FIRST_LOOK).unwrap();
    assert!(tested.negative_control && tested.warnings.contains(&why));

    // The plan may have said so already, about the study as a whole.
    let known = Warning {
        code: WarningCode::NoSharedRunner,
        text: "A and B share no runner".into(),
        limits: vec![Step::Fit, Step::Evaluation],
    };
    request.design.problems = vec![known.clone()];
    let (report, _) = fit_models(request).unwrap();
    assert!(report.design_problems.is_empty());
    assert_eq!(report.warnings, [known.text]);
}

#[test]
fn the_plan_of_a_study_says_what_training_needs() {
    let mut tables = StudyTables::default();
    tables.settings.candidates = vec!["A".into(), "B".into()];
    tables.trials = vec![PlannedTrial {
        trial_id: "t1".into(),
        block_id: "b1".into(),
        planned_role: PlannedRole::Known,
        terminal_status: TerminalStatus::Completed,
        dropped_events: Some(0),
    }];
    tables.labels = vec![Label {
        trial_id: "t1".into(),
        target: "A".into(),
        source: LabelSource::VerifiedLab,
        is_sure: true,
    }];
    let runner = BTreeMap::from([("runner".into(), Some("X".into()))]);
    tables.context = BTreeMap::from([("t1".into(), runner)]);
    let mut plan = plan(&tables).unwrap().report;
    plan.status = CoverageStatus::Collect;
    plan.coverage.warning = Some("A and B share no runner".into());
    plan.coverage.missing_count = 3;
    plan.training_refused = Some("no test trials".into());
    let design = Design::from(plan.clone());
    let expected = Design {
        confounded: None,
        refused: Some("no test trials".into()),
        missing_trials: 3,
        problems: plan.design_problems.clone(),
    };
    assert_eq!(design, expected);

    plan.status = CoverageStatus::ConfoundedNoOverlap;
    let confounded = |plan: &PlanReport| Design::from(plan.clone()).confounded.unwrap();
    assert_eq!(confounded(&plan), "A and B share no runner");
    plan.coverage.warning = None;
    assert_eq!(
        confounded(&plan),
        "some agents share no runner with the others"
    );
}

/// A problem with the plan can come or go between training and the test.
#[test]
fn each_step_repeats_the_design_problems_that_limit_it() {
    let problem = |text: &str, limits: &[Step]| Warning {
        code: WarningCode::AgentNeverRan,
        text: text.into(),
        limits: limits.to_vec(),
    };
    let mut request = fit_request(&easy_study(), Logistic);
    request.design.problems = vec![
        problem("only the audit", &[Step::Audit]),
        problem("before the test", &[Step::Fit]),
    ];
    let (report, models) = fit_models(request).unwrap();
    assert_eq!(report.warnings, ["before the test"]);

    let mut test = test_request(&easy_study(), report, &models);
    test.design.problems = vec![
        problem("only the audit", &[Step::Audit]),
        problem("found since", &[Step::Fit, Step::Evaluation]),
    ];
    let tested = SealedTest::new(test).unwrap().run(FIRST_LOOK).unwrap();
    assert_eq!(tested.warnings, ["found since"]);
}

#[test]
fn a_study_that_is_confounded_as_a_whole_only_trains_a_negative_control() {
    let mut request = fit_request(&easy_study(), Logistic);
    request.design.confounded = Some("A and B share no runner".into());
    let error = fit_models(request.clone()).unwrap_err();
    assert!(matches!(error, HollinError::Confounded { .. }), "{error}");
    request.allow_negative_control = true;
    assert!(fit_models(request).unwrap().0.negative_control);
}

#[test]
fn a_design_without_a_test_trains_nothing() {
    let mut request = fit_request(&easy_study(), Logistic);
    request.allow_negative_control = true;
    request.design.refused = Some("there is nothing to test on".into());
    let error = fit_models(request).unwrap_err();
    assert_eq!(error.to_string(), "there is nothing to test on");
}

#[test]
fn agents_that_hardly_share_a_runner_are_warned_about() {
    let weak = |shared| {
        let request = fit_request(&with_shared_runner(shared), Logistic);
        let warnings = fit_models(request).unwrap().0.warnings;
        warnings.iter().any(|w| w.contains("linked to the others"))
    };
    assert!(weak(4));
    assert!(!weak(5));
}

#[test]
fn an_agent_that_cannot_be_learned_stops_the_training() {
    let mut study = easy_study();
    for t in &mut study {
        if t.record.label.as_deref() == Some("B") {
            t.record.context.clear();
        }
    }
    let error = fit_models(fit_request(&study, Logistic)).unwrap_err();
    let text = error.to_string();
    assert!(text.contains("no usable fit trial of B"), "{text}");
}

#[test]
fn outsiders_count_even_without_a_name() {
    let mut study = easy_study();
    study.extend(trials(10, OutsiderCalibration, "?", &A));
    for t in &mut study {
        if t.record.is_outsider() {
            t.record.label = None;
        }
    }
    let (report, _) = fit_models(fit_request(&study, Logistic)).unwrap();
    let calibration = &report.models[&Logistic].gate.calibration;
    assert_eq!(calibration.outsider_trials, 10);
    assert_eq!(calibration.outsider_agents, Some(0));
}

#[test]
fn trials_without_evidence_or_label_do_not_train() {
    let mut study = easy_study();
    let mut failed = trial("failed", Fit, "B", &A);
    failed.record.dropped_events = 1;
    let mut nameless = trial("nameless", Fit, "?", &A);
    nameless.record.label = None;
    let mut keyless = trial("keyless", Fit, "B", &A);
    keyless.view.exact_key = None;
    study.extend([failed, nameless, keyless]);
    let (report, models) = fit_models(fit_request(&study, Logistic)).unwrap();
    let trained = &report.models[&Logistic];
    assert_eq!((trained.fit_trials, trained.fit_trials_unusable), (20, 2));
    assert_eq!(models[&Logistic].agents(), ["A", "B"]);
}

#[test]
fn trials_without_a_label_are_counted_for_each_split() {
    let mut study = easy_study();
    // Outsiders are used without a label, so they do not count here.
    study.extend(trials(10, OutsiderCalibration, "?", &BETWEEN));
    for (role, count) in [(Fit, 3), (Calibration, 2), (OutsiderCalibration, 10)] {
        let of_role = study.iter_mut().filter(|t| t.record.role == role);
        of_role.take(count).for_each(|t| t.record.label = None);
    }
    let (report, _) = fit_models(fit_request(&study, Logistic)).unwrap();
    let counts = BTreeMap::from([(Fit, 3), (Calibration, 2)]);
    assert_eq!(report.unlabelled_trials, counts);
    let trained = &report.models[&Logistic];
    assert_eq!((trained.fit_trials, trained.fit_trials_unusable), (17, 0));
    assert_eq!(trained.calibration_trials, 14);
}

#[test]
fn models_are_made_from_the_trials_they_learned_from_or_were_calibrated_on() {
    let shapes = |role, change: fn(&mut Trial)| {
        let mut t = trial("t", role, "A", &A);
        change(&mut t);
        t.shapes_models()
    };
    let roles = [
        Fit,
        Calibration,
        OutsiderCalibration,
        Selection,
        OutsiderDev,
        Test,
        OutsiderTest,
    ];
    let found = roles.map(|role| shapes(role, |_| {}));
    assert_eq!(found, [true, true, true, false, false, false, false]);
    assert!(!shapes(Fit, |t| t.record.dropped_events = 1));
    assert!(!shapes(Fit, |t| t.record.label = None));
    assert!(shapes(OutsiderCalibration, |t| t.record.label = None));
}

#[test]
fn training_needs_fit_trials_with_evidence() {
    let none: Vec<Trial> = easy_study()
        .into_iter()
        .filter(|t| t.record.role != Fit)
        .collect();
    let error = fit_models(fit_request(&none, Logistic)).unwrap_err();
    assert_eq!(error, HollinError::NoFitTrials);
    let mut silent = easy_study();
    silent.iter_mut().for_each(|t| t.record.dropped_events = 1);
    let error = fit_models(fit_request(&silent, Logistic)).unwrap_err();
    assert!(error
        .to_string()
        .contains("no fit trial has enough evidence for counts_v1@800"));
}

// --- Checks before the test --------------------------------------------------------------------

#[test]
fn a_model_from_another_training_is_refused() {
    let mut request = ready(&easy_study());
    let stored = request.models.get_mut(&Logistic).unwrap();
    stored.sha256 = "checksum of another file".to_string();
    assert_eq!(
        refusal(request).to_string(),
        "model/logistic.json is not the model that report/fit.json describes; train again"
    );
}

#[test]
fn data_that_changed_after_training_is_refused() {
    let study = easy_study();
    type Edit = fn(&mut TestRequest);
    let edits: [Edit; 6] = [
        |r| r.development[0].label = Some("B".to_string()),
        |r| r.development[0].role = Selection,
        |r| r.development[0].group_id = "another group".to_string(),
        |r| r.development[0].recording_sha256 = "another recording".to_string(),
        |r| {
            let context = &mut r.development[0].context;
            context.insert("runner".to_string(), "Y".to_string());
        },
        |r| {
            r.development.pop();
        },
    ];
    for edit in edits {
        let mut request = ready(&study);
        edit(&mut request);
        assert_eq!(refusal(request), HollinError::TrainingDataChanged);
    }
    let mut reordered = ready(&study);
    reordered.development.reverse();
    assert!(SealedTest::new(reordered).is_ok());
}

#[test]
fn settings_that_changed_after_training_are_refused() {
    let mut request = ready(&easy_study());
    request.settings.model.gate.max_outsider_naming_rate = 0.5;
    assert_eq!(
        refusal(request).to_string(),
        "gate.max_outsider_naming_rate in study.toml changed since training, from 0.1 to 0.5; \
         train again"
    );
}

#[test]
fn a_changed_setting_with_an_odd_name_is_shown_in_print() {
    let mut request = ready(&easy_study());
    request.fit.settings.extract = json!({ "a\u{1b}[2J\nYES": 1 });
    let problem = refusal(request).to_string();
    assert!(problem.contains("extract.a"), "{problem:?}");
    assert!(!problem.contains(char::is_control), "{problem:?}");
}

#[test]
fn test_trials_that_shaped_a_model_are_refused() {
    let mut request = ready(&easy_study());
    let first = request.trials[0].record.trial_id.clone();
    request.made_from.insert(first);
    assert_eq!(
        refusal(request),
        HollinError::TestTrialsReused { reused: 1 }
    );
}

#[test]
fn a_test_needs_known_trials_and_a_trained_model() {
    let mut request = ready(&easy_study());
    request.trials = trials(3, OutsiderTest, "O", &A);
    assert_eq!(refusal(request), HollinError::NoTestTrials);
    let mut request = ready(&easy_study());
    request.trials.clear();
    request.withdrawn = [false, false, true]
        .map(|outsider| WithdrawnTrial {
            block_id: "gone".to_string(),
            outsider,
        })
        .to_vec();
    assert_eq!(
        refusal(request).to_string(),
        "all 2 test trials of known agents were withdrawn, so there is nothing to score; make a \
         new study with new test trials"
    );
    let mut request = ready(&easy_study());
    request.models.clear();
    assert!(matches!(refusal(request), HollinError::NotTrained { .. }));
    let mut request = ready(&easy_study());
    request.chosen = Some(WhiteTree);
    assert_eq!(
        refusal(request).to_string(),
        "no model called 'white_tree' was trained; run fit first, or choose one of: logistic"
    );
}

// --- The test ----------------------------------------------------------------------------------

#[test]
fn unlabelled_trials_are_neither_right_nor_wrong_nor_outsiders() {
    let mut study = easy_study();
    for t in study.iter_mut().filter(|t| t.record.role == Test).take(2) {
        t.record.label = None;
    }
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    let result = &report.models[&Logistic];
    let known = &result.scorecard.known;
    assert_eq!((known.assigned, known.unlabelled), (12, 2));
    assert_eq!((known.correct, known.wrong), (10, 0));
    assert_eq!((known.coverage, known.selective_error), (1.0, Some(0.0)));
    assert_eq!(known.per_candidate.keys().collect::<Vec<_>>(), ["A", "B"]);
    assert_eq!(result.scorecard.outsider.assigned, 0);
    assert_eq!(
        json!(result.known_predictions[0])["true_label"],
        Value::Null
    );
}

#[test]
fn withdrawn_trials_are_counted_and_leave_their_block_incomplete() {
    let mut study = easy_study();
    for t in study.iter_mut().filter(|t| t.record.role == Test) {
        t.record.block_id = "one block".to_string();
    }
    let mut request = ready(&study);
    let gone = request.trials.remove(0);
    request.withdrawn = vec![
        WithdrawnTrial {
            block_id: gone.record.block_id,
            outsider: false,
        },
        WithdrawnTrial {
            block_id: "elsewhere".to_string(),
            outsider: true,
        },
    ];
    let report = SealedTest::new(request).unwrap().run(FIRST_LOOK).unwrap();
    let card = &report.models[&Logistic].scorecard;
    assert_eq!(
        (
            card.known.assigned,
            card.known.withdrawn,
            card.known.correct
        ),
        (11, 1, 11)
    );
    assert_eq!(card.outsider.withdrawn, 1);
    let blocks = &card.joint_task_success;
    assert_eq!((blocks.scheduled_blocks, blocks.passed_blocks), (1, 0));
}

#[test]
fn conditions_that_training_never_met_are_warned_about() {
    let mut study = easy_study();
    for t in &mut study {
        let on = if t.record.role == Test {
            "tablet"
        } else {
            "laptop"
        };
        t.record
            .context
            .insert("platform".to_string(), on.to_string());
        t.record
            .context
            .insert("task_lineage".to_string(), t.record.trial_id.clone());
    }
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    assert_eq!(
        report.warnings,
        ["12 of 12 test trials ran on platform = tablet, unlike every trial the model learned from"]
    );
    let slices = &report.models[&Logistic].conditions.slices;
    // Every test trial has the same platform, and it still shows, because training had another.
    assert_eq!(slices.keys().collect::<Vec<_>>(), ["platform"]);
    let tablet = &slices["platform"]["tablet"];
    assert!(!tablet.seen_in_fit && !tablet.seen_in_calibration);
    assert_eq!((tablet.known.correct, tablet.groups), (12, 12));
}

#[test]
fn a_trial_that_was_too_poor_to_learn_from_does_not_make_a_condition_familiar() {
    let mut study = easy_study();
    for t in study.iter_mut().filter(|t| t.record.role == Test) {
        let context = &mut t.record.context;
        context.insert("platform".to_string(), "tablet".to_string());
    }
    let mut lossy = trial("lossy", Fit, "A", &A);
    lossy.record.dropped_events = 1;
    let context = &mut lossy.record.context;
    context.insert("platform".to_string(), "tablet".to_string());
    study.push(lossy);
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    let tablet = &report.models[&Logistic].conditions.slices["platform"]["tablet"];
    assert!(!tablet.seen_in_fit);
}

#[test]
fn how_evidence_was_stored_is_not_a_condition() {
    let mut study = easy_study();
    for t in &mut study {
        let new = t.record.role == Test;
        let context = &mut t.record.context;
        for field in ["trial_id", "task_lineage", "source_granularity"] {
            context.insert(field.to_string(), format!("new: {new}"));
        }
    }
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    let conditions = &report.models[&Logistic].conditions;
    assert!(conditions.slices.is_empty() && conditions.wide_fields.is_empty());
    assert!(report.warnings.is_empty());
}

#[test]
fn a_condition_that_only_outsiders_met_in_calibration_counts_as_calibration() {
    let mut study = easy_study();
    study.extend(trials(10, OutsiderCalibration, "O", &BETWEEN));
    for t in &mut study {
        let on = match t.record.role {
            OutsiderCalibration | Test => "tablet",
            _ => "laptop",
        };
        let context = &mut t.record.context;
        context.insert("platform".to_string(), on.to_string());
    }
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    let tablet = &report.models[&Logistic].conditions.slices["platform"]["tablet"];
    assert!(!tablet.seen_in_fit && tablet.seen_in_calibration);
}

#[test]
fn a_warning_lists_a_few_new_values_and_counts_many() {
    let warning = |values: usize| {
        let mut study = easy_study();
        let sealed = study.iter_mut().filter(|t| t.record.role == Test);
        for (i, t) in sealed.enumerate() {
            let site = format!("s{}", i % values);
            t.record.context.insert("site".to_string(), site);
        }
        run(&study, fit_request(&study, Logistic))
            .unwrap()
            .1
            .warnings
    };
    assert!(warning(3)[0].contains("ran on site = s0 or s1 or s2, unlike"));
    assert!(warning(4)[0].contains("ran on 4 values of site, unlike"));
}

#[test]
fn a_condition_that_only_calibration_met_is_not_called_seen_in_fit() {
    let mut study = easy_study();
    for t in &mut study {
        let on = if t.record.role == Fit {
            "laptop"
        } else {
            "tablet"
        };
        t.record
            .context
            .insert("platform".to_string(), on.to_string());
    }
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    let tablet = &report.models[&Logistic].conditions.slices["platform"]["tablet"];
    assert!(!tablet.seen_in_fit && tablet.seen_in_calibration);
    assert_eq!(report.warnings.len(), 1);
}

/// How many conditions and warnings a study gets from one more field, whose value is chosen from
/// the position of a trial. Four trials in a row share a task, and no stage shares one.
fn found_in(field: fn(usize, &Trial) -> Option<String>) -> (usize, usize) {
    let mut study = easy_study();
    study.extend(trials(48, Test, "A", &A));
    for (i, t) in study.iter_mut().enumerate() {
        t.record.group_id = format!("task {} of {:?}", i / 4, t.record.role);
        if let Some(value) = field(i, t) {
            t.record.context.insert("field".to_string(), value);
        }
    }
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    let found = &report.models[&Logistic].conditions;
    let fields = found.slices.len() + found.wide_fields.len();
    (fields, report.warnings.len())
}

#[test]
fn a_field_that_names_trials_or_tasks_is_not_a_condition() {
    let names: [fn(usize, &Trial) -> Option<String>; 6] = [
        |i, _| Some(format!("session {i}")),
        // One value came twice, in two tasks.
        |i, _| Some(format!("session {}", if i == 4 { 0 } else { i })),
        // Pairs that started together.
        |i, _| Some(format!("10:{}", i / 2)),
        |_, t| Some(format!("issue of {}", t.record.group_id)),
        |i, _| (i % 3 > 0).then(|| format!("session {i}")),
        |i, t| (t.record.role == Test).then(|| format!("session {i}")),
    ];
    for (i, name) in names.into_iter().enumerate() {
        assert_eq!(found_in(name), (0, 0), "field {i}");
    }
}

#[test]
fn a_field_whose_values_return_in_other_tasks_is_a_condition() {
    let conditions: [fn(usize, &Trial) -> Option<String>; 5] = [
        |_, t| Some(if t.record.role == Test { "new" } else { "old" }.to_string()),
        // Nobody wrote it down in training.
        |_, t| (t.record.role == Test).then(|| "new".to_string()),
        // Three values in turn, so each comes back in every other task.
        |i, t| Some(format!("{} {}", t.record.role == Test, i % 3)),
        // Learned at one site, tested at sixty others.
        |i, t| {
            Some(format!(
                "site {}",
                if t.record.role == Test { i } else { 0 }
            ))
        },
        // Every other trial comes from the same site, so half of the trials share theirs.
        |i, _| Some(format!("site {}", if i % 2 == 1 { i } else { 0 })),
    ];
    for (i, condition) in conditions.into_iter().enumerate() {
        assert_eq!(found_in(condition), (1, 1), "field {i}");
    }
}

/// All training trials did the same task on a laptop. That alone does not show whether "laptop"
/// names the task, but "phone" comes back in many others.
#[test]
fn one_training_task_does_not_make_a_condition_the_name_of_a_task() {
    let mut study = easy_study();
    for t in &mut study {
        let on = if t.record.role == Fit {
            "laptop"
        } else {
            "phone"
        };
        t.record.context.insert("platform".into(), on.into());
        if t.record.role == Fit {
            t.record.group_id = "the only task".into();
        }
    }
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    assert_eq!(report.models[&Logistic].conditions.slices.len(), 1);
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
}

/// The results by customer if the test has `customers` of them, each in two trials, and training
/// had the first ten of them.
fn by_customer(customers: usize) -> Slices {
    let mut study = easy_study();
    study.retain(|t| t.record.role != Test);
    for (i, t) in study.iter_mut().enumerate() {
        let customer = format!("c{}", i % 10);
        t.record.context.insert("customer".to_string(), customer);
    }
    // One more customer was met in calibration only.
    let mut calibration = trial("late", Calibration, "A", &A);
    let context = &mut calibration.record.context;
    context.insert("customer".to_string(), "c10".to_string());
    study.push(calibration);
    study.extend((0..2 * customers).map(|i| {
        let mut t = trial(&format!("sealed {i}"), Test, "A", &A);
        let customer = format!("c{}", i % customers);
        t.record.context.insert("customer".to_string(), customer);
        t
    }));
    let (_, mut report) = run(&study, fit_request(&study, Logistic)).unwrap();
    report.models.remove(&Logistic).unwrap().conditions
}

#[test]
fn a_field_with_more_than_twenty_values_is_summed_up() {
    let listed = by_customer(20);
    assert_eq!(listed.slices["customer"].len(), 20);
    assert!(listed.wide_fields.is_empty());

    let summed = by_customer(21);
    assert!(summed.slices.is_empty());
    let wide = &summed.wide_fields["customer"];
    let (seen, new) = (
        wide.seen_in_fit.as_ref().unwrap(),
        wide.not_seen_in_fit.as_ref().unwrap(),
    );
    assert_eq!(wide.test_values, 21);
    assert!(seen.seen_in_fit && !new.seen_in_fit);
    assert_eq!((seen.known.assigned, new.known.assigned), (20, 22));
    // Calibration met one of the new customers, which is not all of them.
    assert!(seen.seen_in_calibration && !new.seen_in_calibration);
}

#[test]
fn naming_too_many_test_outsiders_is_warned_about() {
    let mut study = easy_study();
    study.extend(trials(5, OutsiderTest, "O", &A));
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    assert_eq!(
        report.warnings,
        [
            "logistic gave a known agent's name in 5 of 5 trials by test outsiders. That is above \
             the limit of 10%: O in 5 of 5 trials"
        ]
    );
    assert_eq!(report.models[&Logistic].scorecard.outsider.agents, 1);
}

#[test]
fn predictions_say_under_which_conditions_a_trial_ran() {
    let mut study = easy_study();
    for t in &mut study {
        let context = &mut t.record.context;
        context.insert("condition".to_string(), "low".to_string());
    }
    let (_, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    let first = &report.models[&Logistic].known_predictions[0];
    assert_eq!(first.scored.runner.as_deref(), Some("X"));
    assert_eq!(first.scored.condition.as_deref(), Some("low"));
    assert_eq!(first.scored.group(), study_group(&study));
}

#[test]
fn predictions_hold_every_factor_that_the_study_changes() {
    let mut study = easy_study();
    for t in &mut study {
        let context = &mut t.record.context;
        context.insert("platform".to_string(), "mac".to_string());
        context.insert("noise".to_string(), "loud".to_string());
        context.insert("condition".to_string(), "low".to_string());
    }
    let (fit, models) = fit_models(fit_request(&study, Logistic)).unwrap();
    let mut request = test_request(&study, fit, &models);
    // Runner and condition have fields of their own.
    request.settings.vary = ["runner", "condition", "platform", "never recorded"]
        .map(str::to_string)
        .to_vec();
    let report = SealedTest::new(request).unwrap().run(FIRST_LOOK).unwrap();
    let first = &report.models[&Logistic].known_predictions[0].scored;
    let platform = BTreeMap::from([("platform".to_string(), "mac".to_string())]);
    assert_eq!(first.factors, platform);
}

/// The group of the first test trial.
fn study_group(study: &[Trial]) -> &str {
    let first = study.iter().find(|t| t.record.role == Test).unwrap();
    &first.record.group_id
}

#[test]
fn a_test_set_that_was_used_before_is_warned_about() {
    let look = |others| {
        let opened = TestSet {
            times_opened: 3,
            other_models_tested_before: others,
            ..FIRST_LOOK
        };
        SealedTest::new(ready(&easy_study()))
            .unwrap()
            .run(opened)
            .unwrap()
            .warnings
    };
    assert!(look(0).is_empty());
    assert!(look(1)[0].contains("score 1 other model, so"));
    assert!(look(2)[0].contains("score 2 other models, so"));
}

#[test]
fn a_test_set_that_is_not_the_first_one_any_more_is_warned_about() {
    let test = SealedTest::new(ready(&easy_study())).unwrap();
    let left_out = |id: &str| LeftOutTrial {
        trial_id: id.to_string(),
        block_id: "gone".to_string(),
        outsider: false,
    };
    let first = test.run(FIRST_LOOK).unwrap();
    let one = test.run(TestSet {
        left_out: vec![left_out("a")],
        ..FIRST_LOOK
    });
    let one = one.unwrap();
    assert_eq!(
        one.warnings,
        [
            "1 trial (a) of the first test is left out of this one, so the result can look better \
             than it is; confirm on new trials"
        ]
    );
    let blocks = |report: &EvaluationReport| {
        let result = report.models.values().next().unwrap();
        result.scorecard.joint_task_success.scheduled_blocks
    };
    assert_eq!(blocks(&one), blocks(&first) + 1);

    let both = test.run(TestSet {
        excluded: 5,
        left_out: vec![left_out("a"), left_out("b")],
        added: ["c", "d", "e", "f"].map(String::from).to_vec(),
        ..FIRST_LOOK
    });
    let both = both.unwrap();
    assert_eq!(
        both.warnings,
        [
            "2 trials (a, b) of the first test are left out of this one, so the result can look \
             better than it is; confirm on new trials",
            "4 trials (c, d, e, ...) joined after the first test, so this is not the test that \
             was planned; confirm on new trials",
        ]
    );
    let text = both.to_string();
    let excluded = "The test set was opened once. The splits leave 5 trials out of it.";
    assert!(text.contains(excluded), "{text}");
}

#[test]
fn a_model_that_was_asked_for_is_not_called_selected_on_evidence() {
    let study = easy_study();
    let (fit, models) = fit_models(two_models(&study, Majority, WhiteTree)).unwrap();
    let mut request = test_request(&study, fit, &models);
    request.chosen = Some(Majority);
    let report = SealedTest::new(request).unwrap().run(FIRST_LOOK).unwrap();
    assert_eq!(report.selected_model, Majority);
    assert_eq!(
        report.selected_because,
        Some(SelectedBecause::ChosenForTest)
    );
}

// --- Files from other times --------------------------------------------------------------------

#[test]
fn a_fit_report_from_before_checksums_can_still_be_tested() {
    let mut request = ready(&easy_study());
    let mut old = json!(request.fit);
    let fields = old.as_object_mut().unwrap();
    fields.remove("training_records_sha256");
    fields.remove("selected_because");
    old["models"]["logistic"]
        .as_object_mut()
        .unwrap()
        .remove("sha256");
    old["models"]["logistic"]["gate"] = json!({ "status": "not_used" });
    old["selection"]["logistic"] = json!({ "correct": 8, "wrong": 0 });
    request.fit = serde_json::from_value(old).unwrap();
    let report = SealedTest::new(request).unwrap().run(FIRST_LOOK).unwrap();
    assert_eq!(report.models[&Logistic].scorecard.known.correct, 12);
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].contains("trained by an earlier version of Halbrand"));
}

#[test]
fn an_old_cell_purity_model_is_tested_with_a_warning() {
    let study = easy_study();
    let (fit, models) = fit_models(fit_request(&study, CellPurity)).unwrap();
    let mut request = test_request(&study, fit, &models);
    let file = &mut request.models.get_mut(&CellPurity).unwrap().file;
    file["gate"] = json!({
        "status": "not_calibrated", "min_top_score": 0.55, "min_margin_gap": 0.1,
        "max_ood_z_distance": 4.5, "calibration": {}, "reference": null,
    });
    let report = SealedTest::new(request).unwrap().run(FIRST_LOOK).unwrap();
    assert_eq!(report.models[&CellPurity].scorecard.known.correct, 12);
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].contains("never checked how many outsiders it names"));
}

#[test]
fn a_recording_keeps_its_fingerprint_when_rows_move_or_arrive_twice() {
    let event = |seq: u64, kind: &str, available: i64| {
        serde_json::from_value(json!({
            "trial_id": "t", "stream_id": "main", "seq": seq, "event_kind": kind,
            "occurred_ms": 10, "available_ms": available, "unit": "count",
            "clock_domain": "service_availability",
        }))
        .unwrap()
    };
    let digest = |rows: &[_]| recording_digest(rows);
    let clean = digest(&[event(0, "read", 15), event(1, "open", 25)]);
    let messy = [
        event(1, "open", 25),
        event(0, "read", 900),
        event(0, "read", 15),
    ];
    assert_eq!(digest(&messy), clean);
    assert_ne!(digest(&[event(0, "read", 15), event(1, "edit", 25)]), clean);
    assert_ne!(digest(&[event(0, "read", 16), event(1, "open", 25)]), clean);
    assert_ne!(digest(&[event(0, "read", 15)]), clean);
}

#[test]
fn both_agents_and_settings_reach_the_report() {
    let mut study = easy_study();
    study.extend(trials(8, Calibration, "B", &B));
    let (fit, report) = run(&study, fit_request(&study, Logistic)).unwrap();
    assert_eq!(report.settings, settings());
    assert_eq!(report.candidates, ["A", "B"]);
    assert_eq!(fit.models[&Logistic].calibration_trials, 24);
}
