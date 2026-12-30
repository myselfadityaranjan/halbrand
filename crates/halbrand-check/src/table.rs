//! Learns which of two runs is the first agent's from the difference between their features.

use std::sync::atomic::AtomicBool;

use halbrand_math::logistic::Problem;
use halbrand_math::Matrix;

/// The difference between the features of two runs, one row for each pair of runs.
#[derive(Debug, Clone)]
pub struct Table {
    width: usize,
    values: Vec<f64>,
}

impl Table {
    /// Rows of equal length, first minus second.
    pub fn differences(first: &[&[f64]], second: &[&[f64]]) -> Self {
        let rows = first.iter().zip(second);
        Self {
            width: first.first().map_or(0, |row| row.len()),
            values: rows
                .flat_map(|(a, b)| a.iter().zip(*b).map(|(a, b)| a - b))
                .collect(),
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn row(&self, i: usize) -> &[f64] {
        &self.values[i * self.width..(i + 1) * self.width]
    }

    /// The typical size of each column, over the rows with a weight.
    pub fn scale(&self, weights: &[f64]) -> Vec<f64> {
        let mut squares = vec![0.0; self.width];
        let mut total = 0.0;
        for (i, &weight) in weights.iter().enumerate() {
            total += weight;
            for (sum, v) in squares.iter_mut().zip(self.row(i)) {
                *sum += weight * v * v;
            }
        }
        squares.iter().map(|s| (s / total).sqrt()).collect()
    }
}

/// Weights for each column, for columns that were divided by their scale.
///
/// Swapping the two runs must swap the answer, so the model has no intercept. `start` holds weights
/// that should be close. The result means nothing if `stop` was ever set.
pub fn fit(
    table: &Table,
    scale: &[f64],
    weights: &[f64],
    start: &[f64],
    stop: &AtomicBool,
) -> Vec<f64> {
    // A column that never differs says nothing.
    let columns: Vec<usize> = (0..table.width).filter(|&j| scale[j] > 0.0).collect();
    let mut found = vec![0.0; table.width];
    if columns.is_empty() {
        return found;
    }
    let counted = || weights.iter().enumerate().filter(|(_, w)| **w > 0.0);
    let scaled = |(i, _): (usize, &f64)| -> Vec<f64> {
        let row = table.row(i);
        columns.iter().map(|&j| row[j] / scale[j]).collect()
    };
    let rows = Matrix::from_rows(columns.len(), counted().map(scaled));
    // Every row belongs to the second of two classes, the one that has weights.
    let seen: Vec<f64> = counted().flat_map(|(_, weight)| [0.0, *weight]).collect();
    let problem = Problem {
        rows: &rows,
        seen: &seen,
        classes: 2,
        intercepts: false,
        stop: Some(stop),
    };
    let start = columns.iter().map(|&j| start[j]).collect();
    let model = problem
        .solve_from(start)
        .unwrap_or_else(|last| last.closest);
    for (weights, _) in model.blocks() {
        for (&j, weight) in columns.iter().zip(weights) {
            found[j] = *weight;
        }
    }
    found
}

/// Above zero if the first run looks like the first agent's.
pub fn margin(row: &[f64], scale: &[f64], w: &[f64]) -> f64 {
    let mut sum = 0.0;
    for ((v, s), w) in row.iter().zip(scale).zip(w) {
        if *s > 0.0 {
            sum += v / s * w;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn table(rows: &[[f64; 6]]) -> Table {
        let first: Vec<&[f64]> = rows.iter().map(|r| &r[..]).collect();
        let second = vec![&[0.0; 6][..]; rows.len()];
        Table::differences(&first, &second)
    }

    proptest! {
        #[test]
        fn the_optimum_is_reached_from_anywhere(
            rows in prop::collection::vec(prop::array::uniform6(-3i8..4), 1..40),
            weights in prop::collection::vec(0u8..4, 40),
            start in prop::array::uniform6(-5.0..5.0),
        ) {
            let rows: Vec<[f64; 6]> = rows.iter().map(|r| r.map(f64::from)).collect();
            let mut weights: Vec<f64> = weights[..rows.len()].iter().map(|w| f64::from(*w)).collect();
            weights[0] += 1.0;
            let table = table(&rows);
            let scale = table.scale(&weights);
            let near = fit(&table, &scale, &weights, &[0.0; 6], &AtomicBool::new(false));
            let far = fit(&table, &scale, &weights, &start, &AtomicBool::new(false));
            for (a, b) in near.iter().zip(&far) {
                prop_assert!((a - b).abs() < 1e-7, "{near:?} {far:?}");
            }
            // At the optimum, each weight balances what the rows still get wrong.
            for j in (0..6).filter(|&j| scale[j] > 0.0) {
                let pull: f64 = rows.iter().zip(&weights).map(|(row, weight)| {
                    let wrong = 1.0 / (1.0 + margin(row, &scale, &near).exp());
                    weight * wrong * row[j] / scale[j]
                }).sum();
                prop_assert!((pull - near[j]).abs() < 1e-7);
            }
        }
    }

    #[test]
    fn a_scale_is_the_typical_size_of_a_column() {
        let rows = [
            [3.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            [-4.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            [100.0; 6],
        ];
        // The last row has no weight. (9 + 3 x 16) / 4 = 14.25, and 3 / 4 = 0.75.
        let scale = table(&rows).scale(&[1.0, 3.0, 0.0]);
        let expected = [14.25_f64.sqrt(), 0.75_f64.sqrt(), 0.0, 0.0, 0.0, 0.0];
        assert_eq!(scale, expected);
    }

    #[test]
    fn swapping_the_runs_swaps_the_answer() {
        let rows = [
            [1.0, 2.0, 0.0, -1.0, 0.5, 0.0],
            [2.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        ];
        let other = rows.map(|row| row.map(|v| -v));
        let learn = |rows| {
            let table = table(rows);
            fit(
                &table,
                &table.scale(&[1.0; 2]),
                &[1.0; 2],
                &[0.0; 6],
                &AtomicBool::new(false),
            )
        };
        let (one, two) = (learn(&rows), learn(&other));
        assert!(
            one.iter().zip(&two).all(|(a, b)| *a == -*b),
            "{one:?} {two:?}"
        );
        assert_eq!(one[5], 0.0);
    }
}
