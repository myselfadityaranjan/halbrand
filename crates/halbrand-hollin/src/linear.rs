//! Logistic regression for two or more classes, solved to its optimum.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::{HollinError, HollinResult};
use crate::features::check_finite;
use crate::numeric::{largest, Matrix};

/// Stop once no part of the gradient is larger than this. Going on would move the probabilities by
/// a few millionths at most.
const TOLERANCE: f64 = 1e-6;
const MOST_STEPS: usize = 200;

/// One row of weights per class, or a single row for two classes, which then scores the second.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearModel {
    pub(crate) weights: Vec<Vec<f64>>,
    pub(crate) intercepts: Vec<f64>,
}

impl LinearModel {
    /// Fits weights that minimise the log loss plus half their squared size. Intercepts are free.
    ///
    /// `labels` are class numbers below `classes`, and there must be at least two classes. It fails
    /// once `stop` is true.
    pub fn fit(
        x: &Matrix,
        labels: &[usize],
        classes: usize,
        stop: &AtomicBool,
    ) -> HollinResult<Self> {
        let problem = Problem {
            x,
            labels,
            rows: if classes == 2 { 1 } else { classes },
            // With two classes, the score of the first stays at zero.
            fixed: usize::from(classes == 2),
            stop,
        };
        let solution = problem.solve()?;
        let (mut weights, mut intercepts) = (Vec::new(), Vec::new());
        for row in solution.chunks_exact(x.columns() + 1) {
            weights.push(row[..x.columns()].to_vec());
            intercepts.push(row[x.columns()]);
        }
        Ok(Self {
            weights,
            intercepts,
        })
    }

    /// The probability of each class.
    pub fn probabilities(&self, features: &[f64]) -> Vec<f64> {
        let mut shares = self.margins(features);
        softmax(&mut shares);
        shares
    }

    /// The most likely class. The first one wins a tie.
    pub fn predict(&self, features: &[f64]) -> usize {
        largest(&self.margins(features)).map_or(0, |(class, _)| class)
    }

    /// Checks a model that was read from a file.
    pub(crate) fn check(&self, columns: usize, classes: usize) -> HollinResult<()> {
        let rows = if classes == 2 { 1 } else { classes };
        check_finite("intercepts", &self.intercepts, rows)?;
        if self.weights.len() != rows {
            return Err(HollinError::MalformedModel {
                detail: format!("weights has {} rows, expected {rows}", self.weights.len()),
            });
        }
        let mut weights = self.weights.iter();
        weights.try_for_each(|row| check_finite("weights", row, columns))
    }

    fn margins(&self, features: &[f64]) -> Vec<f64> {
        let two_classes = (self.weights.len() == 1).then_some(0.0);
        let rows = self.weights.iter().zip(&self.intercepts);
        two_classes
            .into_iter()
            .chain(rows.map(|(weights, intercept)| dot(weights, features) + intercept))
            .collect()
    }
}

/// Adds up the products of two equally long rows. Eight sums side by side can be computed at once.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    debug_assert_eq!(a.len(), b.len());
    let ((a, a_rest), (b, b_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let rest = a_rest.iter().zip(b_rest);
    let rest: f64 = rest.map(|(x, y)| x * y).sum();
    let mut lanes = [0.0; 8];
    for (a, b) in a.iter().zip(b) {
        for (lane, (x, y)) in lanes.iter_mut().zip(a.iter().zip(b)) {
            *lane += x * y;
        }
    }
    lanes.iter().sum::<f64>() + rest
}

/// Turns margins into shares that add up to one, and returns the log of their total.
fn softmax(margins: &mut [f64]) -> f64 {
    let top = margins.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut total = 0.0;
    for m in margins.iter_mut() {
        *m = (*m - top).exp();
        total += *m;
    }
    for m in margins.iter_mut() {
        *m /= total;
    }
    top + total.ln()
}

/// The unknowns are one block per row: a weight for each column, then the intercept.
struct Problem<'a> {
    x: &'a Matrix,
    labels: &'a [usize],
    rows: usize,
    fixed: usize,
    stop: &'a AtomicBool,
}

impl Problem<'_> {
    /// Newton's method. Each step solves its linear system with conjugate gradients.
    fn solve(&self) -> HollinResult<Vec<f64>> {
        let mut at = vec![0.0; self.rows * (self.x.columns() + 1)];
        let mut here = self.look(&at);
        for _ in 0..MOST_STEPS {
            if self.should_stop() {
                return Err(HollinError::Stopped);
            }
            let size = dot(&here.gradient, &here.gradient).sqrt();
            if here.gradient.iter().all(|g| g.abs() <= TOLERANCE) {
                return Ok(at);
            }
            let step = self.newton_step(&here, size * size.sqrt().min(0.1));
            let slope = dot(&here.gradient, &step);
            // Close to the optimum, the loss changes by less than it can be computed.
            let rounding = 1e-12 * here.loss.abs();
            let mut length = 1.0;
            loop {
                let next: Vec<f64> = at.iter().zip(&step).map(|(a, s)| a + length * s).collect();
                let there = self.look(&next);
                if there.loss <= here.loss + 1e-4 * length * slope + rounding {
                    (at, here) = (next, there);
                    break;
                }
                length *= 0.5;
                if length < 1e-12 {
                    return Err(HollinError::NotSettled);
                }
            }
        }
        Err(HollinError::NotSettled)
    }

    fn should_stop(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Each row's margins for `at`, with the fixed class first if there is one.
    fn margins(&self, at: &[f64], features: &[f64], out: &mut [f64]) {
        let columns = features.len();
        let blocks = at.chunks_exact(columns + 1);
        for (margin, block) in out[self.fixed..].iter_mut().zip(blocks) {
            *margin = dot(&block[..columns], features) + block[columns];
        }
    }

    /// Adds `amounts` times the features to the blocks of `out`.
    fn spread(&self, amounts: &[f64], features: &[f64], out: &mut [f64]) {
        for (amount, block) in amounts[self.fixed..]
            .iter()
            .zip(out.chunks_exact_mut(features.len() + 1))
        {
            for (o, f) in block.iter_mut().zip(features) {
                *o += amount * f;
            }
            block[features.len()] += amount;
        }
    }

    fn look(&self, at: &[f64]) -> Point {
        let classes = self.rows + self.fixed;
        let mut gradient = self.penalty(at);
        let mut loss = 0.5 * dot(&gradient, &gradient);
        let mut shares = vec![0.0; classes * self.labels.len()];
        let trials = self
            .x
            .rows()
            .zip(self.labels)
            .zip(shares.chunks_exact_mut(classes));
        for ((features, &label), shares) in trials {
            self.margins(at, features, shares);
            let own = shares[label];
            loss += softmax(shares) - own;
            shares[label] -= 1.0;
            self.spread(shares, features, &mut gradient);
            shares[label] += 1.0;
        }
        Point {
            loss,
            gradient,
            shares,
        }
    }

    /// The weights without the intercepts, which is also the slope of the penalty.
    fn penalty(&self, at: &[f64]) -> Vec<f64> {
        let mut weights = at.to_vec();
        for block in weights.chunks_exact_mut(self.x.columns() + 1) {
            block[self.x.columns()] = 0.0;
        }
        weights
    }

    /// Curvature of the loss along `direction`.
    fn curvature(&self, here: &Point, direction: &[f64]) -> Vec<f64> {
        let classes = self.rows + self.fixed;
        let mut out = self.penalty(direction);
        let mut change = vec![0.0; classes];
        for (features, shares) in self.x.rows().zip(here.shares.chunks_exact(classes)) {
            change[..self.fixed].fill(0.0);
            self.margins(direction, features, &mut change);
            let average = dot(&change, shares);
            for (c, share) in change.iter_mut().zip(shares) {
                *c = share * (*c - average);
            }
            self.spread(&change, features, &mut out);
        }
        out
    }

    fn newton_step(&self, here: &Point, tolerance: f64) -> Vec<f64> {
        let mut step = vec![0.0; here.gradient.len()];
        let mut residual: Vec<f64> = here.gradient.iter().map(|g| -g).collect();
        let mut direction = residual.clone();
        let mut size = dot(&residual, &residual);
        for _ in 0..10 * step.len() {
            if size.sqrt() <= tolerance || self.should_stop() {
                break;
            }
            let bent = self.curvature(here, &direction);
            let along = size / dot(&direction, &bent);
            if !along.is_finite() || along <= 0.0 {
                break;
            }
            for (s, d) in step.iter_mut().zip(&direction) {
                *s += along * d;
            }
            for (r, b) in residual.iter_mut().zip(&bent) {
                *r -= along * b;
            }
            let next = dot(&residual, &residual);
            for (d, r) in direction.iter_mut().zip(&residual) {
                *d = r + next / size * *d;
            }
            size = next;
        }
        step
    }
}

/// The loss at one place, its slope, and the class probabilities of every trial there.
struct Point {
    loss: f64,
    gradient: Vec<f64>,
    shares: Vec<f64>,
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #[test]
        fn a_product_of_rows_is_the_sum_of_all_products(
            pairs in prop::collection::vec((-1e3..1e3f64, -1e3..1e3f64), 0..40),
        ) {
            let (a, b): (Vec<f64>, Vec<f64>) = pairs.iter().copied().unzip();
            let one_by_one: f64 = pairs.iter().map(|(x, y)| x * y).sum();
            prop_assert!((dot(&a, &b) - one_by_one).abs() < 1e-6);
        }
    }

    /// One step can take long on a large study, and so can looking for the way of the next one.
    #[test]
    fn a_step_ends_early_when_it_should_stop() {
        let x = Matrix::from_rows(1, [[0.0], [1.0], [2.0]]);
        let moved = |stop: bool| {
            let problem = Problem {
                x: &x,
                labels: &[0, 0, 1],
                rows: 1,
                fixed: 1,
                stop: &AtomicBool::new(stop),
            };
            let start = problem.look(&[0.0, 0.0]);
            problem.newton_step(&start, 0.0).iter().any(|s| *s != 0.0)
        };
        assert!(moved(false) && !moved(true));
    }
}
