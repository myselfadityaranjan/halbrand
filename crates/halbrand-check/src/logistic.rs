//! Learns which of two runs is the first agent's from the difference between their features.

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
/// This is logistic regression with an L2 penalty of 1/2 and no intercept: swapping the two runs
/// must swap the answer. It is solved by Newton's method. There is only one optimum, so a good
/// `start` saves time and changes nothing.
pub fn fit(table: &Table, scale: &[f64], weights: &[f64], start: &[f64]) -> Vec<f64> {
    // A column that never differs says nothing.
    let columns: Vec<usize> = (0..table.width).filter(|&j| scale[j] > 0.0).collect();
    let mut found = vec![0.0; table.width];
    if columns.is_empty() {
        return found;
    }
    let mut data = Data {
        width: columns.len(),
        rows: Vec::with_capacity(weights.len() * columns.len()),
        weights: Vec::with_capacity(weights.len()),
    };
    for (i, &weight) in weights.iter().enumerate().filter(|(_, w)| **w > 0.0) {
        let row = table.row(i);
        data.rows.extend(columns.iter().map(|&j| row[j] / scale[j]));
        data.weights.push(weight);
    }

    let mut w: Vec<f64> = columns.iter().map(|&j| start[j]).collect();
    let mut now = data.at(&w);
    let mut newton: Option<Cholesky> = None;
    let mut largest = f64::INFINITY;
    for _ in 0..100 {
        let gradient = data.gradient(&w, &now);
        let before = largest;
        largest = gradient.iter().fold(0.0, |m, g| g.abs().max(m));
        if largest < 1e-5 {
            break;
        }
        // The curvature changes little close to the optimum, and finding it is most of the work.
        let current = match newton.take() {
            Some(kept) if largest < before / 5.0 => kept,
            _ => Cholesky::of(data.curvature(&now), data.width),
        };
        let step = current.solve(gradient);
        newton = Some(current);
        let mut size = 1.0;
        loop {
            let next: Vec<f64> = w.iter().zip(&step).map(|(w, s)| w - size * s).collect();
            let then = data.at(&next);
            if then.loss <= now.loss || size < 1e-6 {
                (w, now) = (next, then);
                break;
            }
            size /= 2.0;
        }
    }
    for (j, w) in columns.into_iter().zip(w) {
        found[j] = w;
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

/// The scaled rows to learn from.
struct Data {
    width: usize,
    rows: Vec<f64>,
    weights: Vec<f64>,
}

/// How well some weights fit.
struct Fit {
    loss: f64,
    /// For each row, the chance that the model gives to the wrong answer.
    wrong: Vec<f64>,
}

impl Data {
    fn at(&self, w: &[f64]) -> Fit {
        let mut loss = 0.5 * dot(w, w);
        let rows = self.rows.chunks_exact(self.width).zip(&self.weights);
        let wrong = rows.map(|(row, weight)| {
            let x = dot(row, w);
            // Written so that it cannot overflow: ln(1 + e^-x) and 1 / (1 + e^x).
            let e = libm::exp(-x.abs());
            loss += weight * ((-x).max(0.0) + libm::log1p(e));
            if x > 0.0 {
                e / (1.0 + e)
            } else {
                1.0 / (1.0 + e)
            }
        });
        let wrong = wrong.collect();
        Fit { loss, wrong }
    }

    fn gradient(&self, w: &[f64], fit: &Fit) -> Vec<f64> {
        let mut gradient = w.to_vec();
        let rows = self.rows.chunks_exact(self.width).zip(&self.weights);
        for ((row, weight), wrong) in rows.zip(&fit.wrong) {
            add(&mut gradient, -weight * wrong, row);
        }
        gradient
    }

    /// The matrix of second derivatives, of which only the lower half is filled.
    fn curvature(&self, fit: &Fit) -> Vec<f64> {
        let k = self.width;
        let mut found = vec![0.0; k * k];
        let rows = self.rows.chunks_exact(k).zip(&self.weights);
        for ((row, weight), wrong) in rows.zip(&fit.wrong) {
            let curve = weight * wrong * (1.0 - wrong);
            for (a, v) in row.iter().enumerate().filter(|(_, v)| **v != 0.0) {
                add(&mut found[a * k..=a * k + a], curve * v, row);
            }
        }
        for a in 0..k {
            found[a * k + a] += 1.0;
        }
        found
    }
}

/// A positive definite matrix as `L` times its mirror image.
struct Cholesky {
    lower: Vec<f64>,
    width: usize,
}

impl Cholesky {
    /// Reads only the lower half.
    fn of(mut lower: Vec<f64>, width: usize) -> Self {
        for a in 0..width {
            let (above, row) = lower.split_at_mut(a * width);
            for c in 0..a {
                let other = &above[c * width..];
                row[c] = (row[c] - dot(&row[..c], &other[..c])) / other[c];
            }
            row[a] = (row[a] - dot(&row[..a], &row[..a])).sqrt();
        }
        Self { lower, width }
    }

    fn solve(&self, mut b: Vec<f64>) -> Vec<f64> {
        let row = |a: usize| &self.lower[a * self.width..=a * self.width + a];
        for a in 0..self.width {
            b[a] = (b[a] - dot(&row(a)[..a], &b[..a])) / row(a)[a];
        }
        for a in (0..self.width).rev() {
            b[a] /= row(a)[a];
            let (before, now) = b.split_at_mut(a);
            add(before, -now[0], row(a));
        }
        b
    }
}

/// Adds `factor` times `other` to `to`, as far as `to` goes.
fn add(to: &mut [f64], factor: f64, other: &[f64]) {
    for (to, other) in to.iter_mut().zip(other) {
        *to += factor * other;
    }
}

/// Sums in four lanes, always in the same order, so that it is fast and gives the same result on
/// every machine.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let (a_lanes, b_lanes) = (a.chunks_exact(4), b.chunks_exact(4));
    let rest = a_lanes.remainder().iter().zip(b_lanes.remainder());
    let rest: f64 = rest.map(|(a, b)| a * b).sum();
    let mut lanes = [0.0; 4];
    for (a, b) in a_lanes.zip(b_lanes) {
        for i in 0..4 {
            lanes[i] += a[i] * b[i];
        }
    }
    (lanes[0] + lanes[1]) + (lanes[2] + lanes[3]) + rest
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
            let near = fit(&table, &scale, &weights, &[0.0; 6]);
            let far = fit(&table, &scale, &weights, &start);
            for (a, b) in near.iter().zip(&far) {
                prop_assert!((a - b).abs() < 1e-4, "{near:?} {far:?}");
            }
            // At the optimum, each weight balances what the rows still get wrong.
            for j in (0..6).filter(|&j| scale[j] > 0.0) {
                let pull: f64 = rows.iter().zip(&weights).map(|(row, weight)| {
                    let wrong = 1.0 / (1.0 + margin(row, &scale, &near).exp());
                    weight * wrong * row[j] / scale[j]
                }).sum();
                prop_assert!((pull - near[j]).abs() < 1e-4);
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
    fn the_curvature_is_how_the_gradient_changes() {
        let data = Data {
            width: 3,
            rows: vec![1.0, 2.0, -1.0, 0.5, 0.0, 3.0, -2.0, 1.0, 1.0],
            weights: vec![1.0, 2.0, 0.5],
        };
        let w = [0.3, -0.2, 0.1];
        let curvature = data.curvature(&data.at(&w));
        for b in 0..3 {
            let gradient = |step: f64| {
                let mut moved = w;
                moved[b] += step;
                data.gradient(&moved, &data.at(&moved))
            };
            let (up, down) = (gradient(1e-5), gradient(-1e-5));
            for a in b..3 {
                let slope = (up[a] - down[a]) / 2e-5;
                assert!((curvature[a * 3 + b] - slope).abs() < 1e-8, "{a} {b}");
            }
        }
        // Solving with it undoes multiplying by it.
        let full = |a: usize, b: usize| curvature[a.max(b) * 3 + a.min(b)];
        let x = [1.0, -2.0, 3.0];
        let product = (0..3).map(|a| (0..3).map(|b| full(a, b) * x[b]).sum());
        let solved = Cholesky::of(curvature.clone(), 3).solve(product.collect());
        for (solved, x) in solved.iter().zip(x) {
            assert!((solved - x).abs() < 1e-12, "{solved} {x}");
        }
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
            fit(&table, &table.scale(&[1.0; 2]), &[1.0; 2], &[0.0; 6])
        };
        let (one, two) = (learn(&rows), learn(&other));
        assert!(
            one.iter().zip(&two).all(|(a, b)| *a == -*b),
            "{one:?} {two:?}"
        );
        assert_eq!(one[5], 0.0);
    }
}
