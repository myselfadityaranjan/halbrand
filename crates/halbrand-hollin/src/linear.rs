//! Logistic regression on the features of trials, as a model file stores it.

use std::sync::atomic::{AtomicBool, Ordering};

use halbrand_math::logistic::{softmax, Problem};
use halbrand_math::{dot, largest, Matrix};
use serde::{Deserialize, Serialize};

use crate::error::{HollinError, HollinResult};
use crate::features::check_finite;

/// One row of weights per class, or a single row for two classes, which then scores the second.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearModel {
    pub(crate) weights: Vec<Vec<f64>>,
    pub(crate) intercepts: Vec<f64>,
}

impl LinearModel {
    /// Learns from the fit trials. `labels` are class numbers below `classes`, and there must be at
    /// least two classes. It fails once `stop` is true.
    pub fn fit(
        x: &Matrix,
        labels: &[usize],
        classes: usize,
        stop: &AtomicBool,
    ) -> HollinResult<Self> {
        let mut seen = vec![0.0; labels.len() * classes];
        for (row, label) in seen.chunks_exact_mut(classes).zip(labels) {
            row[*label] = 1.0;
        }
        let problem = Problem {
            rows: x,
            seen: &seen,
            classes,
            intercepts: true,
            stop: Some(stop),
        };
        let model = problem
            .solve()
            .map_err(|_| match stop.load(Ordering::Relaxed) {
                true => HollinError::Stopped,
                false => HollinError::NotSettled,
            })?;
        let blocks = model.blocks().map(|(w, intercept)| (w.to_vec(), intercept));
        let (weights, intercepts) = blocks.unzip();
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
