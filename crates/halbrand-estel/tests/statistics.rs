//! Intervals against reference values, their own definition, and simulated studies.

use halbrand_estel::{
    brier_calibration, clopper_pearson_ci, empirical_ceiling, grouped_bootstrap_ci,
    grouped_interval, zero_error_upper_bound,
};
use proptest::prelude::*;

fn assert_close(got: f64, expected: f64) {
    assert!((got - expected).abs() < 1e-9, "{got} is not {expected}");
}

/// The chance of `from..=to` successes in `n` trials, term by term.
fn binomial(n: usize, from: usize, to: usize, p: f64) -> f64 {
    if p > 0.5 {
        // Counting failures keeps the first term away from zero.
        return binomial(n, n - to, n - from, 1.0 - p);
    }
    let mut term = (1.0 - p).powi(n as i32);
    let mut sum = 0.0;
    for k in 0..=to {
        if k >= from {
            sum += term;
        }
        term *= (n - k) as f64 / (k + 1) as f64 * p / (1.0 - p);
    }
    sum
}

proptest! {
    /// By definition, `k` or more successes have chance `alpha / 2` at the lower limit, and `k` or
    /// fewer have it at the upper one.
    #[test]
    fn exact_limits_meet_their_definition(n in 1usize..120, share in 0.0..=1.0f64, alpha in 0.001..0.5f64) {
        let k = (share * n as f64).round() as usize;
        let ci = clopper_pearson_ci(k, n, alpha).unwrap();
        if k == 0 {
            prop_assert_eq!(ci.lower, 0.0);
        } else {
            prop_assert!((binomial(n, k, n, ci.lower) - alpha / 2.0).abs() < 1e-9);
        }
        if k == n {
            prop_assert_eq!(ci.upper, 1.0);
        } else {
            prop_assert!((binomial(n, 0, k, ci.upper) - alpha / 2.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_grouped_interval_holds_its_share_and_has_width(
        groups in prop::collection::vec((0usize..6, 0usize..6), 1..12)
    ) {
        let groups: Vec<_> = groups.into_iter().map(|(right, wrong)| (right, right + wrong)).collect();
        prop_assume!(groups.iter().any(|(_, trials)| *trials > 0));
        let ci = grouped_interval(&groups, 0.05).unwrap();
        prop_assert!(0.0 <= ci.lower && ci.lower <= ci.estimate);
        prop_assert!(ci.estimate <= ci.upper && ci.upper <= 1.0);
        prop_assert!(ci.upper - ci.lower > 0.05);
        prop_assert!((1.0..=ci.n_trials as f64).contains(&ci.effective_trials));

        let reversed: Vec<_> = groups.iter().rev().copied().collect();
        let mirrored: Vec<_> = groups.iter().map(|(right, trials)| (trials - right, *trials)).collect();
        let reversed = grouped_interval(&reversed, 0.05).unwrap();
        let mirrored = grouped_interval(&mirrored, 0.05).unwrap();
        prop_assert!((ci.lower - reversed.lower).abs() < 1e-9);
        prop_assert!((ci.lower - (1.0 - mirrored.upper)).abs() < 1e-9);
    }
}

#[test]
fn exact_interval_matches_reference_values() {
    let ci = clopper_pearson_ci(8, 10, 0.05).unwrap();
    assert_eq!((ci.estimate, ci.n_units, ci.alpha), (0.8, 10, 0.05));
    assert_close(ci.lower, 0.443_904_537_692_358_5);
    assert_close(ci.upper, 0.974_789_273_673_166_6);
    // Large samples answer at once.
    let ci = clopper_pearson_ci(500_000_000, 1_000_000_000, 0.05).unwrap();
    assert!((ci.lower - 0.499_969).abs() < 1e-6 && (ci.upper - 0.500_031).abs() < 1e-6);
}

/// The expected limits are from the published formulas, worked out with SciPy.
#[test]
fn grouped_interval_matches_reference_values() {
    let ci = grouped_interval(&[(4, 4), (3, 4), (4, 4), (2, 4), (4, 4)], 0.05).unwrap();
    assert_close(ci.estimate, 0.85);
    assert_close(ci.effective_trials, 7.2457015502543305);
    assert_close(ci.lower, 0.4226097402212421);
    assert_close(ci.upper, 0.995096918788229);
    assert_eq!((ci.n_groups, ci.n_trials), (5, 20));
}

/// Four perfect groups are four pieces of evidence, however many trials each one has.
#[test]
fn a_perfect_score_still_has_an_interval() {
    let perfect = grouped_interval(&[(18, 18); 4], 0.05).unwrap();
    let four = clopper_pearson_ci(4, 4, 0.05).unwrap();
    assert_eq!((perfect.lower, perfect.upper), (four.lower, 1.0));
    assert_close(perfect.lower, 0.025f64.powf(0.25));

    // Equal shares count the same way, even where the share is no exact fraction.
    let equal = grouped_interval(&[(1, 3); 3], 0.05).unwrap();
    assert_eq!(equal.effective_trials, 3.0);
    // One group cannot show how much groups differ.
    let one = grouped_interval(&[(9, 10), (0, 0)], 0.05).unwrap();
    assert_eq!((one.n_groups, one.effective_trials), (1, 1.0));
}

/// Half of the trials are in one group, so the four groups say as much as three equal ones.
#[test]
fn a_large_group_does_not_count_like_many() {
    let sizes = [3, 1, 1, 1];
    let perfect = grouped_interval(&sizes.map(|n| (n, n)), 0.05).unwrap();
    assert_eq!((perfect.n_groups, perfect.effective_trials), (4, 3.0));

    // One trial beside a billion others adds nothing, and must not break the arithmetic.
    let lopsided = grouped_interval(&[(0, 1), (500_000_000, 999_999_999)], 0.05).unwrap();
    assert_eq!(lopsided.effective_trials, 1.0);
    assert!(lopsided.lower < 0.02 && lopsided.upper > 0.98);
}

struct Draws(u64);

impl Draws {
    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// The accuracy of one group, from a beta distribution with whole shapes.
    fn beta(&mut self, a: usize, b: usize) -> f64 {
        let mut gamma = |shape| {
            (0..shape)
                .map(|_| -(1.0 - self.uniform()).ln())
                .sum::<f64>()
        };
        let (x, y) = (gamma(a), gamma(b));
        x / (x + y)
    }

    fn successes(&mut self, trials: usize, p: f64) -> usize {
        (0..trials).filter(|_| self.uniform() < p).count()
    }
}

/// How often a 95% interval holds the true share, in studies whose groups differ in difficulty.
fn coverage(a: usize, b: usize, sizes: &[usize]) -> f64 {
    const STUDIES: usize = 1000;
    let mut draws = Draws(111);
    let truth = a as f64 / (a + b) as f64;
    let held = (0..STUDIES).filter(|_| {
        let group = |&trials: &usize| {
            let p = draws.beta(a, b);
            (draws.successes(trials, p), trials)
        };
        let study: Vec<(usize, usize)> = sizes.iter().map(group).collect();
        let ci = grouped_interval(&study, 0.05).unwrap();
        ci.lower <= truth && truth <= ci.upper
    });
    held.count() as f64 / STUDIES as f64
}

#[test]
fn a_95_percent_interval_holds_the_truth_with_few_groups_too() {
    let equal = |groups: usize, trials: usize| vec![trials; groups];
    // The tasks of each repository in SWE-bench Verified.
    let repositories = vec![231, 75, 44, 34, 32, 22, 22, 19, 10, 8, 2, 1];
    let studies = [
        equal(4, 18),
        equal(6, 4),
        equal(10, 18),
        equal(20, 6),
        vec![48, 24, 12, 6],
        vec![48, 48, 24, 24, 12, 12, 6, 6, 6, 6],
        repositories[..4].to_vec(),
        repositories,
    ];
    std::thread::scope(|scope| {
        for sizes in &studies {
            scope.spawn(move || {
                for (a, b) in [(8, 2), (19, 1), (3, 1), (1, 1)] {
                    let share = coverage(a, b, sizes);
                    println!("beta({a}, {b}), groups of {sizes:?}: {share}");
                    assert!(share >= 0.93, "beta({a}, {b}), {sizes:?}: {share}");
                }
            });
        }
    });
}

#[test]
fn zero_errors_still_allow_some() {
    assert_close(
        zero_error_upper_bound(27, 0.05).unwrap(),
        0.105_019_230_176_344,
    );
    assert_close(zero_error_upper_bound(1, 0.05).unwrap(), 0.95);
    let tiny = zero_error_upper_bound(100_000_000_000_000_000, 0.05).unwrap();
    assert!(
        (tiny / 2.995_732_273_553_991e-17 - 1.0).abs() < 1e-12,
        "{tiny}"
    );
}

#[test]
fn the_bootstrap_draws_whole_groups() {
    let clusters = [(4.0, 4.0), (3.0, 4.0), (4.0, 4.0), (2.0, 4.0), (4.0, 4.0)];
    let ci = grouped_bootstrap_ci(&clusters, 500, 0.05, 111).unwrap();
    assert_eq!((ci.mean, ci.lower, ci.upper), (0.85, 0.65, 1.0));
    assert_eq!(ci, grouped_bootstrap_ci(&clusters, 500, 0.05, 111).unwrap());

    // Half of all draws from two opposite groups give 0.5, so the middle tenth does.
    let ci = grouped_bootstrap_ci(&[(0.0, 1.0), (1.0, 1.0)], 500, 0.9, 1).unwrap();
    assert_eq!((ci.lower, ci.upper), (0.5, 0.5));
    for alpha in [f64::MIN_POSITIVE, 1.0 - f64::EPSILON] {
        let ci = grouped_bootstrap_ci(&clusters, 500, alpha, 111).unwrap();
        assert!(ci.lower <= ci.upper);
    }
}

#[test]
fn calibration_compares_probabilities_with_outcomes() {
    let outcomes = [true, true, false, false];
    let report = brier_calibration(&[0.9, 0.8, 0.2, 0.1], &outcomes, 5).unwrap();
    assert_close(report.brier_loss, 0.025);
    assert_close(report.expected_calibration_error, 0.15);
    let support: Vec<usize> = report.bins.iter().map(|b| b.support).collect();
    assert_eq!(support, [1, 1, 0, 0, 2]);
    let edges = report.bins.iter().map(|b| (b.lower_edge, b.upper_edge));
    let expected = [(0.0, 0.2), (0.2, 0.4), (0.4, 0.6), (0.6, 0.8), (0.8, 1.0)];
    assert_eq!(edges.collect::<Vec<_>>(), expected);
    let predicted: Vec<_> = report.bins.iter().map(|b| b.mean_predicted).collect();
    assert_eq!(predicted[..4], [Some(0.1), Some(0.2), None, None]);
    assert_close(predicted[4].unwrap(), 0.85);
    let observed: Vec<_> = report.bins.iter().map(|b| b.observed_frequency).collect();
    assert_eq!(observed, [Some(0.0), Some(0.0), None, None, Some(1.0)]);

    let certain = brier_calibration(&[1.0, 0.0], &[true, false], 5).unwrap();
    let support: Vec<usize> = certain.bins.iter().map(|b| b.support).collect();
    assert_eq!((support, certain.brier_loss), (vec![1, 0, 0, 0, 1], 0.0));
}

#[test]
fn a_ceiling_gives_every_key_its_most_frequent_label() {
    let rows = [
        ("k1", "A"),
        ("k1", "A"),
        ("k1", "A"),
        ("k1", "B"),
        ("k2", "B"),
        ("k2", "B"),
        ("k3", "A"),
        ("k3", "B"),
        ("k4", "A"),
    ];
    let rows = rows.map(|(k, l)| (k.to_string(), l.to_string()));
    let report = empirical_ceiling(&rows).unwrap();
    assert_eq!(
        (
            report.n,
            report.best_forced_correct,
            report.unavoidable_errors
        ),
        (9, 7, 2)
    );
    assert_eq!((report.distinct_keys, report.singleton_keys), (4, 1));
    assert_eq!(report.conflicting_keys, ["k1", "k3"]);
    assert!(empirical_ceiling(&[]).is_err());
}

#[test]
fn input_that_makes_no_sense_is_refused() {
    let huge = 1usize << 62;
    let refused = |clusters: &[(f64, f64)], resamples| {
        grouped_bootstrap_ci(clusters, resamples, 0.05, 1)
            .unwrap_err()
            .to_string()
    };
    assert!(refused(&[(1.0, 1.0)], huge).contains("between 20 and 10000000"));
    assert!(refused(&[(1.0, 1.0)], 19).contains("between 20 and 10000000"));
    for bad in [f64::NAN, f64::INFINITY] {
        assert!(refused(&[(bad, 1.0), (1.0, 1.0)], 100).contains("finite numerator"));
        assert!(refused(&[(1.0, bad), (1.0, 1.0)], 100).contains("finite numerator"));
    }
    assert!(refused(&[(1.0, -1.0), (1.0, 5.0)], 100).contains("0 or more (got 1, -1)"));
    assert!(refused(&[(1.0, 0.0)], 100).contains("add up to more than 0"));
    assert!(refused(&[], 100).contains("add up to more than 0"));
    assert!(refused(&[(1e308, 1.0), (1e308, 1.0)], 100).contains("too large"));
    assert!(refused(&[(1.7e308, 1.0), (-1.7e308, 1.0)], 100).contains("too large"));

    for alpha in [0.0, 1.0, -0.1, f64::NAN] {
        assert!(zero_error_upper_bound(5, alpha).is_err());
        assert!(clopper_pearson_ci(1, 5, alpha).is_err());
        assert!(grouped_interval(&[(1, 5)], alpha).is_err());
        assert!(grouped_bootstrap_ci(&[(1.0, 1.0)], 100, alpha, 1).is_err());
    }
    assert!(zero_error_upper_bound(0, 0.05).is_err());
    assert!(clopper_pearson_ci(6, 5, 0.05).is_err());
    assert!(clopper_pearson_ci(0, 0, 0.05).is_err());
    assert!(clopper_pearson_ci(huge, huge, 0.05).is_err());
    assert!(grouped_interval(&[], 0.05).is_err());
    assert!(grouped_interval(&[(0, 0)], 0.05).is_err());
    assert!(grouped_interval(&[(2, 1)], 0.05).is_err());
    assert!(grouped_interval(&[(0, usize::MAX), (0, usize::MAX)], 0.05).is_err());

    assert!(brier_calibration(&[0.5], &[true], huge).is_err());
    assert!(brier_calibration(&[0.5], &[true], 0).is_err());
    assert!(brier_calibration(&[0.5], &[true, false], 5).is_err());
    assert!(brier_calibration(&[], &[], 5).is_err());
    for bad in [f64::NAN, -0.1, 1.1] {
        assert!(brier_calibration(&[bad], &[true], 5).is_err());
    }
}
