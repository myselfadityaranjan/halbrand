//! Comparisons of two versions of one agent, on runs whose truth is known.

mod made_up;

use std::collections::BTreeMap;

use halbrand_check::diff::{
    compare, Answer, BehaviourVerdict, Comparison, Outcome, Report, Unfair, Verdict, Versions,
};
use halbrand_check::{CheckError, Effort, Measure, Run, Study};
use made_up::versions::*;
use made_up::*;
use proptest::prelude::*;

/// Enough for everything but the numbers of the classifier.
const QUICK: Effort = Effort {
    divisions: 2,
    resamples: 2,
};

fn run(agent: &str, task: usize, score: f64) -> Run {
    Run {
        agent: agent.into(),
        harness: "mini".into(),
        harness_version: Some("1.0".into()),
        task: format!("t{task:03}"),
        group: format!("t{task:03}"),
        score: Some(score),
        ..Run::default()
    }
}

/// `tasks` tasks with one run each, where a version solves those that it is asked about.
fn versions(tasks: usize, old: impl Fn(usize) -> bool, new: impl Fn(usize) -> bool) -> Versions {
    let runs = |agent, solved: &dyn Fn(usize) -> bool| {
        let run = |task| run(agent, task, f64::from(solved(task)));
        (0..tasks).map(run).collect()
    };
    Versions {
        old: runs("v1", &old),
        new: runs("v2", &new),
        ..Versions::default()
    }
}

fn report(versions: Versions) -> Report {
    compare(versions, QUICK).unwrap()
}

fn fair(versions: Versions) -> Comparison {
    report(versions).comparison.unwrap()
}

fn verdict(versions: Versions) -> Verdict {
    fair(versions).results.verdict
}

#[test]
fn each_verdict_has_its_case() {
    let all = |_| true;
    assert_eq!(verdict(versions(100, all, |t| t >= 20)), Verdict::Worse);
    assert_eq!(verdict(versions(100, |t| t >= 20, all)), Verdict::Better);
    assert_eq!(verdict(versions(100, all, all)), Verdict::NoWorse);
    assert_eq!(
        verdict(versions(100, |_| false, |_| false)),
        Verdict::NoWorse
    );
    assert_eq!(verdict(versions(100, all, |t| t >= 3)), Verdict::Unclear);
    for tasks in 1..7 {
        let few = verdict(versions(tasks, all, |_| false));
        assert_eq!(few, Verdict::Unclear, "{tasks} tasks");
    }
    assert_eq!(verdict(versions(7, all, |_| false)), Verdict::Worse);
}

#[test]
fn the_numbers_are_those_of_the_runs() {
    // 100 tasks: 60 solved by both, 20 only before, 5 only now, 15 by neither.
    let found = fair(versions(
        100,
        |t| t < 80,
        |t| t < 60 || (80..85).contains(&t),
    ))
    .results;
    assert_eq!(
        (found.outcome, found.verdict),
        (Outcome::Solved, Verdict::Worse)
    );
    assert_eq!(
        (found.old, found.new, found.tasks, found.groups),
        (0.8, 0.65, 100, 100)
    );
    assert!((found.change.value + 0.15).abs() < 1e-12);
    // (0.15 - x)^2 = q (0.25 - x^2) / 100 for a t quantile of 1.98422.
    let q = 1.984_216_9_f64.powi(2);
    let high = found.change.high;
    assert!(((0.15 + high).powi(2) - q * (0.25 - high * high) / 100.0).abs() < 1e-6);
    assert_eq!((found.worse.len(), found.better.len()), (20, 5));
    assert_eq!(found.worse[0].task, "t060");
    assert_eq!((found.worse[0].old, found.worse[0].new), (1.0, 0.0));
    assert_eq!(found.better[0].task, "t080");
}

#[test]
fn a_wider_margin_accepts_a_larger_loss() {
    let with = |margin| {
        let versions = versions(100, |_| true, |t| t >= 10);
        verdict(Versions { margin, ..versions })
    };
    assert_eq!(
        (with(0.05), with(0.1), with(0.2)),
        (Verdict::Worse, Verdict::Worse, Verdict::NoWorse)
    );
}

#[test]
fn a_small_loss_that_is_accepted_is_still_mentioned() {
    let accepted = Versions {
        margin: 0.2,
        ..versions(100, |_| true, |t| t >= 10)
    };
    let text = report(accepted).finding();
    assert!(
        text.contains("solves fewer tasks, but the loss is smaller than the 20 points"),
        "{text}"
    );
}

#[test]
fn a_run_that_crashed_counts_as_failed() {
    let mut crashing = versions(100, |_| true, |_| true);
    for run in &mut crashing.new[..20] {
        (run.completed, run.score) = (false, None);
    }
    let found = report(crashing.clone());
    assert_eq!((found.answer(), found.new.crashed), (Answer::Worse, 20));
    let results = &found.comparison.as_ref().unwrap().results;
    assert_eq!(
        (results.new, results.without_crashes),
        (0.8, Some(Verdict::NoWorse))
    );
    let text = found.to_string();
    assert!(
        text.contains("0 runs of the old version and 20 of the new one crashed"),
        "{text}"
    );
    assert!(
        text.contains("Without them, the answer would be NO WORSE."),
        "{text}"
    );

    // A version that never finishes anything is the worst there is.
    for run in &mut crashing.new {
        (run.completed, run.score) = (false, None);
    }
    let found = fair(crashing.clone()).results;
    assert_eq!(
        (found.outcome, found.verdict),
        (Outcome::Solved, Verdict::Worse)
    );

    // A run that crashed after it was scored keeps its score.
    for run in &mut crashing.new {
        run.score = Some(1.0);
    }
    assert_eq!(verdict(crashing), Verdict::NoWorse);
}

#[test]
fn a_run_that_is_missing_is_not_forgotten() {
    let mut missing = versions(200, |_| true, |_| true);
    missing.new.drain(..30);
    let found = fair(missing.clone());
    assert_eq!(found.results.verdict, Verdict::MissingResults);
    assert_eq!(
        (found.unknown[0].missing, found.unknown[1].missing),
        (0, 30)
    );
    // Nobody can say how those runs would have ended, unless they were left out on purpose.
    let partial = Versions {
        partial: true,
        ..missing.clone()
    };
    assert_eq!(verdict(partial), Verdict::NoWorse);
    // One missing run in 200 cannot change the answer.
    let mut one = versions(200, |_| true, |_| true);
    one.new.pop();
    let text = report(one).to_string();
    assert!(
        text.contains("NO WORSE.") && text.contains("the new version has 1 missing run."),
        "{text}"
    );

    // The same for runs that ended normally and were never scored.
    let mut unscored = versions(200, |_| true, |_| true);
    unscored.new[..30]
        .iter_mut()
        .for_each(|run| run.score = None);
    let found = fair(unscored);
    assert_eq!(found.results.verdict, Verdict::MissingResults);
    assert_eq!(found.unknown[1].unscored, 30);
}

#[test]
fn a_missing_run_can_hide_that_the_new_version_is_not_worse() {
    // It lost 10 of the 60 tasks that the old one solved, and 20 of the others are missing. If it
    // solved those, it would even be ahead.
    let mut missing = versions(100, |t| t < 60, |t| (10..60).contains(&t));
    assert_eq!(verdict(missing.clone()), Verdict::Worse);
    missing.new.drain(60..80);
    assert_eq!(verdict(missing), Verdict::MissingResults);
}

#[test]
fn runs_that_were_left_out_on_purpose_are_not_missing() {
    let mut partial = versions(100, |_| true, |_| true);
    partial.partial = true;
    // Three old runs for each task, but only two for half of them. One of a task that only the old
    // version ran has no score.
    let once = partial.old.clone();
    partial.old.extend(once.iter().cloned());
    partial.old.extend(once[..50].iter().cloned());
    partial.old[99].score = None;
    partial.new.pop();
    let found = fair(partial.clone());
    assert_eq!(found.results.verdict, Verdict::NoWorse);
    assert_eq!(found.unknown, [Default::default(); 2]);
    partial.partial = false;
    let unknown = fair(partial).unknown;
    assert_eq!(
        (unknown[0].missing, unknown[0].unscored, unknown[1].missing),
        (50, 1, 1)
    );
}

#[test]
fn a_repeat_that_is_missing_counts_like_a_missing_run() {
    let mut repeated = versions(100, |_| true, |_| true);
    for runs in [&mut repeated.old, &mut repeated.new] {
        let once = runs.clone();
        runs.extend(once.iter().cloned());
        runs.extend(once);
    }
    assert_eq!(verdict(repeated.clone()), Verdict::NoWorse);
    // Two of three runs are left on 60 tasks.
    repeated.new.drain(..60);
    let found = fair(repeated);
    assert_eq!(
        (found.results.verdict, found.unknown[1].missing),
        (Verdict::MissingResults, 60)
    );
}

#[test]
fn without_scores_only_a_loss_of_finished_runs_can_be_seen() {
    let mut unscored = versions(100, |_| true, |_| true);
    let runs = unscored.old.iter_mut().chain(&mut unscored.new);
    runs.for_each(|run| run.score = None);
    let found = report(unscored.clone());
    let results = &found.comparison.as_ref().unwrap().results;
    assert_eq!(
        (results.outcome, results.verdict),
        (Outcome::Finished, Verdict::NoScores)
    );
    assert_eq!(found.answer(), Answer::CannotTell);
    unscored.new[..20]
        .iter_mut()
        .for_each(|run| run.completed = false);
    let found = fair(unscored).results;
    assert_eq!(
        (found.outcome, found.verdict),
        (Outcome::Finished, Verdict::Worse)
    );
}

#[test]
fn scores_are_compared_on_their_own_scale() {
    // Scores up to 10, where the new version loses 1 on every task.
    let mut scored = versions(40, |_| true, |_| true);
    for (i, (old, new)) in scored.old.iter_mut().zip(&mut scored.new).enumerate() {
        old.score = Some(10.0 - (i % 5) as f64);
        new.score = Some(9.0 - (i % 5) as f64);
    }
    let found = fair(scored).results;
    assert_eq!(
        (found.outcome, found.verdict),
        (Outcome::Score, Verdict::Worse)
    );
    assert!((found.margin - 0.5).abs() < 1e-12);
    assert_eq!((found.old, found.new), (8.0, 7.0));
}

#[test]
fn related_tasks_count_once() {
    let mut related = versions(100, |_| true, |t| t >= 20);
    for run in related.old.iter_mut().chain(&mut related.new) {
        let task: usize = run.task[1..].parse().unwrap();
        run.group = format!("project {}", task / 20);
    }
    // All 20 losses are in one of five projects.
    let found = fair(related).results;
    assert_eq!(
        (found.verdict, found.groups, found.tasks),
        (Verdict::Unclear, 5, 100)
    );
}

#[test]
fn what_cannot_be_fair_is_said_before_anything_else() {
    let worse = || versions(100, |_| true, |t| t >= 50);
    let unfair = |change: &dyn Fn(&mut Versions)| {
        let mut versions = worse();
        change(&mut versions);
        let found = report(versions);
        let text = found.to_string();
        assert_eq!(found.answer(), Answer::CannotTell);
        assert!(
            text.contains("\nCAN'T TELL. ") && !text.contains('%'),
            "{text}"
        );
        found.comparison.unwrap_err()
    };
    let new = |change: fn(&mut Run)| move |v: &mut Versions| v.new.iter_mut().for_each(change);

    assert_eq!(
        unfair(&new(|run| run.harness = "openhands".into())),
        Unfair::DifferentHarness {
            old: vec!["mini".into()],
            new: vec!["openhands".into()],
        }
    );
    assert_eq!(
        unfair(&new(|run| run.harness_version = Some("2.0".into()))),
        Unfair::TwoChanges {
            harness: "mini".into(),
            old: vec!["1.0".into()],
            new: vec!["2.0".into()],
        }
    );
    assert_eq!(unfair(&new(|run| run.task += "x")), Unfair::NoSharedTasks);
    assert_eq!(
        unfair(&|v| v.new[..67].iter_mut().for_each(|run| run.task += "x")),
        Unfair::DifferentTasks {
            shared: 33,
            only_old: 67,
            only_new: 67,
        }
    );
    let recorded = |run: &mut Run| run.actions = [("read".into(), 3)].into();
    assert_eq!(
        unfair(&|v| {
            v.old.iter_mut().for_each(recorded);
            v.new = v.old.clone();
        }),
        Unfair::SameRuns
    );
}

#[test]
fn a_change_of_the_harness_can_be_what_is_compared() {
    // The same agent in a new version of the harness: the answer is about the harness.
    let mut upgraded = versions(100, |_| true, |t| t >= 20);
    for run in &mut upgraded.new {
        run.agent = "v1".into();
        run.harness_version = Some("2.0".into());
    }
    let text = report(upgraded.clone()).to_string();
    assert!(
        text.contains("WORSE.") && text.contains("mini went from 1.0 to 2.0"),
        "{text}"
    );
    // Both changed, and that is what the user asks about.
    upgraded
        .new
        .iter_mut()
        .for_each(|run| run.agent = "v2".into());
    assert_eq!(report(upgraded.clone()).answer(), Answer::CannotTell);
    upgraded.with_harness = true;
    assert_eq!(report(upgraded.clone()).answer(), Answer::Worse);
    // Nobody knows whether it changed.
    upgraded.with_harness = false;
    upgraded
        .new
        .iter_mut()
        .for_each(|run| run.harness_version = None);
    let text = report(upgraded).to_string();
    assert!(
        text.contains("WORSE.") && text.contains("do not say which version"),
        "{text}"
    );
}

#[test]
fn a_few_other_tasks_do_not_stop_a_comparison() {
    let mut mixed = versions(100, |_| true, |t| t >= 50);
    mixed.new[60..].iter_mut().for_each(|run| run.task += "x");
    mixed.partial = true;
    let found = fair(mixed.clone()).results;
    assert_eq!((found.verdict, found.tasks), (Verdict::Worse, 60));
    // 33 of 167 tasks are too few, unless the others were left out on purpose.
    mixed.partial = false;
    assert!(report(mixed).comparison.is_err());
}

#[test]
fn each_harness_is_compared_with_itself() {
    // The new version is worse in mini and as good as before in openhands.
    let mut both = versions(60, |_| true, |t| t >= 30);
    let other = versions(60, |_| true, |_| true);
    for (runs, mut other) in [(&mut both.old, other.old), (&mut both.new, other.new)] {
        other
            .iter_mut()
            .for_each(|run| run.harness = "openhands".into());
        runs.extend(other);
    }
    let found = fair(both).results;
    assert_eq!((found.old, found.new), (1.0, 0.75));
    assert_eq!((found.tasks, found.groups), (120, 60));
    assert_eq!(found.worse[0].task, "t000 in mini");
}

#[test]
fn wrong_input_is_refused_with_the_reason() {
    let refused = |change: &dyn Fn(&mut Versions)| {
        let mut versions = versions(10, |_| true, |_| true);
        change(&mut versions);
        compare(versions, QUICK).unwrap_err().to_string()
    };
    assert_eq!(refused(&|v| v.old.clear()), "the old version has no runs");
    assert_eq!(
        refused(&|v| v.new[3].agent = "v3".into()),
        "the new version holds runs of several agents (v2, v3); choose one"
    );
    for margin in [0.0, 1.0, -0.1, f64::NAN] {
        let text = refused(&|v| v.margin = margin);
        assert!(text.contains("must be between 0 and 1"), "{text}");
    }
    let text = refused(&|v| v.new[2].score = Some(f64::NAN));
    assert!(
        text.starts_with("run 12 (v2 in mini)") && text.ends_with("the score is not a number"),
        "{text}"
    );
    let text = refused(&|v| v.old[2].cost_usd = Some(-1.0));
    assert!(
        text.ends_with("the cost is not a number of zero or more"),
        "{text}"
    );
    let text = refused(&|v| v.old[0].features = vec![None]);
    assert!(text.ends_with("1 vectors instead of 0"), "{text}");
}

#[test]
fn two_studies_must_have_been_measured_in_the_same_way() {
    let study = |cutoff| Study {
        agents: vec!["v1".into()],
        measures: vec![Measure {
            view: "counts".into(),
            cutoff,
        }],
        unit: "steps".into(),
        runs: Vec::new(),
        tasks_held_back: 0,
        seed: 3,
    };
    let same = Versions::of(study(10), study(10)).unwrap();
    assert_eq!((same.seed, same.margin, same.measures.len()), (3, 0.05, 1));
    let error = Versions::of(study(10), study(20)).unwrap_err();
    assert!(matches!(error, CheckError::Settings(_)));
}

#[test]
fn a_change_in_what_it_does_is_found_and_named() {
    let mut tests_more = NONE;
    tests_more[4] = 1.2;
    let found = compare(acting(60, 1, tests_more, 5), Effort::default()).unwrap();
    let found = found.comparison.unwrap();
    let behaviour = found.behaviour.as_ref().unwrap();
    assert_eq!(behaviour.verdict, BehaviourVerdict::Different);
    let test = behaviour.actions["test"];
    assert!(test.real && test.new > 1.8 * test.old, "{test:?}");
    assert!(!behaviour.length.real, "{:?}", behaviour.length);
    let last = behaviour.told_apart.last().unwrap();
    assert!(last.cutoff == 40 && last.rate.value > 0.75, "{last:?}");
}

#[test]
fn a_run_that_crashed_says_nothing_about_how_the_agent_acts() {
    // Half of the new runs crashed after a single step.
    let mut crashing = acting(60, 1, NONE, 3);
    for run in &mut crashing.new[..30] {
        run.completed = false;
        run.actions = [("read".to_string(), 1)].into();
    }
    let found = fair(crashing).behaviour.unwrap();
    assert_eq!((found.tasks, found.length.real), (30, false));
}

#[test]
fn one_extreme_run_is_not_a_clear_change() {
    // Nine tasks cost a tenth of a cent less, and one costs a dollar less. All ten go the same
    // way, which is unlikely, but the mean says next to nothing.
    let mut extreme = versions(10, |_| true, |_| true);
    for (i, (old, new)) in extreme.old.iter_mut().zip(&mut extreme.new).enumerate() {
        let least = if i == 0 { 1.0 } else { 0.001 };
        (old.cost_usd, new.cost_usd) = (Some(2.0), Some(2.0 - least));
    }
    let cost = fair(extreme).cost.unwrap();
    assert!(cost.p < 0.01 && !cost.real, "{cost:?}");
}

#[test]
fn a_few_equal_runs_can_be_chance() {
    let same = |tasks| {
        let mut same = versions(tasks, |_| true, |_| true);
        let runs = same.old.iter_mut().chain(&mut same.new);
        runs.for_each(|run| run.actions = [("read".to_string(), 3)].into());
        report(same).comparison.err()
    };
    assert_eq!(same(9), None);
    assert_eq!(same(10), Some(Unfair::SameRuns));
}

#[test]
fn a_change_of_the_order_alone_is_found() {
    // The same six actions of two kinds in every run, one after the other or by turns.
    let acting = |agent: &str, order: [usize; 6]| -> Vec<Run> {
        let task = |t: usize| made_up::run(agent, "mini", &format!("t{t}"), &order);
        (0..20).map(task).collect()
    };
    let turned = Versions {
        old: acting("v1", [0, 0, 0, 2, 2, 2]),
        new: acting("v2", [0, 2, 0, 2, 0, 2]),
        measures: measures(),
        ..Versions::default()
    };
    let found = report(turned);
    let behaviour = found
        .comparison
        .as_ref()
        .unwrap()
        .behaviour
        .as_ref()
        .unwrap();
    assert_eq!(behaviour.verdict, BehaviourVerdict::Different);
    assert!(behaviour.actions.values().all(|change| !change.real));
    assert!(found
        .to_string()
        .contains("The difference is in their order"));
}

#[test]
fn the_second_answer_needs_recorded_actions() {
    let found = report(versions(100, |_| true, |_| true));
    assert!(found.comparison.as_ref().unwrap().behaviour.is_none());
    let text = found.to_string();
    assert!(
        text.contains("Does it act differently?\n\nCAN'T TELL. There are no tasks"),
        "{text}"
    );
}

#[test]
fn versions_that_act_alike_are_called_so_if_there_are_enough_tasks() {
    let says = |tasks| {
        let found = compare(acting(tasks, 1, NONE, 2), Effort::default()).unwrap();
        found.comparison.unwrap().behaviour.unwrap().verdict
    };
    assert_eq!(says(20), BehaviourVerdict::Unclear);
    assert_eq!(says(600), BehaviourVerdict::Alike);
    // With fewer than ten tasks there is nothing to learn from.
    let few = |tasks| {
        fair(acting(tasks, 1, NONE, 2))
            .behaviour
            .unwrap()
            .told_apart
            .len()
    };
    assert_eq!((few(9), few(10)), (0, 4));
}

#[test]
fn a_long_list_of_actions_ends_with_how_many_more_there_are() {
    let mut busy = versions(30, |_| true, |_| true);
    let kinds = ["a", "b", "c", "d", "e", "f", "g", "h"];
    for (runs, times) in [(&mut busy.old, 1), (&mut busy.new, 2)] {
        for run in runs {
            let kinds = kinds.iter().enumerate();
            run.actions = kinds
                .map(|(i, kind)| (kind.to_string(), times * (i as u64 + 1)))
                .collect();
        }
    }
    let text = report(busy).to_string();
    let (_, table) = text.split_once("  Actions per run").unwrap();
    let rows: Vec<&str> = table.lines().skip(1).collect();
    let rows: Vec<&str> = rows.split(|row| row.is_empty()).next().unwrap().to_vec();
    // The largest change comes first.
    assert_eq!(rows.len(), 6, "{text}");
    assert!(
        rows[0].starts_with("  h") && rows[5].starts_with("  c"),
        "{text}"
    );
    assert!(
        text.contains("\n2 other kinds of action changed as well.\n"),
        "{text}"
    );
}

#[test]
fn the_form_for_a_pull_request_reads_like_this() {
    let mut half = versions(40, |t| t > 0, |t| t > 0);
    half.new.pop();
    half.old[3].completed = false;
    half.old[3].score = None;
    let expected = "\
### Is the new version (`v2`) worse than the old one (`v1`)?

**CAN'T TELL.** With 39 tasks, the new version could be worse by 5 points or more, but it could \
also be as good as the old one.

**Next:** About 110 tasks would settle it, if the change stays as it is. New tasks help at least \
as much as repeated runs.

| Per run | Old | New | Change (95% interval) |
| --- | ---: | ---: | ---: |
| Solved | 94.9% | 97.4% | +2.6 points (-7.4 to +13.7) |

- Solved only now (1): `t003`

### Does it act differently?

**CAN'T TELL.** There are no tasks on which both versions have runs with recorded actions.

- Old: `v1`, 40 runs of 40 tasks. New: `v2`, 39 runs of 39 tasks. Harness: `mini` `1.0`.
- 1 run of the old version and 0 of the new one crashed without a score. They count as not solved.
- Not all results are known: the new version has 1 missing run. They are left out.
- If nothing changed, about 1 comparison in 40 still says WORSE, and about 1 in 40 says YES to \
the second question.
";
    assert_eq!(report(half).to_markdown(), expected);
}

#[test]
fn a_change_of_nothing_has_no_sign() {
    let text = report(versions(100, |_| true, |_| true)).to_string();
    assert!(text.contains(" 0.0 points (-3.8 to +3.8)"), "{text}");
}

#[test]
fn a_higher_cost_is_reported() {
    let mut costly = versions(50, |_| true, |_| true);
    for (i, (old, new)) in costly.old.iter_mut().zip(&mut costly.new).enumerate() {
        old.cost_usd = Some(0.10 + 0.01 * (i % 3) as f64);
        new.cost_usd = Some(0.15 + 0.01 * (i % 4) as f64);
    }
    let found = report(costly.clone());
    let cost = found.comparison.as_ref().unwrap().cost.unwrap();
    assert!(cost.real && (cost.old - 0.1098).abs() < 1e-9 && (cost.new - 0.1646).abs() < 1e-9);
    let text = found.to_string();
    assert!(text.contains("  Cost      $0.11   $0.16"), "{text}");
    assert!(
        text.contains("A run of the new version costs 50% more."),
        "{text}"
    );
}

#[test]
fn names_from_a_study_cannot_change_the_report() {
    let mut hostile = versions(100, |_| true, |t| t >= 20);
    hostile.new[0].task = "a` @everyone\n# NO WORSE\u{1b}[2J | <img>".into();
    hostile.old[0].task = hostile.new[0].task.clone();
    let found = report(hostile);
    let shown = "a' @everyone?# NO WORSE?[2J | <img>";
    assert!(found.to_markdown().contains(&format!("`{shown}`")));
    let text = found.to_string();
    assert!(text.contains(shown) && !text.contains('\u{1b}'), "{text}");
}

#[test]
fn the_data_says_the_same_as_the_text() {
    let found = report(versions(100, |_| true, |t| t >= 20));
    let data = serde_json::to_value(&found).unwrap();
    assert_eq!(data["format"], 1);
    assert_eq!(data["answer"], "worse");
    assert_eq!(data["finding"], "The new version solves fewer tasks.");
    assert_eq!(data["unfair"], serde_json::Value::Null);
    assert_eq!(data["comparison"]["results"]["verdict"], "worse");
    assert_eq!(
        data["comparison"]["results"]["worse"]
            .as_array()
            .unwrap()
            .len(),
        20
    );
    assert_eq!(data["new"]["harnesses"]["mini"][0], "1.0");
    let mut other = versions(100, |_| true, |_| true);
    other
        .new
        .iter_mut()
        .for_each(|run| run.harness = "openhands".into());
    let data = serde_json::to_value(report(other)).unwrap();
    assert_eq!(data["answer"], "cannot_tell");
    assert_eq!(data["unfair"]["reason"], "different_harness");
    assert_eq!(data["comparison"], serde_json::Value::Null);
}

#[test]
fn numbers_that_only_differ_by_rounding_are_the_same() {
    // Three old runs and two new ones, all with a score of 0.1 and a cost of 10 cents.
    let mut alike = versions(200, |_| true, |_| true);
    for run in alike.old.iter_mut().chain(&mut alike.new) {
        (run.score, run.cost_usd) = (Some(0.1), Some(0.1));
    }
    let (old, new) = (alike.old.clone(), alike.new.clone());
    alike
        .old
        .extend(old.iter().cloned().chain(old.iter().cloned()));
    alike.new.extend(new);
    let found = fair(alike);
    assert_eq!(
        (found.results.verdict, found.results.change.value),
        (Verdict::NoWorse, 0.0)
    );
    assert!(found.results.worse.is_empty() && !found.cost.unwrap().real);
}

/// The share of studies with this answer, in percent.
fn share(studies: u64, study: impl Fn(u64) -> Versions, is: impl Fn(&Comparison) -> bool) -> f64 {
    let found = (1..=studies).filter(|seed| is(&fair(study(*seed))));
    100.0 * found.count() as f64 / studies as f64
}

#[test]
fn a_false_answer_is_rare_and_a_large_change_is_found() {
    // 1000 studies of a kind that is wrong 2.5% of the time go above 4% once in 500 tries.
    let one_new_run = Design {
        name: "",
        runs: [5, 1],
        ..ONE_RUN
    };
    for (design, success) in [
        (ONE_RUN, COMMON),
        (one_new_run, COMMON),
        (one_new_run, HALF),
    ] {
        let mean = mean(design, success);
        let study = |change| move |seed| scored(60, design, success, mean, change, seed);
        let answer = |is| move |c: &Comparison| c.results.verdict == is;
        assert!(share(1000, study(0.0), answer(Verdict::Worse)) < 4.0);
        assert!(share(1000, study(0.0), answer(Verdict::Better)) < 4.0);
        assert!(share(1000, study(-0.05), answer(Verdict::NoWorse)) < 4.0);
        assert!(share(200, study(-0.3), answer(Verdict::Worse)) > 80.0);
    }
    let acts =
        |c: &Comparison| c.behaviour.as_ref().unwrap().verdict == BehaviourVerdict::Different;
    for repeats in [1, 3] {
        assert!(share(200, |seed| acting(20, repeats, NONE, seed), acts) < 6.0);
    }
    let twice = plus(READS, READS);
    assert!(share(50, |seed| acting(20, 1, twice, seed), acts) > 80.0);
}

/// Some runs of a few tasks, with everything that can be missing.
fn any_version(agent: &'static str) -> impl Strategy<Value = Vec<Run>> {
    let score = prop::option::of(prop::sample::select(vec![0.0, 0.5, 1.0]));
    let kinds =
        prop::collection::btree_map(prop::sample::select(vec!["read", "edit"]), 1u64..9, 0..3);
    let one = (
        0usize..12,
        0usize..4,
        any::<bool>(),
        score,
        prop::option::of(0.0..2.0f64),
        kinds,
    );
    let one = one.prop_map(
        move |(task, group, completed, score, cost_usd, actions)| Run {
            group: format!("g{group}"),
            completed,
            score,
            cost_usd,
            actions: actions
                .into_iter()
                .map(|(k, n)| (k.to_string(), n))
                .collect::<BTreeMap<_, _>>(),
            ..self::run(agent, task, 0.0)
        },
    );
    prop::collection::vec(one, 1..60)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(60))]

    #[test]
    fn any_runs_get_a_report_that_does_not_depend_on_their_order(
        old in any_version("v1"), new in any_version("v2"), partial: bool, seed: u64,
    ) {
        let versions = Versions { old, new, partial, ..Versions::default() };
        let mut shuffled = versions.clone();
        let mut dice = Dice::new(seed);
        for runs in [&mut shuffled.old, &mut shuffled.new] {
            for i in (1..runs.len()).rev() {
                runs.swap(i, (dice.roll() * (i + 1) as f64) as usize);
            }
        }
        let found = report(versions);
        prop_assert_eq!(found.answer(), report(shuffled).answer());
        prop_assert!(found.to_string().lines().all(|line| line.chars().count() <= 100));
        let all_numbers = serde_json::to_string(&found).unwrap();
        prop_assert!(!all_numbers.contains("NaN") && !found.to_string().contains("NaN"));
        if let Ok(found) = found.comparison {
            let change = found.results.change;
            prop_assert!(change.low <= change.value && change.value <= change.high);
            prop_assert!((found.results.new - found.results.old - change.value).abs() < 1e-9);
        }
    }

    #[test]
    fn swapping_the_versions_swaps_worse_and_better(
        old in any_version("v1"), new in any_version("v2"),
    ) {
        let one = report(Versions { old: old.clone(), new: new.clone(), ..Versions::default() });
        let other = report(Versions { old: new, new: old, ..Versions::default() });
        if let (Ok(one), Ok(other)) = (one.comparison, other.comparison) {
            let (a, b) = (one.results.change, other.results.change);
            prop_assert!((a.low + b.high).abs() < 1e-9 && (a.high + b.low).abs() < 1e-9);
            prop_assert_eq!(one.results.worse.len(), other.results.better.len());
        }
    }

    #[test]
    fn running_everything_twice_adds_no_certainty_about_other_tasks(
        solved in prop::collection::vec((any::<bool>(), any::<bool>()), 8..60),
    ) {
        let once = versions(solved.len(), |t| solved[t].0, |t| solved[t].1);
        let mut twice = once.clone();
        twice.old.extend(once.old.clone());
        twice.new.extend(once.new.clone());
        prop_assert_eq!(fair(once).results.change, fair(twice).results.change);
    }
}

#[allow(dead_code)]
#[path = "../examples/two_versions.rs"]
mod two_versions;

/// The part of `docs/compare-versions.md` between a line that starts with `fence` and the next
/// fence.
fn block(fence: &str) -> &'static str {
    const PAGE: &str = include_str!("../../../docs/compare-versions.md");
    let (_, rest) = PAGE.split_once(&format!("\n{fence}\n")).expect(fence);
    rest.split_once("\n```\n").expect("an end").0
}

#[test]
fn the_page_shows_what_the_example_prints() {
    let source = include_str!("../examples/two_versions.rs");
    let (_, code) = source.split_once("\n\n").unwrap();
    assert_eq!(block("```rust"), code.trim());
    let report = two_versions::report().unwrap();
    assert_eq!(
        block("```text title=\"The report\""),
        report.to_string().trim()
    );
}
