//! Two runs are compared only on trials that are the same in both.

mod common;

use std::collections::BTreeSet;

use common::{easy_study, fit_request, run, trial, trials, A, B, BETWEEN};
use halbrand_anor::ClaimLevel;
use halbrand_hollin::{
    compare_runs, Change, ComparisonReport, EstimatorName, EvaluationReport, LeftOut, Run,
    TrainingData, Trial,
};
use halbrand_westfold::SplitRole::{Calibration, Fit, OutsiderTest, Test};
use proptest::prelude::*;
use serde_json::json;
use EstimatorName::{Logistic, Majority};

fn evaluate(study: &[Trial], estimator: EstimatorName) -> EvaluationReport {
    run(study, fit_request(study, estimator)).unwrap().1
}

fn compare(a: &EvaluationReport, b: &EvaluationReport) -> ComparisonReport {
    let run = |name, report| Run { name, report };
    compare_runs(&run("a.hb", a), &run("b.hb", b)).unwrap()
}

/// An easy study whose test trials pair up in groups, plus test outsiders.
fn study() -> Vec<Trial> {
    let mut study = easy_study();
    for (i, t) in study
        .iter_mut()
        .filter(|t| t.record.role == Test)
        .enumerate()
    {
        t.record.group_id = format!("task {}", i % 6);
    }
    study.extend(trials(3, OutsiderTest, "O", &A));
    study
}

#[test]
fn a_run_compared_with_itself_shows_no_difference() {
    let report = evaluate(&study(), Logistic);
    let found = compare(&report, &report);
    assert_eq!(
        (found.common_assigned_trials, found.compared_trials),
        (12, 12)
    );
    assert_eq!((found.both_correct, found.disagreement_count), (12, 0));
    assert_eq!(found.left_out, LeftOut::default());
    assert!(found.changed_settings.is_empty());
    assert_eq!(found.right_names.p_value, 1.0);
}

#[test]
fn right_wrong_silent_and_outsiders_are_shown_for_both_runs() {
    let study = study();
    let (named, silent) = (evaluate(&study, Logistic), evaluate(&study, Majority));
    let found = compare(&named, &silent);
    assert_eq!((found.counts_a.correct, found.counts_a.silent), (12, 0));
    assert_eq!((found.counts_b.correct, found.counts_b.silent), (0, 12));
    assert_eq!((found.only_a_correct, found.only_b_correct), (12, 0));
    let outsiders = found.outsiders;
    assert_eq!((outsiders.compared_trials, outsiders.agents), (3, 1));
    assert_eq!((outsiders.named_a, outsiders.named_b), (3, 0));
    // All six groups favour the first run: 2 of 64 ways to swap them are as extreme.
    assert_eq!(
        (
            found.independent_groups,
            found.right_names.groups_that_differ
        ),
        (6, 6)
    );
    assert_eq!(found.right_names.p_value, 2.0 / 64.0);
    let model = Change {
        a: json!("logistic"),
        b: json!("majority"),
    };
    assert_eq!(
        found.changed_settings.into_iter().collect::<Vec<_>>(),
        [("model".to_string(), model)]
    );
}

#[test]
fn trials_that_only_share_an_id_are_left_out() {
    let first = study();
    let mut second = study();
    let mut test = second.iter_mut().filter(|t| t.record.role == Test);
    test.next().unwrap().record.recording_sha256 = "another recording".to_string();
    test.next().unwrap().record.label = Some("B".to_string());
    test.next().unwrap().record.role = OutsiderTest;
    test.next().unwrap().record.trial_id = "renamed".to_string();
    let (a, b) = (evaluate(&first, Logistic), evaluate(&second, Logistic));
    let found = compare(&a, &b);
    let swapped = compare(&b, &a);
    assert_eq!(swapped.left_out, found.left_out);
    assert_eq!((swapped.only_in_a, swapped.only_in_b), (1, 1));
    let expected = LeftOut {
        different_recordings: 1,
        different_labels: 1,
        unlabelled: 0,
        known_in_one_run_only: 1,
    };
    assert_eq!(found.left_out, expected);
    assert_eq!(
        (found.common_assigned_trials, found.compared_trials),
        (10, 8)
    );
    assert_eq!((found.only_in_a, found.only_in_b), (1, 1));
}

#[test]
fn outsiders_that_only_share_an_id_are_left_out() {
    let mut second = study();
    let mut outsiders = second.iter_mut().filter(|t| t.record.is_outsider());
    outsiders.next().unwrap().record.recording_sha256 = "another recording".to_string();
    outsiders.next().unwrap().record.label = Some("P".to_string());
    let found = compare(&evaluate(&study(), Logistic), &evaluate(&second, Logistic));
    let expected = LeftOut {
        different_recordings: 1,
        different_labels: 1,
        ..LeftOut::default()
    };
    assert_eq!(found.left_out, expected);
    let outsiders = found.outsiders;
    assert_eq!((outsiders.compared_trials, outsiders.agents), (1, 1));
    assert_eq!((outsiders.named_a, outsiders.named_b), (1, 1));
}

#[test]
fn unlabelled_trials_are_left_out() {
    let mut study = study();
    study
        .iter_mut()
        .find(|t| t.record.role == Test)
        .unwrap()
        .record
        .label = None;
    let report = evaluate(&study, Logistic);
    let found = compare(&report, &report);
    assert_eq!((found.left_out.unlabelled, found.compared_trials), (1, 11));
}

#[test]
fn every_kind_of_silence_is_alike() {
    let first = study();
    let mut second = study();
    // One trial is silent in both runs, for different reasons.
    let set = |study: &mut Vec<Trial>, dropped| {
        let mut unsure = trial("unsure", Test, "A", &BETWEEN);
        unsure.record.dropped_events = dropped;
        study.push(unsure);
    };
    let mut first = first;
    set(&mut first, 0);
    set(&mut second, 1);
    let (a, b) = (evaluate(&first, Logistic), evaluate(&second, Logistic));
    let states: Vec<_> = [&a, &b]
        .iter()
        .map(|r| {
            r.models[&Logistic]
                .known_predictions
                .last()
                .unwrap()
                .scored
                .state
        })
        .collect();
    assert_ne!(states[0], states[1]);
    let found = compare(&a, &b);
    assert_eq!((found.compared_trials, found.disagreement_count), (13, 0));
}

#[test]
fn trials_related_in_either_run_form_one_group() {
    let regroup = |by: fn(usize) -> usize| {
        let mut study = study();
        let test = study.iter_mut().filter(|t| t.record.role == Test);
        test.enumerate()
            .for_each(|(i, t)| t.record.group_id = format!("g{}", by(i)));
        evaluate(&study, Logistic)
    };
    // Pairs in one run and other pairs in the other run: 0-1, 1-2, 2-3 and so on.
    let chained = compare(&regroup(|i| i / 2), &regroup(|i| i.div_ceil(2)));
    assert_eq!(chained.independent_groups, 1);
    let separate = compare(&regroup(|i| i / 2), &regroup(|i| i / 4));
    assert_eq!(separate.independent_groups, 3);
}

/// Counts the groups by giving related trials the smallest number among them until nothing changes.
fn groups_by_hand(related: &[(u8, u8)]) -> usize {
    let mut group: Vec<usize> = (0..related.len()).collect();
    for _ in related {
        for (i, a) in related.iter().enumerate() {
            for (j, b) in related.iter().enumerate() {
                if a.0 == b.0 || a.1 == b.1 {
                    group[i] = group[i].min(group[j]);
                }
            }
        }
    }
    group.iter().collect::<BTreeSet<_>>().len()
}

proptest! {
    #[test]
    fn groups_that_meet_in_either_run_are_merged(
        related in prop::collection::vec((0..6_u8, 0..6_u8), 12)
    ) {
        let mut a = evaluate(&study(), Majority);
        let mut b = a.clone();
        for (i, (in_a, in_b)) in related.iter().enumerate() {
            for (report, group) in [(&mut a, in_a), (&mut b, in_b)] {
                let model = report.models.get_mut(&Majority).unwrap();
                model.known_predictions[i].scored.group_id = Some(format!("task {group}"));
            }
        }
        prop_assert_eq!(compare(&a, &b).independent_groups, groups_by_hand(&related));
    }
}

#[test]
fn a_change_of_claim_or_of_what_varies_is_listed() {
    let first = evaluate(&study(), Logistic);
    let mut second = first.clone();
    second.claim = ClaimLevel::Runner;
    second.vary.push("platform".to_string());
    let changed = compare(&first, &second).changed_settings;
    let vary = Change {
        a: json!(["runner"]),
        b: json!(["runner", "platform"]),
    };
    assert_eq!(changed["vary"], vary);
    assert_eq!(changed.into_keys().collect::<Vec<_>>(), ["claim", "vary"]);
}

#[test]
fn changed_settings_are_listed_with_both_values() {
    let study = study();
    let first = evaluate(&study, Logistic);
    let mut request = fit_request(&study, Logistic);
    request.settings.seed = 5;
    request.settings.gate.max_outsider_naming_rate = 0.2;
    request.settings.group_by = vec!["site".to_string()];
    let (_, second) = run(&study, request).unwrap();
    let changed = compare(&first, &second).changed_settings;
    let names: Vec<&str> = changed.keys().map(String::as_str).collect();
    assert_eq!(names, ["gate.max_outsider_naming_rate", "group_by", "seed"]);
    assert_eq!(
        changed["seed"],
        Change {
            a: json!(111),
            b: json!(5)
        }
    );
}

#[test]
fn a_change_of_training_data_is_reported() {
    let first = evaluate(&study(), Logistic);
    // The models are tested on the same trials, but learned the names the wrong way round.
    let mut swapped = study();
    for t in swapped.iter_mut().filter(|t| t.record.role == Fit) {
        let is_a = t.record.label.as_deref() == Some("A");
        t.view.values = (if is_a { B } else { A }).to_vec();
        t.record.recording_sha256 += " swapped";
    }
    let second = evaluate(&swapped, Logistic);
    let found = compare(&first, &second);
    assert_eq!(found.compared_trials, 12);
    assert!(found.changed_settings.is_empty());
    assert_eq!(found.training_data, TrainingData::Different);
    let same = compare(&first, &evaluate(&study(), Logistic));
    assert_eq!(same.training_data, TrainingData::Same);

    let mut old = first.clone();
    old.training_records_sha256 = None;
    assert_eq!(compare(&old, &first).training_data, TrainingData::Unknown);
    assert_eq!(compare(&old, &old).training_data, TrainingData::Unknown);
}

#[test]
fn a_negative_control_is_marked_and_listed_as_a_change() {
    let study = study();
    let normal = evaluate(&study, Logistic);
    let mut request = fit_request(&study, Logistic);
    request.design.confounded = Some("no runner is shared".to_owned());
    request.allow_negative_control = true;
    let control = run(&study, request).unwrap().1;
    let found = compare(&normal, &control);
    assert_eq!(
        (found.negative_control_a, found.negative_control_b),
        (false, true)
    );
    let changed: Vec<_> = found.changed_settings.keys().collect();
    assert_eq!(changed, ["negative_control"]);
    let line = |a, b| {
        let text = compare(a, b).to_string();
        let mut lines = text.lines().map(str::to_string);
        lines.find(|line| line.contains("some agents share no runner"))
    };
    assert_eq!(line(&normal, &normal), None);
    for (a, b, whose) in [
        (&control, &normal, "A is a negative control: "),
        (&normal, &control, "B is a negative control: "),
        (&control, &control, "Both models are negative controls: "),
    ] {
        assert!(line(a, b).unwrap().starts_with(whose));
    }
}

#[test]
fn a_change_of_cutoff_is_listed_once() {
    let study = study();
    let mut request = fit_request(&study, Logistic);
    request.settings.primary = "counts_v1@1600".to_string();
    request.cutoff.cutoff_ms = 1600;
    let (_, later) = run(&study, request).unwrap();
    let changed = compare(&evaluate(&study, Logistic), &later).changed_settings;
    assert_eq!(changed.into_keys().collect::<Vec<_>>(), ["cutoff_ms"]);

    let mut request = fit_request(&study, Logistic);
    request.cutoff.cutoff_unit = "events".to_string();
    let (_, by_events) = run(&study, request).unwrap();
    let changed = compare(&evaluate(&study, Logistic), &by_events).changed_settings;
    assert_eq!(changed.into_keys().collect::<Vec<_>>(), ["cutoff_unit"]);
}

#[test]
fn right_and_wrong_names_are_tested_on_their_own() {
    let silent = evaluate(&study(), Majority);
    // This model learned the names the wrong way round.
    let mut swapped = study();
    for t in &mut swapped {
        if !t.record.is_outsider() && t.record.role != Test {
            let other = if t.record.label.as_deref() == Some("A") {
                "B"
            } else {
                "A"
            };
            t.record.label = Some(other.to_string());
        }
    }
    let wrong = evaluate(&swapped, Logistic);
    let found = compare(&silent, &wrong);
    assert_eq!((found.counts_b.correct, found.counts_b.wrong), (0, 12));
    assert_eq!(
        (
            found.right_names.groups_that_differ,
            found.right_names.p_value
        ),
        (0, 1.0)
    );
    assert_eq!(found.wrong_names.groups_that_differ, 6);
    assert_eq!(found.wrong_names.p_value, 2.0 / 64.0);
}

#[test]
fn two_different_wrong_names_are_a_disagreement() {
    let report = evaluate(&study(), Logistic);
    let naming = |name: &str| {
        let mut report = report.clone();
        let model = report.models.get_mut(&Logistic).unwrap();
        model.known_predictions[0].scored.pred_label = Some(name.to_string());
        report
    };
    let found = compare(&naming("C"), &naming("D"));
    assert_eq!((found.counts_a.wrong, found.counts_b.wrong), (1, 1));
    assert_eq!(found.disagreement_count, 1);
    let alike = compare(&naming("C"), &naming("C"));
    assert_eq!(alike.disagreement_count, 0);
}

#[test]
fn a_long_list_of_disagreements_is_cut() {
    let mut study = study();
    study.extend(trials(30, Test, "A", &[3.0, 0.5]));
    let found = compare(&evaluate(&study, Logistic), &evaluate(&study, Majority));
    assert_eq!(
        (found.disagreement_count, found.disagreement_trials.len()),
        (42, 25)
    );
}

#[test]
fn an_evaluation_that_cannot_be_read_is_refused_by_name() {
    let error = Run::read("odd.hb", json!({ "settings": 1 })).unwrap_err();
    let error = error.to_string();
    assert!(error.starts_with("cannot read the evaluation of odd.hb"));
    assert!(error.ends_with("run test again"));
}

#[test]
fn runs_without_common_trials_are_reported_as_such() {
    let mut other = study();
    for t in other.iter_mut().filter(|t| t.record.role != Calibration) {
        t.record.trial_id = format!("other {}", t.record.trial_id);
    }
    let found = compare(&evaluate(&study(), Logistic), &evaluate(&other, Logistic));
    assert_eq!(
        (found.compared_trials, found.only_in_a, found.only_in_b),
        (0, 12, 12)
    );
    assert!(found
        .to_string()
        .contains("The studies have nothing in common"));
}
