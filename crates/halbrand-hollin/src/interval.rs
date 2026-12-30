//! Confidence intervals for shares measured on related trials.

use halbrand_estel::{clopper_pearson_ci, grouped_bootstrap_ci};
use serde::{Deserialize, Serialize};

const ALPHA: f64 = 0.05;
const RESAMPLES: usize = 500;
/// With fewer groups than this, resampling them misses the truth more often than it should.
const ENOUGH_GROUPS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntervalMethod {
    /// Resamples whole groups.
    GroupedBootstrap,
    /// Counts each group as one trial, because all groups agree and resampling shows no spread.
    ExactOnGroups,
}

/// A share with its 95% confidence interval.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Interval {
    pub estimate: f64,
    pub lower: f64,
    pub upper: f64,
    pub confidence: f64,
    pub method: IntervalMethod,
    /// The independent pieces of evidence behind it.
    pub groups: usize,
    pub trials: usize,
}

impl Interval {
    /// Whether the interval is likely to be narrower than it should be.
    pub fn is_rough(&self) -> bool {
        self.method == IntervalMethod::GroupedBootstrap && self.groups < ENOUGH_GROUPS
    }
}

/// How often something happened, from `(times, trials)` for each group of related trials.
/// `None` with fewer than two groups, because one group cannot show how much groups differ.
pub fn share_interval(groups: &[(usize, usize)], seed: u64) -> Option<Interval> {
    if groups.len() < 2 {
        return None;
    }
    let shares: Vec<(f64, f64)> = groups
        .iter()
        .map(|(times, trials)| (*times as f64, *trials as f64))
        .collect();
    let resampled = grouped_bootstrap_ci(&shares, RESAMPLES, ALPHA, seed).ok()?;
    let mut found = Interval {
        estimate: resampled.mean,
        lower: resampled.lower,
        upper: resampled.upper,
        confidence: 1.0 - ALPHA,
        method: IntervalMethod::GroupedBootstrap,
        groups: groups.len(),
        trials: groups.iter().map(|(_, trials)| trials).sum(),
    };
    if found.lower == found.upper {
        let times = found.estimate * groups.len() as f64;
        let exact = |times: f64| clopper_pearson_ci(times as usize, groups.len(), ALPHA).ok();
        found.lower = exact(times.floor())?.lower;
        found.upper = exact(times.ceil())?.upper;
        found.method = IntervalMethod::ExactOnGroups;
    }
    Some(found)
}
