//! Sums, averages and tables of numbers.

/// Scores closer than this are tied. Without a real difference, rounding must not pick a winner.
pub const TIE: f64 = 1e-6;

/// A table of numbers stored row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct Matrix {
    columns: usize,
    values: Vec<f64>,
}

impl Matrix {
    /// Builds a table from rows that all have `columns` values.
    pub fn from_rows<R: AsRef<[f64]>>(columns: usize, rows: impl IntoIterator<Item = R>) -> Self {
        let mut values = Vec::new();
        for row in rows {
            debug_assert_eq!(row.as_ref().len(), columns);
            values.extend_from_slice(row.as_ref());
        }
        Self { columns, values }
    }

    /// How many numbers each row has.
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// A table without columns has no rows worth visiting.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &[f64]> + Clone {
        self.values.chunks_exact(self.columns.max(1))
    }

    /// One row, counted from 0.
    pub fn row(&self, index: usize) -> &[f64] {
        &self.values[index * self.columns..(index + 1) * self.columns]
    }

    /// The numbers of one column, counted from 0.
    pub fn column(&self, index: usize) -> impl Iterator<Item = f64> + Clone + '_ {
        self.values
            .iter()
            .skip(index)
            .step_by(self.columns.max(1))
            .copied()
    }
}

/// Adds up the products of two equally long rows. Eight sums side by side can be computed at once.
pub fn dot(a: &[f64], b: &[f64]) -> f64 {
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

/// Adds `times` the numbers of `what` to those of `to`.
pub(crate) fn add(to: &mut [f64], times: f64, what: &[f64]) {
    for (to, what) in to.iter_mut().zip(what) {
        *to += times * what;
    }
}

/// Adds in the same order as NumPy, so that limits saved by earlier versions, which used NumPy,
/// still match the distances computed here to the last bit.
pub fn sum(values: &[f64]) -> f64 {
    const BLOCK: usize = 128;
    let n = values.len();
    if n > BLOCK {
        let half = n / 2;
        let half = half - half % 8;
        return sum(&values[..half]) + sum(&values[half..]);
    }
    let mut lanes = [0.0; 8];
    let (chunks, rest) = values.as_chunks::<8>();
    for chunk in chunks {
        for (lane, value) in lanes.iter_mut().zip(chunk) {
            *lane += value;
        }
    }
    let [a, b, c, d, e, f, g, h] = lanes;
    let total = ((a + b) + (c + d)) + ((e + f) + (g + h));
    rest.iter().fold(total, |acc, v| acc + v)
}

/// The average. It is not a number if there are no values.
pub fn mean(values: &[f64]) -> f64 {
    sum(values) / values.len() as f64
}

/// Standard deviation of a whole population, not of a sample from it.
pub fn deviation(values: &[f64]) -> f64 {
    let centre = mean(values);
    let squares: Vec<f64> = values.iter().map(|v| (v - centre) * (v - centre)).collect();
    mean(&squares).sqrt()
}

/// The middle value, or the mean of the two middle values. `None` without values.
pub fn median(values: &[f64]) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    match sorted.len() {
        0 => None,
        n if n % 2 == 1 => Some(sorted[middle]),
        _ => Some((sorted[middle - 1] + sorted[middle]) / 2.0),
    }
}

/// The value below which a share `q` of the sorted values lies, interpolated between neighbours.
pub fn quantile(sorted: &[f64], q: f64) -> Option<f64> {
    let last = sorted.len().checked_sub(1)?;
    let position = last as f64 * q;
    let below = position.floor() as usize;
    let (low, high) = (sorted[below], sorted[(below + 1).min(last)]);
    let along = position - below as f64;
    // Measuring from the nearer neighbour keeps the ends exact.
    Some(if along < 0.5 {
        low + (high - low) * along
    } else {
        high - (high - low) * (1.0 - along)
    })
}

/// The largest score, and the position of the first one that is tied with it. `None` without scores.
pub fn largest(scores: &[f64]) -> Option<(usize, f64)> {
    let top = scores.iter().copied().reduce(f64::max)?;
    let first = scores.iter().position(|score| *score >= top - TIE)?;
    Some((first, top))
}

/// Shannon entropy in nats (`-sum p * ln(p)`) over nonnegative counts, computed with `libm::log`
/// so results are bit-identical across architectures and WebAssembly.
#[must_use]
pub fn entropy(counts: &[usize]) -> f64 {
    let total: usize = counts.iter().sum();
    if total == 0 {
        return 0.0;
    }
    let denom = total as f64;
    let terms: Vec<f64> = counts
        .iter()
        .filter(|&&c| c > 0)
        .map(|&c| {
            let p = c as f64 / denom;
            -p * libm::log(p)
        })
        .collect();
    sum(&terms).max(0.0)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn known_values() {
        assert_eq!(mean(&[1.0, 2.0, 6.0]), 3.0);
        assert_eq!(deviation(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]), 2.0);
        assert_eq!(median(&[3.0, 1.0]), Some(2.0));
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[5.0, 3.0, 1.0, 2.0, 4.0]), Some(3.0));
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
        assert_eq!(median(&[]), None);
        assert_eq!(quantile(&[0.0, 10.0], 0.25), Some(2.5));
        assert_eq!(quantile(&[0.0, 10.0, 20.0], 0.9), Some(18.0));
        assert_eq!(quantile(&[7.0], 0.9), Some(7.0));
        assert_eq!(quantile(&[], 0.9), None);
        assert_eq!(largest(&[0.2, 0.4, 0.4]), Some((1, 0.4)));
        assert_eq!(largest(&[0.2, 0.4, 0.4 + 1e-9]), Some((1, 0.4 + 1e-9)));
        assert_eq!(largest(&[0.2, 0.4, 0.4001]), Some((2, 0.4001)));
        assert_eq!(largest(&[]), None);
    }

    /// From numpy.std and numpy.quantile. Other ways to write the same formulas round differently.
    #[test]
    fn the_last_digit_is_the_one_that_numpy_gives() {
        let far = [100_000_000.1, 100_000_000.2, 100_000_000.4];
        assert_eq!(deviation(&far), 0.12472191740596884);
        assert_eq!(quantile(&[0.2, 0.6], 0.1), Some(0.24000000000000002));
        assert_eq!(quantile(&[0.1, 0.7], 0.5), Some(0.39999999999999997));
        assert_eq!(quantile(&[0.2, 0.8], 0.8), Some(0.68));
    }

    #[test]
    fn a_sum_adds_in_numpys_order() {
        // From numpy.sum. From left to right, all but the first two differ in the last digit.
        let series = |n: i32| (1..=n).map(|i| 1.0 / f64::from(i * i)).collect::<Vec<_>>();
        let sums = [0, 1, 128, 129, 300].map(|n| sum(&series(n)));
        let from_numpy = [
            0.0,
            1.0,
            1.6371520049544623,
            1.6372120974969775,
            1.641606282897623,
        ];
        assert_eq!(sums, from_numpy);
        let eight: Vec<f64> = (3..11).map(|i| 1.0 / f64::from(i)).collect();
        assert_eq!(sum(&eight), 1.4289682539682538);
        let table = Matrix::from_rows(2, [[1.0, 2.0], [3.0, 4.0]]);
        assert_eq!(table.column(1).collect::<Vec<_>>(), [2.0, 4.0]);
        assert_eq!(table.rows().len(), 2);
    }

    proptest! {
        #[test]
        fn a_sum_is_close_to_adding_one_by_one(values in prop::collection::vec(-1e3..1e3f64, 0..600)) {
            let plain: f64 = values.iter().sum();
            prop_assert!((sum(&values) - plain).abs() < 1e-8);
        }

        #[test]
        fn quantiles_stay_between_their_neighbours(
            mut values in prop::collection::vec(-1e3..1e3f64, 1..50), q in 0.0..=1.0f64,
        ) {
            values.sort_by(f64::total_cmp);
            let found = quantile(&values, q).unwrap();
            let below = values.iter().filter(|v| **v < found).count();
            prop_assert!(values[0] <= found && found <= values[values.len() - 1]);
            prop_assert!(below as f64 <= (values.len() - 1) as f64 * q + 1.0);
        }
    }
}
