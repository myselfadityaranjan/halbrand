//! Whether two versions act differently, how strongly, and in which actions.

use std::collections::BTreeMap;

use rayon::prelude::*;
use serde::Serialize;

use super::shuffles::{chances, Row, Rows};
use super::tasks::{Pair, Paired, Tasks};
use crate::check::{Effort, Resampled, MIN_TASKS, NOTABLE};
use crate::estimate::{real, Estimate};
use crate::runs::{Measure, Run, Shared};
use crate::watch::Parts;

/// Do the two versions act differently?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// They do, and chance does not explain it.
    Different,
    /// Two runs are told apart less than 60% of the time, and no difference was found.
    Alike,
    /// These tasks do not settle it.
    Unclear,
}

/// A number per run in both versions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Change {
    /// Tasks where it is known for both.
    pub tasks: usize,
    /// The mean of the old version.
    pub old: f64,
    /// The mean of the new version.
    pub new: f64,
    /// New minus old, with a 95% interval. None if there are too few tasks for one.
    pub change: Option<Estimate>,
    /// The chance of a change like this if nothing changed on average. For the number of actions, that
    /// is a change in any kind of action or in all of them.
    pub p: f64,
    /// Whether chance does not explain it, allowing for all tests of the same question. Never if there
    /// are too few tasks for an interval.
    pub real: bool,
}

/// How often a classifier says which of two runs is from the new version.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ToldApart {
    /// How much of each run it saw.
    pub cutoff: i64,
    /// How often it was right. 0.5 is a guess.
    pub rate: Estimate,
}

/// How the versions act on tasks where both have runs that ended normally with recorded actions.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Behaviour {
    /// Whether they act differently.
    pub verdict: Verdict,
    /// Tasks with recorded actions of both versions.
    pub tasks: usize,
    /// Independent groups of these tasks.
    pub groups: usize,
    /// The chance of such differences in all features together if nothing changed on average.
    pub p: f64,
    /// Empty if there are fewer than 10 groups of related tasks to learn from.
    pub told_apart: Vec<ToldApart>,
    /// All actions of a run.
    pub length: Change,
    /// Each kind of action, or the 1,000 most common ones.
    pub actions: BTreeMap<String, Change>,
}

/// More kinds than this are not kinds, but names or arguments.
const MOST_KINDS: usize = 1000;
/// With fewer groups of related tasks, all of them can go one way by chance too often to call a change
/// real: with seven, that is 2 of 128 cases. The actions take one more, because two tests ask about
/// them.
const LEAST_FOR_COST: usize = 7;
const LEAST_FOR_ACTIONS: usize = 8;

fn acted(run: &Run) -> bool {
    run.completed && !run.actions.is_empty()
}

pub fn behaviour(
    tasks: &Tasks,
    measures: &[Measure],
    effort: Effort,
    seed: u64,
    work: &Parts,
) -> Option<Behaviour> {
    let measured = Measured::new(tasks, measures);
    if measured.shared.tasks.is_empty() {
        return None;
    }
    let kinds = measured.kinds();
    let length = |run: &Run| run.actions.values().map(|times| *times as f64).sum::<f64>();
    let times = |run: &Run, kind| run.actions.get(kind).map_or(0.0, |times| *times as f64);
    let row = |run: &Run| -> Row {
        let counts = [length(run)]
            .into_iter()
            .chain(kinds.iter().map(|kind| times(run, *kind)));
        counts.chain(measured.features(run)).collect()
    };
    let chances = chances(&measured.rows(row), 1 + kinds.len(), seed, work);
    let together = chances.together;
    let judged = |of: &(dyn Fn(&Run) -> f64 + Sync), p: f64| {
        let paired = Paired::new(tasks, |run| acted(run).then(|| of(run)));
        let interval = paired.changes(false).unlimited(LEAST_FOR_ACTIONS, seed);
        change(&paired, interval, p, real(&[together, p])[1])
    };
    let (first, each) = chances.each.split_first()?;
    let length = judged(&length, *first);
    let actions = kinds.par_iter().zip(each);
    let actions: BTreeMap<String, Change> = actions
        .map(|(kind, p)| (kind.to_string(), judged(&|run| times(run, kind), *p)))
        .collect();

    let told_apart = measured.told_apart(measures, effort, seed, work);
    let alike = |t: &ToldApart| t.rate.high < 0.5 + NOTABLE;
    let least = chances.each.iter().copied().fold(1.0, f64::min);
    let verdict =
        if real(&[together, least])[0] || length.real || actions.values().any(|change| change.real)
        {
            Verdict::Different
        } else if !told_apart.is_empty() && told_apart.iter().all(alike) {
            Verdict::Alike
        } else {
            Verdict::Unclear
        };
    Some(Behaviour {
        verdict,
        tasks: measured.shared.tasks.len(),
        groups: measured.shared.groups(),
        p: together,
        told_apart,
        length,
        actions,
    })
}

/// What each run cost, on the tasks where that is known for both versions.
pub fn cost(tasks: &Tasks, seed: u64, work: &Parts) -> Option<Change> {
    let paired = Paired::new(tasks, |run| run.cost_usd);
    let rows = |costs: &Vec<f64>| costs.iter().map(|cost| vec![*cost]).collect();
    let rows = |pair: &Pair| Rows {
        group: pair.group,
        runs: pair.values.each_ref().map(rows),
    };
    let rows: Vec<Rows> = paired.tasks().iter().map(rows).collect();
    let p = *chances(&rows, 1, seed, work).each.first()?;
    let interval = paired.changes(false).unlimited(LEAST_FOR_COST, seed);
    Some(change(&paired, interval, p, real(&[p])[0]))
}

fn change(paired: &Paired, change: Option<Estimate>, p: f64, real: bool) -> Change {
    let [old, new] = paired.means();
    // One extreme run can look unlikely and still say little about the mean.
    let clear = change.is_some_and(|c| c.low > 0.0 || c.high < 0.0);
    Change {
        tasks: paired.tasks().len(),
        old,
        new,
        change,
        p,
        real: real && clear,
    }
}

/// The features of the runs that acted, on the tasks that both versions have such runs of.
struct Measured<'a> {
    runs: crate::runs::Pair<'a>,
    shared: Shared<'a>,
    /// The measures that all of these runs have, by cutoff.
    used: Vec<Vec<usize>>,
}

impl<'a> Measured<'a> {
    fn new(tasks: &Tasks<'a>, measures: &[Measure]) -> Self {
        let mut runs = [BTreeMap::new(), BTreeMap::new()];
        let mut shared = Vec::new();
        for (task, both) in tasks {
            let acted = both.runs.each_ref().map(|runs| {
                let acted = runs.iter().filter(|run| acted(run));
                acted.copied().collect::<Vec<&Run>>()
            });
            if acted.iter().any(Vec::is_empty) {
                continue;
            }
            shared.push((*task, both.group));
            for (of, acted) in runs.iter_mut().zip(acted) {
                of.insert(*task, acted);
            }
        }
        let shared = Shared::of(shared);
        let used = shared.measures(std::slice::from_ref(&runs), measures);
        Self { runs, shared, used }
    }

    /// The most common kinds of action.
    fn kinds(&self) -> Vec<&'a str> {
        let mut runs: BTreeMap<&str, usize> = BTreeMap::new();
        for run in self.runs.iter().flat_map(|runs| runs.values().flatten()) {
            for kind in run.actions.keys() {
                *runs.entry(kind).or_default() += 1;
            }
        }
        let mut kinds: Vec<&str> = runs.keys().copied().collect();
        kinds.sort_by_key(|kind| std::cmp::Reverse(runs[kind]));
        kinds.truncate(MOST_KINDS);
        kinds
    }

    fn rows(&self, row: impl Fn(&Run) -> Row) -> Vec<Rows> {
        let rows = |runs: &Vec<&Run>| runs.iter().map(|run| row(run)).collect();
        let tasks = self.shared.tasks.iter().map(|(task, group)| Rows {
            group: *group,
            runs: self.runs.each_ref().map(|runs| rows(&runs[task])),
        });
        tasks.collect()
    }

    /// Everything that was measured in all of the runs.
    fn features<'r>(&'r self, run: &'r Run) -> impl Iterator<Item = f64> + 'r {
        let used = self.used.iter().flatten();
        used.filter_map(|&measure| run.features[measure].as_ref())
            .flatten()
            .copied()
    }

    fn told_apart(
        &self,
        measures: &[Measure],
        effort: Effort,
        seed: u64,
        work: &Parts,
    ) -> Vec<ToldApart> {
        if self.shared.groups() < MIN_TASKS || self.used.is_empty() {
            return Vec::new();
        }
        let sides = [self.shared.side(&self.runs, &self.used, work)];
        let mut rates = Resampled::new(&sides, self.shared.groups(), seed, effort, work);
        rates.resample(effort.resamples);
        let at = |(i, views): (usize, &Vec<usize>)| ToldApart {
            cutoff: measures[views[0]].cutoff,
            rate: rates.estimate(i, |r| r[0][0]),
        };
        self.used.iter().enumerate().map(at).collect()
    }
}
