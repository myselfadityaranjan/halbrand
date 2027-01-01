//! How likely a change is if nothing changed on average.
//!
//! Two tests must agree, because each of them is fooled by something that the other one sees:
//!
//! 1. If the versions are alike, any run of a task could as well have come from the other version. So
//!    the runs of each task are dealt out again, as many to each version as it had. This is right for
//!    any number of runs, but not if repeats are copies of each other or if a change goes one way in
//!    some groups and the other way in others.
//! 2. Then any group of related tasks could as well have changed the other way round. So the changes
//!    of whole groups are turned around. This is right for alike repeats and for alike tasks in a
//!    group, but not if one version has many runs, the other has one, and a few runs stand out.
//!
//! Both are done many times over, and the question is how often the total change gets as large as the
//! real one. With few groups, the second test goes through all ways to turn them around.

use std::collections::BTreeMap;
use std::ops::Range;

use halbrand_math::Rng;
use rayon::prelude::*;

use super::halves::Halves;
use super::tasks::without_rounding;
use crate::watch::Parts;

/// How often runs are dealt out. The first time stands for the real runs.
const DEALS: u64 = 5000;
/// So many times are one part of the work.
const PER_PART: u64 = 25;
/// How many parts of the work one call of [`chances`] is at most: the runs are dealt out, and then
/// the groups are turned around.
pub const PARTS: usize = 2 * DEALS.div_ceil(PER_PART) as usize;

/// What was counted in one run. Every run has the same columns.
pub type Row = Vec<f64>;

/// The runs of one task by the old and by the new version.
#[derive(Debug, Clone)]
pub struct Rows {
    /// Related tasks have the same.
    pub group: usize,
    pub runs: [Vec<Row>; 2],
}

/// The chance of changes as large as the real ones if nothing changed on average.
#[derive(Debug, Clone, PartialEq)]
pub struct Chances {
    /// For each of the first columns, how often any one of them changes as much. This allows for
    /// their number.
    pub each: Vec<f64>,
    /// How often the other columns change as much, all taken together.
    pub together: f64,
}

/// The larger chance of the two tests. The first `each` columns are judged one by one. The result
/// means nothing if the work was stopped.
pub fn chances(tasks: &[Rows], each: usize, seed: u64, work: &Parts) -> Chances {
    let table = Table::new(tasks);
    let groups = Groups::new(&table, tasks);
    let dealt = share_as_large(DEALS, |deal| table.dealt(deal, seed), each, work);
    let halves = Halves::new(groups.changes.len(), seed);
    let turned = share_as_large(
        halves.count(),
        |n| groups.turned(halves.half(n)),
        each,
        work,
    );
    let both = dealt.each.iter().zip(&turned.each);
    Chances {
        each: both.map(|(a, b)| a.max(*b)).collect(),
        together: dealt.together.max(turned.together),
    }
}

/// How often changes are as large as the real ones, which are those with the number 0.
fn share_as_large(
    count: u64,
    changes: impl Fn(u64) -> Vec<f64> + Sync,
    each: usize,
    work: &Parts,
) -> Chances {
    let sizes = |number: u64| -> (Vec<f64>, f64) {
        let changes = changes(number);
        let mut sizes: Vec<f64> = changes.iter().map(|change| change * change).collect();
        let rest = sizes.split_off(each.min(sizes.len()));
        (sizes, rest.iter().sum())
    };
    let (real, real_rest) = sizes(0);
    // The same sum can differ in its last digits if it is added up in another order. A usual size
    // is 1.
    let reached = |size: f64, real: f64| u64::from(size >= real - 1e-9 * (1.0 + real));
    let counted = (0..count).into_par_iter().map(|number| {
        if work.is_stopped() {
            return vec![0; real.len() + 1];
        }
        if number.is_multiple_of(PER_PART) {
            work.one_done();
        }
        let (sizes, rest) = sizes(number);
        let largest = sizes.into_iter().fold(0.0, f64::max);
        let each = real.iter().map(|real| reached(largest, *real));
        each.chain([reached(rest, real_rest)]).collect::<Vec<u64>>()
    });
    let sum = |a: Vec<u64>, b: Vec<u64>| a.iter().zip(&b).map(|(a, b)| a + b).collect();
    let counts = counted.reduce(|| vec![0; real.len() + 1], sum);
    let mut each: Vec<f64> = counts.iter().map(|n| *n as f64 / count as f64).collect();
    let together = each.pop().unwrap_or(1.0);
    Chances { each, together }
}

/// The runs of all tasks, one after the other, in numbers that add up to the change of a task: it
/// is the sum over the runs of the version that has fewer of them.
struct Table {
    width: usize,
    values: Vec<f64>,
    tasks: Vec<Task>,
}

struct Task {
    /// The runs of the version with fewer of them come first.
    runs: Range<usize>,
    fewer: usize,
}

impl Table {
    /// Columns are scaled by how much they change by chance, so that no action counts more because
    /// it is common.
    fn new(tasks: &[Rows]) -> Self {
        let runs = || tasks.iter().flat_map(|task| &task.runs);
        let width = runs().flatten().next().map_or(0, Vec::len);
        let mut values = Vec::new();
        let mut spread = vec![0.0; width];
        let mut blocks = Vec::new();
        let mut first = 0;
        for [old, new] in tasks.iter().map(|task| &task.runs) {
            let (fewer, more, sign) = match new.len() <= old.len() {
                true => (new, old, 1.0),
                false => (old, new, -1.0),
            };
            let runs: Vec<&Row> = fewer.iter().chain(more).collect();
            let n = runs.len() as f64;
            let shares = 1.0 / fewer.len() as f64 + 1.0 / more.len() as f64;
            let center = |column: usize| {
                let numbers = || runs.iter().map(|run| run[column]);
                let largest = numbers().fold(0.0, |a: f64, b| a.max(b.abs()));
                (numbers().sum::<f64>() / n, largest)
            };
            let centers: Vec<(f64, f64)> = (0..width).map(center).collect();
            for run in &runs {
                for ((value, (mean, largest)), spread) in run.iter().zip(&centers).zip(&mut spread)
                {
                    let value = without_rounding(value - mean, *largest);
                    *spread += value * value * shares / (n - 1.0);
                    values.push(sign * shares * value);
                }
            }
            blocks.push(Task {
                runs: first..first + runs.len(),
                fewer: fewer.len(),
            });
            first += runs.len();
        }
        for row in values.chunks_exact_mut(width.max(1)) {
            for (value, spread) in row.iter_mut().zip(&spread) {
                *value = if *spread > 0.0 {
                    *value / spread.sqrt()
                } else {
                    0.0
                };
            }
        }
        Self {
            width,
            values,
            tasks: blocks,
        }
    }

    fn add(&self, run: usize, totals: &mut [f64]) {
        let row = &self.values[run * self.width..][..self.width];
        add(row, 1.0, totals);
    }

    /// Adds the change of each column in one task as it is.
    fn add_change(&self, task: &Task, totals: &mut [f64]) {
        let fewer = task.runs.clone().take(task.fewer);
        fewer.for_each(|run| self.add(run, totals));
    }

    /// The change of each column in all tasks after the runs of each task were dealt out again, or
    /// the real one for deal 0.
    fn dealt(&self, deal: u64, seed: u64) -> Vec<f64> {
        let mut totals = vec![0.0; self.width];
        if deal == 0 {
            let tasks = self.tasks.iter();
            tasks.for_each(|task| self.add_change(task, &mut totals));
            return totals;
        }
        let mut rng = Rng::new(seed, deal);
        let mut runs = Vec::new();
        for task in &self.tasks {
            runs.clear();
            runs.extend(task.runs.clone());
            for i in 0..task.fewer {
                let drawn = i + rng.below(runs.len() - i);
                runs.swap(i, drawn);
                self.add(runs[i], &mut totals);
            }
        }
        totals
    }
}

/// The change of every group of related tasks.
struct Groups {
    width: usize,
    changes: Vec<Vec<f64>>,
}

impl Groups {
    /// Columns are scaled by how much they change over all groups. So a small change stands out if
    /// it is the same in every group, and a large one in a single group does not.
    fn new(table: &Table, tasks: &[Rows]) -> Self {
        let width = table.width;
        let mut groups: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
        for (task, rows) in table.tasks.iter().zip(tasks) {
            let group = groups.entry(rows.group);
            table.add_change(task, group.or_insert_with(|| vec![0.0; width]));
        }
        let mut changes: Vec<Vec<f64>> = groups.into_values().collect();
        for column in 0..width {
            let mut values: Vec<&mut f64> = changes.iter_mut().map(|g| &mut g[column]).collect();
            // A usual change of all groups together is 1.
            values
                .iter_mut()
                .for_each(|v| **v = without_rounding(**v, 1.0));
            let size = values.iter().map(|v| v.powi(2)).sum::<f64>().sqrt();
            if size > 0.0 {
                values.into_iter().for_each(|v| *v /= size);
            }
        }
        Self { width, changes }
    }

    /// The change of each column after those of one half of the groups were turned around.
    fn turned(&self, half: impl Iterator<Item = bool>) -> Vec<f64> {
        let mut totals = vec![0.0; self.width];
        for (group, turned) in self.changes.iter().zip(half) {
            add(group, if turned { -1.0 } else { 1.0 }, &mut totals);
        }
        totals
    }
}

fn add(values: &[f64], times: f64, totals: &mut [f64]) {
    let both = totals.iter_mut().zip(values);
    both.for_each(|(total, value)| *total += times * value);
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use proptest::prelude::*;

    use super::*;
    use crate::watch::{unwatched, Watch, Work};

    fn likely(tasks: &[Rows], each: usize, seed: u64) -> Chances {
        unwatched(|watch| chances(tasks, each, seed, &Work::new(watch, PARTS).parts(PARTS)))
    }

    fn all_shares(count: u64, changes: impl Fn(u64) -> Vec<f64> + Sync, each: usize) -> Chances {
        unwatched(|watch| {
            share_as_large(count, changes, each, &Work::new(watch, PARTS).parts(PARTS))
        })
    }

    /// Tasks with one column, from the runs of the old and the new version.
    fn tasks(runs: &[(&[f64], &[f64])]) -> Vec<Rows> {
        let rows = |values: &[f64]| values.iter().map(|v| vec![*v]).collect();
        let unrelated = runs.iter().enumerate().map(|(group, (old, new))| Rows {
            group,
            runs: [rows(old), rows(new)],
        });
        unrelated.collect()
    }

    /// The same in groups of a few tasks each.
    fn in_groups(mut tasks: Vec<Rows>, size: usize) -> Vec<Rows> {
        tasks.iter_mut().for_each(|task| task.group /= size);
        tasks
    }

    /// The chance of a change in the only column, judged alone or together with no other.
    fn chance(tasks: &[Rows], each: usize) -> f64 {
        let found = likely(tasks, each, 0);
        found.each.first().copied().unwrap_or(found.together)
    }

    /// The chances if only the changes of groups are turned around.
    fn turned(tasks: &[Rows], each: usize) -> Chances {
        let groups = Groups::new(&Table::new(tasks), tasks);
        let halves = Halves::new(groups.changes.len(), 0);
        all_shares(halves.count(), |n| groups.turned(halves.half(n)), each)
    }

    #[test]
    fn ten_changes_in_one_direction_come_up_twice_in_1024() {
        let mut runs = [(&[0.0][..], &[1.0][..]); 10];
        let p = likely(&tasks(&runs), 1, 0).each[0];
        assert!((p - 2.0 / 1024.0).abs() < 0.002, "{p}");
        runs[3] = (&[1.0], &[0.0]);
        let p = likely(&tasks(&runs), 1, 0).each[0];
        assert!((p - 22.0 / 1024.0).abs() < 0.008, "{p}");
    }

    #[test]
    fn one_new_run_that_differs_from_many_old_ones_is_no_surprise() {
        // On each of 8 tasks, the old runs are 0, 1, 0 and 1, and the new one is 1: a change of 0.5.
        // If the runs are dealt out again, the new one is 1 in 3 of 5 cases, and otherwise the
        // change is -0.75. So the total gets as large with 0, 7 or 8 such tasks.
        let runs = [(&[0.0, 1.0, 0.0, 1.0][..], &[1.0][..]); 8];
        let exact = 0.6_f64.powi(8) + 8.0 * 0.6 * 0.4_f64.powi(7) + 0.4_f64.powi(8);
        for each in [0, 1] {
            let p = chance(&tasks(&runs), each);
            assert!((p - exact).abs() < 0.008, "{p} instead of {exact}");
        }
    }

    #[test]
    fn repeats_that_are_copies_are_no_more_evidence_than_one_run() {
        // 7 of 8 tasks go up: 2 (1 + 8) of 256 ways to turn them around get as far.
        let mut runs = [(&[0.0; 5][..], &[1.0; 5][..]); 8];
        runs[2] = (&[1.0; 5], &[0.0; 5]);
        for each in [0, 1] {
            let p = chance(&tasks(&runs), each);
            assert!((p - 18.0 / 256.0).abs() < 0.02, "{p}");
        }
    }

    #[test]
    fn tasks_that_change_together_are_one_change() {
        // 40 tasks go up. In 8 groups, 2 of 256 ways to turn them around get as far, and in one group
        // both do.
        let up = tasks(&[(&[0.0][..], &[1.0][..]); 40]);
        let p = |size| likely(&in_groups(up.clone(), size), 1, 0).each[0];
        assert!(p(1) < 0.001);
        assert!((p(5) - 2.0 / 256.0).abs() < 0.006, "{}", p(5));
        assert_eq!(p(40), 1.0);
    }

    #[test]
    fn no_change_at_all_is_certain_to_come_up() {
        let run: (&[f64], &[f64]) = (&[0.1, 0.1, 0.1], &[0.1, 0.1]);
        let same = tasks(&[run; 8]);
        let certain = |each| Chances {
            each: vec![1.0; each],
            together: 1.0,
        };
        assert_eq!(likely(&same, 1, 0), certain(1));
        assert_eq!(likely(&same, 0, 0), certain(0));
        // 0.1 + 0.2 is not 0.3.
        let run: (&[f64], &[f64]) = (&[0.1 + 0.2], &[0.3]);
        assert_eq!(likely(&tasks(&[run; 12]), 1, 0), certain(1));
        assert_eq!(likely(&[], 0, 0), certain(0));
    }

    #[test]
    fn no_runs_are_dealt_out_after_a_stop() {
        let run: (&[f64], &[f64]) = (&[0.1], &[0.1]);
        let same = tasks(&[run; 8]);
        // Each time that runs are dealt out here, the change is as large as the real one.
        assert_eq!(likely(&same, 1, 0).each, [1.0]);
        let watch = Watch {
            stop: &AtomicBool::new(true),
            progress: &|_| (),
        };
        let stopped = chances(&same, 1, 0, &Work::new(watch, PARTS).parts(PARTS));
        assert_eq!(stopped.each, [0.0]);
    }

    #[test]
    fn changes_that_cancel_out_are_no_change() {
        // 0.5 - 4.5 + 2 + 2 is 0, whatever its last digits are.
        let runs: [(&[f64], &[f64]); 4] = [
            (&[0.0, 0.0], &[-1.0, 2.0]),
            (&[2.0, 1.0], &[-3.0]),
            (&[-1.0, 3.0], &[3.0]),
            (&[-1.0], &[1.0]),
        ];
        assert_eq!(likely(&tasks(&runs), 1, 0).each, [1.0]);
    }

    #[test]
    fn a_common_action_does_not_drown_a_rare_one() {
        let task = |group: usize| {
            let common = if group.is_multiple_of(2) {
                500.0
            } else {
                -500.0
            };
            let runs = [vec![vec![0.0, 0.0]], vec![vec![common, 0.1]]];
            Rows { group, runs }
        };
        let found = likely(&(0..20).map(task).collect::<Vec<_>>(), 0, 0);
        assert!(found.together < 0.001, "{found:?}");
    }

    #[test]
    fn a_change_of_whole_groups_does_not_drown_a_small_one_in_every_group() {
        // In each of 10 groups, 6 tasks do more of the second action and 4 do less. The first one
        // goes up or down in whole groups. Each reaches as much as the second one in 2 of 1024 ways.
        let task = |t: usize| {
            let up = |yes: bool| if yes { 1.0 } else { -1.0 };
            let new = vec![up((t / 10).is_multiple_of(2)), up(t % 10 < 6)];
            let runs = [vec![vec![0.0, 0.0]], vec![new]];
            Rows {
                group: t / 10,
                runs,
            }
        };
        let p = turned(&(0..100).map(task).collect::<Vec<_>>(), 2).each[1];
        assert!((p - 4.0 / 1024.0).abs() < 0.004, "{p}");
    }

    #[test]
    fn groups_whose_tasks_cancel_out_have_not_changed() {
        // 0.1 + 0.2 - 0.3 is not quite 0, and it is the same in each of 12 groups.
        let group: [(&[f64], &[f64]); 3] = [(&[0.0], &[0.1]), (&[0.0], &[0.2]), (&[0.3], &[0.0])];
        let tasks = in_groups(tasks(&[group; 12].concat()), 3);
        assert_eq!(turned(&tasks, 1).each, [1.0]);
    }

    #[test]
    fn many_columns_are_allowed_for() {
        // The same column a hundred times is one question. A hundred different ones are many.
        let values = |same: bool| {
            let mut rng = halbrand_math::Rng::new(3, 0);
            let mut task = |group: usize| {
                let change = |c: usize| match (c, same) {
                    (0, _) | (_, true) => f64::from(group < 11),
                    _ => rng.below(2) as f64,
                };
                let new: Row = (0..100).map(change).collect();
                let runs = [vec![vec![0.5; 100]], vec![new]];
                Rows { group, runs }
            };
            likely(&(0..12).map(&mut task).collect::<Vec<_>>(), 100, 0).each[0]
        };
        // 11 of 12 in one direction: 26 of 4096.
        assert!((values(true) - 26.0 / 4096.0).abs() < 0.005);
        assert!(values(false) > 0.2);
    }

    /// The chance over every way to deal out the runs, one after the other.
    fn exact(tasks: &[(Vec<i8>, Vec<i8>)]) -> f64 {
        let mean =
            |values: &[i8]| values.iter().map(|v| f64::from(*v)).sum::<f64>() / values.len() as f64;
        // The change of a task for each choice of the runs that are called new.
        let ways = |(old, new): &(Vec<i8>, Vec<i8>)| -> Vec<f64> {
            let all: Vec<i8> = old.iter().chain(new).copied().collect();
            let choices = (0u32..1 << all.len()).filter(|c| c.count_ones() as usize == new.len());
            let change = |choice: u32| {
                let part = |of: u32| -> Vec<i8> {
                    let chosen = all
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| choice >> i & 1 == of);
                    chosen.map(|(_, value)| *value).collect()
                };
                mean(&part(1)) - mean(&part(0))
            };
            choices.map(change).collect()
        };
        let real: f64 = tasks.iter().map(|(old, new)| mean(new) - mean(old)).sum();
        let mut totals = vec![0.0];
        for task in tasks {
            let ways = ways(task);
            totals = totals
                .iter()
                .flat_map(|sum| ways.iter().map(move |way| sum + way))
                .collect();
        }
        let reached = totals
            .iter()
            .filter(|total| total.abs() >= real.abs() - 1e-9);
        reached.count() as f64 / totals.len() as f64
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(40))]
        #[test]
        fn the_chance_is_that_over_all_ways_to_deal_out_the_runs(
            tasks in prop::collection::vec(
                (prop::collection::vec(-3i8..4, 1..4), prop::collection::vec(-3i8..4, 1..3)), 1..6,
            ),
            seed: u64,
        ) {
            let rows = |values: &[i8]| values.iter().map(|v| vec![f64::from(*v)]).collect();
            let rows = |(group, (old, new)): (usize, &(Vec<i8>, Vec<i8>))| Rows {
                group,
                runs: [rows(old), rows(new)],
            };
            let table = Table::new(&tasks.iter().enumerate().map(rows).collect::<Vec<_>>());
            let exact = exact(&tasks);
            let found = |each| all_shares(DEALS, |deal| table.dealt(deal, seed), each);
            // Five standard errors of the share among 5000 deals.
            prop_assert!((found(1).each[0] - exact).abs() < 0.036);
            prop_assert!((found(0).together - exact).abs() < 0.036);
        }

        #[test]
        fn the_chance_is_that_over_all_ways_to_turn_groups_around(
            changes in prop::collection::vec((0usize..5, -3i8..4), 1..12),
        ) {
            let rows = |(group, change): &(usize, i8)| Rows {
                group: *group,
                runs: [vec![vec![0.0]], vec![vec![f64::from(*change)]]],
            };
            let mut sums = [0i32; 5];
            changes.iter().for_each(|(group, change)| sums[*group] += i32::from(*change));
            let real: i32 = sums.iter().sum();
            let total = |signs: u32| -> i32 {
                let signed = sums.iter().enumerate();
                signed.map(|(g, sum)| if signs >> g & 1 == 1 { *sum } else { -sum }).sum()
            };
            let reached = (0u32..32).filter(|signs| total(*signs).abs() >= real.abs()).count();
            let rows: Vec<Rows> = changes.iter().map(rows).collect();
            let exact = reached as f64 / 32.0;
            prop_assert_eq!(turned(&rows, 1).each[0], exact);
            prop_assert_eq!(turned(&rows, 0).together, exact);
        }
    }
}
