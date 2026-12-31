//! Numbers with their uncertainty, and the rules for reading many of them at once.

use serde::{Deserialize, Serialize};

/// 95% intervals, for one number at a time.
const Z: f64 = 1.959_963_984_540_054;
/// The chance of calling something real when it is not, for all tests of one question together.
pub const ALPHA: f64 = 0.025;

/// A number, and how far it would typically move in a study of the same size with other tasks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    pub value: f64,
    pub error: f64,
    pub low: f64,
    pub high: f64,
}

impl Estimate {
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
        // Seeing nothing go wrong in n tasks still leaves room for about 3 in n.
        let least = 1.5 / groups as f64;
        let error = (tasks + division / divided.len() as f64).sqrt();
        Self::new(value, error.max(least))
    }

    /// The mean of one value per group of related tasks.
    pub fn from_groups(values: &[f64]) -> Self {
        let n = values.len() as f64;
        let (value, variance) = mean_and_variance(values);
        // The error is itself uncertain with few groups (Student's t).
        let widen = student(n - 1.0) / Z;
        Self::new(value, (variance / n).sqrt().max(1.5 / n) * widen)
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

    /// The chance of a value this high if the truth were `limit`.
    pub fn p_above(&self, limit: f64) -> f64 {
        0.5 * libm::erfc((self.value - limit) / self.error / std::f64::consts::SQRT_2)
    }

    /// The chance of a value this far from zero, on either side, if the truth were zero.
    pub fn p_not_zero(&self) -> f64 {
        libm::erfc(self.value.abs() / self.error / std::f64::consts::SQRT_2)
    }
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
        let e = Estimate::from_groups(&(1..=10).map(f64::from).collect::<Vec<_>>());
        assert!((e.value - 5.5).abs() < 1e-12);
        assert!((e.low - 3.334).abs() < 1e-3 && (e.high - 7.666).abs() < 1e-3);
    }

    #[test]
    fn only_the_test_for_both_sides_counts_both() {
        for sign in [1.0, -1.0] {
            assert!((Estimate::new(sign * Z, 1.0).p_not_zero() - 0.05).abs() < 1e-9);
        }
        assert!((Estimate::new(Z, 1.0).p_above(0.0) - 0.025).abs() < 1e-9);
        assert!((Estimate::new(-Z, 1.0).p_above(0.0) - 0.975).abs() < 1e-9);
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
            real(&[Estimate::from_groups(&change).p_not_zero()])[0]
        });
        let alarms = alarms.count();
        assert!(
            (60..=140).contains(&alarms),
            "{alarms} of 4000 is not about 1 in 40"
        );
    }

    #[test]
    fn a_perfect_small_study_is_not_certain() {
        let e = Estimate::from_resamples(&[1.0; 20], &[1.0; 200], 30);
        assert!((e.high - e.low - 0.196).abs() < 1e-3);
    }
}
