//! The runs of both versions side by side, task by task.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use super::change::{Changes, Group};
use crate::runs::Run;

/// All runs of one task: those of the old version, then those of the new one.
#[derive(Debug, Default)]
pub struct Both<'a> {
    pub group: usize,
    /// All runs of a task are in the same one.
    pub harness: &'a str,
    /// The runs that can be compared.
    pub runs: [Vec<&'a Run>; 2],
    /// How many other runs there are, in other versions of the harness.
    pub other_harness: [usize; 2],
}

impl Both<'_> {
    /// How many runs of the task a version has.
    pub fn ran(&self, version: usize) -> usize {
        self.runs[version].len() + self.other_harness[version]
    }

    /// Keeps the runs in one version of the harness: the one with the most runs of both sides. If
    /// there is none, no run of this task can be compared.
    fn keep_one_harness(&mut self) {
        let mut ran: BTreeMap<Option<&str>, [usize; 2]> = BTreeMap::new();
        for (v, runs) in self.runs.iter().enumerate() {
            for run in runs {
                ran.entry(run.harness_version.as_deref()).or_default()[v] += 1;
            }
        }
        let shared = ran.into_iter().filter(|(_, [old, new])| old.min(new) > &0);
        let most = shared.max_by_key(|(_, [old, new])| (*old.min(new), old + new));
        let kept = most.map(|(version, _)| version.map(String::from));
        for (runs, others) in self.runs.iter_mut().zip(&mut self.other_harness) {
            let all = runs.len();
            runs.retain(|run| kept.as_ref() == Some(&run.harness_version));
            *others = all - runs.len();
        }
    }
}

/// Every task that either version ran.
pub type Tasks<'a> = BTreeMap<&'a str, Both<'a>>;

/// The runs of a task are sorted by what they hold, so that a report does not depend on the order in
/// which they were read. Unless `with_harness` says that the harness is part of the change, they are
/// only compared in the same version of it. If a single version of a harness is known, all runs count
/// as runs in that one.
pub fn by_task<'a>(versions: [&'a [Run]; 2], with_harness: bool) -> Tasks<'a> {
    let mut tasks = Tasks::new();
    let mut known: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (v, runs) in versions.into_iter().enumerate() {
        for run in runs {
            let both = tasks.entry(&run.task).or_default();
            both.harness = &run.harness;
            both.runs[v].push(run);
            let known = known.entry(&run.harness).or_default();
            known.extend(run.harness_version.as_deref());
        }
    }
    number_groups(&mut tasks);
    for both in tasks.values_mut() {
        let shared = both.runs.iter().all(|runs| !runs.is_empty());
        if shared && !with_harness && known[both.harness].len() > 1 {
            both.keep_one_harness();
        }
        for runs in &mut both.runs {
            runs.sort_by(|a, b| by_content(a, b));
        }
    }
    tasks
}

/// Runs are equal if nothing that was recorded tells them apart.
pub fn by_content(a: &Run, b: &Run) -> Ordering {
    let vectors = a.features.iter().zip(&b.features);
    let vectors = vectors.map(|(a, b)| {
        by_numbers(
            a.as_deref().unwrap_or_default(),
            b.as_deref().unwrap_or_default(),
        )
    });
    (a.completed.cmp(&b.completed))
        .then_with(|| by_numbers(a.score.as_slice(), b.score.as_slice()))
        .then_with(|| by_numbers(a.cost_usd.as_slice(), b.cost_usd.as_slice()))
        .then_with(|| a.actions.cmp(&b.actions))
        .then_with(|| first(vectors))
}

fn by_numbers(a: &[f64], b: &[f64]) -> Ordering {
    let values = a.iter().zip(b).map(|(a, b)| a.total_cmp(b));
    a.len().cmp(&b.len()).then(first(values))
}

/// The first order that says which one comes first.
fn first(mut orders: impl Iterator<Item = Ordering>) -> Ordering {
    let found = orders.find(|order| order.is_ne());
    found.unwrap_or(Ordering::Equal)
}

/// Tasks are related if any two of their runs name the same group.
fn number_groups(tasks: &mut Tasks) {
    let mut first_with: BTreeMap<&str, usize> = BTreeMap::new();
    // Each task points to an earlier one that it is related to, or to itself.
    let mut parent: Vec<usize> = Vec::new();
    let root = |parent: &[usize], mut i: usize| {
        while parent[i] != i {
            i = parent[i];
        }
        i
    };
    for (i, both) in tasks.values().enumerate() {
        parent.push(i);
        for run in both.runs.iter().flatten() {
            let other = *first_with.entry(&run.group).or_insert(i);
            let (a, b) = (root(&parent, i), root(&parent, other));
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut numbers = BTreeMap::new();
    for (i, both) in tasks.values_mut().enumerate() {
        let next = numbers.len();
        both.group = *numbers.entry(root(&parent, i)).or_insert(next);
    }
}

/// One number for each run, on the tasks where both versions have it.
#[derive(Debug, Clone, Default)]
pub struct Paired<'a>(Vec<Pair<'a>>);

/// What the runs of one task came to, for the old and the new version.
#[derive(Debug, Clone)]
pub struct Pair<'a, T = f64> {
    pub task: &'a str,
    pub group: usize,
    pub values: [Vec<T>; 2],
}

impl<'a> FromIterator<Pair<'a>> for Paired<'a> {
    /// Leaves out tasks that one version has no number for.
    fn from_iter<I: IntoIterator<Item = Pair<'a>>>(pairs: I) -> Self {
        let both = |pair: &Pair| pair.values.iter().all(|v| !v.is_empty());
        Self(pairs.into_iter().filter(both).collect())
    }
}

impl<'a> Paired<'a> {
    pub fn new(tasks: &Tasks<'a>, number: impl Fn(&Run) -> Option<f64>) -> Self {
        let pairs = tasks.iter().map(|(task, both)| Pair {
            task,
            group: both.group,
            values: both.runs.each_ref().map(|runs| {
                let known = runs.iter().filter_map(|run| number(run));
                known.collect()
            }),
        });
        pairs.collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn tasks(&self) -> &[Pair<'a>] {
        &self.0
    }

    /// Whether each version has one run of each task.
    pub fn single_runs(&self) -> bool {
        let single = |pair: &Pair| pair.values.iter().all(|v| v.len() == 1);
        self.0.iter().all(single)
    }

    /// The mean of each version. A task counts once, however many runs it has.
    pub fn means(&self) -> [f64; 2] {
        let sum = |v: usize| self.0.iter().map(|pair| mean(&pair.values[v])).sum::<f64>();
        [0, 1].map(|v| sum(v) / self.0.len() as f64)
    }

    pub fn groups(&self) -> Vec<Group> {
        let mut groups: BTreeMap<usize, (Group, f64)> = BTreeMap::new();
        for pair in &self.0 {
            let (group, size) = groups.entry(pair.group).or_default();
            group.tasks += 1.0;
            group.change += pair.change();
            *size += pair.change().abs();
        }
        let whole = |(group, size): (Group, f64)| Group {
            change: without_rounding(group.change, size),
            ..group
        };
        groups.into_values().map(whole).collect()
    }

    /// `yes_no` says that every number is 0 or 1.
    pub fn changes(&self, yes_no: bool) -> Changes {
        Changes::new(self.groups(), yes_no && self.single_runs())
    }
}

impl Pair<'_> {
    /// The means of the old and the new version.
    pub fn means(&self) -> [f64; 2] {
        self.values.each_ref().map(|values| mean(values))
    }

    pub fn change(&self) -> f64 {
        let [old, new] = self.means();
        without_rounding(new - old, old.abs().max(new.abs()))
    }
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

/// The mean of three runs with the same number can differ from that number in its last digits. If
/// that happens on every task, it would look like a change that never fails to appear.
pub fn without_rounding(change: f64, size: f64) -> f64 {
    if change.abs() > 1e-9 * size {
        change
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(task: &str, group: &str, score: f64) -> Run {
        Run {
            task: task.into(),
            group: group.into(),
            score: Some(score),
            ..Run::default()
        }
    }

    #[test]
    fn tasks_are_related_if_either_version_says_so() {
        // a and b share a group in the old version, and b and d in the new one.
        let old = [run("a", "1", 0.0), run("b", "1", 0.0), run("c", "2", 0.0)];
        let new = [run("d", "4", 0.0), run("b", "4", 0.0), run("c", "3", 0.0)];
        let groups: Vec<(&str, usize)> = by_task([&old, &new], false)
            .iter()
            .map(|(task, both)| (*task, both.group))
            .collect();
        assert_eq!(groups, [("a", 0), ("b", 0), ("c", 1), ("d", 0)]);
    }

    #[test]
    fn a_task_counts_once_however_many_runs_it_has() {
        let old = [run("a", "a", 1.0), run("b", "b", 0.0)];
        let new = [
            run("a", "a", 0.0),
            run("a", "a", 0.0),
            run("a", "a", 1.0),
            run("b", "b", 1.0),
            run("only new", "c", 1.0),
        ];
        let tasks = by_task([&old, &new], false);
        let paired = Paired::new(&tasks, |run| run.score);
        let [old, new] = paired.means();
        assert_eq!((old, paired.tasks().len()), (0.5, 2));
        assert!((new - (1.0 / 3.0 + 1.0) / 2.0).abs() < 1e-12);
        let groups = paired.groups();
        assert!((groups[0].change + 2.0 / 3.0).abs() < 1e-12);
        assert_eq!((groups[1].tasks, groups[1].change), (1.0, 1.0));
        assert!(!paired.single_runs());
    }

    #[test]
    fn rounding_is_not_a_change() {
        // 0.1 + 0.1 + 0.1 is not 0.3, and 0.1 + 0.2 - 0.3 is not 0.
        let pair = |task, old: &[f64], new: &[f64]| Pair {
            task,
            group: 0,
            values: [old.to_vec(), new.to_vec()],
        };
        let same = pair("a", &[0.1, 0.1, 0.1], &[0.1, 0.1]);
        assert!(same.means()[0] != same.means()[1] && same.change() == 0.0);
        let even = [
            pair("a", &[0.0], &[0.1]),
            pair("b", &[0.0], &[0.2]),
            pair("c", &[0.3], &[0.0]),
        ];
        let sum: f64 = even.iter().map(Pair::change).sum();
        assert!(sum != 0.0);
        assert_eq!(Paired::from_iter(even).groups()[0].change, 0.0);
        assert_eq!(pair("a", &[1e-12], &[2e-12]).change(), 1e-12);
    }
}
