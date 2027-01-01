//! Which version gets better results.

use std::collections::BTreeMap;

use serde::Serialize;

use super::change::Changes;
use super::tasks::{Pair, Paired, Tasks};
use crate::estimate::Estimate;
use crate::runs::Run;

/// What the result of a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Every score is 0 or 1.
    Solved,
    /// There are other scores.
    Score,
    /// Whether the run ended normally, because not both versions have scores.
    Finished,
}

/// What the results say about the new version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// It does worse.
    Worse,
    /// It does better.
    Better,
    /// It may be a little worse, but by less than the margin.
    NoWorse,
    /// There are too few tasks to say.
    Unclear,
    /// It depends on runs that are missing or cannot be compared. An unclear answer only does so if
    /// these are a fifth of the runs of a version, or more.
    MissingResults,
    /// Not both versions have scores.
    NoScores,
}

/// A task on which the two versions did not do equally well, with the mean result of each.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChangedTask {
    /// The task. If there are several harnesses, also the harness, such as "task-01 in terminal".
    pub task: String,
    /// The mean result of the old version.
    pub old: f64,
    /// The mean result of the new version.
    pub new: f64,
}

/// The results of both versions on the tasks that both have results for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Results {
    /// What the result of a run is.
    pub outcome: Outcome,
    /// What the results say about the new version.
    pub verdict: Verdict,
    /// The mean result of the old version.
    pub old: f64,
    /// The mean result of the new version.
    pub new: f64,
    /// New minus old.
    pub change: Estimate,
    /// A loss smaller than this is accepted.
    pub margin: f64,
    /// The lowest and the highest result that a run can have.
    pub range: Range,
    /// Tasks that both versions have results for.
    pub tasks: usize,
    /// Groups of related tasks. Each counts once.
    pub groups: usize,
    /// Whether each version has one result per task.
    pub single_runs: bool,
    /// If they are too few: about how many tasks tell a loss of the margin from no loss at all, four
    /// times in five.
    pub tasks_needed: Option<usize>,
    /// About how many tasks show that there is a change, four times in five, if the true one is as
    /// large as this one. Only if it is well away from zero and takes fewer tasks than the margin.
    pub tasks_for_this_change: Option<usize>,
    /// What the answer would be without the runs that crashed, if it would be another one.
    pub without_crashes: Option<Verdict>,
    /// From the largest to the smallest change.
    pub worse: Vec<ChangedTask>,
    /// Tasks on which the new version does better, in the same order.
    pub better: Vec<ChangedTask>,
}

/// The lowest and the highest result that a run can have.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Range {
    /// The lowest result.
    pub lowest: f64,
    /// The highest result.
    pub highest: f64,
    /// Whether the caller said so. Otherwise, scores go from 0 to 1, or as far as those of the runs.
    pub given: bool,
}

/// Runs whose result nobody knows, or that cannot be compared, for each version.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Unknown {
    /// Runs that ended normally and have no score.
    pub unscored: usize,
    /// Runs that are not there, although the other version or other tasks have them.
    pub missing: usize,
    /// Runs in another version of the harness than those of the other version of the agent.
    pub other_harness: usize,
}

impl Unknown {
    /// Whether there are any such runs.
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

/// How results are read as numbers, and how much of a loss is accepted.
#[derive(Clone, Copy)]
struct Scale {
    outcome: Outcome,
    range: Range,
    margin: f64,
    seed: u64,
}

impl Scale {
    /// `margin` is a share of the range of scores.
    fn new(tasks: &Tasks, scores: Option<[f64; 2]>, margin: f64, seed: u64) -> Self {
        let runs = |v: usize| tasks.values().flat_map(move |both| &both.runs[v]);
        // If every run crashed, nothing was there to score.
        let scored = |v| runs(v).any(|r| r.score.is_some()) || runs(v).all(|r| !r.completed);
        let found = || runs(0).chain(runs(1)).filter_map(|r| r.score);
        let both = Paired::new(tasks, |r| r.score.or((!r.completed).then_some(0.0)));
        let (outcome, [lowest, highest]) =
            if !scored(0) || !scored(1) || found().next().is_none() || both.is_empty() {
                (Outcome::Finished, [0.0, 1.0])
            } else {
                let seen = [found().fold(0.0, f64::min), found().fold(1.0, f64::max)];
                let range = scores.unwrap_or(seen);
                match range == [0.0, 1.0] && found().all(|s| s == 0.0 || s == 1.0) {
                    true => (Outcome::Solved, range),
                    false => (Outcome::Score, range),
                }
            };
        Self {
            outcome,
            range: Range {
                lowest,
                highest,
                given: scores.is_some(),
            },
            margin: margin * (highest - lowest),
            seed,
        }
    }

    /// A run that crashed before it got a score failed.
    fn result(self, run: &Run) -> Option<f64> {
        match self.outcome {
            Outcome::Finished => Some(f64::from(run.completed)),
            _ => run.score.or((!run.completed).then_some(self.range.lowest)),
        }
    }

    fn changes(self, paired: &Paired) -> Changes {
        paired.changes(self.outcome != Outcome::Score)
    }

    fn width(self) -> f64 {
        self.range.highest - self.range.lowest
    }

    fn estimate(self, paired: &Paired) -> Estimate {
        self.changes(paired).within(self.width(), self.seed)
    }

    fn judge(self, change: Estimate) -> Verdict {
        settle(change.low, change.high, self.margin)
    }

    fn tasks_needed(self, paired: &Paired) -> usize {
        round_up(self.changes(paired).tasks_needed(self.width(), self.margin))
    }

    fn tasks_for_this_change(self, paired: &Paired) -> usize {
        round_up(self.changes(paired).tasks_for_this_change(self.width()))
    }
}

/// `scores` are the lowest and the highest that there can be, if that is known, and `margin` is a
/// share of the range between them. `partial` says that runs which are not there were left out on
/// purpose.
pub fn results(
    tasks: &Tasks,
    scores: Option<[f64; 2]>,
    margin: f64,
    partial: bool,
    seed: u64,
) -> (Results, [Unknown; 2]) {
    let scale = Scale::new(tasks, scores, margin, seed);
    let all = Listed::new(tasks, scale, partial, |_| true);
    let paired = all.known();
    let change = scale.estimate(&paired);
    let verdict = match all.verdict(scale, change) {
        verdict if scale.outcome != Outcome::Finished => verdict,
        Verdict::Worse => Verdict::Worse,
        _ => Verdict::NoScores,
    };
    // A run that crashed and has a score is judged by its score.
    let lost = |run: &Run| !run.completed && run.score.is_none();
    let any_lost = tasks
        .values()
        .flat_map(|both| both.runs.iter().flatten())
        .any(|run| lost(run));
    let without_crashes = (any_lost && scale.outcome != Outcome::Finished)
        .then(|| {
            let others = Listed::new(tasks, scale, partial, |run| !lost(run));
            others.verdict(scale, scale.estimate(&others.known()))
        })
        .filter(|other| *other != verdict);
    let [old, new] = paired.means();
    let tasks_needed = (verdict == Verdict::Unclear).then(|| scale.tasks_needed(&paired));
    let beyond_luck = change.value.abs() > change.error;
    let tasks_for_this_change = tasks_needed.filter(|_| beyond_luck).and_then(|needed| {
        let tasks = scale.tasks_for_this_change(&paired);
        (paired.tasks().len() < tasks && tasks < needed).then_some(tasks)
    });
    let found = Results {
        outcome: scale.outcome,
        verdict,
        old,
        new,
        change,
        margin: scale.margin,
        range: scale.range,
        tasks: paired.tasks().len(),
        groups: paired.groups().len(),
        single_runs: paired.single_runs(),
        tasks_needed,
        tasks_for_this_change,
        without_crashes,
        worse: changed(&paired, -1.0),
        better: changed(&paired, 1.0),
    };
    (found, all.unknown)
}

/// The tasks that moved in the direction of `sign`, from the largest to the smallest change.
fn changed(paired: &Paired, sign: f64) -> Vec<ChangedTask> {
    let moved = paired.tasks().iter().filter(|p| sign * p.change() > 0.0);
    let mut found: Vec<ChangedTask> = moved
        .map(|pair| {
            let [old, new] = pair.means();
            let task = pair.task.into();
            ChangedTask { task, old, new }
        })
        .collect();
    found.sort_by(|a, b| (sign * (b.new - b.old)).total_cmp(&(sign * (a.new - a.old))));
    found
}

fn settle(low: f64, high: f64, margin: f64) -> Verdict {
    if low > 0.0 {
        Verdict::Better
    } else if low > -margin {
        Verdict::NoWorse
    } else if high < 0.0 {
        Verdict::Worse
    } else {
        Verdict::Unclear
    }
}

/// To two digits, because it is a rough number.
fn round_up(tasks: f64) -> usize {
    let mut step = 1.0;
    while tasks / step >= 100.0 {
        step *= 10.0;
    }
    ((tasks / step).ceil() * step) as usize
}

/// The result of every run that is or should be there, or none if nobody knows it.
struct Listed<'a> {
    tasks: Vec<Pair<'a, Option<f64>>>,
    unknown: [Unknown; 2],
}

impl<'a> Listed<'a> {
    /// `counts` says which of the runs that are there count.
    fn new(tasks: &Tasks<'a>, scale: Scale, partial: bool, counts: impl Fn(&Run) -> bool) -> Self {
        let planned = planned(tasks);
        let mut unknown = [Unknown::default(); 2];
        let mut listed = Vec::new();
        for (task, both) in tasks {
            if partial && [0, 1].iter().any(|v| both.ran(*v) == 0) {
                continue;
            }
            let values = [0, 1].map(|v| {
                let there = both.runs[v].iter().filter(|run| counts(run));
                let mut values: Vec<Option<f64>> = there.map(|run| scale.result(run)).collect();
                let missing = match partial {
                    true => 0,
                    false => planned[both.harness][v].saturating_sub(both.ran(v)),
                };
                unknown[v].unscored += values.iter().filter(|r| r.is_none()).count();
                unknown[v].missing += missing;
                unknown[v].other_harness += both.other_harness[v];
                values.extend(vec![None; missing + both.other_harness[v]]);
                values
            });
            let group = both.group;
            listed.push(Pair {
                task,
                group,
                values,
            });
        }
        Self {
            tasks: listed,
            unknown,
        }
    }

    fn known(&self) -> Paired<'a> {
        self.read(|_| None)
    }

    /// The results, with `unknown` for those of the old and the new version that nobody knows.
    fn read(&self, unknown: impl Fn(usize) -> Option<f64>) -> Paired<'a> {
        let read = self.tasks.iter().map(|pair| Pair {
            task: pair.task,
            group: pair.group,
            values: [0, 1].map(|v| {
                let values = pair.values[v].iter();
                values.filter_map(|r| r.or_else(|| unknown(v))).collect()
            }),
        });
        read.collect()
    }

    /// What the known results say, whose mean change is `change`. The answer must be the same if all
    /// unknown results were as bad or as good for the new version as they can be.
    fn verdict(&self, scale: Scale, change: Estimate) -> Verdict {
        if self.known().is_empty() {
            return Verdict::Unclear;
        }
        let verdict = scale.judge(change);
        let Range {
            lowest, highest, ..
        } = scale.range;
        let differs = |with: [f64; 2]| {
            let change = scale.estimate(&self.read(|v| Some(with[v])));
            scale.judge(change) != verdict
        };
        // If nothing is clear anyway, a few unknown results are not the reason.
        if (verdict != Verdict::Unclear || self.much_is_unknown())
            && self.unknown.iter().any(Unknown::any)
            && (differs([highest, lowest]) || differs([lowest, highest]))
        {
            return Verdict::MissingResults;
        }
        verdict
    }

    /// Whether nobody knows the results of a fifth of the runs of a version, or more.
    fn much_is_unknown(&self) -> bool {
        [0, 1].into_iter().any(|v| {
            let results = || self.tasks.iter().flat_map(|pair| &pair.values[v]);
            results().filter(|r| r.is_none()).count() * 5 >= results().count()
        })
    }
}

/// How many runs each version was meant to have for every task, by harness: its usual number. If more
/// than a few tasks have even more runs, then most tasks may have lost some, and the usual number of
/// the other version counts if it is higher.
fn planned<'a>(tasks: &'a Tasks) -> BTreeMap<&'a str, [usize; 2]> {
    let mut runs: BTreeMap<&str, [Vec<usize>; 2]> = BTreeMap::new();
    for both in tasks.values() {
        let counts = runs.entry(both.harness).or_default();
        for v in [0, 1] {
            counts[v].extend(Some(both.ran(v)).filter(|n| *n > 0));
        }
    }
    let of = |counts: [Vec<usize>; 2]| {
        let usual = counts.each_ref().map(|counts| usual(counts.clone()));
        [0, 1].map(|v| {
            let more = counts[v].iter().filter(|n| **n > usual[v]).count();
            match more <= 1 || more * 20 <= counts[v].len() {
                true => usual[v],
                false => usual[0].max(usual[1]),
            }
        })
    };
    runs.into_iter()
        .map(|(harness, counts)| (harness, of(counts)))
        .collect()
}

/// The most runs that a fifth of the tasks reach, because a few may have been given more.
fn usual(mut runs: Vec<usize>) -> usize {
    runs.sort_unstable_by(|a, b| b.cmp(a));
    let fifth = runs.len().div_ceil(5).saturating_sub(1);
    runs.get(fifth).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fifth_of_the_tasks_show_how_many_runs_were_meant() {
        let of = |runs: &[usize]| usual(runs.to_vec());
        assert_eq!(of(&[3, 3, 2, 2, 2, 2, 2, 2, 2, 0]), 3);
        assert_eq!(of(&[3, 1, 1, 1, 1, 1, 1, 1, 1, 1]), 1);
        assert_eq!(of(&[4]), 4);
        assert_eq!(of(&[]), 0);
    }

    #[test]
    fn a_number_of_tasks_is_rounded_up_to_two_digits() {
        let rounded = [7.2, 99.5, 217.8, 1001.0, 25_400.0].map(round_up);
        assert_eq!(rounded, [8, 100, 220, 1100, 26_000]);
    }

    #[test]
    fn a_limit_that_is_reached_does_not_count_as_passed() {
        let at = |low, high| settle(low, high, 0.05);
        assert_eq!(at(0.0, 0.1), Verdict::NoWorse);
        assert_eq!(at(0.001, 0.1), Verdict::Better);
        assert_eq!(at(-0.05, 0.0), Verdict::Unclear);
        assert_eq!(at(-0.05, -0.001), Verdict::Worse);
        assert_eq!(at(-0.049, -0.001), Verdict::NoWorse);
    }
}
