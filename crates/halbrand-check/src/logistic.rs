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
        for (i, &weight) in weights.iter().enumerate().filter(|(_, w)| **w > 0.0) {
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
    let k = columns.len();
    let mut rows = Vec::new();
    let mut row_weights = Vec::new();
    for (i, &weight) in weights.iter().enumerate().filter(|(_, w)| **w > 0.0) {
        let row = table.row(i);
        rows.extend(columns.iter().map(|&j| row[j] / scale[j]));
        row_weights.push(weight);
    }
    let mut found = vec![0.0; table.width];
    if k == 0 {
        return found;
    }

    let mut w: Vec<f64> = columns.iter().map(|&j| start[j]).collect();
    let mut now = loss(&rows, &row_weights, &w);
    for _ in 0..50 {
        let mut gradient = w.clone();
        let mut hessian = vec![0.0; k * k];
        for (row, weight) in rows.chunks_exact(k).zip(&row_weights) {
            let wrong = 1.0 / (1.0 + libm::exp(dot(row, &w)));
            let curve = weight * wrong * (1.0 - wrong);
            for a in 0..k {
                gradient[a] -= weight * wrong * row[a];
                let c = curve * row[a];
                if c != 0.0 {
                    for (h, v) in hessian[a * k..=a * k + a].iter_mut().zip(row) {
                        *h += c * v;
                    }
                }
            }
        }
        if gradient.iter().all(|g| g.abs() < 1e-5) {
            break;
        }
        for a in 0..k {
            hessian[a * k + a] += 1.0;
        }
        let step = solve(hessian, gradient);
        let mut size = 1.0;
        loop {
            let next: Vec<f64> = w.iter().zip(&step).map(|(w, s)| w - size * s).collect();
            let then = loss(&rows, &row_weights, &next);
            if then <= now || size < 1e-6 {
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

fn loss(rows: &[f64], weights: &[f64], w: &[f64]) -> f64 {
    let fit: f64 = rows
        .chunks_exact(w.len())
        .zip(weights)
        .map(|(row, weight)| weight * softplus(-dot(row, w)))
        .sum();
    fit + 0.5 * dot(w, w)
}

/// ln(1 + e^x), without overflow.
fn softplus(x: f64) -> f64 {
    x.max(0.0) + libm::log1p(libm::exp(-x.abs()))
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// Solves `h x = b` for a positive definite `h`, of which only the lower half is read.
fn solve(mut h: Vec<f64>, mut b: Vec<f64>) -> Vec<f64> {
    let k = b.len();
    for a in 0..k {
        for c in 0..=a {
            let done: f64 = (0..c).map(|i| h[a * k + i] * h[c * k + i]).sum();
            let rest = h[a * k + c] - done;
            h[a * k + c] = if a == c {
                rest.sqrt()
            } else {
                rest / h[c * k + c]
            };
        }
    }
    for a in 0..k {
        let done: f64 = (0..a).map(|i| h[a * k + i] * b[i]).sum();
        b[a] = (b[a] - done) / h[a * k + a];
    }
    for a in (0..k).rev() {
        let done: f64 = (a + 1..k).map(|i| h[i * k + a] * b[i]).sum();
        b[a] = (b[a] - done) / h[a * k + a];
    }
    b
}
