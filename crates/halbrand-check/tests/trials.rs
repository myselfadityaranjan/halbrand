//! Recorded trials become the runs that they should.

use halbrand_anor::{ObservationRecord, SourceGranularity};
use halbrand_check::{check, CheckError, Effort, Trial, Trials, Verdict};
use serde_json::json;

fn events(trial: &str, kinds: &[&str]) -> Vec<ObservationRecord> {
    let event = |(i, kind): (usize, &&str)| {
        serde_json::from_value(json!({
            "trial_id": trial, "stream_id": "s", "seq": i, "event_kind": kind,
            "occurred_ms": i + 1, "available_ms": i + 1,
            "clock_domain": "step_order", "unit": "count",
        }))
        .unwrap()
    };
    kinds.iter().enumerate().map(event).collect()
}

fn trial(id: &str, agent: &str, harness: &str, task: &str, kinds: &[&str]) -> Trial {
    Trial {
        trial_id: id.into(),
        agent: agent.into(),
        harness: harness.into(),
        harness_version: None,
        task: task.into(),
        repeat_of: None,
        group: task.into(),
        completed: true,
        score: None,
        cost_usd: None,
        source_granularity: SourceGranularity::EventStream,
        observations: events(id, kinds),
    }
}

fn study(views: &[&str], trials: Vec<Trial>) -> Trials {
    Trials {
        agents: vec!["A".into(), "B".into()],
        views: views.iter().map(|v| v.to_string()).collect(),
        cutoffs: vec![1, 3],
        unit: "steps".into(),
        extract: serde_json::from_value(json!({"vocabulary": ["read", "edit"]})).unwrap(),
        trials,
        tasks_held_back: 0,
        tasks_in_groups: None,
        seed: 1,
    }
}

#[test]
fn every_view_is_measured_at_every_cutoff() {
    let one = trial("t", "A", "X", "1", &["read", "edit", "read", "read"]);
    let measured = study(&["counts_v1", "order_v1"], vec![one])
        .measure()
        .unwrap();
    let names: Vec<_> = measured
        .measures
        .iter()
        .map(|m| (m.view.as_str(), m.cutoff))
        .collect();
    assert_eq!(
        names,
        [
            ("counts_v1", 1),
            ("counts_v1", 3),
            ("order_v1", 1),
            ("order_v1", 3)
        ]
    );
    // read, edit, all; then read-read, read-edit, edit-read, edit-edit, pairs.
    assert_eq!(
        measured.runs[0].features,
        [
            Some(vec![1.0, 0.0, 1.0]),
            Some(vec![2.0, 1.0, 3.0]),
            Some(vec![0.0; 5]),
            Some(vec![0.0, 1.0, 1.0, 0.0, 2.0]),
        ]
    );
    assert_eq!(measured.runs[0].lengths, [1, 3, 1, 3]);
}

#[test]
fn a_trial_without_event_order_has_no_order_views() {
    let mut one = trial("t", "A", "X", "1", &["read", "edit"]);
    one.source_granularity = SourceGranularity::SummaryOnly;
    let measured = study(&["order_v1", "counts_v1"], vec![one])
        .measure()
        .unwrap();
    let there: Vec<bool> = measured.runs[0]
        .features
        .iter()
        .map(Option::is_some)
        .collect();
    assert_eq!(there, [false, false, true, true]);
}

#[test]
fn trials_without_usable_actions_do_not_count_as_runs() {
    let mut failed = trial("f", "A", "X", "1", &["read"]);
    failed.completed = false;
    failed.score = Some(0.0);
    let idle = trial("i", "A", "X", "2", &[]);
    let good = trial("g", "A", "X", "3", &["read"]);
    // Nobody can say which of two versions of an event is right.
    let mut torn = trial("c", "A", "X", "4", &["read", "edit"]);
    torn.observations[1].seq = 0;
    let measured = study(&["counts_v1"], vec![failed, idle, good, torn])
        .measure()
        .unwrap();
    let acted: Vec<bool> = measured.runs.iter().map(|r| r.acted()).collect();
    assert_eq!(acted, [false, false, true, false]);
    let lengths = measured.runs.iter().map(|r| r.lengths.len());
    assert_eq!(lengths.collect::<Vec<_>>(), [0, 0, 2, 0]);
    assert_eq!(measured.runs[0].score, Some(0.0));
}

#[test]
fn the_most_common_reason_why_no_run_can_be_used_is_named() {
    let error = |views: &[&str], trials: Vec<Trial>| {
        let study = study(views, trials).measure().unwrap();
        check(study, Effort::default()).unwrap_err().to_string()
    };
    let four = |change: &dyn Fn(usize, &mut Trial)| {
        let trials = (0..4).map(|i| {
            let id = i.to_string();
            let mut one = trial(&id, ["A", "B"][i % 2], "X", "1", &["read", "edit"]);
            change(i, &mut one);
            one
        });
        trials.collect::<Vec<_>>()
    };
    // The times of three are those of a clock, and one has two events with the same number.
    let late = four(&|i, one| match i {
        0 => one.observations[1].seq = 0,
        _ => {
            for event in &mut one.observations {
                event.occurred_ms += 1_790_000_000_000;
                event.available_ms += 1_790_000_000_000;
            }
        }
    });
    let says = "no completed run can be checked; most often, ";
    assert_eq!(
        error(&["counts_v1", "order_v1"], late),
        format!("{says}the run has no action in the first 3 steps, counted from its start")
    );
    let torn = four(&|_, one| one.observations[1].seq = 0);
    assert_eq!(
        error(&["counts_v1"], torn),
        format!("{says}the run has different events with the same number (`seq`)")
    );
    let summary = |_, one: &mut Trial| one.source_granularity = SourceGranularity::SummaryOnly;
    assert_eq!(
        error(&["order_v1"], four(&summary)),
        format!("{says}the views need the order of its events, which was not recorded")
    );
    // Most of them have no actions, or did not end.
    let none = "there are no completed runs with recorded actions to check";
    let idle = |i, one: &mut Trial| match i {
        0 => one.observations[1].seq = 0,
        _ => one.observations.clear(),
    };
    assert_eq!(error(&["counts_v1"], four(&idle)), none);
    let failed = |_, one: &mut Trial| one.completed = false;
    assert_eq!(error(&["counts_v1"], four(&failed)), none);
}

#[test]
fn a_run_keeps_its_cost_and_counts_every_action_once() {
    let kinds = ["read", "edit", "read", "read", "click"];
    let mut good = trial("g", "A", "X", "1", &kinds);
    good.cost_usd = Some(0.25);
    // The third event was sent twice.
    good.observations.push(good.observations[2].clone());
    let mut failed = trial("f", "A", "X", "2", &kinds);
    (failed.completed, failed.cost_usd) = (false, Some(0.5));
    // After the last cutoff, there are two versions of one event.
    let mut torn = trial("t", "A", "X", "3", &kinds);
    torn.observations[4].seq = 3;
    let measured = study(&["counts_v1"], vec![good, failed, torn]).measure();
    let runs = measured.unwrap().runs;
    let counts: Vec<(&str, u64)> = runs[0].actions.iter().map(|(k, n)| (&**k, *n)).collect();
    assert_eq!(counts, [("click", 1), ("edit", 1), ("read", 3)]);
    assert_eq!(
        (runs[0].cost_usd, runs[1].cost_usd),
        (Some(0.25), Some(0.5))
    );
    assert!(runs[1].actions.is_empty() && !runs[1].acted());
    assert!(runs[2].actions.is_empty() && runs[2].acted());
}

#[test]
fn actions_after_the_last_cutoff_count_too() {
    // The cutoffs are 1 and 3 steps, and the run has 90.
    let long = trial("t", "A", "X", "1", &["read", "edit", "test"].repeat(30));
    let runs = study(&["counts_v1"], vec![long]).measure().unwrap().runs;
    let expected = ["edit", "read", "test"].map(|kind| (kind.to_string(), 30));
    assert_eq!(runs[0].actions, expected.into());
}

#[test]
fn a_malformed_event_after_the_last_cutoff_does_not_stop_the_check() {
    let mut late = trial("t", "A", "X", "1", &["read", "edit", "read", "read"]);
    // It happened after it was available.
    late.observations[3].occurred_ms += 1;
    let measured = study(&["counts_v1"], vec![late.clone()]).measure().unwrap();
    let before = [Some(vec![1.0, 0.0, 1.0]), Some(vec![2.0, 1.0, 3.0])];
    assert_eq!(measured.runs[0].features, before);
    // Nobody can say what the whole run did.
    assert!(measured.runs[0].actions.is_empty());
    // Before the last cutoff, it is an error.
    late.observations[2].occurred_ms += 1;
    let error = study(&["counts_v1"], vec![late]).measure().unwrap_err();
    assert!(matches!(error, CheckError::Trial { .. }), "{error}");
}

#[test]
fn only_views_that_all_runs_have_are_compared() {
    let mut trials = Vec::new();
    for task in 0..12 {
        for (agent, harness) in [("A", "X"), ("B", "X"), ("A", "Y"), ("B", "Y")] {
            let id = format!("{task}-{agent}-{harness}");
            let mut one = trial(
                &id,
                agent,
                harness,
                &task.to_string(),
                &["read", "edit", "read"],
            );
            if agent == "B" {
                one.source_granularity = SourceGranularity::SummaryOnly;
            }
            trials.push(one);
        }
    }
    let quick = Effort {
        divisions: 2,
        resamples: 4,
        if_clear: 4,
    };
    let compare = |views| {
        let report = check(study(views, trials.clone()).measure().unwrap(), quick).unwrap();
        report.comparisons[0].clone()
    };
    let both = compare(&["order_v1", "counts_v1"]);
    assert_eq!(both.steps.len(), 2);
    assert!(both.steps.iter().all(|s| s.views == ["counts_v1"]));
    assert_eq!(compare(&["order_v1"]).verdict, Verdict::NoRuns);
}

#[test]
fn a_study_that_would_see_nothing_is_refused() {
    let one = || vec![trial("t", "A", "X", "1", &["click", "type", "click"])];
    let error = |views, trials| study(views, trials).measure().unwrap_err().to_string();
    assert_eq!(
        error(&["counts_v1"], one()),
        "the action vocabulary (read, edit) matches none of the recorded events (click, type); \
         list the actions to count under [extract] vocabulary in study.toml"
    );
    // The most common actions are listed, because they are the ones to add.
    let mut kinds: Vec<String> = (10..22).map(|i| format!("k{i}")).collect();
    kinds.extend(kinds.clone());
    kinds.push("a-rare-one".into());
    let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
    let many = error(&["counts_v1"], vec![trial("t", "A", "X", "1", &kinds)]);
    assert!(many.contains("(k10, k11, "), "{many}");
    // Timing does not read the vocabulary.
    assert!(study(&["timing_v1"], one()).measure().is_ok());
    assert!(error(&["nonsense"], one()).contains("nonsense"));

    let mut bad = one();
    bad[0].observations[0].occurred_ms = 5;
    let found = study(&["timing_v1"], bad).measure().unwrap_err();
    assert!(
        matches!(found, CheckError::Trial { ref trial_id, .. } if trial_id == "t"),
        "{found}"
    );
}
