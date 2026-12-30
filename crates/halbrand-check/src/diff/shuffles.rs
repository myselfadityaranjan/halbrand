//! How likely a change is if the versions are alike.
//!
//! If they are, any run of a task could as well have come from the other version. So the runs of
//! each task are dealt out again, many times over, as many to each version as it had, and the
//! question is how often the total change gets as large as the real one. This needs no assumption
//! on how the numbers are spread, and it is right for any number of runs.

use std::ops::Range;

use rayon::prelude::*;

use super::tasks::without_rounding;
use crate::rng::Rng;
use crate::watch::Work;

const SHUFFLES: u64 = 4999;
/// So many shuffles are one part of the work.
const PER_PART: u64 = 25;
/// How many parts of the work one call of [`chances`] is.
pub const PARTS: usize = SHUFFLES.div_ceil(PER_PART) as usize;

/// What was counted in one run. Every run has the same columns.
pub type Row = Vec<f64>;

/// The chance of changes as large as the real ones if the versions are alike.
#[derive(Debug, Clone, PartialEq)]
pub struct Chances {
    /// For each of the first columns, how often any one of them changes as much. This allows for
    /// their number.
    pub each: Vec<f64>,
    /// How often the other columns change as much, all taken together.
    pub together: f64,
}

/// `tasks` holds the runs of the old and of the new version. The first `each` columns are judged one
/// by one. The result means nothing if the work was stopped.
pub fn chances(tasks: &[[Vec<Row>; 2]], each: usize, seed: u64, work: &Work) -> Chances {
    let table = Table::new(tasks);
    let sizes = |changes: Vec<f64>| -> (Vec<f64>, f64) {
        let mut sizes: Vec<f64> = changes.iter().map(|change| change * change).collect();
        let rest = sizes.split_off(each.min(sizes.len()));
        (sizes, rest.iter().sum())
    };
    let (real, real_rest) = sizes(table.real());
    // The same sum can differ in its last digits if it is added up in another order. A usual size
    // is 1.
    let reached = |size: f64, real: f64| u64::from(size >= real - 1e-9 * (1.0 + real));
    let shuffled = (0..SHUFFLES).into_par_iter().map(|i| {
        if work.is_stopped() {
            return vec![0; real.len() + 1];
        }
        if i.is_multiple_of(PER_PART) {
            work.done(1);
        }
        let (sizes, rest) = sizes(table.dealt(&mut Rng::new(seed, i)));
        let largest = sizes.into_iter().fold(0.0, f64::max);
        let each = real.iter().map(|real| reached(largest, *real));
        each.chain([reached(rest, real_rest)]).collect::<Vec<u64>>()
    });
    let add = |a: Vec<u64>, b: Vec<u64>| a.iter().zip(&b).map(|(a, b)| a + b).collect();
    let counts = shuffled.reduce(|| vec![0; real.len() + 1], add);
    let chance = |count: &u64| (count + 1) as f64 / (SHUFFLES + 1) as f64;
    let mut each: Vec<f64> = counts.iter().map(chance).collect();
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
    fn new(tasks: &[[Vec<Row>; 2]]) -> Self {
        let width = tasks.iter().flatten().flatten().next().map_or(0, Vec::len);
        let mut values = Vec::new();
        let mut spread = vec![0.0; width];
        let mut blocks = Vec::new();
        let mut first = 0;
        for [old, new] in tasks {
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
        totals
            .iter_mut()
            .zip(row)
            .for_each(|(total, value)| *total += value);
    }

    /// The change of each column in the runs as they are.
    fn real(&self) -> Vec<f64> {
        let mut totals = vec![0.0; self.width];
        for task in &self.tasks {
            let fewer = task.runs.clone().take(task.fewer);
            fewer.for_each(|run| self.add(run, &mut totals));
        }
        totals
    }

    /// The same after the runs of each task were dealt out again.
    fn dealt(&self, rng: &mut Rng) -> Vec<f64> {
        let mut totals = vec![0.0; self.width];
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use proptest::prelude::*;

    use super::*;
    use crate::rng::Rng;
    use crate::watch::{unwatched, Watch};

    fn likely(tasks: &[[Vec<Row>; 2]], each: usize, seed: u64) -> Chances {
        unwatched(|watch| chances(tasks, each, seed, &Work::new(watch, PARTS)))
    }

    /// Tasks with one column, from the runs of the old and the new version.
    fn tasks(runs: &[(&[f64], &[f64])]) -> Vec<[Vec<Row>; 2]> {
        let rows = |values: &[f64]| values.iter().map(|v| vec![*v]).collect();
        runs.iter()
            .map(|(old, new)| [rows(old), rows(new)])
            .collect()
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
        let p = likely(&tasks(&runs), 1, 0).each[0];
        let exact = 0.6_f64.powi(8) + 8.0 * 0.6 * 0.4_f64.powi(7) + 0.4_f64.powi(8);
        assert!((p - exact).abs() < 0.008, "{p} instead of {exact}");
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
        let stopped = chances(&same, 1, 0, &Work::new(watch, PARTS));
        assert_eq!(stopped.each, [1.0 / 5000.0]);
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
        let task = |t: usize| {
            let common = if t % 2 == 0 { 500.0 } else { -500.0 };
            [vec![vec![0.0, 0.0]], vec![vec![common, 0.1]]]
        };
        let found = likely(&(0..20).map(task).collect::<Vec<_>>(), 0, 0);
        assert!(found.together < 0.001, "{found:?}");
    }

    #[test]
    fn many_columns_are_allowed_for() {
        // The same column a hundred times is one question. A hundred different ones are many.
        let values = |same: bool| {
            let mut rng = Rng::new(3, 0);
            let mut task = |t: usize| {
                let change = |c: usize| match (c, same) {
                    (0, _) | (_, true) => f64::from(t < 11),
                    _ => rng.below(2) as f64,
                };
                let new: Row = (0..100).map(change).collect();
                [vec![vec![0.5; 100]], vec![new]]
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
            let table: Vec<_> = tasks.iter().map(|(old, new)| [rows(old), rows(new)]).collect();
            let exact = exact(&tasks);
            // Five standard errors of the share among 4999 draws.
            prop_assert!((likely(&table, 1, seed).each[0] - exact).abs() < 0.036);
            prop_assert!((likely(&table, 0, seed).together - exact).abs() < 0.036);
        }
    }
}
