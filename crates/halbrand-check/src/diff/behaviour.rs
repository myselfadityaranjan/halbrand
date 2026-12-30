//! Whether two versions act differently, how strongly, and in which actions.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;

use serde::Serialize;

use super::flips::{chances, Test};
use super::tasks::{Paired, Tasks};
use crate::check::{Effort, Resampled, MIN_TASKS, NOTABLE};
use crate::estimate::{real, Estimate};
use crate::runs::{Measure, Run, Shared};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Different,
    /// Two runs are told apart less than 60% of the time, and no difference was found.
    Alike,
    Unclear,
}

/// A number per run in both versions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Change {
    /// Tasks where it is known for both.
    pub tasks: usize,
    pub old: f64,
    pub new: f64,
    /// New minus old, with a 95% interval. None if there are too few tasks for one.
    pub change: Option<Estimate>,
    /// The chance of such a change if the versions are alike.
    pub p: f64,
    /// Whether chance does not explain it, allowing for all tests of the same question.
    pub real: bool,
}

/// How often a classifier says which of two runs is from the new version.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ToldApart {
    /// How much of each run it saw.
    pub cutoff: i64,
    pub rate: Estimate,
}

/// How the versions act on tasks where both have runs that ended normally with recorded actions.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Behaviour {
    pub verdict: Verdict,
    pub tasks: usize,
    pub groups: usize,
    /// The chance of differences like these in everything that was measured, if the versions are
    /// alike.
    pub p: f64,
    /// Empty if there are fewer than 10 groups of related tasks to learn from.
    pub told_apart: Vec<ToldApart>,
    /// All actions of a run.
    pub length: Change,
    /// Each kind of action.
    pub actions: BTreeMap<String, Change>,
}

fn acted(run: &Run) -> bool {
    run.completed && !run.actions.is_empty()
}

pub fn behaviour(
    tasks: &Tasks,
    measures: &[Measure],
    effort: Effort,
    seed: u64,
) -> Option<Behaviour> {
    let count =
        |of: &dyn Fn(&Run) -> u64| Paired::new(tasks, |run| acted(run).then(|| of(run) as f64));
    let length = count(&|run| run.actions.values().sum());
    if length.is_empty() {
        return None;
    }
    let measured = Measured::new(tasks, measures);
    let kinds = measured.kinds();
    let of_kind = |kind: &&String| count(&|run| run.actions.get(*kind).copied().unwrap_or(0));
    let mut counts = vec![length];
    counts.extend(kinds.iter().map(of_kind));

    let mut tests: Vec<Test> = counts.iter().map(|paired| vec![column(paired)]).collect();
    tests.push(measured.columns(tasks));
    let p = chances(&tests, measured.shared.groups, seed);
    let found = real(&p);
    let judged = counts.iter().zip(&p).zip(&found);
    let mut changes = judged.map(|((paired, p), real)| change(paired, *p, *real));
    let length = changes.next()?;
    let actions: BTreeMap<String, Change> = kinds.into_iter().cloned().zip(changes).collect();

    let told_apart = measured.told_apart(measures, effort, seed);
    let alike = |t: &ToldApart| t.rate.high < 0.5 + NOTABLE;
    let overall = found[found.len() - 1];
    let verdict = if overall || length.real || actions.values().any(|change| change.real) {
        Verdict::Different
    } else if !told_apart.is_empty() && told_apart.iter().all(alike) {
        Verdict::Alike
    } else {
        Verdict::Unclear
    };
    Some(Behaviour {
        verdict,
        tasks: measured.shared.tasks.len(),
        groups: measured.shared.groups,
        p: p[p.len() - 1],
        told_apart,
        length,
        actions,
    })
}

/// What each run cost, on the tasks where that is known for both versions.
pub fn cost(tasks: &Tasks, seed: u64) -> Option<Change> {
    let paired = Paired::new(tasks, |run| run.cost_usd);
    if paired.is_empty() {
        return None;
    }
    let p = chances(&[vec![column(&paired)]], paired.groups().len(), seed)[0];
    Some(change(&paired, p, real(&[p])[0]))
}

fn change(paired: &Paired, p: f64, real: bool) -> Change {
    let [old, new] = paired.means();
    let change = paired.changes().unlimited();
    // One extreme run can look unlikely and still say little about the mean.
    let clear = change.is_none_or(|c| c.low > 0.0 || c.high < 0.0);
    Change {
        tasks: paired.tasks().len(),
        old,
        new,
        change,
        p,
        real: real && clear,
    }
}

fn column(paired: &Paired) -> Vec<f64> {
    paired.groups().iter().map(|group| group.change).collect()
}

/// The features of the runs that acted, on the tasks that both versions have such runs of.
struct Measured<'a> {
    runs: [crate::runs::Tasks<'a>; 2],
    shared: Shared<'a>,
    /// The measures that all of these runs have, by cutoff.
    used: Vec<Vec<usize>>,
}

impl<'a> Measured<'a> {
    fn new(tasks: &Tasks<'a>, measures: &[Measure]) -> Self {
        let mut runs = [BTreeMap::new(), BTreeMap::new()];
        let mut numbers = BTreeMap::new();
        let mut shared = Vec::new();
        for (task, both) in tasks {
            let acted = both.runs.each_ref().map(|runs| {
                let acted = runs.iter().filter(|run| acted(run));
                acted.copied().collect::<Vec<&Run>>()
            });
            if acted.iter().any(Vec::is_empty) {
                continue;
            }
            let next = numbers.len();
            shared.push((*task, *numbers.entry(both.group).or_insert(next)));
            for (of, acted) in runs.iter_mut().zip(acted) {
                of.insert(*task, acted);
            }
        }
        let shared = Shared {
            tasks: shared,
            groups: numbers.len(),
        };
        let used = shared.measures(&[runs.each_ref()], measures);
        Self { runs, shared, used }
    }

    fn kinds(&self) -> BTreeSet<&'a String> {
        let runs = self.runs.iter().flat_map(|runs| runs.values().flatten());
        runs.flat_map(|run| run.actions.keys()).collect()
    }

    /// The change of every feature.
    fn columns(&self, tasks: &Tasks) -> Test {
        let first = |m: usize| {
            self.runs[0]
                .values()
                .flatten()
                .find_map(|r| r.features[m].as_ref())
        };
        let width = |m: usize| first(m).map_or(0, Vec::len);
        let used = self.used.iter().flatten();
        let features = used.flat_map(|&m| (0..width(m)).map(move |i| (m, i)));
        let change = |(m, i): (usize, usize)| {
            let value = |run: &Run| acted(run).then_some(run.features[m].as_ref()?[i]);
            column(&Paired::new(tasks, value))
        };
        features.map(change).collect()
    }

    fn told_apart(&self, measures: &[Measure], effort: Effort, seed: u64) -> Vec<ToldApart> {
        if self.shared.groups < MIN_TASKS || self.used.is_empty() {
            return Vec::new();
        }
        let side = self.shared.side(self.runs.each_ref(), &self.used);
        let never = AtomicBool::new(false);
        let rates = Resampled::new(&[side], self.shared.groups, seed, effort, &never);
        let at = |(i, views): (usize, &Vec<usize>)| ToldApart {
            cutoff: measures[views[0]].cutoff,
            rate: rates.estimate(i, |r| r[0][0]),
        };
        self.used.iter().enumerate().map(at).collect()
    }
}
