//! Which version gets better results.

use serde::Serialize;

use super::tasks::{Pair, Paired, Tasks};
use crate::estimate::Estimate;
use crate::runs::Run;

/// What the result of a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Every score is 0 or 1.
    Solved,
    Score,
    /// Whether the run ended normally, because not both versions have scores.
    Finished,
}

/// What the results say about the new version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Worse,
    Better,
    /// It may be a little worse, but by less than the margin.
    NoWorse,
    /// There are too few tasks to say.
    Unclear,
    /// It depends on runs whose result is not known.
    MissingResults,
    /// Not both versions have scores.
    NoScores,
}

/// A task on which the two versions did not do equally well, with the mean result of each.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChangedTask {
    pub task: String,
    pub old: f64,
    pub new: f64,
}

/// The results of both versions on the tasks that both have results for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Results {
    pub outcome: Outcome,
    pub verdict: Verdict,
    pub old: f64,
    pub new: f64,
    /// New minus old.
    pub change: Estimate,
    /// A loss smaller than this is accepted.
    pub margin: f64,
    pub tasks: usize,
    /// Groups of related tasks. Each counts once.
    pub groups: usize,
    /// Whether each version has one result per task.
    pub single_runs: bool,
    /// About how many tasks would settle it, if they are too few.
    pub tasks_needed: Option<usize>,
    /// What the answer would be without the runs that crashed, if it would be another one.
    pub without_crashes: Option<Verdict>,
    /// From the largest to the smallest change.
    pub worse: Vec<ChangedTask>,
    pub better: Vec<ChangedTask>,
}

/// Runs whose result nobody knows, for each version.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Unknown {
    /// Runs that ended normally and have no score.
    pub unscored: usize,
    /// Runs that are not there, although the other version or most other tasks have them.
    pub missing: usize,
}

/// How results are read as numbers.
#[derive(Clone, Copy)]
struct Scale {
    outcome: Outcome,
    lowest: f64,
    highest: f64,
}

impl Scale {
    fn of(tasks: &Tasks) -> Self {
        let runs = |v: usize| tasks.values().flat_map(move |both| &both.runs[v]);
        // If every run crashed, nothing was there to score.
        let scored = |v| runs(v).any(|r| r.score.is_some()) || runs(v).all(|r| !r.completed);
        let scores = || runs(0).chain(runs(1)).filter_map(|r| r.score);
        let both = Paired::new(tasks, |r| r.score.or((!r.completed).then_some(0.0)));
        if !scored(0) || !scored(1) || scores().next().is_none() || both.is_empty() {
            return Self {
                outcome: Outcome::Finished,
                lowest: 0.0,
                highest: 1.0,
            };
        }
        Self {
            outcome: match scores().all(|s| s == 0.0 || s == 1.0) {
                true => Outcome::Solved,
                false => Outcome::Score,
            },
            lowest: scores().fold(0.0, f64::min),
            highest: scores().fold(1.0, f64::max),
        }
    }

    /// A run that crashed before it got a score failed.
    fn result(self, run: &Run) -> Option<f64> {
        match self.outcome {
            Outcome::Finished => Some(f64::from(run.completed)),
            _ => run.score.or((!run.completed).then_some(self.lowest)),
        }
    }

    fn range(self) -> f64 {
        self.highest - self.lowest
    }
}

/// `margin` is a share of the range of scores. `partial` says that runs which are not there were
/// left out on purpose.
pub fn results(tasks: &Tasks, margin: f64, partial: bool) -> (Results, [Unknown; 2]) {
    let scale = Scale::of(tasks);
    let margin = margin * scale.range();
    let paired = Paired::new(tasks, |run| scale.result(run));
    let change = estimate(&paired, scale);
    let gaps = Gaps::of(tasks, scale, partial);
    let verdict = match judge(&change, margin) {
        Verdict::Unclear => Verdict::Unclear,
        clear if gaps.could_change(clear, scale, margin) => Verdict::MissingResults,
        clear => clear,
    };
    let verdict = match scale.outcome {
        Outcome::Finished if verdict != Verdict::Worse => Verdict::NoScores,
        _ => verdict,
    };
    let needed = || {
        let settled = |low, high| settle(low, high, margin) != Verdict::Unclear;
        let needed = paired.changes().tasks_needed(scale.range(), settled);
        round_up(needed)
    };
    let [old, new] = paired.means();
    let found = Results {
        outcome: scale.outcome,
        verdict,
        old,
        new,
        change,
        margin,
        tasks: paired.tasks().len(),
        groups: paired.groups().len(),
        single_runs: paired
            .tasks()
            .iter()
            .all(|p| p.values.iter().all(|v| v.len() == 1)),
        tasks_needed: (verdict == Verdict::Unclear).then(needed),
        without_crashes: without_crashes(tasks, scale, margin).filter(|v| *v != verdict),
        worse: changed(&paired, -1.0),
        better: changed(&paired, 1.0),
    };
    (found, gaps.unknown)
}

/// The answer without the runs that count as failed only because they crashed, if there are any.
fn without_crashes(tasks: &Tasks, scale: Scale, margin: f64) -> Option<Verdict> {
    let crashed = |run: &Run| !run.completed && run.score.is_none();
    let runs = tasks.values().flat_map(|both| both.runs.iter().flatten());
    if scale.outcome == Outcome::Finished || !runs.into_iter().any(|run| crashed(run)) {
        return None;
    }
    let others = Paired::new(tasks, |run| scale.result(run).filter(|_| !crashed(run)));
    Some(match others.is_empty() {
        true => Verdict::Unclear,
        false => judge(&estimate(&others, scale), margin),
    })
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

fn judge(change: &Estimate, margin: f64) -> Verdict {
    settle(change.low, change.high, margin)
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

fn estimate(paired: &Paired, scale: Scale) -> Estimate {
    paired.changes().within(scale.range())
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
struct Gaps<'a> {
    tasks: Vec<Pair<'a, Option<f64>>>,
    unknown: [Unknown; 2],
}

impl<'a> Gaps<'a> {
    fn of(tasks: &Tasks<'a>, scale: Scale, partial: bool) -> Self {
        let usual = [0, 1].map(|v| usual(tasks.values().map(|both| both.runs[v].len())));
        let mut unknown = [Unknown::default(); 2];
        let mut found = Vec::new();
        for (task, both) in tasks {
            if partial && both.runs.iter().any(Vec::is_empty) {
                continue;
            }
            let values = [0, 1].map(|v| {
                let runs = both.runs[v].iter();
                let mut values: Vec<Option<f64>> = runs.map(|run| scale.result(run)).collect();
                unknown[v].unscored += values.iter().filter(|r| r.is_none()).count();
                if !partial && values.len() < usual[v] {
                    unknown[v].missing += usual[v] - values.len();
                    values.resize(usual[v], None);
                }
                values
            });
            let group = both.group;
            found.push(Pair {
                task,
                group,
                values,
            });
        }
        Self {
            tasks: found,
            unknown,
        }
    }

    /// Whether the answer would be another one if all unknown results were as bad or as good for
    /// the new version as they can be.
    fn could_change(&self, verdict: Verdict, scale: Scale, margin: f64) -> bool {
        let (low, high) = (scale.lowest, scale.highest);
        let differs = |with| judge(&estimate(&self.filled(with), scale), margin) != verdict;
        self.unknown.iter().any(|u| u.unscored + u.missing > 0)
            && (differs([high, low]) || differs([low, high]))
    }

    /// The results if every unknown one was `with`, for the old and the new version.
    fn filled(&self, with: [f64; 2]) -> Paired<'a> {
        let filled = self.tasks.iter().map(|pair| Pair {
            task: pair.task,
            group: pair.group,
            values: [0, 1].map(|v| {
                pair.values[v]
                    .iter()
                    .map(|r| r.unwrap_or(with[v]))
                    .collect()
            }),
        });
        filled.collect()
    }
}

/// How many runs a task was meant to have: the most that a fifth of the tasks reach. The others may
/// have lost some, and a few may have been given more.
fn usual(runs: impl Iterator<Item = usize>) -> usize {
    let mut runs: Vec<usize> = runs.filter(|n| *n > 0).collect();
    runs.sort_unstable_by(|a, b| b.cmp(a));
    let fifth = runs.len().div_ceil(5).saturating_sub(1);
    runs.get(fifth).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fifth_of_the_tasks_show_how_many_runs_were_meant() {
        let of = |runs: &[usize]| usual(runs.iter().copied());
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
