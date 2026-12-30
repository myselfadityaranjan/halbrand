//! How often two agents' runs of the same task can be told apart, inside a harness and across two.

use std::ops::Range;

use halbrand_math::{Rng, TIE};
use rayon::prelude::*;

use crate::table::{fit, margin, Table};
use crate::watch::Parts;

const FOLDS: usize = 5;
/// Resamples draw their random numbers from this stream on, and divisions from 0 on.
const RESAMPLES: u64 = 0x1_0000_0000;

/// Pairs of runs of the same tasks. Each row holds the first run's features minus the second's.
pub struct Side {
    /// For each number of steps seen, one table per view. Its views decide together.
    cutoffs: Vec<Vec<Table>>,
    /// What a classifier learns from all rows of each table.
    starts: Vec<Vec<Vec<f64>>>,
    rows: Vec<Row>,
}

impl Side {
    pub fn new(cutoffs: Vec<Vec<Table>>, rows: Vec<Row>, work: &Parts) -> Self {
        let weights: Vec<f64> = rows.iter().map(|r| r.fit_weight).collect();
        let start = |t: &Table| {
            let nothing = vec![0.0; t.width()];
            fit(t, &t.scale(&weights), &weights, &nothing, work.stop())
        };
        let starts = cutoffs
            .iter()
            .map(|views| views.iter().map(start).collect());
        Self {
            starts: starts.collect(),
            cutoffs,
            rows,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Row {
    /// The group of related tasks. A group is never split between learning and testing.
    pub group: usize,
    /// A task counts once when learning, however many runs it has.
    pub fit_weight: f64,
    /// A group counts once in the result, however many tasks it has.
    pub score_weight: f64,
}

/// How often a classifier says correctly which run is whose: `[learned in side][tested in side]`.
/// It is always tested on other tasks than it learned from.
pub type Rates<const N: usize> = [[f64; N]; N];

/// One result per number of steps seen, for each of several ways to divide the tasks into parts.
pub fn divided<const N: usize>(
    sides: &[Side; N],
    groups: usize,
    times: usize,
    seed: u64,
    work: &Parts,
) -> Vec<Vec<Rates<N>>> {
    let all = vec![1.0; groups];
    each(0..times, work, |i| {
        rates(sides, &all, &mut Rng::new(seed, i), work)
    })
}

/// Calculates one result for each number.
fn each<const N: usize>(
    numbers: Range<usize>,
    work: &Parts,
    rates: impl Fn(u64) -> Vec<Rates<N>> + Sync,
) -> Vec<Vec<Rates<N>>> {
    let numbers = numbers.into_par_iter().map(|i| {
        let rates = rates(i as u64);
        work.one_done();
        rates
    });
    numbers.collect()
}

/// The same for studies with other tasks: draws groups again and learns anew each time. The number
/// of a study decides which groups it has.
pub fn resampled<const N: usize>(
    sides: &[Side; N],
    groups: usize,
    numbers: Range<usize>,
    seed: u64,
    work: &Parts,
) -> Vec<Vec<Rates<N>>> {
    each(numbers, work, |i| {
        let mut rng = Rng::new(seed, RESAMPLES | i);
        let mut counts = vec![0.0; groups];
        for _ in 0..groups {
            counts[rng.below(groups)] += 1.0;
        }
        rates(sides, &counts, &mut rng, work)
    })
}

/// The result means nothing if the work was stopped.
fn rates<const N: usize>(
    sides: &[Side; N],
    counts: &[f64],
    rng: &mut Rng,
    work: &Parts,
) -> Vec<Rates<N>> {
    let mut drawn: Vec<usize> = (0..counts.len()).filter(|&g| counts[g] > 0.0).collect();
    rng.shuffle(&mut drawn);
    let mut fold = vec![FOLDS; counts.len()];
    for (i, &group) in drawn.iter().enumerate() {
        fold[group] = i % FOLDS;
    }

    let mut right = vec![[[0.0; N]; N]; sides[0].cutoffs.len()];
    for f in 0..FOLDS {
        let learn: [Vec<f64>; N] = std::array::from_fn(|s| {
            let weight = |r: &Row| match fold[r.group] == f {
                true => 0.0,
                false => counts[r.group] * r.fit_weight,
            };
            sides[s].rows.iter().map(weight).collect()
        });
        for (c, at_cutoff) in right.iter_mut().enumerate() {
            if work.is_stopped() {
                return right;
            }
            // Columns are scaled within the side they are used in, so that a harness which
            // stretches all numbers changes nothing.
            let scales: [Vec<Vec<f64>>; N] = std::array::from_fn(|s| {
                let views = sides[s].cutoffs[c].iter();
                views.map(|t| t.scale(&learn[s])).collect()
            });
            let fitted: [Vec<Vec<f64>>; N] = std::array::from_fn(|s| {
                let views = sides[s].cutoffs[c].iter().zip(&scales[s]);
                let views = views.zip(&sides[s].starts[c]);
                let learned =
                    views.map(|((t, scale), start)| fit(t, scale, &learn[s], start, work.stop()));
                learned.collect()
            });
            for (tested, side) in sides.iter().enumerate() {
                let held_out = side.rows.iter().enumerate();
                for (i, row) in held_out.filter(|(_, r)| fold[r.group] == f) {
                    let weight = counts[row.group] * row.score_weight;
                    for (learned, models) in fitted.iter().enumerate() {
                        let views = side.cutoffs[c].iter().zip(&scales[tested]).zip(models);
                        let vote: f64 = views.map(|((t, s), w)| margin(t.row(i), s, w)).sum();
                        at_cutoff[learned][tested] += weight * hit(vote);
                    }
                }
            }
        }
    }
    let total: f64 = counts.iter().sum();
    for value in right.iter_mut().flatten().flatten() {
        *value /= total;
    }
    right
}

/// Whether the first run was named, or half of that in a tie.
fn hit(vote: f64) -> f64 {
    if vote > TIE {
        1.0
    } else if vote < -TIE {
        0.0
    } else {
        0.5
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::watch::{Watch, Work};

    #[test]
    fn rounding_does_not_decide_a_tie() {
        let votes = [1e-3, 1e-9, 0.0, -1e-9, -1e-3];
        assert_eq!(votes.map(hit), [1.0, 0.5, 0.5, 0.5, 0.0]);
    }

    #[test]
    fn nothing_is_learned_once_the_work_is_stopped() {
        let stop = AtomicBool::new(false);
        let watch = Watch {
            stop: &stop,
            progress: &|_| (),
        };
        let work = Work::new(watch, 3);
        let parts = work.parts(3);
        let row = |group| Row {
            group,
            fit_weight: 1.0,
            score_weight: 1.0,
        };
        let side = || {
            let (more, less) = ([1.0, 0.0], [0.0, 1.0]);
            let table = Table::differences(&[&more[..]; 10], &[&less[..]; 10]);
            Side::new(vec![vec![table]], (0..10).map(row).collect(), &parts)
        };
        let told_apart = |side: Side| divided(&[side], 10, 1, 0, &parts)[0][0];
        let learned = side();
        assert_ne!(learned.starts, [[[0.0; 2]]]);
        assert_eq!(told_apart(learned), [[1.0]]);

        let learned = side();
        stop.store(true, Ordering::Relaxed);
        assert_eq!(side().starts, [[[0.0; 2]]]);
        assert_eq!(told_apart(learned), [[0.0]]);
    }
}
