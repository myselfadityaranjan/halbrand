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
        let loss = Loss {
            rows,
            features,
            classes,
            // With two classes, scikit-learn has one set of weights w instead of the pair
            // (-w/2, w/2), whose squares sum to half as much.
            penalty: if classes == 2 { 2.0 } else { 1.0 },
        };
        Self {
            classes,
            features,
            weights: minimize(&loss.curvature(), |x, gradient| loss.at(x, gradient)),
        }
    }

    /// The most likely class of a row, and the first of them in a tie.
    pub fn predict(&self, on: &[usize]) -> usize {
        let scores = scores(&self.weights, self.features + 1, self.classes, on);
        let best = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        scores.iter().position(|s| best - s < TIE).unwrap_or(0)
    }
}

/// What a fit makes as small as possible.
struct Loss<'a> {
    rows: &'a [Rows],
    features: usize,
    classes: usize,
    penalty: f64,
}

impl Loss<'_> {
    /// Returns the loss of the weights `x`, and writes its gradient.
    fn at(&self, x: &[f64], gradient: &mut [f64]) -> f64 {
        let stride = self.features + 1;
        gradient.fill(0.0);
        let mut total = 0.0;
        for row in self.rows {
            let scores = scores(x, stride, self.classes, &row.on);
            let largest = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let sum: f64 = scores.iter().map(|s| (s - largest).exp()).sum();
            let n: f64 = row.per_class.iter().sum();
            for (class, (score, seen)) in scores.iter().zip(&row.per_class).enumerate() {
                let log_p = score - largest - sum.ln();
                total -= seen * log_p;
                let slope = n * log_p.exp() - seen;
                let own = &mut gradient[class * stride..(class + 1) * stride];
                own[self.features] += slope;
                for feature in &row.on {
                    own[*feature] += slope;
                }
            }
        }
        for (i, (x, g)) in x.iter().zip(gradient).enumerate() {
            if i % stride != self.features {
                total += 0.5 * self.penalty * x * x;
                *g += self.penalty * x;
            }
        }
        total
    }

    /// How fast the slope along each weight changes at the start, where all classes are equally
    /// likely.
    fn curvature(&self) -> Vec<f64> {
        let p = 1.0 / self.classes as f64;
        let mut of_class = vec![self.penalty; self.features];
        of_class.push(0.0);
        for row in self.rows {
            let n: f64 = row.per_class.iter().sum();
            for i in row.on.iter().chain([&self.features]) {
                of_class[*i] += n * p * (1.0 - p);
            }
        }
        of_class.repeat(self.classes)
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
/// `f` returns the value at a point and writes the gradient there. `curvature` scales the steps:
/// a weight that many rows share needs far smaller ones than a weight of a single row.
fn minimize(curvature: &[f64], f: impl Fn(&[f64], &mut [f64]) -> f64) -> Vec<f64> {
    const STEPS: usize = 500;
    const MEMORY: usize = 10;
    const FLAT: f64 = 1e-8;
    /// Close to the lowest point, a value changes by less than its rounding error. A smaller
    /// allowance would reject good steps there and halve them again and again.
    const ROUNDING: f64 = 1e-12;
    let n = curvature.len();
    let mut x = vec![0.0; n];
    let mut gradient = vec![0.0; n];
    let mut value = f(&x, &mut gradient);
    // The last steps (how far, how much the gradient changed, 1 / their product).
    let mut memory: VecDeque<(Vec<f64>, Vec<f64>, f64)> = VecDeque::new();
    for _ in 0..STEPS {
        if gradient.iter().all(|g| g.abs() < FLAT) {
            break;
        }
        let direction = descent(&gradient, curvature, &memory);
        let slope = dot(&direction, &gradient);
        let mut step = 1.0;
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
        let product = dot(&moved, &bent);
        if product > 0.0 {
            memory.truncate(MEMORY - 1);
            memory.push_front((moved, bent, 1.0 / product));
        }
        (x, gradient, value) = (next, next_gradient, next_value);
    }
    x
}

/// The gradient, turned downhill, scaled, and corrected by what the last steps showed.
fn descent(
    gradient: &[f64],
    curvature: &[f64],
    memory: &VecDeque<(Vec<f64>, Vec<f64>, f64)>,
) -> Vec<f64> {
    let mut direction: Vec<f64> = gradient.iter().map(|g| -g).collect();
    let mut taken = Vec::with_capacity(memory.len());
    for (moved, bent, inverse) in memory {
        let share = inverse * dot(moved, &direction);
        add(&mut direction, -share, bent);
        taken.push(share);
    }
    for (d, c) in direction.iter_mut().zip(curvature) {
        *d /= c;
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
    use std::cell::Cell;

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

    /// A start time, a duration and a price differ in almost every run. Such fits used to need tens
    /// of thousands of evaluations, because rounding stopped the last steps.
    #[test]
    fn values_that_hardly_repeat_do_not_slow_the_fit_down() {
        for (runs, classes) in [(1000, 2), (3000, 3)] {
            let row = |i: usize| {
                let runner = i / classes % 2;
                let start = 2 + i;
                let duration = 2 + runs + i * 7919 % 881;
                let price = 2 + runs + 881 + i * 104_729 % 30_011;
                let mut per_class = vec![0.0; classes];
                per_class[i % classes] = 1.0;
                Rows {
                    on: vec![runner, start, duration, price],
                    per_class,
                }
            };
            let rows: Vec<Rows> = (0..runs).map(row).collect();
            let loss = Loss {
                rows: &rows,
                features: 2 + runs + 881 + 30_011,
                classes,
                penalty: 1.0,
            };
            let evaluations = Cell::new(0);
            minimize(&loss.curvature(), |x, gradient| {
                evaluations.set(evaluations.get() + 1);
                loss.at(x, gradient)
            });
            assert!(evaluations.get() < 50, "{} for {runs}", evaluations.get());
        }
    }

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
