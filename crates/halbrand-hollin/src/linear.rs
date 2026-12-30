//! Logistic regression for two or more classes, solved to its optimum.

use serde::{Deserialize, Serialize};

use crate::error::{HollinError, HollinResult};
use crate::features::check_finite;
use crate::numeric::{largest, Matrix};

/// Stop once no part of the gradient is larger than this.
const TOLERANCE: f64 = 1e-8;
const MOST_STEPS: usize = 200;
/// Scores closer than this are tied. Without a real difference, rounding must not pick a winner.
const TIE: f64 = 1e-6;

/// One row of weights per class, or a single row for two classes, which then scores the second.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearModel {
    pub(crate) weights: Vec<Vec<f64>>,
    pub(crate) intercepts: Vec<f64>,
}

impl LinearModel {
    /// Fits weights that minimise the log loss plus half their squared size. Intercepts are free.
    ///
    /// `labels` are class numbers below `classes`, and there must be at least two classes.
    pub fn fit(x: &Matrix, labels: &[usize], classes: usize) -> HollinResult<Self> {
        let problem = Problem {
            x,
            labels,
            rows: if classes == 2 { 1 } else { classes },
            // With two classes, the score of the first stays at zero.
            fixed: usize::from(classes == 2),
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
        let margins = self.margins(features);
        let top = largest(&margins).map_or(0.0, |(_, value)| value);
        margins.iter().position(|m| *m >= top - TIE).unwrap_or(0)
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

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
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
}

impl Problem<'_> {
    /// Newton's method. Each step solves its linear system with conjugate gradients.
    fn solve(&self) -> HollinResult<Vec<f64>> {
        let mut at = vec![0.0; self.rows * (self.x.columns() + 1)];
        let mut here = self.look(&at);
        for _ in 0..MOST_STEPS {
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

    /// Each row's margins for `at`, with the fixed class first if there is one.
    fn margins(&self, at: &[f64], features: &[f64], out: &mut [f64]) {
        for (margin, block) in out[self.fixed..]
            .iter_mut()
            .zip(at.chunks_exact(features.len() + 1))
        {
            *margin = dot(block, features) + block[features.len()];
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
            if size.sqrt() <= tolerance {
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
    use super::*;

    #[test]
    fn rounding_does_not_pick_a_winner() {
        let winner = |lead: f64| {
            let model = LinearModel {
                weights: vec![vec![0.0]; 3],
                intercepts: vec![0.0, lead, 0.0],
            };
            model.predict(&[1.0])
        };
        assert_eq!(winner(1e-9), 0);
        assert_eq!(winner(1e-3), 1);
    }
}
