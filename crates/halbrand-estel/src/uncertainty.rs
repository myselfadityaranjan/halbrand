use serde::{Deserialize, Serialize};

use crate::frontier::{EstelError, EstelResult};

/// Two-sided or one-sided confidence interval for an empirical error or coverage rate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConfidenceInterval {
    pub estimate: f64,
    pub lower: f64,
    pub upper: f64,
    pub alpha: f64,
    pub n_units: usize,
}

/// Cluster-grouped bootstrap uncertainty summary.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BootstrapCi {
    pub mean: f64,
    pub lower: f64,
    pub upper: f64,
    pub alpha: f64,
    pub n_clusters: usize,
    pub n_resamples: usize,
    pub seed: u64,
}

/// One bin of a reliability diagram for held-out probability calibration (Blueprint p. 30).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CalibrationBin {
    pub bin_index: usize,
    pub lower_edge: f64,
    pub upper_edge: f64,
    pub support: usize,
    pub mean_predicted: f64,
    pub observed_frequency: f64,
}

/// Proper Brier calibration loss and reliability bins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationReport {
    pub n: usize,
    pub brier_loss: f64,
    pub expected_calibration_error: f64,
    pub bins: Vec<CalibrationBin>,
}

/// Exact one-sided `(1 - alpha)` upper bound on error rate when 0 errors are observed in `n`
/// independent Bernoulli trials: `1 - alpha^(1/n)` (Blueprint p. 31).
///
/// At `alpha = 0.05`: `n = 27 -> ~0.1050`, `n = 300 -> ~0.00994`, `n = 3000 -> ~0.000998`.
pub fn zero_error_upper_bound(n: usize, alpha: f64) -> EstelResult<f64> {
    if n == 0 || !(0.0 < alpha && alpha < 1.0) {
        return Err(EstelError::InvalidParameter {
            detail: format!("require n >= 1 and 0 < alpha < 1 (got n={n}, alpha={alpha})"),
        });
    }
    Ok(1.0 - alpha.powf(1.0 / (n as f64)))
}

fn log_gamma_int(k: usize) -> f64 {
    // Exact log((k-1)!) via direct sum for small k or Stirling's series for large k
    if k <= 1 {
        return 0.0;
    }
    if k <= 256 {
        (2..k).map(|i| (i as f64).ln()).sum()
    } else {
        let x = k as f64;
        (x - 0.5) * x.ln() - x + 0.5 * (2.0 * std::f64::consts::PI).ln()
            + 1.0 / (12.0 * x)
            - 1.0 / (360.0 * x.powi(3))
    }
}

fn log_choose(n: usize, k: usize) -> f64 {
    log_gamma_int(n + 1) - log_gamma_int(k + 1) - log_gamma_int(n - k + 1)
}

fn binom_pmf(n: usize, k: usize, p: f64) -> f64 {
    if p <= 0.0 {
        return if k == 0 { 1.0 } else { 0.0 };
    }
    if p >= 1.0 {
        return if k == n { 1.0 } else { 0.0 };
    }
    let lp = log_choose(n, k) + (k as f64) * p.ln() + ((n - k) as f64) * (1.0 - p).ln();
    lp.exp()
}

fn binom_cdf_le(n: usize, k: usize, p: f64) -> f64 {
    (0..=k).map(|i| binom_pmf(n, i, p)).sum::<f64>().min(1.0)
}

fn binom_cdf_ge(n: usize, k: usize, p: f64) -> f64 {
    (k..=n).map(|i| binom_pmf(n, i, p)).sum::<f64>().min(1.0)
}

/// Exact two-sided `(1 - alpha)` Clopper-Pearson confidence interval for `k` successes in `n` trials.
pub fn clopper_pearson_ci(k: usize, n: usize, alpha: f64) -> EstelResult<ConfidenceInterval> {
    if n == 0 || k > n || !(0.0 < alpha && alpha < 1.0) {
        return Err(EstelError::InvalidParameter {
            detail: format!("invalid Clopper-Pearson params: k={k}, n={n}, alpha={alpha}"),
        });
    }
    let half = alpha / 2.0;

    let lower = if k == 0 {
        0.0
    } else {
        let mut lo = 0.0;
        let mut hi = (k as f64) / (n as f64);
        for _ in 0..64 {
            let mid = 0.5 * (lo + hi);
            if binom_cdf_ge(n, k, mid) < half {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    };

    let upper = if k == n {
        1.0
    } else {
        let mut lo = (k as f64) / (n as f64);
        let mut hi = 1.0;
        for _ in 0..64 {
            let mid = 0.5 * (lo + hi);
            if binom_cdf_le(n, k, mid) < half {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        0.5 * (lo + hi)
    };

    Ok(ConfidenceInterval {
        estimate: (k as f64) / (n as f64),
        lower,
        upper,
        alpha,
        n_units: n,
    })
}

/// Deterministic xorshift64* PRNG for reproducible cluster bootstrap resampling.
struct Rng64(u64);

impl Rng64 {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 { 0x9e3779b97f4a7c15 } else { seed })
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545f4914f6cdd1d)
    }
    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }
}

/// Cluster-aware percentile bootstrap preserving full task blocks, application families,
/// or participants as the independent resampling unit (Blueprint p. 31).
///
/// Each element of `clusters` is `(numerator, denominator)` for one independent group.
pub fn grouped_bootstrap_ci(
    clusters: &[(f64, f64)],
    n_resamples: usize,
    alpha: f64,
    seed: u64,
) -> EstelResult<BootstrapCi> {
    if clusters.is_empty() || n_resamples < 20 || !(0.0 < alpha && alpha < 1.0) {
        return Err(EstelError::InvalidParameter {
            detail: "require nonempty clusters, n_resamples >= 20, and 0 < alpha < 1".to_string(),
        });
    }
    let total_den: f64 = clusters.iter().map(|&(_, d)| d).sum();
    if total_den <= 0.0 {
        return Err(EstelError::InvalidParameter {
            detail: "sum of cluster denominators must be positive".to_string(),
        });
    }
    let point_mean = clusters.iter().map(|&(num, _)| num).sum::<f64>() / total_den;

    let mut rng = Rng64::new(seed);
    let m = clusters.len();
    let mut estimates = Vec::with_capacity(n_resamples);

    for _ in 0..n_resamples {
        let mut num = 0.0;
        let mut den = 0.0;
        for _ in 0..m {
            let (cn, cd) = clusters[rng.next_usize(m)];
            num += cn;
            den += cd;
        }
        if den > 0.0 {
            estimates.push(num / den);
        }
    }
    if estimates.is_empty() {
        return Err(EstelError::InvalidParameter {
            detail: "all bootstrap resamples had zero denominator".to_string(),
        });
    }
    estimates.sort_by(|a, b| a.total_cmp(b));
    let lo_idx = (((alpha / 2.0) * (estimates.len() as f64)).floor() as usize)
        .min(estimates.len() - 1);
    let hi_idx = ((((1.0 - alpha / 2.0) * (estimates.len() as f64)).ceil() as usize)
        .saturating_sub(1))
    .min(estimates.len() - 1);

    Ok(BootstrapCi {
        mean: point_mean,
        lower: estimates[lo_idx],
        upper: estimates[hi_idx],
        alpha,
        n_clusters: m,
        n_resamples,
        seed,
    })
}

/// Computes proper Brier score and binned reliability diagram on held-out probability predictions.
pub fn brier_calibration(
    probs: &[f64],
    outcomes: &[bool],
    num_bins: usize,
) -> EstelResult<CalibrationReport> {
    if probs.is_empty() || probs.len() != outcomes.len() || num_bins == 0 {
        return Err(EstelError::InvalidParameter {
            detail: "require equal nonempty probs/outcomes and num_bins >= 1".to_string(),
        });
    }
    let n = probs.len();
    let mut brier_sum = 0.0;
    let mut bin_sum_p = vec![0.0; num_bins];
    let mut bin_sum_y = vec![0.0; num_bins];
    let mut bin_count = vec![0usize; num_bins];

    for (&p, &y) in probs.iter().zip(outcomes.iter()) {
        if !(0.0..=1.0).contains(&p) || !p.is_finite() {
            return Err(EstelError::InvalidParameter {
                detail: format!("predicted probability {p} out of [0, 1]"),
            });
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
        let (mean_predicted, observed_frequency) = if support > 0 {
            let mp = bin_sum_p[i] / (support as f64);
            let of = bin_sum_y[i] / (support as f64);
            ece += ((support as f64) / (n as f64)) * (mp - of).abs();
            (mp, of)
        } else {
            (0.0, 0.0)
        };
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
