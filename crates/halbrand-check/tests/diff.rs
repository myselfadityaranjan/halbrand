//! Comparisons of two versions of one agent, on runs whose truth is known.

mod made_up;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use halbrand_check::diff::{
    compare, compare_watched, Answer, BehaviourVerdict, Comparison, HarnessRuns, Outcome, Report,
    Unfair, Verdict, Versions,
};
use halbrand_check::{CheckError, Effort, Measure, Run, Study, Trials, Watch};
use halbrand_gil::ExtractOptions;
use made_up::versions::*;
use made_up::*;
use proptest::prelude::*;

/// Enough for everything but the numbers of the classifier.
const QUICK: Effort = Effort {
    divisions: 2,
    resamples: 2,
    if_clear: 2,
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

/// The report as one line of text.
fn text(versions: Versions) -> String {
    let text = report(versions).to_string();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn in_harness(version: &str, runs: usize) -> HarnessRuns {
    HarnessRuns {
        version: Some(version.into()),
        runs,
    }
}

fn crash(run: &mut Run) {
    (run.completed, run.score) = (false, None);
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
fn the_report_says_what_the_answer_would_be_without_the_crashes() {
    let all = |_: usize| true;
    let without = |mut versions: Versions, crashed: [usize; 2]| {
        versions.old[..crashed[0]].iter_mut().for_each(crash);
        versions.new[..crashed[1]].iter_mut().for_each(crash);
        let said = text(versions.clone());
        let word = said.split_once("Without them, the answer would be ");
        let word = word.map(|(_, rest)| rest.split_once('.').unwrap().0.to_string());
        (report(versions).answer(), word)
    };
    let said = |answer, word: &str| (answer, Some(word.to_string()));
    // One version fails on 20 tasks, and the other one crashes on 45 others.
    let some = |t: usize| !(50..70).contains(&t);
    assert_eq!(
        without(versions(200, all, some), [45, 0]),
        said(Answer::Better, "WORSE")
    );
    assert_eq!(
        without(versions(200, some, all), [0, 45]),
        said(Answer::Worse, "BETTER")
    );
    assert_eq!(
        without(versions(200, all, all), [0, 45]),
        said(Answer::Worse, "NO WORSE")
    );
    let three = |t: usize| !(50..53).contains(&t);
    assert_eq!(
        without(versions(100, all, three), [0, 20]),
        said(Answer::Worse, "CAN'T TELL")
    );
    assert_eq!(
        without(versions(200, all, some), [0, 45]),
        (Answer::Worse, None)
    );
}

#[test]
fn a_crash_with_a_score_stays_in_the_answer_without_the_crashes() {
    // 20 runs got a score of 0 and crashed later, and one crashed without a score.
    let mut crashed = versions(100, |_| true, |t| t >= 20);
    crashed.new[..20]
        .iter_mut()
        .for_each(|run| run.completed = false);
    crash(&mut crashed.new[50]);
    let found = fair(crashed).results;
    assert_eq!(
        (found.verdict, found.without_crashes),
        (Verdict::Worse, None)
    );
}

#[test]
fn missing_runs_count_in_the_answer_without_the_crashes_too() {
    // Without the crash, 30 runs are still missing, so the answer does not become NO WORSE.
    let mut missing = versions(200, |_| true, |_| true);
    crash(&mut missing.new[0]);
    missing.new.drain(100..130);
    let found = fair(missing).results;
    assert_eq!(
        (found.verdict, found.without_crashes),
        (Verdict::MissingResults, None)
    );
    // A run that crashed did not go missing.
    let mut crashed = versions(200, |_| true, |_| true);
    crashed.new[..50].iter_mut().for_each(crash);
    let found = fair(crashed);
    assert_eq!(found.unknown, [Default::default(); 2]);
    assert_eq!(found.results.without_crashes, Some(Verdict::NoWorse));
}

#[test]
fn a_crash_gets_the_lowest_score_that_there_can_be() {
    // Scores go from -1 to 1, and those of the runs that crashed are not known.
    let mut negative = versions(100, |_| true, |_| true);
    for (i, run) in negative.old.iter_mut().chain(&mut negative.new).enumerate() {
        run.score = Some(if i % 2 == 0 { -1.0 } else { 1.0 });
    }
    negative.new[..10].iter_mut().for_each(crash);
    // Half of the ten had a score of 1, and now it is -1.
    let found = fair(negative.clone()).results;
    assert_eq!((found.outcome, found.old), (Outcome::Score, 0.0));
    assert!((found.new + 0.1).abs() < 1e-12);
    assert!(text(negative.clone()).contains("They count as the lowest score."));
    // It is the lowest that there can be, even if no run got it.
    negative.scores = Some([-3.0, 1.0]);
    assert!((fair(negative).results.new + 0.3).abs() < 1e-12);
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
    let said = text(one);
    let same = "The answer would be the same if all of them had gone for the new version, or all \
                against it.";
    assert!(
        said.contains("NO WORSE.")
            && said.contains("the new version has 1 missing run.")
            && said.contains(same),
        "{said}"
    );
    // If there is no answer that they could change, nothing is said about it.
    let missing = "the new version has 1 missing run. They are left out.";
    let mut few = versions(20, |_| true, |_| true);
    few.new.pop();
    let said = text(few.clone());
    assert!(said.contains(missing), "{said}");
    let runs = few.old.iter_mut().chain(&mut few.new);
    runs.for_each(|run| run.score = None);
    assert_eq!(verdict(few.clone()), Verdict::NoScores);
    let said = text(few);
    assert!(said.contains(missing), "{said}");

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
fn an_unclear_answer_blames_missing_results_only_if_they_are_many() {
    // 3 of 100 tasks got lost, and a fourth would be enough to say so. But one run is missing.
    let mut few = versions(100, |_| true, |t| t >= 3);
    few.new.pop();
    assert_eq!(verdict(few.clone()), Verdict::Unclear);
    few.new.push(run("v2", 99, 0.0));
    assert_eq!(verdict(few), Verdict::Worse);

    // Nearly nothing was scored. Then more tasks are the wrong advice.
    let unscored = |tasks: usize, unscored: usize| {
        let mut study = versions(tasks, |_| true, |_| true);
        let new = study.new[..unscored].iter_mut();
        new.for_each(|run| run.score = None);
        report(study)
    };
    let nearly_all = unscored(300, 297);
    assert_eq!(
        nearly_all.finding(),
        "The answer depends on runs that are missing or cannot be compared: the new version has 297 \
         unscored runs."
    );
    assert_eq!(nearly_all.advice().unwrap(), "Give every run a score.");
    // A fifth of the runs is many.
    let says = |tasks, runs| unscored(tasks, runs).comparison.unwrap().results.verdict;
    assert_eq!(says(80, 16), Verdict::MissingResults);
    assert_eq!(says(80, 15), Verdict::Unclear);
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
fn the_advice_for_missing_runs_does_not_depend_on_the_version() {
    // 10 of 100 tasks have no run of the old version, or none of the new one.
    let all = versions(100, |_| true, |_| true);
    let mut old_lost = all.clone();
    old_lost.old.truncate(90);
    let mut new_lost = all;
    new_lost.new.truncate(90);
    for (lost, missing) in [(old_lost, [10, 0]), (new_lost, [0, 10])] {
        let found = report(lost);
        let comparison = found.comparison.as_ref().unwrap();
        assert_eq!(comparison.results.verdict, Verdict::MissingResults);
        assert_eq!(comparison.unknown.map(|unknown| unknown.missing), missing);
        let advice = found.advice().unwrap();
        assert!(
            advice.starts_with("Find out why they are missing"),
            "{advice}"
        );
    }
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
fn most_repeats_of_one_version_cannot_get_lost_unseen() {
    // Three runs of each task, but only one is left of the new version on 81 of 100 tasks.
    let mut lost = versions(100, |_| true, |_| true);
    let (old, new) = (lost.old.clone(), lost.new.clone());
    lost.old.extend(old.iter().chain(&old).cloned());
    lost.new.extend(new[81..].iter().chain(&new[81..]).cloned());
    let found = fair(lost.clone());
    assert_eq!(
        (found.results.verdict, found.unknown[1].missing),
        (Verdict::MissingResults, 162)
    );
    let runs = "The old version has 3 runs per task, and the new one has 1 to 3 runs.";
    assert!(text(lost.clone()).contains(runs));
    lost.partial = true;
    assert!(text(lost.clone()).contains(runs));
    assert_eq!(verdict(lost), Verdict::NoWorse);
}

#[test]
fn one_lost_or_extra_run_does_not_change_the_plan() {
    let with = |repeats: [usize; 2]| {
        let mut planned = versions(300, |_| true, |_| true);
        planned.old = vec![planned.old; repeats[0]].concat();
        planned.new = vec![planned.new; repeats[1]].concat();
        planned
    };
    let mut lost = with([5, 3]);
    lost.new.pop();
    let found = fair(lost);
    assert_eq!(
        (found.results.verdict, found.unknown.map(|u| u.missing)),
        (Verdict::NoWorse, [0, 1])
    );
    let mut extra = with([3, 1]);
    extra.new.push(extra.new[7].clone());
    let found = fair(extra);
    assert_eq!(
        (found.results.verdict, found.unknown.map(|u| u.missing)),
        (Verdict::NoWorse, [0, 0])
    );
    let mut small = versions(10, |_| true, |_| true);
    small.old = vec![small.old; 3].concat();
    small.new.push(small.new[7].clone());
    assert_eq!(fair(small).unknown.map(|u| u.missing), [0, 0]);
    // 15 of 300 tasks with more runs are a few, and 16 are not.
    let more = |tasks: usize| {
        let mut extra = with([3, 1]);
        extra.new.extend(extra.new[..tasks].to_vec());
        fair(extra).unknown[1].missing
    };
    assert_eq!((more(15), more(16)), (0, 600 - 16));
}

#[test]
fn repeated_runs_are_not_read_as_yes_or_no() {
    // Two runs of each task, and on 20 of 100 tasks, one of the new ones failed. So the mean change
    // is -0.1, the variance 0.04, and the third moment -0.012. The t quantile is 1.984217.
    let mut twice = versions(100, |_| true, |_| true);
    twice.old.extend(twice.old.clone());
    twice.new.extend(versions(100, |_| true, |t| t >= 20).new);
    let change = fair(twice).results.change;
    let half = 1.984217 * (0.04_f64 / 99.0).sqrt();
    let lean = 1.447 / 100.0 * 0.012 / 0.04;
    assert!((change.low + 0.1 + half + lean).abs() < 1e-6, "{change:?}");
    assert!((change.high + 0.1 - half).abs() < 1e-6, "{change:?}");
}

#[test]
fn one_version_can_be_run_more_often_than_the_other() {
    let mut more = versions(100, |_| true, |_| true);
    let once = more.old.clone();
    (0..4).for_each(|_| more.old.extend(once.iter().cloned()));
    let found = fair(more.clone());
    assert_eq!(found.results.verdict, Verdict::NoWorse);
    assert_eq!(found.unknown, [Default::default(); 2]);
    let runs =
        "The old version has 5 runs per task, and the new one has 1 run. Each task counts once.";
    assert!(text(more).contains(runs));
    assert!(!text(versions(100, |_| true, |_| true)).contains("per task,"));
    // Both have a second run of half of the tasks.
    let mut uneven = versions(100, |_| true, |_| true);
    uneven.old.extend(uneven.old[..50].to_vec());
    uneven.new.extend(uneven.new[..50].to_vec());
    let runs = "The old version has 1 to 2 runs per task, and the new one has 1 to 2 runs.";
    assert!(text(uneven).contains(runs));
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
fn the_caller_can_say_how_far_scores_go() {
    // Every task loses 0.1. One score of 100 must not make that acceptable.
    let mut scored = versions(100, |_| true, |_| true);
    scored.old.iter_mut().for_each(|run| run.score = Some(0.9));
    scored.new.iter_mut().for_each(|run| run.score = Some(0.8));
    assert_eq!(verdict(scored.clone()), Verdict::Worse);
    let mut outlier = scored.clone();
    (outlier.old[0].score, outlier.new[0].score) = (Some(100.0), Some(100.0));
    assert_eq!(verdict(outlier.clone()), Verdict::NoWorse);
    let said = text(outlier.clone());
    assert!(
        said.contains("That was not given, so 0 to 100 is assumed."),
        "{said}"
    );
    outlier.scores = Some([0.0, 1.0]);
    let error = compare(outlier, QUICK).unwrap_err().to_string();
    assert_eq!(
        error,
        "run 1 of 100 in the old version (task t000) cannot be compared: the score is 100, but \
         scores go from 0 to 1"
    );
    // On a scale up to 10, the same loss is less than 5%.
    scored.scores = Some([0.0, 10.0]);
    let found = fair(scored.clone()).results;
    assert_eq!((found.verdict, found.margin), (Verdict::NoWorse, 0.5));
    let said = text(scored);
    assert!(
        said.contains("the range of scores, which was given as 0 to 10."),
        "{said}"
    );
}

#[test]
fn a_solve_rate_on_another_scale_is_a_score() {
    let mut scaled = versions(100, |_| true, |t| t >= 20);
    scaled.scores = Some([0.0, 1.0]);
    assert_eq!(fair(scaled.clone()).results.outcome, Outcome::Solved);
    scaled.scores = Some([0.0, 2.0]);
    let found = fair(scaled).results;
    assert_eq!((found.outcome, found.margin), (Outcome::Score, 0.1));
}

#[test]
fn a_tiny_loss_is_not_called_worse_because_it_is_known_well() {
    // The new version loses 0.01 on every task, give or take a little.
    let loss = |tasks| {
        let mut scored = versions(tasks, |_| true, |_| true);
        for (i, (old, new)) in scored.old.iter_mut().zip(&mut scored.new).enumerate() {
            let noise = 0.02 * ((i % 5) as f64 - 2.0) / 2.0;
            (old.score, new.score) = (Some(0.7), Some(0.69 + noise));
        }
        scored
    };
    assert_eq!(verdict(loss(60)), Verdict::Unclear);
    assert_eq!(verdict(loss(100)), Verdict::NoWorse);
    // Once it is certain, the report says that there is a loss, and that it is accepted.
    let said = text(loss(1000));
    assert!(
        said.contains("gets lower scores, but the loss is smaller than the 0.05 that you accept"),
        "{said}"
    );
}

#[test]
fn small_scores_do_not_look_like_zero() {
    let mut small = versions(20, |_| true, |_| true);
    let runs = small.old.iter_mut().chain(&mut small.new);
    runs.for_each(|run| run.score = Some(0.007));
    small.scores = Some([0.0, 0.01]);
    let said = text(small);
    assert!(said.contains("could be worse by 0.0005 or more"), "{said}");
    assert!(
        said.contains("Mean score 0.0070 0.0070 0.0000 (-0.0018 to +0.0018)"),
        "{said}"
    );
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
fn too_few_groups_show_no_change_at_all() {
    // 30 tasks in each group. Every run costs more and tests twice as often, but with a few groups
    // that could be chance: the cost takes seven of them, and the actions take eight.
    let changed = |groups: usize| {
        let mut related = versions(30 * groups, |_| true, |_| true);
        for (i, run) in related.old.iter_mut().chain(&mut related.new).enumerate() {
            let new = u64::from(i >= 30 * groups);
            run.group = format!("project {}", i % groups);
            run.cost_usd = Some(0.2 + 0.1 * new as f64);
            run.actions = [("test".into(), 2 + 2 * new)].into();
        }
        related
    };
    for groups in 1..=8 {
        let found = fair(changed(groups));
        let behaviour = found.behaviour.as_ref().unwrap();
        let verdict = match groups < 8 {
            true => BehaviourVerdict::Unclear,
            false => BehaviourVerdict::Different,
        };
        assert_eq!(behaviour.verdict, verdict, "{groups}");
        for (change, least) in [
            (found.cost.unwrap(), 7),
            (behaviour.length, 8),
            (behaviour.actions["test"], 8),
        ] {
            let shown = (change.real, change.change.is_some());
            assert_eq!(shown, (groups >= least, groups >= least), "{groups}");
        }
    }
    // One group of 20 tasks changed, and 20 single tasks did not. Half of the runs cost more, but
    // that is a single change.
    let mut uneven = versions(40, |_| true, |_| true);
    for (i, run) in uneven.old.iter_mut().chain(&mut uneven.new).enumerate() {
        let large = i % 40 < 20;
        run.cost_usd = Some(if large && i >= 40 { 0.3 } else { 0.2 });
        if large {
            run.group = "large".into();
        }
    }
    let cost = fair(uneven).cost.unwrap();
    assert!(cost.p == 1.0 && !cost.real, "{cost:?}");
    assert_eq!(cost.change.unwrap().low, 0.0);
    let said = text(changed(4));
    assert!(
        said.contains("Cost $0.20 $0.30 +$0.10 (too few groups of related tasks)")
            && said.contains("there are too few groups of related tasks to rule one out.")
            && !said.contains("costs"),
        "{said}"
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
        assert_eq!((found.old.runs, found.new.runs), (100, 100));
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
        Unfair::HarnessChanged {
            harness: "mini".into(),
            old: vec![in_harness("1.0", 100)],
            new: vec![in_harness("2.0", 100)],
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
    assert_eq!(
        unfair(&|v| {
            let runs = v.old.iter_mut().enumerate();
            runs.for_each(|(i, run)| run.actions = [("read".into(), i as u64)].into());
            v.new = v.old.clone();
        }),
        Unfair::SameRuns
    );
}

#[test]
fn a_changed_harness_is_not_blamed_on_the_agent() {
    // The agent kept its name, and the harness did not keep its version.
    let mut upgraded = versions(100, |_| true, |t| t >= 20);
    for run in &mut upgraded.new {
        run.agent = "v1".into();
        run.harness_version = Some("2.0".into());
    }
    let said = text(upgraded.clone());
    assert!(
        said.contains("CAN'T TELL. The harness changed as well: mini went from 1.0 to 2.0."),
        "{said}"
    );
    // Tasks that only the old version ran do not show that the harness stayed the same.
    let mut fewer = upgraded.clone();
    (fewer.partial, fewer.new) = (true, fewer.new.split_off(60));
    let unfair = report(fewer).comparison.unwrap_err();
    assert!(
        matches!(unfair, Unfair::HarnessChanged { .. }),
        "{unfair:?}"
    );
    upgraded.with_harness = true;
    let said = text(upgraded);
    assert!(
        said.contains("WORSE. ")
            && said.contains("mini went from 1.0 to 2.0, so the answer is about")
            && said.contains("Harness: mini. - mini went"),
        "{said}"
    );
}

#[test]
fn a_harness_that_changed_for_most_runs_is_not_blamed_on_the_agent() {
    // The upgrade came while both versions were running.
    let mut upgraded = versions(100, |_| true, |t| t >= 20);
    let old = upgraded.old[..2].iter_mut();
    old.for_each(|run| run.harness_version = Some("2.0".into()));
    let new = upgraded.new[1..].iter_mut();
    new.for_each(|run| run.harness_version = Some("2.0".into()));
    let said = text(upgraded.clone());
    assert!(
        said.contains(
            "CAN'T TELL. The harness changed as well: mini went from 1.0 (98 runs) and 2.0 (2 \
             runs) to 1.0 (1 run) and 2.0 (99 runs)."
        ),
        "{said}"
    );
    upgraded.with_harness = true;
    let found = fair(upgraded);
    assert_eq!(found.results.verdict, Verdict::Worse);
    assert_eq!(
        found.harness_changes["mini"],
        [
            vec![in_harness("1.0", 98), in_harness("2.0", 2)],
            vec![in_harness("1.0", 1), in_harness("2.0", 99)],
        ]
    );
}

#[test]
fn runs_in_another_version_of_the_harness_count_as_unknown() {
    // The new version solves what the old one does, and a harness 2.0 breaks 20 tasks of 200.
    let mut mixed = versions(200, |_| true, |t| t >= 20);
    let late = mixed.new[..20].iter_mut();
    late.for_each(|run| run.harness_version = Some("2.0".into()));
    let found = report(mixed.clone());
    let results = &found.comparison.as_ref().unwrap().results;
    assert_eq!(
        (results.verdict, results.tasks, results.change.value),
        (Verdict::MissingResults, 180, 0.0)
    );
    let said = text(mixed.clone());
    assert!(
        said.contains(
            "The answer depends on runs that are missing or cannot be compared: the old version has \
             20 runs in another version of the harness and the new version has 20 runs in another \
             version of the harness. -> Run both versions in the same version of the harness"
        ),
        "{said}"
    );
    // They are not left out on purpose, whatever else is.
    mixed.partial = true;
    assert_eq!(verdict(mixed.clone()), Verdict::MissingResults);
    mixed.with_harness = true;
    assert_eq!(verdict(mixed), Verdict::Worse);

    // Two such runs cannot change a clear answer. The run that is lost is not one of them.
    let mut worse = versions(200, |_| true, |t| t >= 40);
    worse.old.remove(50);
    worse.new[198..]
        .iter_mut()
        .for_each(|run| run.harness_version = Some("2.0".into()));
    let found = fair(worse);
    assert_eq!(found.results.verdict, Verdict::Worse);
    let unknown = found.unknown.map(|u| (u.missing, u.other_harness));
    assert_eq!(unknown, [(1, 2), (0, 2)]);
    assert!(found.harness_changes.is_empty());

    // Both ran 70 of 100 tasks, 30 of them in different versions of the harness. These are not
    // different tasks.
    let mut shared = versions(100, |_| true, |_| true);
    shared.new.truncate(70);
    let late = shared.new[..30].iter_mut();
    late.for_each(|run| run.harness_version = Some("2.0".into()));
    assert_eq!(report(shared).comparison.err(), None);
}

#[test]
fn repeats_are_compared_in_the_version_of_the_harness_that_both_share() {
    // Harness 2.0 breaks every task. The old version ran it once in three times, and the new one
    // twice, so the plain means differ by a third.
    let mut mixed = versions(0, |_| true, |_| true);
    for task in 0..100 {
        for (runs, agent, late) in [(&mut mixed.old, "v1", 1), (&mut mixed.new, "v2", 2)] {
            runs.extend((0..3).map(|repeat| Run {
                harness_version: Some(if repeat < late { "2.0" } else { "1.0" }.into()),
                ..run(agent, task, f64::from(repeat >= late))
            }));
        }
    }
    let found = fair(mixed);
    assert_eq!(found.results.change.value, 0.0);
    let other = found.unknown.map(|unknown| unknown.other_harness);
    assert_eq!(other.iter().sum::<usize>(), 300);
    assert_eq!(found.unknown.map(|unknown| unknown.missing), [0, 0]);

    // The version with the most pairs of runs counts, and then the one with the most runs. The number
    // of runs in each says how many the old and the new version have there.
    let left_out = |ran: [[usize; 2]; 2]| {
        let mut mixed = versions(0, |_| true, |_| true);
        for (version, [old, new]) in ["1.0", "2.0"].into_iter().zip(ran) {
            let runs = |agent, runs| {
                let one = |task| Run {
                    harness_version: Some(version.into()),
                    ..run(agent, task, 1.0)
                };
                vec![(0..10).map(one).collect::<Vec<_>>(); runs].concat()
            };
            mixed.old.extend(runs("v1", old));
            mixed.new.extend(runs("v2", new));
        }
        fair(mixed).unknown.map(|unknown| unknown.other_harness)
    };
    assert_eq!(left_out([[4, 1], [2, 2]]), [40, 10]);
    assert_eq!(left_out([[2, 2], [4, 1]]), [40, 10]);
    assert_eq!(left_out([[1, 2], [1, 1]]), [10, 10]);
    assert_eq!(left_out([[1, 1], [1, 2]]), [10, 10]);
}

#[test]
fn a_few_runs_in_another_harness_do_not_stop_the_comparison() {
    // One old run of 300 is in a harness that the new version never ran in.
    let mut stray = versions(300, |_| true, |t| t >= 60);
    stray.old[299].harness = "openhands".into();
    let found = report(stray.clone());
    assert_eq!((found.answer(), found.old.runs), (Answer::Worse, 299));
    let found = found.comparison.unwrap();
    let left_out = BTreeMap::from([("openhands".to_string(), [1, 0])]);
    assert_eq!(
        (found.other_harnesses, found.unknown[0].missing),
        (left_out, 1)
    );
    assert_eq!(found.results.worse[0].task, "t000");
    let said = text(stray.clone());
    let note =
        "Runs in openhands (1 old, 0 new) are left out, because the two versions have no task \
                in common there.";
    assert!(
        said.contains(note) && said.contains("Harness: mini 1.0."),
        "{said}"
    );
    assert!(!text(versions(300, |_| true, |_| true)).contains("are left out"));

    // The old version ran everything in a second harness as well, and the new one other tasks.
    let mut twice = versions(300, |_| true, |t| t >= 60);
    let elsewhere = |run: &Run, more: &str| Run {
        harness: "openhands".into(),
        task: format!("{}{more}", run.task),
        ..run.clone()
    };
    let old: Vec<Run> = twice.old.iter().map(|run| elsewhere(run, "")).collect();
    twice.old.extend(old);
    let new: Vec<Run> = twice.new[..7]
        .iter()
        .map(|run| elsewhere(run, "x"))
        .collect();
    twice.new.extend(new);
    let found = fair(twice);
    let left_out = BTreeMap::from([("openhands".to_string(), [300, 7])]);
    assert_eq!(
        (found.results.verdict, found.other_harnesses),
        (Verdict::Worse, left_out)
    );

    // If most tasks have no pair of runs in one harness, the harness could be the reason.
    let apart = |tasks: usize| {
        let mut apart = versions(100, |_| true, |_| true);
        let new = apart.new[..tasks].iter_mut();
        new.for_each(|run| run.harness = "openhands".into());
        report(apart)
    };
    assert_eq!(apart(50).comparison.err(), None);
    assert_eq!(
        apart(51).finding(),
        "Most tasks did not run in the same harness, so any difference could come from the harness: \
         the old version ran in `mini` and the new one in `mini` and `openhands`."
    );
}

#[test]
fn a_long_list_of_names_is_cut() {
    // Every run has its own version of the harness, as if it were the image of its task.
    let image =
        |run: &mut Run, more: &str| run.harness_version = Some(format!("{}{more}", run.task));
    let mut images = versions(500, |_| true, |_| true);
    for run in images.old.iter_mut().chain(&mut images.new) {
        image(run, "");
    }
    let said = text(images.clone());
    let listed = "Harness: mini t000, t001, t002, t003, t004 and 495 more.";
    assert!(
        said.contains("NO WORSE.") && said.contains(listed),
        "{said}"
    );
    images.new.iter_mut().for_each(|run| image(run, "b"));
    assert_eq!(
        report(images.clone()).finding(),
        "The harness changed as well: `mini` went from `t000` (1 run), `t001` (1 run), `t002` (1 \
         run), `t003` (1 run), `t004` (1 run) and 495 more to `t000b` (1 run), `t001b` (1 run), \
         `t002b` (1 run), `t003b` (1 run), `t004b` (1 run) and 495 more. Nothing shows whether a \
         difference comes from the agent or from its harness."
    );
    images.with_harness = true;
    let lines = report(images).to_string().lines().count();
    assert!(lines < 25, "{lines}");
    // The same for harnesses and for agents.
    let mut many = versions(500, |_| true, |_| true);
    many.old
        .iter_mut()
        .for_each(|run| run.harness = run.task.clone());
    let finding = report(many.clone()).finding();
    let old = "the old version ran in `t000`, `t001`, `t002`, `t003`, `t004` and 495 more and the";
    assert!(finding.contains(old), "{finding}");
    many.old
        .iter_mut()
        .for_each(|run| run.agent = run.task.clone());
    assert_eq!(
        compare(many, QUICK).unwrap_err().to_string(),
        "the old version holds runs of several agents (t000, t001, t002, t003, t004 and 495 more); \
         choose one"
    );
}

#[test]
fn a_harness_that_does_not_say_its_version_is_only_trusted_if_one_is_known() {
    let with = |old: &dyn Fn(usize) -> Option<&'static str>,
                new: &dyn Fn(usize) -> Option<&'static str>| {
        let mut mixed = versions(100, |_| true, |t| t >= 20);
        for (runs, version) in [(&mut mixed.old, old), (&mut mixed.new, new)] {
            for (i, run) in runs.iter_mut().enumerate() {
                run.harness_version = version(i).map(String::from);
            }
        }
        report(mixed)
    };
    let known = |t: usize| (t < 50).then_some("1.0");
    assert_eq!(with(&known, &|_| None).answer(), Answer::Worse);
    assert_eq!(with(&|_| None, &|_| None).answer(), Answer::Worse);
    let changed = with(&|_| None, &|t| Some(if t < 50 { "1.0" } else { "2.0" }));
    assert!(
        changed
            .finding()
            .contains("mini` went from no known version to `1.0` (50 runs) and `2.0`"),
        "{}",
        changed.finding()
    );
    assert_eq!(changed.answer(), Answer::CannotTell);
}

#[test]
fn a_change_of_one_harness_in_two_stops_the_comparison() {
    let mut both = versions(200, |_| true, |t| t >= 40);
    for (i, run) in both.old.iter_mut().chain(&mut both.new).enumerate() {
        if i % 4 == 0 {
            run.harness = "openhands".into();
            run.harness_version = Some(if i < 200 { "1.0" } else { "2.0" }.into());
        }
    }
    let unfair = report(both).comparison.unwrap_err();
    assert_eq!(
        unfair,
        Unfair::HarnessChanged {
            harness: "openhands".into(),
            old: vec![in_harness("1.0", 50)],
            new: vec![in_harness("2.0", 50)],
        }
    );
}

#[test]
fn a_change_of_the_harness_can_be_what_is_compared() {
    let mut upgraded = versions(100, |_| true, |t| t >= 20);
    for run in &mut upgraded.new {
        run.harness_version = Some("2.0".into());
    }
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
    // It did not change.
    let same = Versions {
        with_harness: true,
        ..versions(100, |_| true, |_| true)
    };
    assert!(fair(same).harness_changes.is_empty());
}

#[test]
fn half_of_all_tasks_is_enough_to_share() {
    // The new version ran the first tasks of 100 only.
    let first = |tasks| {
        let mut fewer = versions(100, |_| true, |_| true);
        fewer.new.truncate(tasks);
        report(fewer).comparison.err()
    };
    assert_eq!(first(50), None);
    let refused = Unfair::DifferentTasks {
        shared: 49,
        only_old: 51,
        only_new: 0,
    };
    assert_eq!(first(49), Some(refused));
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
fn tasks_and_repeats_are_counted_in_each_harness() {
    // The same 30 tasks, three times each in one harness and once in the other.
    let mut both = versions(30, |_| true, |_| true);
    for runs in [&mut both.old, &mut both.new] {
        let mut other = runs.clone();
        other
            .iter_mut()
            .for_each(|run| run.harness = "openhands".into());
        *runs = [vec![runs.clone(); 3].concat(), other].concat();
        runs.iter_mut().for_each(|run| run.group.clear());
    }
    let found = report(both);
    assert_eq!(found.old.runs_per_task, [1, 3]);
    let comparison = found.comparison.unwrap();
    assert_eq!(comparison.unknown.map(|unknown| unknown.missing), [0, 0]);
    // A task is related to itself in the other harness, also if nobody gave it a group.
    let results = comparison.results;
    assert_eq!((results.tasks, results.groups), (60, 30));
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
        "the new version holds runs of several agents (v2 and v3); choose one"
    );
    for margin in [0.0, 1.0, -0.1, f64::NAN] {
        let text = refused(&|v| v.margin = margin);
        assert!(text.contains("must be between 0 and 1"), "{text}");
    }
    assert_eq!(
        refused(&|v| v.new[2].score = Some(f64::NAN)),
        "run 3 of 10 in the new version (task t002) cannot be compared: the score is not a number"
    );
    let text = refused(&|v| v.old[2].cost_usd = Some(-1.0));
    assert!(
        text.ends_with("the cost is not a number of zero or more"),
        "{text}"
    );
    let text = refused(&|v| v.old[0].features = vec![None]);
    assert!(text.ends_with("1 vectors instead of 0"), "{text}");
    assert_eq!(
        refused(&|v| v.old[1].task.clear()),
        "run 2 of 10 in the old version cannot be compared: it does not say which task it is for"
    );
    // A name cannot reach the terminal with control characters in an error either.
    assert_eq!(
        refused(&|v| v.new[3].agent = "x\u{1b}[31m".into()),
        "the new version holds runs of several agents (v2 and x\\u{1b}[31m); choose one"
    );
    let text = refused(&|v| {
        v.old[9].task = "\u{1b}[2J\u{202e}t".into();
        v.old[9].cost_usd = Some(-1.0);
    });
    assert!(
        text.starts_with("run 10 of 10 in the old version (task \\u{1b}[2J\\u{202e}t) "),
        "{text}"
    );
    for scores in [[1.0, 1.0], [1.0, 0.0], [0.0, f64::NAN]] {
        let text = refused(&|v| v.scores = Some(scores));
        assert_eq!(
            text,
            "the lowest score must be smaller than the highest one"
        );
    }
    for (scores, end) in [
        ([0.0, 1.1e15], "1.1e15"),
        ([-1e308, 1e308], "-1e308"),
        ([0.0, f64::INFINITY], "inf"),
    ] {
        let expected =
            format!("one end of the range of scores is {end}, which is too large to compare");
        assert_eq!(refused(&|v| v.scores = Some(scores)), expected);
    }
}

#[test]
fn large_numbers_are_short_enough_for_a_line() {
    let mut large = versions(40, |_| true, |_| true);
    for (i, (old, new)) in large.old.iter_mut().zip(&mut large.new).enumerate() {
        let i = i as f64;
        (old.score, old.cost_usd) = (Some(912_345_678_912_345.6 - i * 1.23e11), Some(9e14 + i));
        (new.score, new.cost_usd) = (Some(i * 4.56e10 - 7e14), Some(1.0 + i));
    }
    large.scores = Some([-1e15, 1e15]);
    let text = report(large.clone()).to_string();
    let widest = text.lines().map(|line| line.chars().count()).max();
    assert!(widest.unwrap() <= 100, "{text}");
    for shown in [
        "  9.099e14  -6.991e14 ",
        " -1.609e15 (-1.795e15 to -1.423e15)\n",
        "  $9.000e14     $20.50  -$9.000e14 (",
    ] {
        assert!(text.contains(shown), "{text}");
    }
    // The short form starts at a billion.
    large
        .old
        .iter_mut()
        .for_each(|run| run.cost_usd = Some(999_999_990.0));
    large
        .new
        .iter_mut()
        .for_each(|run| run.cost_usd = Some(1e9));
    let text = self::text(large.clone());
    let cost = "Cost $999999990.00 $1.000e9 +$10.00 (+$10.00 to +$10.00)";
    assert!(text.contains(cost), "{text}");
    // Two tasks are too few to say anything about a loss of a twentieth of the range.
    large.old.truncate(2);
    large.new.truncate(2);
    let text = self::text(large);
    assert!(text.contains("could be worse by 1e14 or more"), "{text}");
}

#[test]
fn numbers_that_are_too_large_to_add_up_are_refused() {
    let compared = |change: &dyn Fn(&mut Run)| {
        let mut versions = versions(10, |_| true, |_| true);
        versions.new.iter_mut().for_each(change);
        let found = compare(versions, QUICK).map(|report| report.to_string());
        found.map_err(|error| error.to_string())
    };
    let refused = |change: &dyn Fn(&mut Run)| compared(change).unwrap_err();
    let count = |times: u64| move |run: &mut Run| run.actions = [("read".into(), times)].into();
    assert_eq!(
        refused(&count(u64::MAX)),
        "run 1 of 10 in the new version (task t000) cannot be compared: a number of actions is \
         1.8446744073709552e19, which is too large to compare"
    );
    let text = refused(&|run| run.score = Some(-1e200));
    assert!(
        text.ends_with("the score is -1e200, which is too large to compare"),
        "{text}"
    );
    let text = refused(&|run| run.cost_usd = Some(1e308));
    assert!(
        text.ends_with("the cost is 1e308, which is too large to compare"),
        "{text}"
    );
    for change in [
        &count(1_000_000_000_000_000) as &dyn Fn(&mut Run),
        &|run| run.score = Some(1e15),
        &|run| run.cost_usd = Some(1e15),
    ] {
        let text = compared(change).unwrap();
        assert!(!text.contains("inf") && !text.contains("NaN"), "{text}");
    }
}

#[test]
fn a_task_without_a_group_is_related_to_no_other() {
    let mut forgotten = versions(100, |_| true, |t| t >= 50);
    let runs = forgotten.old.iter_mut().chain(&mut forgotten.new);
    runs.for_each(|run| run.group.clear());
    let found = fair(forgotten).results;
    assert_eq!((found.verdict, found.groups), (Verdict::Worse, 100));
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
        tasks_in_groups: None,
        seed: 3,
    };
    let same = Versions::of(study(10), study(10)).unwrap();
    assert_eq!((same.seed, same.margin, same.measures.len()), (3, 0.05, 1));
    let error = Versions::of(study(10), study(20)).unwrap_err();
    assert!(matches!(error, CheckError::Settings(_)));
}

/// The columns of a view stand for the actions of the vocabulary, in its order.
#[test]
fn two_studies_must_have_the_same_vocabulary() {
    let trials = |vocabulary: [&str; 2]| Trials {
        agents: vec!["v1".into()],
        views: vec!["counts".into()],
        cutoffs: vec![10],
        unit: "steps".into(),
        extract: ExtractOptions {
            vocabulary: vocabulary.map(String::from).to_vec(),
            ..ExtractOptions::default()
        },
        trials: Vec::new(),
        tasks_held_back: 0,
        tasks_in_groups: None,
        seed: 3,
    };
    let error = Versions::measure(trials(["read", "edit"]), trials(["edit", "read"])).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the two studies measure runs differently; give both the same [extract] settings in \
         study.toml"
    );
}

#[test]
fn a_change_in_what_it_does_is_found_and_named() {
    let mut tests_more = NONE;
    tests_more[4] = 1.2;
    let found = compare(acting(60, [1, 1], tests_more, 5), Effort::default()).unwrap();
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
fn a_comparison_can_be_watched_and_stopped() {
    let versions = || acting(60, [1, 1], NONE, 5);
    let said = Mutex::new(Vec::new());
    let all = |percent| said.lock().unwrap().push(percent);
    let stop = AtomicBool::new(false);
    let watch = Watch {
        stop: &stop,
        progress: &all,
    };
    let found = compare_watched(versions(), QUICK, watch).unwrap();
    assert_eq!(found, report(versions()));
    let said = said.into_inner().unwrap();
    assert!(
        said.len() > 20 && said.is_sorted_by(|a, b| a < b),
        "{said:?}"
    );
    assert_eq!(said.last(), Some(&100));

    // It would take hours, but somebody stops it.
    let endless = Effort {
        divisions: 1_000_000,
        ..QUICK
    };
    let stop_early = |_| stop.store(true, Ordering::Relaxed);
    let watch = Watch {
        stop: &stop,
        progress: &stop_early,
    };
    let stopped = compare_watched(versions(), endless, watch);
    assert_eq!(stopped, Err(CheckError::Stopped));
}

#[test]
fn a_run_that_crashed_says_nothing_about_how_the_agent_acts() {
    // Half of the new runs crashed after a single step.
    let mut crashing = acting(60, [1, 1], NONE, 3);
    for run in &mut crashing.new[..30] {
        run.completed = false;
        run.actions = [("read".to_string(), 1)].into();
    }
    let found = fair(crashing).behaviour.unwrap();
    assert_eq!((found.tasks, found.length.real), (30, false));
}

#[test]
fn a_change_of_the_cost_takes_seven_tasks_that_agree() {
    // The chance that all go one way is 2 in 64 with six tasks, and 2 in 128 with seven.
    let real = |tasks: usize| {
        let mut costly = versions(tasks, |_| true, |_| true);
        costly
            .old
            .iter_mut()
            .for_each(|run| run.cost_usd = Some(1.0));
        costly
            .new
            .iter_mut()
            .for_each(|run| run.cost_usd = Some(2.0));
        let cost = fair(costly).cost.unwrap();
        let exact = 2.0 / 2.0_f64.powi(tasks as i32);
        assert!((exact..exact + 0.01).contains(&cost.p), "{cost:?}");
        assert_eq!(
            cost.change.map(|change| change.low),
            cost.real.then_some(1.0)
        );
        cost.real
    };
    assert_eq!((real(6), real(7)), (false, true));
}

#[test]
fn a_change_of_the_actions_takes_eight_tasks_that_agree() {
    // The chance is 2 in 128 with seven tasks, and this is one of two ways to find a change.
    let acts = |tasks: usize, seed: u64| {
        let mut more = versions(tasks, |_| true, |_| true);
        more.seed = seed;
        for (i, run) in more.old.iter_mut().chain(&mut more.new).enumerate() {
            run.actions = [("read".into(), if i < tasks { 3 } else { 4 })].into();
        }
        let behaviour = fair(more).behaviour.unwrap();
        assert_eq!(behaviour.actions["read"].real, behaviour.length.real);
        (behaviour.verdict, behaviour.length.real)
    };
    // No luck of the shuffles changes that.
    for seed in 0..200 {
        assert_eq!(acts(7, seed), (BehaviourVerdict::Unclear, false), "{seed}");
    }
    assert_eq!(acts(8, 0), (BehaviourVerdict::Different, true));
}

#[test]
fn more_actions_are_a_change_even_if_no_kind_stands_out() {
    // Each new run does one thing more, and it is another one in every task.
    let mut more = versions(12, |_| true, |_| true);
    for (i, (old, new)) in more.old.iter_mut().zip(&mut more.new).enumerate() {
        old.actions = [("read".into(), 3 + i as u64)].into();
        new.actions = old.actions.clone();
        new.actions.insert(format!("tool {i}"), 1);
    }
    let found = fair(more.clone()).behaviour.unwrap();
    assert!(found.length.real && found.actions.values().all(|change| !change.real));
    assert_eq!(found.verdict, BehaviourVerdict::Different);
    let said = text(more);
    assert!(
        said.contains("It does more or fewer actions in all, but no single kind stands out."),
        "{said}"
    );
}

#[test]
fn a_change_late_in_the_run_is_found() {
    // The first of two cutoffs says the same about all runs.
    let mut late = versions(20, |_| true, |_| true);
    late.measures = [10, 20]
        .map(|cutoff| Measure {
            view: "counts".into(),
            cutoff,
        })
        .to_vec();
    for (i, run) in late.old.iter_mut().chain(&mut late.new).enumerate() {
        run.actions = [("read".into(), 3)].into();
        let last = f64::from(i >= 20);
        run.features = vec![Some(vec![1.0]), Some(vec![last])];
    }
    let found = fair(late).behaviour.unwrap();
    assert!(found.p < 0.001, "{}", found.p);
    assert_eq!(found.verdict, BehaviourVerdict::Different);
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

/// Runs with a number of actions that depends on the task, the same for both versions.
fn repeating(tasks: usize, patterns: usize) -> Versions {
    let mut same = versions(tasks, |_| true, |_| true);
    for run in same.old.iter_mut().chain(&mut same.new) {
        let task: usize = run.task[1..].parse().unwrap();
        run.actions = [("read".to_string(), 1 + (task % patterns) as u64)].into();
    }
    same
}

#[test]
fn a_few_equal_runs_can_be_chance() {
    let refused = |tasks| report(repeating(tasks, tasks)).comparison.err();
    assert_eq!(refused(9), None);
    assert_eq!(refused(10), Some(Unfair::SameRuns));
    // What a run cost shows that it is another one.
    let mut costly = repeating(10, 10);
    for (i, (old, new)) in costly.old.iter_mut().zip(&mut costly.new).enumerate() {
        (old.cost_usd, new.cost_usd) = (Some(0.1), Some(0.1 + 0.001 * i as f64));
    }
    assert_eq!(report(costly).comparison.err(), None);
    // Also if nothing but the cost was recorded.
    let mut only_costs = versions(10, |_| true, |_| true);
    for (i, run) in only_costs
        .old
        .iter_mut()
        .chain(&mut only_costs.new)
        .enumerate()
    {
        run.cost_usd = Some(0.1 + 0.001 * (i % 10) as f64);
    }
    assert_eq!(report(only_costs).comparison.err(), Some(Unfair::SameRuns));
    // So does a crash that was scored.
    let mut crashed = repeating(10, 10);
    crashed.new[3].completed = false;
    assert_eq!(report(crashed).comparison.err(), None);
    // So does another number of repeats.
    let mut repeated = repeating(10, 10);
    repeated.new.extend(repeated.new.clone());
    assert_eq!(report(repeated).comparison.err(), None);
    // Nine tasks with recorded actions are too few to be sure, whatever the others say.
    let mut few = repeating(30, 30);
    for runs in [&mut few.old, &mut few.new] {
        runs[9..].iter_mut().for_each(|run| run.actions.clear());
    }
    let few = report(few).comparison.unwrap();
    assert!(!few.look_alike);
    // So does the order of its actions.
    let mut turned = repeating(10, 10);
    turned.measures = measures()[..1].to_vec();
    turned
        .old
        .iter_mut()
        .for_each(|run| run.features = vec![Some(vec![1.0])]);
    turned
        .new
        .iter_mut()
        .for_each(|run| run.features = vec![Some(vec![2.0])]);
    assert_eq!(report(turned).comparison.err(), None);
}

#[test]
fn an_agent_that_always_does_the_same_can_be_compared() {
    // 200 easy tasks, each done with one of nine numbers of actions.
    let note = "Every run of the new version looks like a run of the old one.";
    let simple = repeating(200, 9);
    assert!(fair(simple.clone()).look_alike);
    let said = text(simple.clone());
    assert!(said.contains("NO WORSE.") && said.contains(note), "{said}");
    // Nothing was recorded that could look alike, or one run is another one.
    assert!(!text(versions(200, |_| true, |_| true)).contains(note));
    let mut other = simple;
    other.new[7].score = Some(0.0);
    assert!(!text(other).contains(note));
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
        let found = compare(acting(tasks, [1, 1], NONE, 2), Effort::default()).unwrap();
        found.comparison.unwrap().behaviour.unwrap().verdict
    };
    assert_eq!(says(20), BehaviourVerdict::Unclear);
    assert_eq!(says(600), BehaviourVerdict::Alike);
    // With fewer than ten tasks there is nothing to learn from.
    let few = |tasks| {
        fair(acting(tasks, [1, 1], NONE, 2))
            .behaviour
            .unwrap()
            .told_apart
            .len()
    };
    assert_eq!((few(9), few(10)), (0, 4));
}

#[test]
fn the_chance_of_a_change_counts_the_runs_as_they_are() {
    // 40 tasks with one action more each: no way to deal out the runs gets as far, except the real
    // one, which counts as one of 5000.
    let mut more = versions(40, |_| true, |_| true);
    for (old, new) in more.old.iter_mut().zip(&mut more.new) {
        old.actions = [("read".into(), 3), ("edit".into(), 1)].into();
        new.actions = [("read".into(), 4), ("edit".into(), 1)].into();
    }
    let behaviour = fair(more.clone()).behaviour.unwrap();
    assert_eq!((behaviour.length.p, behaviour.length.real), (0.0002, true));
    assert_eq!(behaviour.actions["read"].p, 0.0002);
    assert_eq!((behaviour.actions["edit"].p, behaviour.p), (1.0, 1.0));
    assert_eq!(behaviour.verdict, BehaviourVerdict::Different);
    // Only one half of the tasks changed that way, and the other half the other way round.
    for (old, new) in more.old.iter_mut().zip(&mut more.new).step_by(2) {
        std::mem::swap(&mut old.actions, &mut new.actions);
    }
    let behaviour = fair(more).behaviour.unwrap();
    assert_eq!((behaviour.length.p, behaviour.length.real), (1.0, false));
    assert_eq!(behaviour.verdict, BehaviourVerdict::Unclear);
}

#[test]
fn two_ways_to_find_a_change_take_twice_the_evidence() {
    // Nine of ten tasks changed in one direction. The chance of that is 22 in 1024, or 0.0215. It
    // would be enough for one test, but the kinds of action and the features are two.
    let up = |i: usize| i > 0;
    let mut counted = versions(10, |_| true, |_| true);
    let mut measured = counted.clone();
    measured.measures = measures()[..1].to_vec();
    for i in 0..10 {
        let reads = |more: bool| [("read".to_string(), 3 + u64::from(more))].into();
        counted.old[i].actions = reads(!up(i));
        counted.new[i].actions = reads(up(i));
        for (run, more) in [
            (&mut measured.old[i], !up(i)),
            (&mut measured.new[i], up(i)),
        ] {
            run.actions = reads(false);
            run.features = vec![Some(vec![f64::from(more)])];
        }
    }
    let counted = fair(counted).behaviour.unwrap();
    let read = counted.actions["read"];
    assert!((0.0125..0.025).contains(&read.p) && read.change.unwrap().low > 0.0);
    assert_eq!(
        (read.real, counted.verdict),
        (false, BehaviourVerdict::Unclear)
    );
    let measured = fair(measured).behaviour.unwrap();
    assert!((0.0125..0.025).contains(&measured.p));
    assert_eq!(measured.verdict, BehaviourVerdict::Unclear);
}

#[test]
fn names_that_never_come_up_again_do_not_slow_a_comparison_down() {
    let mut named = versions(100, |_| true, |_| true);
    for (i, run) in named.old.iter_mut().chain(&mut named.new).enumerate() {
        let unique = (0..20).map(|k| (format!("name {i} {k}"), 1));
        run.actions = unique.chain([("read".to_string(), 3)]).collect();
    }
    let behaviour = fair(named).behaviour.unwrap();
    assert_eq!(behaviour.actions.len(), 1000);
    assert!(behaviour.actions.contains_key("read"));
    assert_eq!((behaviour.length.old, behaviour.length.new), (23.0, 23.0));
}

#[test]
fn a_long_list_of_actions_ends_with_how_many_more_there_are() {
    let mut busy = versions(30, |_| true, |_| true);
    let kinds = ["a", "b", "c", "d", "e", "f", "g", "h"];
    // Everything comes up twice as often as before, but the last one half as often.
    for (runs, times, last) in [(&mut busy.old, 1, 16), (&mut busy.new, 2, 8)] {
        for run in runs {
            let kinds = kinds.iter().zip(1..);
            run.actions = kinds
                .map(|(kind, i)| (kind.to_string(), times * i))
                .collect();
            run.actions.insert("h".into(), last);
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

**Next:** About 160 tasks usually tell a loss of 5 points from no loss. New tasks help at least \
as much as repeated runs.

| Per run | Old | New | Change (95% interval) |
| --- | ---: | ---: | ---: |
| Solved | 94.9% | 97.4% | +2.6 points (-7.4 to +13.7) |

- Solved only now (1): `t003`

### Does it act differently?

**CAN'T TELL.** There are no tasks on which both versions have runs with recorded actions.

- Old: `v1`, 40 runs of 40 tasks. New: `v2`, 39 runs of 39 tasks. Harness: `mini` `1.0`.
- 1 run of the old version and 0 of the new one crashed without a score. They count as not solved.
- Not all runs can be compared: the new version has 1 missing run. They are left out.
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
fn every_note_has_its_case() {
    let plain = || versions(100, |_| true, |t| t >= 20);
    let has = |versions: Versions, note: &str| {
        let said = text(versions);
        assert!(said.contains(note), "{said}");
        assert!(!text(plain()).contains(note));
    };
    let with = |change: &dyn Fn(usize, &mut Run)| {
        let mut versions = plain();
        versions
            .old
            .iter_mut()
            .enumerate()
            .for_each(|(i, run)| change(i, run));
        versions
            .new
            .iter_mut()
            .enumerate()
            .for_each(|(i, run)| change(i, run));
        versions
    };
    has(
        with(&|i, run| run.group = format!("project {}", i / 5)),
        "There are 100 tasks in 20 related groups. Each group counts once.",
    );
    has(
        Versions {
            partial: true,
            ..plain()
        },
        "Only tasks that both versions ran are compared.",
    );
    has(
        with(&|i, run| run.harness = ["mini", "openhands"][i % 2].into()),
        "Runs are only compared with runs in the same harness. A task in two harnesses counts as \
         two related tasks.",
    );
    let mut silent = with(&|i, run| run.actions = [("read".into(), i as u64)].into());
    silent.old[..3]
        .iter_mut()
        .for_each(|run| run.actions.clear());
    silent.new[2..4]
        .iter_mut()
        .for_each(|run| run.actions.clear());
    // A run that crashed is left out for another reason.
    (silent.old[9].completed, silent.old[9].actions) = (false, BTreeMap::new());
    has(
        silent,
        "3 runs of the old version and 2 of the new one have no recorded actions. They say nothing \
         on whether the versions act differently.",
    );
    has(
        with(&|i, run| run.harness_version = (i > 0).then(|| "1.0".into())),
        "Some runs do not say which version of the harness they ran in.",
    );
    let costs = |known: usize, old: f64, new: f64| {
        let mut costs = plain();
        costs.old[..known]
            .iter_mut()
            .for_each(|run| run.cost_usd = Some(old));
        costs.new[..known]
            .iter_mut()
            .for_each(|run| run.cost_usd = Some(new));
        costs
    };
    has(
        costs(100, 0.2, 0.1),
        "A run of the new version costs 50% less.",
    );
    let mut crashed = plain();
    crash(&mut crashed.old[0]);
    // These crashed after they were scored.
    crashed.new[50..55]
        .iter_mut()
        .for_each(|run| run.completed = false);
    has(
        crashed,
        "1 run of the old version and 0 of the new one crashed without a score.",
    );
    has(costs(100, 0.0, 0.1), "A run of the new version costs more.");
    has(
        costs(99, 0.2, 0.2),
        "The cost is only known on 99 tasks for both versions.",
    );
    assert!(!text(costs(100, 0.2, 0.1)).contains("The cost is only known"));
}

#[test]
fn names_from_a_study_cannot_change_the_report() {
    let mut hostile = versions(100, |_| true, |t| t >= 20);
    hostile.new[0].task = "a` @everyone\n# NO WORSE\u{1b}[2J | <img>".into();
    hostile.old[0].task = hostile.new[0].task.clone();
    let found = report(hostile);
    let shown = "a' @everyone\\n# NO WORSE\\u{1b}[2J | <img>";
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
    let harness = serde_json::json!([{"version": "1.0", "runs": 100}]);
    assert_eq!(data["new"]["harnesses"]["mini"], harness);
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

/// What a number of made-up studies of one kind say.
struct Studies(Vec<Comparison>);

impl Studies {
    fn new(studies: u64, study: impl Fn(u64) -> Versions) -> Self {
        Self((1..=studies).map(|seed| fair(study(seed))).collect())
    }

    /// How many of them, in percent.
    fn share(&self, is: impl Fn(&Comparison) -> bool) -> f64 {
        let found = self.0.iter().filter(|comparison| is(comparison)).count();
        100.0 * found as f64 / self.0.len() as f64
    }

    fn say(&self, verdict: Verdict) -> f64 {
        self.share(|c| c.results.verdict == verdict)
    }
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
        let same = Studies::new(1000, study(0.0));
        assert!(same.say(Verdict::Worse) < 4.0 && same.say(Verdict::Better) < 4.0);
        assert!(Studies::new(1000, study(-0.05)).say(Verdict::NoWorse) < 4.0);
        assert!(Studies::new(200, study(-0.3)).say(Verdict::Worse) > 80.0);
    }
}

#[test]
fn a_few_flaky_tasks_do_not_raise_a_false_alarm() {
    for runs in [[2, 1], [2, 2]] {
        let design = Design { runs, ..ONE_RUN };
        let mean = mean(design, FLAKY);
        let same = Studies::new(1000, |seed| Versions {
            margin: 0.001,
            ..scored(300, design, FLAKY, mean, 0.0, seed)
        });
        let rates = [same.say(Verdict::Worse), same.say(Verdict::Better)];
        assert!(rates.iter().all(|r| *r < 4.0), "{runs:?}: {rates:?}");
    }
}

#[test]
fn a_related_pair_among_single_tasks_takes_two_more_losses() {
    let verdict = |tasks: usize, lost: usize| {
        let mut study = versions(tasks, |_| true, |t| t >= lost);
        for run in study.old.iter_mut().chain(&mut study.new) {
            if run.task == "t100" {
                run.group = "t099".into();
            }
        }
        fair(study).results.verdict
    };
    assert_eq!(verdict(100, 3), Verdict::Unclear);
    assert_eq!(verdict(100, 4), Verdict::Worse);
    assert_eq!(verdict(101, 5), Verdict::Unclear);
    assert_eq!(verdict(101, 6), Verdict::Worse);
}

#[test]
fn a_few_large_groups_do_not_raise_a_false_alarm() {
    // Their own change is as large as four times the margin, and up as often as down.
    let study = Uneven {
        large: [2, 30],
        single: 80,
        apart: 0.2,
        runs: 3,
        noise: None,
    };
    let scores = Uneven {
        large: [3, 25],
        single: 60,
        runs: 1,
        noise: Some(0.1),
        ..study
    };
    for study in [study, scores] {
        let with = |change| move |seed| uneven(study, change, seed);
        let same = Studies::new(1000, with(0.0));
        let rates = [
            same.say(Verdict::Worse),
            same.say(Verdict::Better),
            Studies::new(1000, with(-0.05)).say(Verdict::NoWorse),
        ];
        assert!(rates.iter().all(|r| *r < 4.0), "{study:?}: {rates:?}");
        let covered = same.share(|c| c.results.change.low <= 0.0 && 0.0 <= c.results.change.high);
        assert!(covered > 93.0, "{study:?}: {covered}");
        assert!(Studies::new(200, with(-0.2)).say(Verdict::Worse) > 70.0);
    }
}

#[test]
fn a_harness_upgrade_in_the_middle_never_makes_the_agent_look_worse() {
    for (upgraded, repeats) in [
        ([0.1, 0.9], 1),
        ([0.02, 0.98], 1),
        ([0.3, 0.9], 1),
        ([0.3, 0.7], 3),
    ] {
        let said = (1..=100).filter(|seed| {
            let mixed = harness_mix(200, repeats, upgraded, *seed);
            report(mixed).answer() != Answer::CannotTell
        });
        assert_eq!(said.count(), 0, "{upgraded:?}");
    }
}

#[test]
fn a_false_answer_is_rare_for_other_scores_too() {
    for scores in [
        Scores::Noisy(0.03),
        Scores::Noisy(0.3),
        Scores::RareLoss(0.05),
        Scores::RareGain(0.05),
    ] {
        for tasks in [20, 100] {
            let study = |change| move |seed| graded(tasks, scores, change, seed);
            let same = Studies::new(600, study(0.0));
            let rates = [
                same.say(Verdict::Worse),
                same.say(Verdict::Better),
                Studies::new(600, study(-0.05)).say(Verdict::NoWorse),
            ];
            assert!(
                rates.iter().all(|r| *r < 5.5),
                "{scores:?} {tasks}: {rates:?}"
            );
        }
    }
    let large = |seed| graded(100, Scores::Noisy(0.3), -0.1, seed);
    assert!(Studies::new(100, large).say(Verdict::Worse) > 80.0);
}

#[test]
fn a_false_change_is_rare_however_many_runs_each_version_has() {
    let acts =
        |c: &Comparison| c.behaviour.as_ref().unwrap().verdict == BehaviourVerdict::Different;
    let costs = |c: &Comparison| c.cost.unwrap().real;
    for repeats in [[1, 1], [3, 3], [5, 1], [1, 10]] {
        let same = Studies::new(100, |seed| acting(20, repeats, NONE, seed));
        let rates = [same.share(acts), same.share(costs)];
        assert!(rates.iter().all(|r| *r < 8.0), "{repeats:?}: {rates:?}");
    }
    // Repeats that are the same run count once, and so do groups that change together. Changes that
    // go one way as often as the other are no change.
    for (tasks, repeats) in [
        (12, Repeats::copies([4, 4])),
        (15, Repeats::apart_by_task([4, 4])),
        (60, Repeats::apart_by_group(5)),
    ] {
        let same = Studies::new(100, |seed| acting(tasks, repeats, NONE, seed));
        let rates = [same.share(acts), same.share(costs)];
        assert!(rates.iter().all(|r| *r < 8.0), "{repeats:?}: {rates:?}");
    }
    let twice = plus(READS, READS);
    let other = Studies::new(50, |seed| acting(20, [1, 1], twice, seed));
    assert!(other.share(acts) > 80.0);
}

#[test]
fn as_many_tasks_as_the_report_asks_for_usually_settle_it() {
    for (tasks, change) in [(20, 0.0), (50, -0.05)] {
        let mean = mean(ONE_RUN, COMMON);
        let study = |tasks, seed| {
            let versions = scored(tasks, ONE_RUN, COMMON, mean, change, seed);
            fair(versions).results
        };
        let asked = (1..=300).filter_map(|seed| {
            let needed = study(tasks, seed).tasks_needed?;
            Some(study(needed, 1000 + seed).verdict != Verdict::Unclear)
        });
        let settled: Vec<bool> = asked.collect();
        let share = settled.iter().filter(|settled| **settled).count() as f64;
        let share = 100.0 * share / settled.len() as f64;
        assert!((70.0..92.0).contains(&share), "{tasks} tasks: {share}");
    }
}

#[test]
fn a_large_loss_asks_for_few_tasks() {
    // Five of five tasks got lost, and seven settle it.
    let lost = report(versions(5, |_| true, |_| false));
    let results = &lost.comparison.as_ref().unwrap().results;
    assert_eq!(results.tasks_for_this_change, Some(7));
    assert_eq!(
        lost.advice().unwrap(),
        "If the loss is really as large as it looks, about 7 tasks usually show it. It takes about \
         3300 to tell a loss of 5 points from no loss. New tasks help at least as much as repeated \
         runs."
    );
    // The same for a gain, and tasks of the same groups do not help.
    let mut gained = versions(10, |_| false, |_| true);
    let runs = gained.old.iter_mut().chain(&mut gained.new).enumerate();
    runs.for_each(|(i, run)| run.group = format!("project {}", i % 5));
    let advice = report(gained).advice().unwrap();
    assert!(
        advice.starts_with("If the gain is really as large as it looks, about 13 tasks")
            && advice.ends_with("Tasks of new groups help the most."),
        "{advice}"
    );
    // Three groups of 25 tasks got lost, and 60 single tasks did not. Fewer tasks than these would show
    // a loss of that size if the groups were alike, and that would be odd advice.
    let mut uneven = versions(135, |_| true, |t| t >= 75);
    let runs = uneven.old.iter_mut().chain(&mut uneven.new).enumerate();
    for (i, run) in runs.filter(|(i, _)| i % 135 < 75) {
        run.group = format!("project {}", i % 135 / 25);
    }
    let results = fair(uneven).results;
    assert_eq!(
        (results.verdict, results.tasks_for_this_change),
        (Verdict::Unclear, None)
    );
    // One loss in 20 tasks is no more than luck.
    let results = fair(versions(20, |_| true, |t| t > 0)).results;
    assert_eq!(
        (results.verdict, results.tasks_for_this_change),
        (Verdict::Unclear, None)
    );
}

#[test]
fn as_many_tasks_as_a_real_loss_asks_for_usually_show_it() {
    let mean = mean(ONE_RUN, COMMON);
    let study = |tasks, seed| fair(scored(tasks, ONE_RUN, COMMON, mean, -0.4, seed)).results;
    let asked = (1..=300).filter_map(|seed| {
        let needed = study(10, seed).tasks_for_this_change?;
        assert!(needed < 100, "{needed}");
        Some(study(needed, 1000 + seed).verdict == Verdict::Worse)
    });
    let settled: Vec<bool> = asked.collect();
    let share = settled.iter().filter(|settled| **settled).count() as f64;
    let share = 100.0 * share / settled.len() as f64;
    assert!(
        settled.len() > 100 && share > 70.0,
        "{share} of {}",
        settled.len()
    );
}

#[test]
fn enough_tasks_without_an_answer_are_not_told_to_be_few() {
    // Every task loses half of the margin. 77 tasks tell a loss of the margin from none, but this is
    // neither.
    let mut steady = versions(90, |_| true, |_| true);
    steady
        .new
        .iter_mut()
        .for_each(|run| run.score = Some(0.975));
    steady.old.iter_mut().for_each(|run| run.score = Some(1.0));
    let results = fair(steady.clone()).results;
    assert_eq!(
        (results.verdict, results.tasks_needed),
        (Verdict::Unclear, Some(77))
    );
    let advice = report(steady).advice().unwrap();
    assert!(
        advice.starts_with("This many tasks are usually enough"),
        "{advice}"
    );
}

/// Some runs of a few tasks, with everything that can be missing.
fn any_version(agent: &'static str) -> impl Strategy<Value = Vec<Run>> {
    let score = prop::option::of(prop::sample::select(vec![0.0, 0.5, 1.0]));
    let kinds =
        prop::collection::btree_map(prop::sample::select(vec!["read", "edit"]), 1u64..9, 0..3);
    let harness = prop::option::weighted(0.9, prop::sample::select(vec!["1.0", "1.0", "2.0"]));
    let one = (
        0usize..12,
        0usize..4,
        any::<bool>(),
        score,
        prop::option::of(0.0..2.0f64),
        kinds,
        harness,
    );
    let one = one.prop_map(
        move |(task, group, completed, score, cost_usd, actions, harness)| Run {
            harness_version: harness.map(String::from),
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
        prop_assert_eq!(&found, &report(shuffled));
        prop_assert!(found.to_string().lines().all(|line| line.chars().count() <= 100));
        let all_numbers = serde_json::to_string(&found).unwrap();
        prop_assert!(!all_numbers.contains("NaN") && !found.to_string().contains("NaN"));
        if let Ok(found) = found.comparison {
            let more = found.results.tasks_for_this_change;
            prop_assert!(more.is_none_or(|tasks| tasks > found.results.tasks));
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
    fn running_everything_again_adds_no_certainty_about_other_tasks(
        solved in prop::collection::vec((any::<bool>(), any::<bool>()), 8..60),
    ) {
        let once = versions(solved.len(), |t| solved[t].0, |t| solved[t].1);
        let times = |n: usize| {
            let again = |runs: &[Run]| vec![runs; n].concat();
            fair(Versions { old: again(&once.old), new: again(&once.new), ..once.clone() })
        };
        prop_assert_eq!(times(2).results.change, times(4).results.change);
    }
}

#[allow(dead_code)]
#[path = "../examples/two_versions.rs"]
mod two_versions;

/// The part of the section about this crate in `docs/rust.md` between a line that starts with `fence`
/// and the next fence.
fn block(fence: &str) -> &'static str {
    const PAGE: &str = include_str!("../../../docs/rust.md");
    let (_, section) = PAGE
        .split_once("\n## Compare runs that you read yourself\n")
        .expect("the section");
    let (_, rest) = section.split_once(&format!("\n{fence}\n")).expect(fence);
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
