//! Logistic regression on yes-or-no features, for the control model behind the setup shortcut.

use std::collections::VecDeque;

/// Rows with the same features, and how many of them belong to each class.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Rows {
    /// The features that are on.
    pub on: Vec<usize>,
    pub per_class: Vec<f64>,
}

/// One weight per feature and class, and one intercept per class.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Model {
    classes: usize,
    features: usize,
    weights: Vec<f64>,
}

/// Scores closer than this are a tie: the fit is not exact enough to tell them apart.
const TIE: f64 = 1e-6;

impl Model {
    /// The only weights that minimise the log loss plus half the squared weights. Intercepts cost
    /// nothing. This is what scikit-learn fits with its default settings.
    pub fn fit(rows: &[Rows], features: usize, classes: usize) -> Self {
        // With two classes, scikit-learn has one set of weights w instead of the pair (-w/2, w/2),
        // whose squares sum to half as much.
        let penalty = if classes == 2 { 2.0 } else { 1.0 };
        let stride = features + 1;
        let loss = |x: &[f64], gradient: &mut [f64]| {
            gradient.fill(0.0);
            let mut total = 0.0;
            for row in rows {
                let scores = scores(x, stride, classes, &row.on);
                let largest = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let sum: f64 = scores.iter().map(|s| (s - largest).exp()).sum();
                let n: f64 = row.per_class.iter().sum();
                for (class, (score, seen)) in scores.iter().zip(&row.per_class).enumerate() {
                    let log_p = score - largest - sum.ln();
                    total -= seen * log_p;
                    let slope = n * log_p.exp() - seen;
                    let own = &mut gradient[class * stride..(class + 1) * stride];
                    own[features] += slope;
                    for feature in &row.on {
                        own[*feature] += slope;
                    }
                }
            }
            for (i, (x, g)) in x.iter().zip(gradient).enumerate() {
                if i % stride != features {
                    total += 0.5 * penalty * x * x;
                    *g += penalty * x;
                }
            }
            total
        };
        Self {
            classes,
            features,
            weights: minimize(classes * stride, loss),
        }
    }

    /// The most likely class of a row, and the first of them in a tie.
    pub fn predict(&self, on: &[usize]) -> usize {
        let scores = scores(&self.weights, self.features + 1, self.classes, on);
        let best = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        scores.iter().position(|s| best - s < TIE).unwrap_or(0)
    }
}

fn scores(weights: &[f64], stride: usize, classes: usize, on: &[usize]) -> Vec<f64> {
    (0..classes)
        .map(|class| {
            let own = &weights[class * stride..(class + 1) * stride];
            own[stride - 1] + on.iter().map(|i| own[*i]).sum::<f64>()
        })
        .collect()
}

/// Finds the lowest point of a smooth convex function with L-BFGS, starting from zero.
///
/// `f` returns the value at a point and writes the gradient there.
fn minimize(n: usize, f: impl Fn(&[f64], &mut [f64]) -> f64) -> Vec<f64> {
    const STEPS: usize = 2000;
    const MEMORY: usize = 10;
    const FLAT: f64 = 1e-8;
    const ROUNDING: f64 = 1e-14;
    let mut x = vec![0.0; n];
    let mut gradient = vec![0.0; n];
    let mut value = f(&x, &mut gradient);
    // The last steps (how far, how much the gradient changed, 1 / their product).
    let mut memory: VecDeque<(Vec<f64>, Vec<f64>, f64)> = VecDeque::new();
    for _ in 0..STEPS {
        if gradient.iter().all(|g| g.abs() < FLAT) {
            break;
        }
        let direction = descent(&gradient, &memory);
        let slope = dot(&direction, &gradient);
        // Without a memory the direction is the plain gradient, whose length says nothing.
        let mut step = if memory.is_empty() {
            1.0 / dot(&gradient, &gradient).sqrt().max(1.0)
        } else {
            1.0
        };
        let mut next = x.clone();
        let mut next_gradient = vec![0.0; n];
        let next_value = loop {
            for ((next, x), d) in next.iter_mut().zip(&x).zip(&direction) {
                *next = x + step * d;
            }
            let found = f(&next, &mut next_gradient);
            if found <= value + 1e-4 * step * slope + ROUNDING * value.abs() {
                break found;
            }
            step /= 2.0;
            if step < 1e-12 {
                // Rounding hides any further progress.
                return x;
            }
        };
        let moved: Vec<f64> = next.iter().zip(&x).map(|(a, b)| a - b).collect();
        let bent: Vec<f64> = next_gradient
            .iter()
            .zip(&gradient)
            .map(|(a, b)| a - b)
            .collect();
        let curvature = dot(&moved, &bent);
        if curvature > 0.0 {
            memory.truncate(MEMORY - 1);
            memory.push_front((moved, bent, 1.0 / curvature));
        }
        (x, gradient, value) = (next, next_gradient, next_value);
    }
    x
}

/// The gradient, turned downhill and corrected by the curvature seen in the last steps.
fn descent(gradient: &[f64], memory: &VecDeque<(Vec<f64>, Vec<f64>, f64)>) -> Vec<f64> {
    let mut direction: Vec<f64> = gradient.iter().map(|g| -g).collect();
    let mut taken = Vec::with_capacity(memory.len());
    for (moved, bent, inverse) in memory {
        let share = inverse * dot(moved, &direction);
        add(&mut direction, -share, bent);
        taken.push(share);
    }
    if let Some((_, bent, inverse)) = memory.front() {
        let scale = 1.0 / (inverse * dot(bent, bent));
        direction.iter_mut().for_each(|d| *d *= scale);
    }
    for ((moved, bent, inverse), share) in memory.iter().zip(taken).rev() {
        let back = inverse * dot(bent, &direction);
        add(&mut direction, share - back, moved);
    }
    direction
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn add(to: &mut [f64], times: f64, what: &[f64]) {
    for (to, what) in to.iter_mut().zip(what) {
        *to += times * what;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(rows: &[(&[usize], &[f64])]) -> Vec<Rows> {
        let row = |(on, per_class): &(&[usize], &[f64])| Rows {
            on: on.to_vec(),
            per_class: per_class.to_vec(),
        };
        rows.iter().map(row).collect()
    }

    /// Expected scores come from scikit-learn 1.10 with tol=1e-12:
    /// `LogisticRegression(tol=1e-12, max_iter=10000).fit(x, y, sample_weight=w)`.
    #[test]
    fn fits_what_scikit_learn_fits() {
        let two = rows(&[
            (&[0], &[5.0, 1.0]),
            (&[1], &[2.0, 4.0]),
            (&[1, 2], &[0.0, 3.0]),
        ]);
        let model = Model::fit(&two, 3, 2);
        let margin = |on: &[usize]| {
            let s = scores(&model.weights, 4, 2, on);
            s[1] - s[0]
        };
        for (on, expected) in [(&[0][..], TWO[0]), (&[1], TWO[1]), (&[1, 2], TWO[2])] {
            assert!(
                (margin(on) - expected).abs() < 1e-6,
                "{} {expected}",
                margin(on)
            );
        }

        let three = rows(&[
            (&[0], &[5.0, 1.0, 1.0]),
            (&[1], &[2.0, 4.0, 0.0]),
            (&[0, 2], &[0.0, 1.0, 3.0]),
        ]);
        let model = Model::fit(&three, 3, 3);
        for (on, expected) in [(&[0][..], THREE[0]), (&[1], THREE[1]), (&[0, 2], THREE[2])] {
            let s = scores(&model.weights, 4, 3, on);
            for class in 1..3 {
                let found = s[class] - s[0];
                assert!(
                    (found - expected[class - 1]).abs() < 1e-6,
                    "{found} {expected:?}"
                );
            }
        }
    }

    const TWO: [f64; 3] = [-0.885_034_063_8, 0.620_594_147_7, 1.275_530_250_3];
    const THREE: [[f64; 2]; 3] = [
        [-0.906_955_593_8, -0.993_165_805_9],
        [0.478_481_505_8, -1.596_000_243_2],
        [0.047_801_757_8, 0.824_146_152_9],
    ];

    #[test]
    fn a_tie_goes_to_the_first_class() {
        let even = rows(&[(&[0], &[3.0, 3.0]), (&[1], &[3.0, 3.0])]);
        let model = Model::fit(&even, 2, 2);
        assert_eq!((model.predict(&[0]), model.predict(&[1])), (0, 0));
    }
    /// Features 0 and 1 speak equally loudly for one of the first two classes each. The fit is not
    /// exact, so the second class scores up to 2e-9 more here.
    #[test]
    fn ties_go_to_the_first_class() {
        for (a, b) in [(10.0, 3.0), (9.0, 2.0), (7.0, 3.0)] {
            let even = rows(&[
                (&[0], &[a, b, 1.0]),
                (&[1], &[b, a, 1.0]),
                (&[0, 2], &[0.0, 0.0, 1.0]),
                (&[1, 3], &[0.0, 0.0, 1.0]),
            ]);
            let model = Model::fit(&even, 4, 3);
            let scores = scores(&model.weights, 5, 3, &[0, 1]);
            assert!((scores[1] - scores[0]).abs() < 1e-8, "{scores:?}");
            assert_eq!(model.predict(&[0, 1]), 0);
        }
    }
}
