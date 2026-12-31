//! Numbers with their uncertainty, and the rules for reading many of them at once.

use halbrand_math::t_two_sided;
use serde::{Deserialize, Serialize};

/// 95% intervals, for one number at a time.
const Z: f64 = 1.959_963_984_540_054;
/// The chance of calling something real when it is not, for all tests of one question together.
pub const ALPHA: f64 = 0.025;

/// A number, and how far it would typically move in a study of the same size with other tasks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    /// The number.
    pub value: f64,
    /// Its standard error.
    pub error: f64,
    /// The lower end of its 95% interval.
    pub low: f64,
    /// The upper end. The ends are not cut off, so the interval of a share can go below 0 or above
    /// 1.
    pub high: f64,
}

impl Estimate {
    /// A number with this standard error and the 95% interval that follows from it.
    pub fn new(value: f64, error: f64) -> Self {
        Self {
            value,
            error,
            low: value - Z * error,
            high: value + Z * error,
        }
    }

    /// `divided` and `resampled` hold the same number for other divisions and for other tasks.
    pub fn from_resamples(divided: &[f64], resampled: &[f64], groups: usize) -> Self {
        let (value, division) = mean_and_variance(divided);
        // Each resample is divided once, so it also moves with the division. The value is a mean
        // over many divisions, so most of that part does not apply to it.
        let tasks = (mean_and_variance(resampled).1 - division).max(0.0);
        let error = (tasks + division / divided.len() as f64).sqrt();
        Self::new(value, error.max(least_error(groups)))
    }

    /// The mean of one value per group of related tasks, in a study where two values can be `range`
    /// apart.
    pub fn from_groups(values: &[f64], range: f64) -> Self {
        let groups = values.len();
        let (value, variance) = mean_and_variance(values);
        let error = (variance / groups as f64).sqrt();
        let error = error.max(least_error(groups) * range);
        // The error is itself uncertain with few groups.
        Self::new(value, error * widened_by(groups))
    }

    /// The same number with an error that is this many times as large.
    pub fn with_error(&self, times: f64) -> Self {
        let near = |end: f64| self.value + times * (end - self.value);
        Self {
            value: self.value,
            error: times * self.error,
            low: near(self.low),
            high: near(self.high),
        }
    }

    /// The chance of a value from this many groups that is this high, if the truth were `limit`.
    pub fn p_above(&self, limit: f64, groups: usize) -> f64 {
        let half = 0.5 * self.p_away_from(limit, groups);
        if self.value > limit {
            half
        } else {
            1.0 - half
        }
    }

    /// The chance of a value from this many groups that is this far from `limit`, on either side, if
    /// that were the truth. It is 5% where the 95% interval ends.
    ///
    /// The error of a few groups is itself uncertain, so a value that is many errors away is not as
    /// rare as in the normal curve (Student's t).
    pub fn p_away_from(&self, limit: f64, groups: usize) -> f64 {
        let t = (self.value - limit) / self.error * widened_by(groups);
        t_two_sided(t, groups as f64 - 1.0)
    }
}

/// Seeing nothing go wrong in n groups still leaves room for about 3 in n.
fn least_error(groups: usize) -> f64 {
    1.5 / groups as f64
}

/// How much wider the 95% interval of Student's t is than that of the normal curve.
fn widened_by(groups: usize) -> f64 {
    student(groups as f64 - 1.0) / Z
}

/// Which of these tests are real findings, so that one false finding among all of them stays rare
/// (Holm's method).
pub fn real(p: &[f64]) -> Vec<bool> {
    let mut order: Vec<usize> = (0..p.len()).collect();
    order.sort_by(|&a, &b| p[a].total_cmp(&p[b]));
    let mut found = vec![false; p.len()];
    for (i, &test) in order.iter().enumerate() {
        if p[test] > ALPHA / (p.len() - i) as f64 {
            break;
        }
        found[test] = true;
    }
    found
}

fn mean_and_variance(values: &[f64]) -> (f64, f64) {
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let squares: f64 = values.iter().map(|v| (v - mean).powi(2)).sum();
    (mean, squares / (n - 1.0))
}

/// The 97.5% point of Student's t, to three decimals from 9 degrees of freedom (Cornish-Fisher).
pub fn student(freedom: f64) -> f64 {
    let z3 = Z * Z * Z;
    let z5 = z3 * Z * Z;
    let z7 = z5 * Z * Z;
    Z + (z3 + Z) / (4.0 * freedom)
        + (5.0 * z5 + 16.0 * z3 + 3.0 * Z) / (96.0 * freedom * freedom)
        + (3.0 * z7 + 19.0 * z5 + 17.0 * z3 - 15.0 * Z) / (384.0 * freedom * freedom * freedom)
}

#[cfg(test)]
mod tests {
    use halbrand_math::Rng;

    use super::*;

    #[test]
    fn student_matches_the_published_table() {
        for (freedom, published) in [(9.0, 2.262), (15.0, 2.131), (30.0, 2.042), (100.0, 1.984)] {
            assert!((student(freedom) - published).abs() < 1e-3, "{freedom}");
        }
    }

    #[test]
    fn what_student_leaves_out_shrinks_with_the_fourth_power() {
        // From scipy.stats.t.ppf(0.975, freedom). The formula has every term up to the third power.
        let exact = [
            (20.0, 2.085_963_447_266),
            (40.0, 2.021_075_390_306),
            (60.0, 2.000_297_822_014),
        ];
        for (freedom, exact) in exact {
            let left = (student(freedom) - exact) * freedom.powi(4);
            assert!((-1.7..-1.5).contains(&left), "{freedom}: {left}");
        }
    }

    #[test]
    fn the_error_is_the_spread_between_tasks_and_a_share_of_the_spread_between_divisions() {
        // The variances are 0.02 and 0.18, so 0.16 is left for the tasks. 0.02 / 2 is added.
        let e = Estimate::from_resamples(&[0.4, 0.6], &[0.2, 0.8], 1000);
        assert!((e.value - 0.5).abs() < 1e-12);
        assert!((e.error - 0.17_f64.sqrt()).abs() < 1e-12, "{}", e.error);
    }

    #[test]
    fn holm_stops_at_the_first_test_that_fails() {
        // Limits for four tests: 0.00625, 0.00833, 0.0125, 0.025.
        assert_eq!(
            real(&[0.02, 0.001, 0.013, 0.008]),
            [false, true, false, true]
        );
        // A test at its limit counts.
        assert_eq!(real(&[ALPHA]), [true]);
        assert_eq!(real(&[]), [false; 0]);
    }

    #[test]
    fn a_mean_of_groups_has_the_textbook_interval() {
        // mean 5.5, sd 3.0277, t(9) = 2.262
        let e = Estimate::from_groups(&(1..=10).map(f64::from).collect::<Vec<_>>(), 1.0);
        assert!((e.value - 5.5).abs() < 1e-12);
        assert!((e.low - 3.334).abs() < 1e-3 && (e.high - 7.666).abs() < 1e-3);
    }

    #[test]
    fn a_chance_of_5_percent_is_an_interval_that_ends_at_zero() {
        for groups in [10, 30, 500] {
            let values: Vec<f64> = (0..groups).map(|i| f64::from(i % 3)).collect();
            let e = Estimate::from_groups(&values, 2.0);
            for end in [e.low, e.high] {
                let moved = Estimate {
                    value: e.value - end,
                    ..e
                };
                assert!(
                    (moved.p_away_from(0.0, values.len()) - 0.05).abs() < 1e-4,
                    "{groups}"
                );
            }
        }
    }

    #[test]
    fn a_test_for_one_side_counts_one() {
        let p = |value| Estimate::new(value, 1.0).p_above(0.0, 30);
        assert!((p(Z) - 0.025).abs() < 1e-5);
        assert!((p(-Z) - 0.975).abs() < 1e-5);
        assert_eq!(p(0.0), 0.5);
    }

    #[test]
    fn scores_that_do_not_change_rarely_look_as_if_they_did() {
        // 40 tasks, and 4,000 studies in which each task moves the score by -1, 0 or 1 by chance.
        let mut state = 7_u64;
        let mut third = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            f64::from((state >> 33) as u32 % 3) - 1.0
        };
        let alarms = (0..4000).filter(|_| {
            let change: Vec<f64> = (0..40).map(|_| third()).collect();
            real(&[Estimate::from_groups(&change, 1.0).p_away_from(0.0, 40)])[0]
        });
        let alarms = alarms.count();
        assert!(
            (60..=140).contains(&alarms),
            "{alarms} of 4000 is not about 1 in 40"
        );
    }

    #[test]
    fn many_agents_on_few_tasks_rarely_look_as_if_one_did() {
        // 10 agents solve each of 10 tasks with a coin toss in both harnesses, in 2,000 studies.
        let mut dice = Rng::new(1, 0);
        let mut change = || dice.below(2) as f64 - dice.below(2) as f64;
        let alarms = (0..2000).filter(|_| {
            let agents: Vec<[f64; 10]> =
                (0..10).map(|_| std::array::from_fn(|_| change())).collect();
            let pairs = (0..10).flat_map(|a| (0..a).map(move |b| [a, b]));
            let p = pairs.map(|[a, b]| {
                let change: Vec<f64> = agents[a]
                    .iter()
                    .zip(&agents[b])
                    .map(|(a, b)| a - b)
                    .collect();
                Estimate::from_groups(&change, 1.0).p_away_from(0.0, 10)
            });
            real(&p.collect::<Vec<_>>()).contains(&true)
        });
        let alarms = alarms.count();
        assert!(alarms <= 50, "{alarms} of 2000 is more than 1 in 40");
    }

    /// The pages about the check name these rates.
    #[test]
    fn a_few_tasks_that_are_solved_or_not_look_too_often_as_if_a_gap_changed() {
        // Every agent solves each task with a coin toss in every harness.
        let false_alarms = |agents: usize, harnesses: usize, tasks: usize, studies: usize| {
            let mut dice = Rng::new(2, 0);
            let pairs = |n: usize| (0..n).flat_map(|a| (0..a).map(move |b| [a, b]));
            let alarms = (0..studies).filter(|_| {
                let of_tasks = (0..tasks * agents * harnesses).map(|_| dice.below(2) as f64);
                let scores: Vec<f64> = of_tasks.collect();
                let score = |agent: usize, harness: usize, task: usize| {
                    scores[(task * agents + agent) * harnesses + harness]
                };
                let p = pairs(agents).flat_map(|[a, b]| {
                    pairs(harnesses).map(move |[x, y]| {
                        let gap = |harness, task| score(a, harness, task) - score(b, harness, task);
                        let change = (0..tasks).map(|task| gap(x, task) - gap(y, task));
                        let change = Estimate::from_groups(&change.collect::<Vec<_>>(), 1.0);
                        change.p_away_from(0.0, tasks)
                    })
                });
                real(&p.collect::<Vec<_>>()).contains(&true)
            });
            alarms.count() as f64 / studies as f64
        };
        // The exact chance is 3.31%, or 1 in 30.
        let of_two = false_alarms(2, 2, 10, 20_000);
        assert!((of_two - 0.0331).abs() < 0.004, "{of_two}");
        // In 60,000 studies it was 3.8%, or 1 in 26.
        let of_many = false_alarms(4, 4, 12, 10_000);
        assert!((of_many - 0.038).abs() < 0.006, "{of_many}");
    }

    #[test]
    fn a_perfect_small_study_is_not_certain() {
        let e = Estimate::from_resamples(&[1.0; 20], &[1.0; 200], 30);
        assert!((e.high - e.low - 0.196).abs() < 1e-3);
    }
}
