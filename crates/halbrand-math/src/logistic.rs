//! Logistic regression, solved to its optimum.
//!
//! The model gives every class a score: a weight for each column of the features, and an intercept
//! if it may have one. The fit minimises the log loss plus half the sum of the squared weights.
//! Intercepts cost nothing. This is what scikit-learn's `LogisticRegression` fits by default, and
//! there is only one such model.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::numbers::{add, dot, Matrix};

/// Stop once no part of the gradient is larger than this.
const FLAT: f64 = 1e-8;
const MOST_STEPS: usize = 200;

/// Rows of features, however they are stored.
pub trait Rows {
    /// How many features each row has.
    fn columns(&self) -> usize;

    /// The features of one row, each times its weight, added up.
    fn dot(&self, row: usize, weights: &[f64]) -> f64;

    /// Adds `times` the features of one row to `to`.
    fn add(&self, row: usize, times: f64, to: &mut [f64]);
}

impl Rows for Matrix {
    fn columns(&self) -> usize {
        self.columns()
    }

    fn dot(&self, row: usize, weights: &[f64]) -> f64 {
        dot(self.row(row), weights)
    }

    fn add(&self, row: usize, times: f64, to: &mut [f64]) {
        add(to, times, self.row(row));
    }
}

/// Features that are either on, which counts as 1, or off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flags<'a> {
    /// How many features each row has.
    pub columns: usize,
    /// The columns that are on in each row.
    pub on: Vec<&'a [usize]>,
}

impl Rows for Flags<'_> {
    fn columns(&self) -> usize {
        self.columns
    }

    fn dot(&self, row: usize, weights: &[f64]) -> f64 {
        self.on[row].iter().map(|column| weights[*column]).sum()
    }

    fn add(&self, row: usize, times: f64, to: &mut [f64]) {
        for column in self.on[row] {
            to[*column] += times;
        }
    }
}

/// What a model should learn.
#[derive(Debug, Clone, Copy)]
pub struct Problem<'a, R> {
    /// The features that it learns from.
    pub rows: &'a R,
    /// How often each class was seen with each row: one number per class, row after row.
    pub seen: &'a [f64],
    /// At least two.
    pub classes: usize,
    /// Without intercepts, turning the sign of a row turns the answer.
    pub intercepts: bool,
    /// The fit gives up soon after this becomes true.
    pub stop: Option<&'a AtomicBool>,
}

/// What a model learned: one block of weights for each class, and an intercept behind each block if
/// it may have one.
///
/// With two classes only the second has a block. The score of the first is always 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    classes: usize,
    columns: usize,
    blocks: Vec<f64>,
}

/// The fit ended before the optimum: it was stopped, or the numbers are too extreme to go on.
#[derive(Debug, Clone, PartialEq)]
pub struct Unsettled {
    /// The best model that was found.
    pub closest: Model,
}

impl Model {
    /// The weights and the intercept of each class that has a block. The intercept is 0 if the
    /// model has none.
    pub fn blocks(&self) -> impl Iterator<Item = (&[f64], f64)> {
        let size = self.blocks.len() / own_blocks(self.classes);
        let blocks = self.blocks.chunks_exact(size.max(1));
        blocks.map(|block| {
            let (weights, intercept) = block.split_at(self.columns);
            (weights, intercept.first().copied().unwrap_or(0.0))
        })
    }

    /// The score of each class for one row.
    pub fn scores(&self, rows: &impl Rows, row: usize) -> Vec<f64> {
        let mut scores = vec![0.0; self.classes];
        score(rows, row, &self.blocks, &mut scores);
        scores
    }
}

/// How many classes have weights of their own.
fn own_blocks(classes: usize) -> usize {
    if classes == 2 {
        1
    } else {
        classes
    }
}

/// Writes the score of each class. If one class has no block, it is the first, and scores 0.
fn score(rows: &impl Rows, row: usize, blocks: &[f64], scores: &mut [f64]) {
    let columns = rows.columns();
    let own = own_blocks(scores.len());
    let (fixed, scores) = scores.split_at_mut(scores.len() - own);
    fixed.fill(0.0);
    let size = blocks.len() / own;
    for (class, score) in scores.iter_mut().enumerate() {
        let (weights, intercept) = blocks[class * size..(class + 1) * size].split_at(columns);
        *score = rows.dot(row, weights) + intercept.first().copied().unwrap_or(0.0);
    }
}

/// Turns scores into shares that add up to one, and returns the log of their total.
pub fn softmax(scores: &mut [f64]) -> f64 {
    let top = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut total = 0.0;
    for score in scores.iter_mut() {
        *score = libm::exp(*score - top);
        total += *score;
    }
    for score in scores.iter_mut() {
        *score /= total;
    }
    top + libm::log(total)
}

/// The loss at one place, its slope, and what the model says about every row there.
struct Point {
    loss: f64,
    gradient: Vec<f64>,
    /// The probability of each class, row after row.
    shares: Vec<f64>,
}

impl<R: Rows> Problem<'_, R> {
    /// Fits the model.
    pub fn solve(&self) -> Result<Model, Unsettled> {
        self.improve(vec![0.0; own_blocks(self.classes) * self.block()])
    }

    /// Fits the model, beginning with these weights and intercepts: the blocks of [`Model`], one
    /// after the other. A good start saves time, and a bad one changes nothing.
    pub fn solve_from(&self, start: Vec<f64>) -> Result<Model, Unsettled> {
        // Where the model is certain of wrong answers, the curvature is too small to go on.
        self.improve(start).or_else(|_| self.solve())
    }

    /// Newton's method, where conjugate gradients solve each step.
    fn improve(&self, start: Vec<f64>) -> Result<Model, Unsettled> {
        let mut at = start;
        let model = |at| Model {
            classes: self.classes,
            columns: self.rows.columns(),
            blocks: at,
        };
        let mut here = self.look(&at);
        for _ in 0..MOST_STEPS {
            if here.gradient.iter().all(|slope| slope.abs() <= FLAT) {
                return Ok(model(at));
            }
            if self.is_stopped() {
                break;
            }
            let step = self.step(&here);
            let Some((next, there)) = self.walk(&at, &here, &step) else {
                break;
            };
            (at, here) = (next, there);
        }
        Err(Unsettled { closest: model(at) })
    }

    fn is_stopped(&self) -> bool {
        self.stop.is_some_and(|stop| stop.load(Ordering::Relaxed))
    }

    /// Goes along `step`, or as far as the loss gets smaller.
    fn walk(&self, at: &[f64], here: &Point, step: &[f64]) -> Option<(Vec<f64>, Point)> {
        let slope = dot(&here.gradient, step);
        // Close to the optimum, the loss changes by less than the rounding errors of all rows.
        let rounding = 1e-12 * (here.loss + self.seen.len() as f64);
        let mut length = 1.0;
        while length >= 1e-12 {
            let mut next = at.to_vec();
            add(&mut next, length, step);
            let there = self.look(&next);
            if there.loss <= here.loss + 1e-4 * length * slope + rounding {
                return Some((next, there));
            }
            length *= 0.5;
        }
        None
    }

    /// How many numbers belong to one class.
    fn block(&self) -> usize {
        self.rows.columns() + usize::from(self.intercepts)
    }

    /// How often the classes were seen, for each row.
    fn seen(&self) -> impl Iterator<Item = &[f64]> {
        self.seen.chunks_exact(self.classes)
    }

    fn look(&self, at: &[f64]) -> Point {
        let mut gradient = self.penalty(at);
        let mut loss = 0.5 * dot(&gradient, &gradient);
        let mut shares = vec![0.0; self.seen.len()];
        let mut miss = vec![0.0; self.classes];
        for (row, (seen, shares)) in self
            .seen()
            .zip(shares.chunks_exact_mut(self.classes))
            .enumerate()
        {
            score(self.rows, row, at, shares);
            let own = dot(seen, shares);
            let times: f64 = seen.iter().sum();
            loss += times * softmax(shares) - own;
            for ((miss, share), seen) in miss.iter_mut().zip(&*shares).zip(seen) {
                *miss = times * share - seen;
            }
            self.spread(&miss, row, &mut gradient);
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
        if self.intercepts {
            for block in weights.chunks_exact_mut(self.block()) {
                block[self.rows.columns()] = 0.0;
            }
        }
        weights
    }

    /// Adds the features of a row to the block of each class, times the amount of that class.
    fn spread(&self, amounts: &[f64], row: usize, to: &mut [f64]) {
        let own = &amounts[self.classes - own_blocks(self.classes)..];
        for (amount, block) in own.iter().zip(to.chunks_exact_mut(self.block())) {
            let (weights, intercept) = block.split_at_mut(self.rows.columns());
            self.rows.add(row, *amount, weights);
            intercept.iter_mut().for_each(|i| *i += amount);
        }
    }

    /// How the gradient changes along `direction`.
    fn curvature(&self, here: &Point, direction: &[f64]) -> Vec<f64> {
        let mut out = self.penalty(direction);
        let mut change = vec![0.0; self.classes];
        let rows = self.seen().zip(here.shares.chunks_exact(self.classes));
        for (row, (seen, shares)) in rows.enumerate() {
            score(self.rows, row, direction, &mut change);
            let average = dot(&change, shares);
            let times: f64 = seen.iter().sum();
            for (change, share) in change.iter_mut().zip(shares) {
                *change = times * share * (*change - average);
            }
            self.spread(&change, row, &mut out);
        }
        out
    }

    /// The step to where the gradient would vanish if the curvature stayed the same.
    fn step(&self, here: &Point) -> Vec<f64> {
        let size = dot(&here.gradient, &here.gradient).sqrt();
        // Far from the optimum, a rough step is as good as an exact one.
        let enough = size * size.sqrt().min(0.1);
        let mut step = vec![0.0; here.gradient.len()];
        let mut rest: Vec<f64> = here.gradient.iter().map(|slope| -slope).collect();
        let mut direction = rest.clone();
        let mut size = dot(&rest, &rest);
        for _ in 0..10 * step.len() {
            // One step can take long if there are many rows.
            if size.sqrt() <= enough || self.is_stopped() {
                break;
            }
            let bent = self.curvature(here, &direction);
            let along = size / dot(&direction, &bent);
            // A curve that rounding made flat or hollow has no lowest point.
            if !(0.0..f64::INFINITY).contains(&along) {
                break;
            }
            add(&mut step, along, &direction);
            add(&mut rest, -along, &bent);
            let next = dot(&rest, &rest);
            for (direction, rest) in direction.iter_mut().zip(&rest) {
                *direction = rest + next / size * *direction;
            }
            size = next;
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_fit_ends_early_when_it_should_stop() {
        let rows = Matrix::from_rows(1, [[0.0], [1.0], [2.0]]);
        let ends = |stop: bool| {
            let problem = Problem {
                rows: &rows,
                seen: &[1.0, 0.0, 1.0, 0.0, 0.0, 1.0],
                classes: 2,
                intercepts: true,
                stop: Some(&AtomicBool::new(stop)),
            };
            let start = problem.look(&[0.0, 0.0]);
            let moves = problem.step(&start).iter().any(|s| *s != 0.0);
            (moves, problem.solve().is_ok())
        };
        assert_eq!((ends(false), ends(true)), ((true, true), (false, false)));
    }

    fn flags<'a>(columns: usize, on: &[&'a [usize]]) -> Flags<'a> {
        Flags {
            columns,
            on: on.to_vec(),
        }
    }

    fn learn(rows: &impl Rows, classes: usize, seen: &[f64]) -> Model {
        let problem = Problem {
            rows,
            seen,
            classes,
            intercepts: true,
            stop: None,
        };
        problem.solve().unwrap()
    }

    fn assert_close(found: &[f64], expected: &[f64], within: f64) {
        assert_eq!(found.len(), expected.len());
        let mut pairs = found.iter().zip(expected);
        assert!(
            pairs.all(|(a, b)| (a - b).abs() < within),
            "{found:?} {expected:?}"
        );
    }

    fn assert_blocks(model: &Model, expected: &[(&[f64], f64)]) {
        assert_eq!(model.blocks().count(), expected.len());
        for ((weights, intercept), (w, i)) in model.blocks().zip(expected) {
            assert_close(weights, w, 1e-7);
            assert_close(&[intercept], &[*i], 1e-7);
        }
    }

    /// The expected weights come from scikit-learn 1.10:
    /// `LogisticRegression(tol=1e-14, solver="newton-cholesky").fit(x, y)`.
    #[test]
    fn numbers_give_the_weights_of_scikit_learn() {
        let rows = [
            [1.5, -0.5],
            [0.25, 2.0],
            [-1.0, 0.75],
            [2.0, 1.0],
            [-0.5, -1.5],
            [0.0, 0.5],
        ];
        let x = Matrix::from_rows(2, rows);
        let seen = |labels: [usize; 6], classes| {
            let row = |label| (0..classes).map(move |class| f64::from(u8::from(class == label)));
            labels.into_iter().flat_map(row).collect::<Vec<_>>()
        };

        let two = learn(&x, 2, &seen([0, 1, 1, 0, 1, 0], 2));
        let weights = [-0.971_261_759_1, 0.120_569_560_2];
        assert_blocks(&two, &[(&weights, 0.288_732_928_3)]);

        let three = learn(&x, 3, &seen([0, 1, 2, 0, 2, 1], 3));
        assert_blocks(
            &three,
            &[
                (&[0.977_317_597_7, -0.157_212_841_0], -0.372_431_774_7),
                (&[-0.151_104_506_1, 0.550_174_971_2], 0.008_931_691_7),
                (&[-0.826_213_091_6, -0.392_962_130_2], 0.363_500_083_0),
            ],
        );
    }

    /// The expected scores come from scikit-learn 1.10, where the counts are sample weights:
    /// `LogisticRegression(tol=1e-15, solver="newton-cholesky").fit(x, y, sample_weight=w)`.
    #[test]
    fn flags_that_were_seen_several_times_give_the_scores_of_scikit_learn() {
        let rows = flags(3, &[&[0], &[1], &[1, 2]]);
        let model = learn(&rows, 2, &[5.0, 1.0, 2.0, 4.0, 0.0, 3.0]);
        for (row, expected) in [-0.885_034_064_1, 0.620_594_147_8, 1.275_530_250_7]
            .into_iter()
            .enumerate()
        {
            assert_close(&model.scores(&rows, row), &[0.0, expected], 1e-9);
        }

        let rows = flags(3, &[&[0], &[1], &[0, 2]]);
        let model = learn(&rows, 3, &[5.0, 1.0, 1.0, 2.0, 4.0, 0.0, 0.0, 1.0, 3.0]);
        for (row, expected) in [
            [-0.906_955_640_9, -0.993_165_811_3],
            [0.478_481_462_3, -1.596_000_263_8],
            [0.047_801_730_9, 0.824_146_197_9],
        ]
        .iter()
        .enumerate()
        {
            let scores = model.scores(&rows, row);
            let found = [scores[1] - scores[0], scores[2] - scores[0]];
            assert_close(&found, expected, 1e-9);
        }
    }

    /// The expected weights come from scikit-learn 1.10, which needs two classes. It learned from
    /// every row, and from the same row with the other sign as the other class, half as often each:
    /// `LogisticRegression(tol=1e-14, solver="newton-cholesky", fit_intercept=False)`.
    #[test]
    fn differences_between_pairs_give_the_weights_of_scikit_learn() {
        let rows = [
            [2.0, -1.0, 0.0],
            [0.5, 1.0, -1.0],
            [1.0, 0.0, 2.0],
            [-1.0, 0.5, 1.0],
        ];
        let expected = [0.614_189_382_3, 0.580_298_916_5, 0.165_477_628_5];
        let learn = |rows: [[f64; 3]; 4], start: [f64; 3]| {
            let problem = Problem {
                rows: &Matrix::from_rows(3, rows),
                seen: &[0.0, 1.0, 0.0, 2.0, 0.0, 0.5, 0.0, 1.0],
                classes: 2,
                intercepts: false,
                stop: None,
            };
            problem.solve_from(start.to_vec()).unwrap()
        };
        assert_blocks(&learn(rows, [0.0; 3]), &[(&expected, 0.0)]);
        assert_blocks(&learn(rows, [9.0, -9.0, 3.0]), &[(&expected, 0.0)]);
        let turned = learn(rows.map(|row| row.map(|v| -v)), [0.0; 3]);
        assert_blocks(&turned, &[(&expected.map(|w| -w), 0.0)]);
    }

    /// From here, the model gets certain of the wrong answer for one row, where the loss has a slope
    /// but hardly any curvature.
    #[test]
    fn a_bad_start_does_not_matter() {
        let rows = [[0.0, -1.0, 1.5], [0.0, -1.0, 3.0], [0.0, -2.5, 2.5]];
        for times in [1.0, 1000.0] {
            let problem = Problem {
                rows: &Matrix::from_rows(3, rows),
                seen: &[1.0, 2.0 * times, 0.0, 2.0 * times, 0.0, 2.0 * times],
                classes: 2,
                intercepts: true,
                stop: None,
            };
            let expected = problem.solve().unwrap();
            for start in [[0.0, 1.3, -1.0, -1.7], [0.0, 9.0, -9.0, -30.0], [30.0; 4]] {
                let found = problem.solve_from(start.to_vec()).unwrap();
                assert_close(&found.blocks, &expected.blocks, 1e-6);
            }
        }
    }

    /// Rows that say how often they were used.
    struct Watched<'a>(Flags<'a>, Cell<usize>);

    impl Rows for Watched<'_> {
        fn columns(&self) -> usize {
            self.0.columns
        }

        fn dot(&self, row: usize, weights: &[f64]) -> f64 {
            self.1.set(self.1.get() + 1);
            self.0.dot(row, weights)
        }

        fn add(&self, row: usize, times: f64, to: &mut [f64]) {
            self.0.add(row, times, to);
        }
    }

    /// A start time, a duration and a price differ in almost every run.
    #[test]
    fn values_that_hardly_repeat_do_not_slow_the_fit_down() {
        for (runs, classes) in [(1000, 2), (3000, 3)] {
            let row = |i: usize| {
                let start = 2 + i;
                let duration = 2 + runs + i * 7919 % 881;
                let price = 2 + runs + 881 + i * 104_729 % 30_011;
                [i / classes % 2, start, duration, price]
            };
            let on: Vec<_> = (0..runs).map(row).collect();
            let on: Vec<&[usize]> = on.iter().map(|row| &row[..]).collect();
            let rows = Watched(flags(2 + runs + 881 + 30_011, &on), Cell::new(0));
            let mut seen = vec![0.0; runs * classes];
            for (i, seen) in seen.chunks_exact_mut(classes).enumerate() {
                seen[i % classes] = 1.0;
            }
            learn(&rows, classes, &seen);
            let passes = rows.1.get() / runs / own_blocks(classes);
            assert!(passes < 60, "{passes} passes over {runs} runs");
        }
    }

    #[test]
    fn classes_that_look_the_same_score_the_same() {
        let rows = flags(2, &[&[0], &[1]]);
        let model = learn(&rows, 2, &[3.0; 4]);
        assert_eq!(model.scores(&rows, 0), [0.0, 0.0]);
        assert_eq!(model.scores(&rows, 1), [0.0, 0.0]);
    }

    #[test]
    fn numbers_that_cannot_be_computed_with_stop_the_fit() {
        for extreme in [1e200, f64::INFINITY, f64::NAN] {
            let problem = Problem {
                rows: &Matrix::from_rows(1, [[extreme], [1.0], [-1.0]]),
                seen: &[1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
                classes: 2,
                intercepts: true,
                stop: None,
            };
            assert!(problem.solve().is_err(), "{extreme}");
        }
    }

    /// Scores of 34 against -68 leave a rounding error in the loss that is larger than what the
    /// last step gains.
    #[test]
    fn rounding_does_not_stop_the_last_step() {
        let rows = [
            [-0.54, -1468.0],
            [-0.52, 1508.0],
            [-1120.0, 4.000_000_000_000_003_6],
            [-4.88, 1_279.999_999_999_999_8],
            [12.000_000_000_000_002, 1620.0],
        ];
        let mut seen = [0.0; 15];
        for (row, class) in [0, 1, 2, 2, 1].into_iter().enumerate() {
            seen[row * 3 + class] = 1.0;
        }
        learn(&Matrix::from_rows(2, rows), 3, &seen);
    }

    #[test]
    fn a_softmax_shares_one_among_the_scores() {
        let mut scores = [1000.0, 1000.0 + 3.0_f64.ln(), f64::NEG_INFINITY];
        let total = softmax(&mut scores);
        assert_close(&scores, &[0.25, 0.75, 0.0], 1e-12);
        assert!((total - (1000.0 + 4.0_f64.ln())).abs() < 1e-12);
    }

    /// Three features, and how often each class was seen with them.
    type Seen = ([f64; 3], Vec<f64>);

    /// The number of classes, whether there are intercepts, and the rows.
    fn small_problem() -> impl Strategy<Value = (usize, bool, Vec<Seen>)> {
        (2_usize..5, any::<bool>()).prop_flat_map(|(classes, intercepts)| {
            let number = (-6_i8..7).prop_map(|v| f64::from(v) / 2.0);
            let times = (0_u8..4).prop_map(f64::from);
            let row = (
                prop::array::uniform3(number),
                prop::collection::vec(times, classes),
            );
            let rows = prop::collection::vec(row, 1..25);
            rows.prop_map(move |mut rows| {
                // An intercept has an optimum only if every class was seen.
                rows[0].1.iter_mut().for_each(|times| *times += 1.0);
                (classes, intercepts, rows)
            })
        })
    }

    /// The loss, written down as directly as possible.
    fn loss(rows: &[Seen], classes: usize, blocks: &[(Vec<f64>, f64)]) -> f64 {
        let mut loss = 0.0;
        for (weights, _) in blocks {
            loss += weights.iter().map(|w| w * w).sum::<f64>() / 2.0;
        }
        for (x, seen) in rows {
            let mut scores = vec![0.0; classes - blocks.len()];
            for (weights, intercept) in blocks {
                scores.push(weights.iter().zip(x).map(|(w, x)| w * x).sum::<f64>() + intercept);
            }
            let total: f64 = scores.iter().map(|score| score.exp()).sum();
            for (score, times) in scores.iter().zip(seen) {
                loss -= times * (score.exp() / total).ln();
            }
        }
        loss
    }

    proptest! {
        #[test]
        fn no_other_weights_fit_better(
            (classes, intercepts, rows) in small_problem(),
            moves in prop::collection::vec(-1.0..1.0, 16),
            start in prop::collection::vec(-20.0..20.0, 16),
        ) {
            let x = Matrix::from_rows(3, rows.iter().map(|(x, _)| x));
            let seen: Vec<f64> = rows.iter().flat_map(|(_, seen)| seen.clone()).collect();
            let problem = Problem { rows: &x, seen: &seen, classes, intercepts, stop: None };
            let model = problem.solve().unwrap();
            let best: Vec<_> = model.blocks().map(|(w, i)| (w.to_vec(), i)).collect();
            let least = loss(&rows, classes, &best);

            for size in [1.0, 1e-3] {
                let mut moves = moves.iter().map(|step| step * size);
                let mut other = best.clone();
                for (weights, intercept) in &mut other {
                    weights.iter_mut().for_each(|w| *w += moves.next().unwrap());
                    let moved = *intercept + moves.next().unwrap();
                    *intercept = if intercepts { moved } else { 0.0 };
                }
                prop_assert!(least <= loss(&rows, classes, &other) + 1e-12 * least);
            }

            let numbers = own_blocks(classes) * (3 + usize::from(intercepts));
            let again = problem.solve_from(start[..numbers].to_vec()).unwrap();
            for row in 0..rows.len() {
                let mut shares = [model.scores(&x, row), again.scores(&x, row)];
                shares.iter_mut().for_each(|scores| {
                    softmax(scores);
                });
                for (a, b) in shares[0].iter().zip(&shares[1]) {
                    prop_assert!((a - b).abs() < 1e-7);
                }
            }
        }
    }
}
