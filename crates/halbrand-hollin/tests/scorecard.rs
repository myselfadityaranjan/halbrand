//! Counting right, wrong and silent answers without losing a trial.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::AssessmentState::{self, Abstain, Degraded, Insufficient, Issued, Unsupported};
use halbrand_hollin::{LeftOutTrial, Outcome, Scorecard, ScoredTrial, WithdrawnTrial};
use proptest::prelude::*;

/// A trial of `truth` in `block` that got the name `named`, or none.
fn row(block: &str, truth: &str, named: Option<&str>) -> ScoredTrial {
    ScoredTrial {
        trial_id: format!("{block}/{truth}"),
        block_id: block.to_string(),
        group_id: None,
        true_label: Some(truth.to_string()),
        runner: Some("X".to_string()),
        condition: None,
        factors: BTreeMap::new(),
        state: if named.is_some() { Issued } else { Abstain },
        pred_label: named.map(str::to_string),
        best_guess: named.map(str::to_string),
        raw_score: Some(0.9),
    }
}

fn count(known: &[ScoredTrial], outsiders: &[ScoredTrial]) -> Scorecard {
    Scorecard::count(known, outsiders, &[], &[])
}

#[test]
fn a_silent_model_has_no_error_rate() {
    let card = count(&[row("1", "A", None), row("1", "B", None)], &[]);
    assert_eq!(card.known.selective_error, None);
    assert_eq!((card.known.coverage, card.known.abstain), (0.0, 2));
    assert!(!card.known.passes_coverage_gate);
    assert_eq!(card.uncertainty.selective_error, None);
    assert_eq!(card.uncertainty.zero_error_95_upper_limit, None);
}

/// A file from outside can hold a guess for a trial that got no name.
#[test]
fn a_guess_is_a_name_only_if_it_was_issued() {
    let mut trial = row("1", "A", Some("A"));
    assert_eq!(
        (trial.name(), trial.outcome()),
        (Some("A"), Outcome::Correct)
    );
    for state in [Abstain, Insufficient, Unsupported, Degraded] {
        trial.state = state;
        assert_eq!((trial.name(), trial.outcome()), (None, Outcome::Silent));
    }
    trial.state = Issued;
    trial.pred_label = None;
    assert_eq!((trial.name(), trial.outcome()), (None, Outcome::Silent));
}

#[test]
fn names_are_counted_for_the_agent_that_got_them() {
    let rows = [
        row("1", "A", Some("A")),
        row("1", "B", Some("A")),
        row("2", "A", Some("A")),
        row("2", "B", None),
    ];
    let card = count(&rows, &[]);
    let agent = |name: &str| {
        let a = &card.known.per_candidate[name];
        (a.assigned, a.correct, a.wrong, a.times_named, a.recall)
    };
    assert_eq!(agent("A"), (2, 2, 0, 3, 1.0));
    assert_eq!(agent("B"), (2, 0, 1, 0, 0.0));
    assert_eq!(card.known.selective_error, Some(1.0 / 3.0));
}

#[test]
fn a_block_passes_only_if_every_planned_trial_in_it_does() {
    let rows = [
        row("1", "A", Some("A")),
        row("1", "B", Some("B")),
        row("2", "A", Some("A")),
        row("2", "B", None),
        row("3", "A", Some("A")),
    ];
    let gone = |block: &str, outsider| WithdrawnTrial {
        block_id: block.to_string(),
        outsider,
    };
    let withdrawn = [gone("3", false), gone("4", false), gone("1", true)];
    let found = Scorecard::count(&rows, &[], &withdrawn, &[]);
    assert_eq!(found.joint_task_success.blocks, ["1"]);
    assert_eq!(found.joint_task_success.scheduled_blocks, 4);
    assert_eq!((found.known.withdrawn, found.outsider.withdrawn), (2, 1));
}

#[test]
fn a_failed_run_does_not_fail_its_block_if_a_repeat_of_it_is_named_right() {
    let failed = |block, runner: &str| ScoredTrial {
        state: Insufficient,
        runner: Some(runner.into()),
        ..row(block, "A", None)
    };
    let ran = |block, named, runner: &str| ScoredTrial {
        runner: Some(runner.into()),
        ..row(block, "A", named)
    };
    let rows = [
        failed("repeated", "one"),
        ran("repeated", Some("A"), "one"),
        // The repeat has to be right, and it has to be one of the same run.
        failed("wrong", "one"),
        ran("wrong", Some("B"), "one"),
        failed("silent", "one"),
        ran("silent", None, "one"),
        failed("elsewhere", "one"),
        ran("elsewhere", Some("A"), "two"),
        failed("other agent", "one"),
        ScoredTrial {
            true_label: Some("B".into()),
            ..ran("other agent", Some("B"), "one")
        },
        failed("only", "one"),
    ];
    let card = count(&rows, &[]);
    assert_eq!(card.joint_task_success.blocks, ["repeated"]);
    assert_eq!(card.joint_task_success.scheduled_blocks, 6);
    // It is still counted among the trials.
    assert_eq!((card.known.assigned, card.known.insufficient), (11, 6));
}

#[test]
fn a_block_whose_trial_was_left_out_after_the_first_test_cannot_pass() {
    let rows = [
        row("1", "A", Some("A")),
        row("2", "A", Some("A")),
        row("3", "A", Some("A")),
    ];
    let gone = |block: &str, outsider| LeftOutTrial {
        trial_id: format!("gone from {block}"),
        block_id: block.to_string(),
        outsider,
    };
    let left_out = [gone("2", false), gone("3", true), gone("4", false)];
    let found = Scorecard::count(&rows, &[], &[], &left_out);
    assert_eq!(found.joint_task_success.blocks, ["1", "3"]);
    assert_eq!(found.joint_task_success.scheduled_blocks, 4);
    assert_eq!(found.known.assigned, 3);
}

/// The same agent and the same runner twice, under two conditions.
fn crossed(name: impl Fn(&str, &str, &str) -> Option<&'static str>) -> Vec<ScoredTrial> {
    let mut rows = Vec::new();
    for condition in ["low", "high"] {
        for runner in ["X", "Y"] {
            for agent in ["A", "B"] {
                rows.push(ScoredTrial {
                    trial_id: format!("{agent}/{runner}/{condition}"),
                    runner: Some(runner.to_string()),
                    condition: Some(condition.to_string()),
                    ..row("1", agent, name(agent, runner, condition))
                });
            }
        }
    }
    rows
}

#[test]
fn a_pair_differs_in_one_factor_only() {
    // The name depends on the condition alone, so neither runner nor agent changes it.
    let by_condition = crossed(|_, _, c| Some(if c == "low" { "A" } else { "B" }));
    let found = count(&by_condition, &[]).paired_sensitivity;
    assert_eq!((found.runner_pairs, found.change_runner_all_state), (4, 0));
    assert_eq!((found.agent_pairs, found.change_agent_all_state), (4, 0));

    let by_runner = crossed(|_, r, _| Some(if r == "X" { "A" } else { "B" }));
    let found = count(&by_runner, &[]).paired_sensitivity;
    assert_eq!(
        (
            found.change_runner_all_state,
            found.change_runner_both_issued
        ),
        (4, 4)
    );
    assert_eq!(found.change_agent_all_state, 0);

    let by_agent = crossed(|a, _, _| Some(if a == "A" { "A" } else { "B" }));
    let found = count(&by_agent, &[]).paired_sensitivity;
    let agent = (found.change_agent_all_state, found.change_agent_both_issued);
    assert_eq!((agent, found.change_runner_all_state), ((4, 4), 0));

    let silent_on_y = crossed(|_, r, _| (r == "X").then_some("A"));
    let found = count(&silent_on_y, &[]).paired_sensitivity;
    assert_eq!(
        (
            found.change_runner_all_state,
            found.change_runner_both_issued
        ),
        (4, 0)
    );
}

#[test]
fn trials_that_also_differ_in_another_factor_are_not_pairs() {
    let on = |row: ScoredTrial, platform: &str| ScoredTrial {
        factors: BTreeMap::from([("platform".to_string(), platform.to_string())]),
        ..row
    };
    let rows = crossed(|agent, _, _| Some(if agent == "A" { "A" } else { "B" }));
    let pairs = |platform: fn(&ScoredTrial) -> &'static str| {
        let rows = rows.iter().cloned();
        let rows: Vec<_> = rows
            .map(|r| {
                let platform = platform(&r);
                on(r, platform)
            })
            .collect();
        let found = count(&rows, &[]).paired_sensitivity;
        (found.runner_pairs, found.agent_pairs)
    };
    assert_eq!(pairs(|_| "mac"), (4, 4));
    let by_runner = |r: &ScoredTrial| match r.runner.as_deref() {
        Some("X") => "mac",
        _ => "linux",
    };
    assert_eq!(pairs(by_runner), (0, 4));
    let by_agent = |r: &ScoredTrial| match r.true_label.as_deref() {
        Some("A") => "mac",
        _ => "linux",
    };
    assert_eq!(pairs(by_agent), (4, 0));
}

#[test]
fn repeats_of_a_trial_are_not_pairs() {
    let mut rows = crossed(|_, _, _| Some("A"));
    rows.retain(|r| r.runner.as_deref() == Some("X") && r.true_label.as_deref() == Some("A"));
    let repeats: Vec<_> = rows.iter().cloned().chain(rows.clone()).collect();
    let found = count(&repeats, &[]).paired_sensitivity;
    assert_eq!((found.runner_pairs, found.agent_pairs), (0, 0));
}

#[test]
fn outsiders_are_counted_by_agent() {
    let mut rows = vec![
        row("1", "O1", Some("A")),
        row("2", "O1", None),
        row("3", "O2", None),
    ];
    let one = count(&[], &rows[..2]);
    assert_eq!((one.outsider.agents, one.outsider.named_wrongly), (1, 1));
    // One agent cannot show how much agents differ.
    assert_eq!(one.uncertainty.outsider_naming, None);
    let two = count(&[], &rows);
    let interval = two.uncertainty.outsider_naming.unwrap();
    assert_eq!((interval.n_groups, interval.n_trials), (2, 3));
    assert!((interval.estimate - 1.0 / 3.0).abs() < 1e-12);

    rows[2].true_label = None;
    let nameless = count(&[], &rows).outsider;
    assert_eq!((nameless.agents, nameless.by_agent.len()), (1, 2));
}

#[test]
fn calibration_covers_silent_trials_and_leaves_empty_bins_empty() {
    let mut silent = row("1", "A", None);
    silent.best_guess = Some("B".to_string());
    silent.raw_score = Some(0.5);
    // Without enough evidence or without a label, there is no guess to judge.
    let mut lost = row("2", "A", None);
    lost.state = Insufficient;
    lost.best_guess = Some("B".to_string());
    let mut unlabelled = row("4", "A", Some("A"));
    unlabelled.true_label = None;
    let card = count(&[row("3", "A", Some("A")), silent, lost, unlabelled], &[]);
    let found = card.calibration.unwrap();
    assert_eq!(
        (
            found.all_scored.trials,
            found.named_only.as_ref().unwrap().trials
        ),
        (2, 1)
    );
    // (1 - 0.9)^2 and (0 - 0.5)^2, on average.
    assert!((found.all_scored.brier_loss - 0.13).abs() < 1e-12);
    let empty = &found.all_scored.bins[0];
    assert_eq!(
        (empty.trials, empty.mean_predicted, empty.observed_frequency),
        (0, None, None)
    );
    let full = &found.all_scored.bins[4];
    assert_eq!((full.trials, full.observed_frequency), (1, Some(1.0)));
}

#[test]
fn a_score_that_is_no_probability_is_left_out_and_counted() {
    let scored = |score| ScoredTrial {
        raw_score: Some(score),
        ..row("1", "A", Some("A"))
    };
    let calibration = |scores: &[f64]| {
        let rows: Vec<_> = scores.iter().map(|s| scored(*s)).collect();
        count(&rows, &[]).calibration
    };
    let found = calibration(&[0.0, 1.0, 1.5, -0.1]).unwrap();
    assert_eq!((found.all_scored.trials, found.invalid_scores), (2, 2));
    // (1 - 0)^2 and (1 - 1)^2, on average.
    assert_eq!(found.all_scored.brier_loss, 0.5);
    assert_eq!(calibration(&[0.5]).unwrap().invalid_scores, 0);
    assert_eq!(calibration(&[2.0]), None);
}

#[test]
fn an_interval_needs_two_groups() {
    let one = [row("1", "A", Some("A")), row("1", "B", Some("A"))];
    assert_eq!(count(&one, &[]).uncertainty.accuracy, None);
    let two = [row("1", "A", Some("A")), row("2", "A", Some("A"))];
    let found = count(&two, &[]).uncertainty.accuracy.unwrap();
    assert_eq!(
        (found.estimate, found.n_groups, found.n_trials),
        (1.0, 2, 2)
    );
    let mut unlabelled = two.clone();
    unlabelled[1].true_label = None;
    assert_eq!(count(&unlabelled, &[]).uncertainty.accuracy, None);
    // Two right answers in a row are not certainty: 0.025 to the power 1/2.
    assert!((found.lower - 0.025_f64.sqrt()).abs() < 1e-9);
}

#[test]
fn intervals_ignore_trials_that_nobody_can_judge() {
    let mut rows = vec![
        row("1", "A", Some("A")),
        row("2", "A", Some("A")),
        row("2", "B", Some("A")),
    ];
    rows[2].true_label = None;
    let card = count(&rows, &rows);
    assert_eq!(card.known.per_candidate["A"].times_named, 2);
    assert_eq!(card.uncertainty.accuracy.unwrap().n_trials, 2);
    assert_eq!(card.uncertainty.selective_error.unwrap().n_trials, 2);
    // Two of the three outsider trials have a name, and both are of one agent.
    assert_eq!(card.uncertainty.outsider_naming, None);
}

#[test]
fn trials_without_a_group_are_related_within_their_block() {
    let rows = [
        row("1", "A", Some("A")),
        row("1", "B", None),
        row("2", "A", None),
    ];
    let found = count(&rows, &[]).uncertainty;
    assert_eq!(
        (found.independent_groups, found.groups_with_answers),
        (2, 1)
    );
}

#[test]
fn only_a_test_without_errors_has_an_upper_limit() {
    let perfect = [row("1", "A", Some("A")), row("2", "A", Some("A"))];
    let limit = count(&perfect, &[]).uncertainty.zero_error_95_upper_limit;
    // Two groups without an error: 1 minus the root of 0.05.
    assert!((limit.unwrap() - (1.0 - 0.05_f64.sqrt())).abs() < 1e-12);
    let flawed = [row("1", "A", Some("A")), row("2", "A", Some("B"))];
    let limit = count(&flawed, &[]).uncertainty.zero_error_95_upper_limit;
    assert_eq!(limit, None);
}

#[test]
fn one_trial_in_twenty_must_be_named() {
    let passes = |silent: usize| {
        let mut rows = vec![row("1", "A", None); silent];
        rows.push(row("2", "A", Some("A")));
        count(&rows, &[]).known.passes_coverage_gate
    };
    assert!(passes(19) && !passes(20));
}

/// Numbers between 0 and 1 that look random, the same ones every time.
fn draws() -> impl FnMut() -> f64 {
    let mut state = 111_u64;
    move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    }
}

#[test]
fn an_accuracy_from_a_few_tasks_has_an_interval_that_holds_the_truth() {
    let mut draw = draws();
    for tasks in [3, 6] {
        let studies = 500;
        let holds = (0..studies).filter(|_| {
            let mut rows = Vec::new();
            for task in 0..tasks {
                // The eighth of nine sorted draws: tasks differ, and 80% is right on average.
                let mut sorted: Vec<f64> = (0..9).map(|_| draw()).collect();
                sorted.sort_by(f64::total_cmp);
                let named = |right| if right { "A" } else { "B" };
                let trials = (0..18).map(|_| named(draw() < sorted[7]));
                rows.extend(trials.map(|name| row(&task.to_string(), "A", Some(name))));
            }
            let found = count(&rows, &[]).uncertainty.accuracy.unwrap();
            found.lower <= 0.8 && 0.8 <= found.upper
        });
        let share = holds.count() as f64 / f64::from(studies);
        assert!(share > 0.94, "{share} with {tasks} tasks");
    }
}

fn any_row() -> impl Strategy<Value = ScoredTrial> {
    let state = prop::sample::select(vec![Issued, Abstain, Insufficient, Unsupported, Degraded]);
    let agent = || prop::sample::select(vec!["A", "B", "C"]);
    (
        0..5_u8,
        prop::option::weighted(0.9, agent()),
        state,
        agent(),
    )
        .prop_map(|(block, truth, state, guess)| ScoredTrial {
            true_label: truth.map(str::to_string),
            state,
            pred_label: (state == Issued).then(|| guess.to_string()),
            ..row(&block.to_string(), "?", None)
        })
}

proptest! {
    #[test]
    fn no_trial_is_lost(known in prop::collection::vec(any_row(), 0..40), outsiders in prop::collection::vec(any_row(), 0..40)) {
        let card = count(&known, &outsiders);
        let k = &card.known;
        prop_assert_eq!(k.assigned, known.len());
        prop_assert_eq!(k.correct + k.wrong + k.silent() + k.unlabelled, k.assigned);
        prop_assert_eq!(k.correct + k.wrong, k.issued);
        let per_agent = |f: fn(&halbrand_hollin::AgentScore) -> usize| k.per_candidate.values().map(f).sum::<usize>();
        prop_assert_eq!(per_agent(|a| a.assigned), k.labelled());
        prop_assert_eq!(per_agent(|a| a.correct), k.correct);
        prop_assert_eq!(per_agent(|a| a.wrong), k.wrong);

        // The same counts, written out by hand.
        let right = |r: &&ScoredTrial| r.true_label.is_some() && r.pred_label == r.true_label;
        prop_assert_eq!(k.correct, known.iter().filter(right).count());
        prop_assert_eq!(k.unlabelled, known.iter().filter(|r| r.true_label.is_none()).count());
        prop_assert_eq!(known.iter().filter(|r| r.outcome() == Outcome::Correct).count(), k.correct);
        let mut blocks: BTreeMap<&str, Vec<&ScoredTrial>> = BTreeMap::new();
        for r in &known {
            blocks.entry(&r.block_id).or_default().push(r);
        }
        let usable = |r: &&&ScoredTrial| r.true_label.is_some() && matches!(r.state, Issued | Abstain);
        let passes = |rows: &[&ScoredTrial]| rows.iter().all(|r| {
            let has_repeat = r.true_label.is_some() && rows.iter().filter(usable).any(|other| other.true_label == r.true_label);
            right(r) || (!usable(&r) && has_repeat)
        });
        let passed: BTreeSet<&str> = blocks.iter().filter(|(_, rows)| passes(rows)).map(|(b, _)| *b).collect();
        prop_assert_eq!(card.joint_task_success.blocks.iter().map(String::as_str).collect::<BTreeSet<_>>(), passed);

        let o = &card.outsider;
        prop_assert_eq!(o.named_wrongly + o.abstain, o.eligible);
        prop_assert_eq!(o.eligible + o.insufficient + o.unsupported + o.degraded, o.assigned);
        let share = |of: usize| (of > 0).then_some(o.named_wrongly as f64 / of as f64);
        prop_assert_eq!(o.naming_rate_assigned, share(o.assigned));
        prop_assert_eq!(o.naming_rate_eligible, share(o.eligible));
        prop_assert_eq!(o.by_agent.iter().map(|a| a.trials).sum::<usize>(), outsiders.len());
        prop_assert_eq!(o.by_agent.iter().map(|a| a.named).sum::<usize>(), o.named_wrongly);
    }

    /// Pairs counted by comparing every two trials of a block, both ways round.
    #[test]
    fn pairs_match_a_plain_count(rows in prop::collection::vec((any_row(), 0..2_u8, 0..2_u8), 0..25)) {
        let rows: Vec<ScoredTrial> = rows.into_iter().map(|(r, runner, condition)| ScoredTrial {
            runner: Some(runner.to_string()),
            condition: Some(condition.to_string()),
            ..r
        }).collect();
        let found = count(&rows, &[]).paired_sensitivity;
        let answer = |r: &ScoredTrial| (r.state, r.pred_label.clone());
        let (mut runner, mut agent) = ((0, 0), (0, 0));
        for (i, a) in rows.iter().enumerate() {
            for (j, b) in rows.iter().enumerate() {
                let labelled = a.true_label.is_some() && b.true_label.is_some();
                if i == j || !labelled || a.block_id != b.block_id || a.condition != b.condition {
                    continue;
                }
                let changed = usize::from(answer(a) != answer(b));
                if a.true_label == b.true_label && a.runner != b.runner {
                    runner = (runner.0 + 1, runner.1 + changed);
                }
                if a.true_label != b.true_label && a.runner == b.runner {
                    agent = (agent.0 + 1, agent.1 + changed);
                }
            }
        }
        prop_assert_eq!((2 * found.runner_pairs, 2 * found.change_runner_all_state), runner);
        prop_assert_eq!((2 * found.agent_pairs, 2 * found.change_agent_all_state), agent);
    }
}

#[test]
fn rows_from_outside_need_only_the_essentials() {
    let row: ScoredTrial = serde_json::from_value(serde_json::json!({
        "trial_id": "t", "block_id": "b", "true_label": "A", "state": "issued", "pred_label": "A",
        "raw_score": 0.5,
    }))
    .unwrap();
    assert_eq!(row.outcome(), Outcome::Correct);
    assert_eq!(row.state, AssessmentState::Issued);
    let card = count(&[row], &[]);
    assert_eq!(card.known.correct, 1);
    // Without a best guess, the name itself is checked against its score.
    assert_eq!(card.calibration.unwrap().all_scored.brier_loss, 0.25);
}
