//! Intervals for shares, and how well probabilities match what happens.

use halbrand_math::Rng;
use serde::{Deserialize, Serialize};

use crate::beta::{beta_quantile, t_critical_squared};
use crate::error::{invalid, EstelResult};

/// Larger samples are refused, because nobody has them and rounding would spoil the answer.
const MOST_TRIALS: usize = 1_000_000_000;
const MOST_RESAMPLES: usize = 10_000_000;
const MOST_BINS: usize = 10_000;

/// A share with its two-sided `1 - alpha` interval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConfidenceInterval {
    /// The share, from 0 to 1.
    pub estimate: f64,
    /// The lower end.
    pub lower: f64,
    /// The upper end.
    pub upper: f64,
    /// How often such an interval may miss the truth. It is 0.05 for a 95% interval.
    pub alpha: f64,
    /// How many trials there are.
    pub n_units: usize,
}

/// How an interval for groups was computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupedMethod {
    /// Korn and Graubard (1998).
    KornGraubard,
}

/// A share measured on groups of related trials, with its two-sided `1 - alpha` interval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GroupedInterval {
    /// The share, from 0 to 1.
    pub estimate: f64,
    /// The lower end.
    pub lower: f64,
    /// The upper end.
    pub upper: f64,
    /// How often such an interval may miss the truth. It is 0.05 for a 95% interval.
    pub alpha: f64,
    /// How it was computed.
    pub method: GroupedMethod,
    /// How many groups there are.
    pub n_groups: usize,
    /// How many trials they have together.
    pub n_trials: usize,
    /// How many unrelated trials would say as much as these related ones.
    pub effective_trials: f64,
}

/// The spread of a ratio when whole groups are drawn again with replacement.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BootstrapCi {
    /// The ratio of all groups together.
    pub mean: f64,
    /// The lower end.
    pub lower: f64,
    /// The upper end.
    pub upper: f64,
    /// How often such an interval may miss the truth. It is 0.05 for a 95% interval.
    pub alpha: f64,
    /// How many groups there are.
    pub n_clusters: usize,
    /// How often they were drawn again.
    pub n_resamples: usize,
    /// Decides which groups were drawn.
    pub seed: u64,
}

/// One bar of a reliability diagram.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CalibrationBin {
    /// Which range it is, counted from 0.
    pub bin_index: usize,
    /// Where the range starts.
    pub lower_edge: f64,
    /// Where it ends.
    pub upper_edge: f64,
    /// How many probabilities lie in this range.
    pub support: usize,
    /// `None` if there are none.
    pub mean_predicted: Option<f64>,
    /// The share of these cases that happened. `None` if there are none.
    pub observed_frequency: Option<f64>,
}

/// How far predicted probabilities are from what happened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationReport {
    /// How many probabilities there are.
    pub n: usize,
    /// The mean squared distance between a probability and what happened, which is 1 or 0. Lower is
    /// better.
    pub brier_loss: f64,
    /// The mean distance between the probabilities in a range and how often it happened.
    pub expected_calibration_error: f64,
    /// The ranges.
    pub bins: Vec<CalibrationBin>,
}

fn check_alpha(alpha: f64) -> EstelResult<()> {
    if 0.0 < alpha && alpha < 1.0 {
        return Ok(());
    }
    invalid(format!("alpha must lie between 0 and 1 (got {alpha})"))
}

/// The highest error rate that still gives no error in `n` unrelated trials with chance `alpha`.
///
/// At `alpha = 0.05` that is about `3 / n`.
pub fn zero_error_upper_bound(n: usize, alpha: f64) -> EstelResult<f64> {
    check_alpha(alpha)?;
    if n == 0 {
        return invalid("an upper bound on the error rate needs at least 1 trial");
    }
    // The same as 1 - alpha^(1/n), but exact for large n too.
    Ok(-(alpha.ln() / n as f64).exp_m1())
}

/// The Clopper-Pearson limits. Neither count has to be whole.
fn exact_limits(successes: f64, trials: f64, alpha: f64) -> (f64, f64) {
    let failures = trials - successes;
    let lower = if successes <= 0.0 {
        0.0
    } else {
        beta_quantile(alpha / 2.0, successes, failures + 1.0)
    };
    let upper = if failures <= 0.0 {
        1.0
    } else {
        1.0 - beta_quantile(alpha / 2.0, failures, successes + 1.0)
    };
    (lower, upper)
}

/// The exact Clopper-Pearson interval for `k` successes in `n` unrelated trials.
pub fn clopper_pearson_ci(k: usize, n: usize, alpha: f64) -> EstelResult<ConfidenceInterval> {
    check_alpha(alpha)?;
    if n == 0 || k > n || n > MOST_TRIALS {
        return invalid(format!(
            "an interval needs between 1 and {MOST_TRIALS} trials and no more successes than \
             trials (got {k} successes in {n} trials)"
        ));
    }
    let (lower, upper) = exact_limits(k as f64, n as f64, alpha);
    Ok(ConfidenceInterval {
        estimate: k as f64 / n as f64,
        lower,
        upper,
        alpha,
        n_units: n,
    })
}

/// An interval for a share, from the `(successes, trials)` of each group of related trials.
///
/// This is the exact interval on the number of unrelated trials that would vary as much as the
/// groups do, corrected for how few groups that variation is measured on (Korn and Graubard 1998).
/// If the groups do not vary at all, each one counts as a single trial. So a perfect score never
/// gives an interval without width.
///
/// A large group next to small ones decides most of the share, so the groups count as fewer than
/// there are: as many as there would be if all had the same size and the share varied as much.
///
/// In simulations a 95% interval holds the truth in at least 94% of studies, from 3 groups on and
/// with sizes from 1 to 231. The exception is a share that a few hopeless groups among nearly
/// perfect ones decide. There it can hold in fewer than half of all studies, because the others
/// have none of the hopeless groups by chance.
pub fn grouped_interval(groups: &[(usize, usize)], alpha: f64) -> EstelResult<GroupedInterval> {
    check_alpha(alpha)?;
    if let Some((successes, trials)) = groups.iter().find(|(successes, trials)| successes > trials)
    {
        return invalid(format!(
            "a group has {successes} successes in only {trials} trials"
        ));
    }
    // A group without trials says nothing.
    let groups: Vec<_> = groups.iter().filter(|(_, trials)| *trials > 0).collect();
    let n_trials = groups
        .iter()
        .try_fold(0usize, |total, (_, trials)| total.checked_add(*trials))
        .filter(|n| (1..=MOST_TRIALS).contains(n));
    let Some(n_trials) = n_trials else {
        return invalid(format!(
            "an interval needs between 1 and {MOST_TRIALS} trials"
        ));
    };
    let successes: usize = groups.iter().map(|(successes, _)| successes).sum();
    let trials = n_trials as f64;
    let sizes: f64 = groups.iter().map(|(_, t)| (*t as f64).powi(2)).sum();
    let equal_groups = trials * trials / sizes;
    let share = successes as f64 / trials;

    // How far each group is from the overall share, in whole numbers so that equal stays equal.
    let times = |a: usize, b: usize| a as u64 * b as u64;
    let off = |(s, t): &&(usize, usize)| {
        times(*s, n_trials).abs_diff(times(successes, *t)) as f64 / trials
    };
    let squares: f64 = groups.iter().map(off).map(|off| off * off).sum();
    let variance = equal_groups / (equal_groups - 1.0) * squares / (trials * trials);
    let varies = groups.len() > 1 && variance > 0.0 && 0 < successes && successes < n_trials;
    let effective_trials = if varies {
        let unrelated = share * (1.0 - share) / variance;
        let few_groups =
            t_critical_squared(alpha, trials - 1.0) / t_critical_squared(alpha, equal_groups - 1.0);
        (unrelated * few_groups).clamp(1.0, trials)
    } else {
        equal_groups
    };
    let (lower, upper) = exact_limits(share * effective_trials, effective_trials, alpha);
    Ok(GroupedInterval {
        estimate: share,
        lower,
        upper,
        alpha,
        method: GroupedMethod::KornGraubard,
        n_groups: groups.len(),
        n_trials,
        effective_trials,
    })
}

/// The percentile bootstrap of a ratio, from the `(numerator, denominator)` of each group.
///
/// It is too narrow with few groups: at 5 groups a 95% interval holds the truth about three times
/// in four. Use [`grouped_interval`] for a share.
pub fn grouped_bootstrap_ci(
    clusters: &[(f64, f64)],
    n_resamples: usize,
    alpha: f64,
    seed: u64,
) -> EstelResult<BootstrapCi> {
    check_alpha(alpha)?;
    if !(20..=MOST_RESAMPLES).contains(&n_resamples) {
        return invalid(format!(
            "n_resamples must lie between 20 and {MOST_RESAMPLES} (got {n_resamples})"
        ));
    }
    let usable = |(num, den): &(f64, f64)| num.is_finite() && den.is_finite() && *den >= 0.0;
    if let Some((num, den)) = clusters.iter().find(|c| !usable(c)) {
        return invalid(format!(
            "every group needs a finite numerator and a denominator of 0 or more (got {num}, {den})"
        ));
    }
    let ratio = |rows: &mut dyn Iterator<Item = (f64, f64)>| {
        let (num, den) = rows.fold((0.0, 0.0), |(n, d), (num, den)| (n + num, d + den));
        (den > 0.0).then_some(num / den)
    };
    let Some(mean) = ratio(&mut clusters.iter().copied()) else {
        return invalid("the denominators of the groups must add up to more than 0");
    };

    let mut rng = Rng::new(seed, 0);
    let m = clusters.len();
    let mut estimates: Vec<f64> = (0..n_resamples)
        .filter_map(|_| ratio(&mut (0..m).map(|_| clusters[rng.below(m)])))
        .collect();
    if estimates.is_empty() {
        return invalid("no resample had a denominator above 0");
    }
    if !mean.is_finite() || !estimates.iter().all(|e| e.is_finite()) {
        return invalid("the values of the groups are too large to add up or divide");
    }
    estimates.sort_by(f64::total_cmp);
    // Alpha lies between 0 and 1, so both places are within the list.
    let count = estimates.len() as f64;
    let lower = (alpha / 2.0 * count).floor() as usize;
    let upper = (((1.0 - alpha / 2.0) * count).ceil() as usize).saturating_sub(1);

    Ok(BootstrapCi {
        mean,
        lower: estimates[lower],
        upper: estimates[upper],
        alpha,
        n_clusters: m,
        n_resamples,
        seed,
    })
}

/// The Brier score and a reliability diagram for probabilities of yes-or-no outcomes.
pub fn brier_calibration(
    probs: &[f64],
    outcomes: &[bool],
    num_bins: usize,
) -> EstelResult<CalibrationReport> {
    if probs.is_empty() || probs.len() != outcomes.len() {
        return invalid(format!(
            "calibration needs one outcome for each probability (got {} probabilities and {} \
             outcomes)",
            probs.len(),
            outcomes.len()
        ));
    }
    if !(1..=MOST_BINS).contains(&num_bins) {
        return invalid(format!(
            "num_bins must lie between 1 and {MOST_BINS} (got {num_bins})"
        ));
    }
    let n = probs.len();
    let mut brier_sum = 0.0;
    let mut bin_sum_p = vec![0.0; num_bins];
    let mut bin_sum_y = vec![0.0; num_bins];
    let mut bin_count = vec![0usize; num_bins];

    for (&p, &y) in probs.iter().zip(outcomes.iter()) {
        if !(0.0..=1.0).contains(&p) {
            return invalid(format!("a probability must lie between 0 and 1 (got {p})"));
        }
        let yf = if y { 1.0 } else { 0.0 };
        brier_sum += (p - yf).powi(2);
        let idx = ((p * (num_bins as f64)).floor() as usize).min(num_bins - 1);
        bin_sum_p[idx] += p;
        bin_sum_y[idx] += yf;
        bin_count[idx] += 1;
    }

    let mut bins = Vec::with_capacity(num_bins);
    let mut ece = 0.0;
    for i in 0..num_bins {
        let lower_edge = (i as f64) / (num_bins as f64);
        let upper_edge = ((i + 1) as f64) / (num_bins as f64);
        let support = bin_count[i];
        let average = |sum: f64| (support > 0).then_some(sum / support as f64);
        let mean_predicted = average(bin_sum_p[i]);
        let observed_frequency = average(bin_sum_y[i]);
        if let (Some(predicted), Some(observed)) = (mean_predicted, observed_frequency) {
            ece += support as f64 / n as f64 * (predicted - observed).abs();
        }
        bins.push(CalibrationBin {
            bin_index: i,
            lower_edge,
            upper_edge,
            support,
            mean_predicted,
            observed_frequency,
        });
    }

    Ok(CalibrationReport {
        n,
        brier_loss: brier_sum / (n as f64),
        expected_calibration_error: ece,
        bins,
    })
}
