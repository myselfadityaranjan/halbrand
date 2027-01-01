//! When a model may name an agent, and when it has to stay silent.

use halbrand_math::{deviation, largest, mean, quantile, Matrix};
use serde::{Deserialize, Serialize};

const TOP_SCORES: [f64; 9] = [0.5, 0.55, 0.6, 0.65, 0.7, 0.75, 0.8, 0.85, 0.9];
const ADAPTIVE_TOP_SCORES: [f64; 13] = [
    0.5, 0.55, 0.6, 0.65, 0.7, 0.75, 0.8, 0.85, 0.9, 0.925, 0.95, 0.975, 0.99,
];
const ADAPTIVE_MARGIN_GAPS: [f64; 4] = [0.05, 0.10, 0.20, 0.35];
const DISTANCE_SHARES: [f64; 4] = [0.90, 0.95, 0.99, 1.0];
const ADAPTIVE_DISTANCE_SHARES: [f64; 10] =
    [0.50, 0.65, 0.75, 0.80, 0.85, 0.90, 0.95, 0.98, 0.99, 1.0];
const USUAL_DISTANCE: f64 = 4.5;
/// A column of fit trials that varies less than this is not used to scale distances.
const SMALLEST_SPREAD: f64 = 1e-6;
/// Shrinkage weight on the per-class variance relative to the pooled variance (Ledoit-Wolf style).
const CLASS_VARIANCE_WEIGHT: f64 = 0.75;

/// Whether a model may name agents at all, and if not, why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateStatus {
    /// Names stayed within the outsider limit and were worth more than silence.
    Open,
    /// The model was never calibrated.
    NotCalibrated,
    /// No known run for calibration could be used.
    NoCalibrationTrials,
    /// No run of an outsider for calibration could be used.
    NoCalibrationOutsiders,
    /// Every choice of limits names too many outsiders.
    NoThresholdMetOutsiderLimit,
    /// Under the limits that name few enough outsiders, its names are not right often enough.
    NoThresholdBeatsSilence,
}

impl GateStatus {
    /// The name of the status, as reports write it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::NotCalibrated => "not_calibrated",
            Self::NoCalibrationTrials => "no_calibration_trials",
            Self::NoCalibrationOutsiders => "no_calibration_outsiders",
            Self::NoThresholdMetOutsiderLimit => "no_threshold_met_outsider_limit",
            Self::NoThresholdBeatsSilence => "no_threshold_beats_silence",
        }
    }

    pub(crate) fn may_name(self) -> bool {
        self == Self::Open
    }

    /// What the status means, in plain words.
    pub fn meaning(self) -> &'static str {
        match self {
            Self::Open => "may name agents",
            Self::NotCalibrated => "stays silent, because it was never calibrated",
            Self::NoCalibrationTrials => "stays silent, because there are no calibration trials",
            Self::NoCalibrationOutsiders => {
                "stays silent, because there are no calibration outsiders"
            }
            Self::NoThresholdMetOutsiderLimit => {
                "stays silent, because it named too many calibration outsiders"
            }
            Self::NoThresholdBeatsSilence => {
                "stays silent, because no limits hold back outsiders and still give names that are \
                 right often enough"
            }
        }
    }
}

/// What the study asks of a gate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateRules {
    /// The largest share of outsiders that may get a known agent's name.
    pub max_outsider_naming_rate: f64,
    /// Whether the gate must stay closed when there is no outsider to calibrate on.
    pub require_outsiders: bool,
}

/// The trials a gate was calibrated on, and what the chosen rule did to them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calibration {
    /// Known runs for calibration.
    #[serde(default)]
    pub known_trials: usize,
    /// Runs of outsiders for calibration.
    #[serde(default)]
    pub outsider_trials: usize,
    /// How many different agents made the outsider trials. Earlier versions did not record it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outsider_agents: Option<usize>,
    /// What the chosen limits did with them. `None` if no limits were tried.
    #[serde(flatten)]
    pub result: Option<Named>,
}

/// How many trials got a name, and how many of those names were right.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    /// Known runs that got their right name.
    pub correct: usize,
    /// Known trials that got another agent's name.
    pub wrong: usize,
    /// Runs of outsiders that got a name.
    pub outsiders_named: usize,
}

impl Named {
    /// A wrong name costs twice what a right one earns.
    fn worth(self) -> i64 {
        self.correct as i64 - 2 * self.wrong as i64
    }
}

/// The outcome of calibrating: the status, and what the chosen rule did.
type Verdict = (GateStatus, Option<Named>);

/// Checks a rule without anything to choose, by what it does to the calibration trials.
pub fn check_rule(
    found: Named,
    known_trials: usize,
    outsider_trials: usize,
    rules: GateRules,
) -> Verdict {
    if let Some(status) = missing_evidence(known_trials, outsider_trials, rules) {
        return (status, None);
    }
    let within =
        found.outsiders_named as f64 <= rules.max_outsider_naming_rate * outsider_trials as f64;
    let status = match (within, found.worth() > 0) {
        (false, _) => GateStatus::NoThresholdMetOutsiderLimit,
        (true, false) => GateStatus::NoThresholdBeatsSilence,
        (true, true) => GateStatus::Open,
    };
    (status, Some(found))
}

fn missing_evidence(
    known_trials: usize,
    outsider_trials: usize,
    rules: GateRules,
) -> Option<GateStatus> {
    if known_trials == 0 {
        Some(GateStatus::NoCalibrationTrials)
    } else if outsider_trials == 0 && rules.require_outsiders {
        Some(GateStatus::NoCalibrationOutsiders)
    } else {
        None
    }
}

/// Where one known agent's fit trials lie, for class-conditional Mahalanobis OOD distance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassReference {
    /// Per-feature mean for this class.
    pub(crate) centre: Vec<f64>,
    /// Per-feature shrunk standard deviation for this class.
    pub(crate) std: Vec<f64>,
}

/// Where the fit trials lie, to tell how unusual another trial is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    pub(crate) centre: Vec<f64>,
    pub(crate) std: Vec<f64>,
    /// Per-class centroids and shrunk spreads. Empty on legacy pooled-only models.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) per_class: Vec<ClassReference>,
}

impl Reference {
    /// Fits a pooled reference centroid and spread across all fit rows.
    pub fn fit(x: &Matrix) -> Self {
        let (centre, std) = (0..x.columns())
            .map(|column| {
                let values: Vec<f64> = x.column(column).collect();
                let std = deviation(&values);
                let std = if std > SMALLEST_SPREAD { std } else { 1.0 };
                (mean(&values), std)
            })
            .unzip();
        Self {
            centre,
            std,
            per_class: Vec::new(),
        }
    }

    /// Fits both the pooled reference and regularized per-class centroids/spreads so outsiders
    /// sitting between known classes receive a large class-conditional Mahalanobis distance.
    pub fn fit_classes(x: &Matrix, labels: &[usize], classes: usize) -> Self {
        let pooled = Self::fit(x);
        let cols = x.columns();
        let mut per_class = Vec::new();
        for class in 0..classes {
            let class_rows: Vec<&[f64]> = x
                .rows()
                .zip(labels)
                .filter_map(|(row, &label)| (label == class).then_some(row))
                .collect();
            if class_rows.len() < 2 {
                continue;
            }
            let mut c_centre = Vec::with_capacity(cols);
            let mut c_std = Vec::with_capacity(cols);
            for col in 0..cols {
                let vals: Vec<f64> = class_rows.iter().map(|r| r[col]).collect();
                let mu = mean(&vals);
                let sd_c = deviation(&vals);
                let sd_g = pooled.std[col];
                let shrunk = (CLASS_VARIANCE_WEIGHT * sd_c * sd_c
                    + (1.0 - CLASS_VARIANCE_WEIGHT) * sd_g * sd_g)
                    .sqrt();
                c_centre.push(mu);
                c_std.push(if shrunk > SMALLEST_SPREAD {
                    shrunk
                } else {
                    1.0
                });
            }
            per_class.push(ClassReference {
                centre: c_centre,
                std: c_std,
            });
        }
        Self {
            centre: pooled.centre,
            std: pooled.std,
            per_class,
        }
    }

    /// Pooled RMS standardized distance from the global fit centroid.
    pub fn pooled_distance(&self, features: &[f64]) -> f64 {
        rms_standardized_distance(features, &self.centre, &self.std)
    }

    /// Minimum class-conditional Mahalanobis (diagonal-shrunk) distance across all known classes,
    /// falling back to the pooled distance when per-class statistics were not recorded.
    pub fn class_distance(&self, features: &[f64]) -> f64 {
        if self.per_class.is_empty() {
            return self.pooled_distance(features);
        }
        self.per_class
            .iter()
            .map(|c| rms_standardized_distance(features, &c.centre, &c.std))
            .fold(f64::INFINITY, f64::min)
    }

    /// How many standard deviations a trial lies from the centre, on average over the features.
    /// Uses class-conditional Mahalanobis distance when per-class statistics are present, and
    /// pooled centroid distance otherwise.
    pub fn distance(&self, features: &[f64]) -> f64 {
        self.class_distance(features)
    }
}

fn rms_standardized_distance(features: &[f64], centre: &[f64], std: &[f64]) -> f64 {
    let squares: Vec<f64> = features
        .iter()
        .zip(centre.iter().zip(std))
        .map(|(value, (centre, std))| {
            let z = (value - centre) / std;
            z * z
        })
        .collect();
    mean(&squares).sqrt()
}

/// The scores of one trial for every agent, and how unusual the trial is.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    /// The score of each agent, in the order of the names.
    pub scores: Vec<f64>,
    /// How far the run is from those that the model learned from.
    pub distance: f64,
}

impl Scored {
    /// Gap between the top score and the runner-up score (0 when fewer than two scores exist).
    pub fn margin(&self) -> f64 {
        let Some((best, top)) = largest(&self.scores) else {
            return 0.0;
        };
        let runner_up = self
            .scores
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != best)
            .map(|(_, s)| *s)
            .reduce(f64::max)
            .unwrap_or(0.0);
        top - runner_up
    }

    /// Negative free-energy OOD score `-T * log(sum_c exp(s_c / T))` at `temperature = 1.0`.
    /// Lower (more negative) energy corresponds to sharper, more confident class scores.
    pub fn energy(&self) -> f64 {
        if self.scores.is_empty() {
            return 0.0;
        }
        let max_s = self
            .scores
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let sum_exp: f64 = self.scores.iter().map(|s| libm::exp(s - max_s)).sum();
        -(max_s + libm::log(sum_exp))
    }

    /// Scalar nonconformity score combining uncertainty (`1 - top_score`) and OOD distance, used
    /// for split-conformal calibration. Smaller values are more conforming (more in-distribution).
    pub fn nonconformity(&self) -> f64 {
        let top = largest(&self.scores).map_or(0.0, |(_, s)| s);
        (1.0 - top) + 0.1 * self.distance
    }
}

/// Limits that a trial has to meet to be named.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScoreLimits {
    /// The best score must be at least this high.
    pub min_top_score: f64,
    /// The best score must be this much higher than the second.
    pub min_margin_gap: f64,
    /// The run must not be further than this from the runs that the model learned from.
    pub max_ood_z_distance: f64,
}

impl Default for ScoreLimits {
    fn default() -> Self {
        Self {
            min_top_score: 0.55,
            min_margin_gap: 0.10,
            max_ood_z_distance: USUAL_DISTANCE,
        }
    }
}

/// What the limits say about one trial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitCheck {
    /// The model may name the run.
    Passed {
        /// The agent with the best score, by its place in the list of scores.
        best: usize,
    },
    /// The run is too far from those that the model learned from.
    TooUnusual,
    /// The best score is too low, or too close to the second.
    TooClose,
}

impl ScoreLimits {
    /// Whether a run meets the limits.
    pub fn check(&self, trial: &Scored) -> LimitCheck {
        if trial.distance > self.max_ood_z_distance {
            return LimitCheck::TooUnusual;
        }
        let Some((best, top)) = largest(&trial.scores) else {
            return LimitCheck::TooClose;
        };
        let others = trial.scores.iter().enumerate().filter(|(i, _)| *i != best);
        let runner_up = others.map(|(_, s)| *s).reduce(f64::max).unwrap_or(0.0);
        if top >= self.min_top_score && top - runner_up >= self.min_margin_gap {
            LimitCheck::Passed { best }
        } else {
            LimitCheck::TooClose
        }
    }

    fn passes(&self, trial: &Scored) -> bool {
        matches!(self.check(trial), LimitCheck::Passed { .. })
    }

    /// Chooses the limits that earn the most on calibration trials. `known` pairs each trial with
    /// the position of its agent, or `None` for an agent that the model cannot name.
    pub fn calibrate(
        known: &[(Scored, Option<usize>)],
        outsiders: &[Scored],
        rules: GateRules,
    ) -> (Self, Verdict) {
        let usual = Self::default();
        if let Some(status) = missing_evidence(known.len(), outsiders.len(), rules) {
            return (usual, (status, None));
        }
        let most_outsiders = rules.max_outsider_naming_rate * outsiders.len() as f64;
        let mut best: Option<(Self, Named)> = None;
        for limits in choices(known) {
            let outsiders_named = outsiders.iter().filter(|t| limits.passes(t)).count();
            if outsiders_named as f64 > most_outsiders {
                continue;
            }
            let mut found = Named {
                outsiders_named,
                ..Named::default()
            };
            for (trial, truth) in known {
                match limits.check(trial) {
                    LimitCheck::Passed { best } if Some(best) == *truth => found.correct += 1,
                    LimitCheck::Passed { .. } => found.wrong += 1,
                    LimitCheck::TooUnusual | LimitCheck::TooClose => {}
                }
            }
            if best
                .as_ref()
                .is_none_or(|b| better((&limits, found), (&b.0, b.1)))
            {
                best = Some((limits, found));
            }
        }
        match best {
            None => (usual, (GateStatus::NoThresholdMetOutsiderLimit, None)),
            Some((limits, found)) if found.worth() <= 0 => {
                (limits, (GateStatus::NoThresholdBeatsSilence, Some(found)))
            }
            Some((limits, found)) => (limits, (GateStatus::Open, Some(found))),
        }
    }

    /// Finite-sample split-conformal calibration over outsider nonconformity scores.
    ///
    /// Computes the conformal cutoff `q_hat` at level `alpha = rules.max_outsider_naming_rate`
    /// such that at most `floor(alpha * (n_outsiders + 1)) - 1` calibration outsiders fall below
    /// `q_hat`, giving a finite-sample bound on outsider naming under exchangeability.
    pub fn calibrate_conformal(
        known: &[(Scored, Option<usize>)],
        outsiders: &[Scored],
        rules: GateRules,
    ) -> (f64, Verdict) {
        if let Some(status) = missing_evidence(known.len(), outsiders.len(), rules) {
            return (0.0, (status, None));
        }
        let mut out_nc: Vec<f64> = outsiders.iter().map(Scored::nonconformity).collect();
        out_nc.sort_by(f64::total_cmp);
        let n = out_nc.len();
        let allowed = ((rules.max_outsider_naming_rate * (n as f64 + 1.0)).floor() as isize - 1)
            .clamp(0, n as isize) as usize;
        // Strict inequality `nc < q_hat` names at most `allowed` calibration outsiders.
        let q_hat = if allowed == 0 {
            out_nc[0] - 1e-12
        } else if allowed >= n {
            out_nc[n - 1] + 1e-12
        } else {
            out_nc[allowed]
        };
        let outsiders_named = outsiders
            .iter()
            .filter(|t| t.nonconformity() < q_hat)
            .count();
        let mut found = Named {
            outsiders_named,
            ..Named::default()
        };
        for (trial, truth) in known {
            if trial.nonconformity() < q_hat {
                if let Some((best, _)) = largest(&trial.scores) {
                    if Some(best) == *truth {
                        found.correct += 1;
                    } else {
                        found.wrong += 1;
                    }
                }
            }
        }
        let verdict = check_rule(found, known.len(), outsiders.len(), rules);
        (q_hat, verdict)
    }

    /// Chooses limits over a fine adaptive grid spanning observed calibration top scores, margin
    /// gaps, and finer distance quantiles (floored at 0.5 to avoid zero-variance collapse).
    pub fn calibrate_adaptive(
        known: &[(Scored, Option<usize>)],
        outsiders: &[Scored],
        rules: GateRules,
    ) -> (Self, Verdict) {
        let usual = Self::default();
        if let Some(status) = missing_evidence(known.len(), outsiders.len(), rules) {
            return (usual, (status, None));
        }
        let most_outsiders = rules.max_outsider_naming_rate * outsiders.len() as f64;
        let mut best: Option<(Self, Named)> = None;
        for limits in adaptive_choices(known) {
            let outsiders_named = outsiders.iter().filter(|t| limits.passes(t)).count();
            if outsiders_named as f64 > most_outsiders {
                continue;
            }
            let mut found = Named {
                outsiders_named,
                ..Named::default()
            };
            for (trial, truth) in known {
                match limits.check(trial) {
                    LimitCheck::Passed { best } if Some(best) == *truth => found.correct += 1,
                    LimitCheck::Passed { .. } => found.wrong += 1,
                    LimitCheck::TooUnusual | LimitCheck::TooClose => {}
                }
            }
            if best
                .as_ref()
                .is_none_or(|b| better((&limits, found), (&b.0, b.1)))
            {
                best = Some((limits, found));
            }
        }
        match best {
            None => (usual, (GateStatus::NoThresholdMetOutsiderLimit, None)),
            Some((limits, found)) if found.worth() <= 0 => {
                (limits, (GateStatus::NoThresholdBeatsSilence, Some(found)))
            }
            Some((limits, found)) => (limits, (GateStatus::Open, Some(found))),
        }
    }
}

/// Every pair of limits to try, from what the calibration trials look like.
fn choices(known: &[(Scored, Option<usize>)]) -> Vec<ScoreLimits> {
    let mut distances: Vec<f64> = known.iter().map(|(trial, _)| trial.distance).collect();
    distances.sort_by(f64::total_cmp);
    let mut limits: Vec<f64> = DISTANCE_SHARES
        .iter()
        .filter_map(|share| quantile(&distances, *share))
        .collect();
    limits.push(USUAL_DISTANCE);
    limits.sort_by(f64::total_cmp);
    limits.dedup();
    let pairs = TOP_SCORES
        .iter()
        .flat_map(|top| limits.iter().map(move |distance| (*top, *distance)));
    pairs
        .map(|(min_top_score, max_ood_z_distance)| ScoreLimits {
            min_top_score,
            max_ood_z_distance,
            ..ScoreLimits::default()
        })
        .collect()
}

/// Fine adaptive grid of top-score, margin, and distance limits from calibration trials.
fn adaptive_choices(known: &[(Scored, Option<usize>)]) -> Vec<ScoreLimits> {
    let mut distances: Vec<f64> = known.iter().map(|(trial, _)| trial.distance).collect();
    distances.sort_by(f64::total_cmp);
    let mut dist_limits: Vec<f64> = ADAPTIVE_DISTANCE_SHARES
        .iter()
        .filter_map(|share| quantile(&distances, *share))
        .map(|d| d.max(0.5))
        .collect();
    dist_limits.push(USUAL_DISTANCE);
    dist_limits.sort_by(f64::total_cmp);
    dist_limits.dedup();

    let mut tops: Vec<f64> = ADAPTIVE_TOP_SCORES.to_vec();
    let mut observed_tops: Vec<f64> = known
        .iter()
        .filter_map(|(trial, _)| largest(&trial.scores).map(|(_, s)| s))
        .filter(|&s| s >= 0.5)
        .collect();
    observed_tops.sort_by(f64::total_cmp);
    for q in [0.25, 0.40, 0.55, 0.70, 0.80, 0.90, 0.95] {
        if let Some(v) = quantile(&observed_tops, q) {
            tops.push(v);
        }
    }
    tops.sort_by(f64::total_cmp);
    tops.dedup();

    let mut result =
        Vec::with_capacity(tops.len() * ADAPTIVE_MARGIN_GAPS.len() * dist_limits.len());
    for &min_top_score in &tops {
        for &min_margin_gap in &ADAPTIVE_MARGIN_GAPS {
            for &max_ood_z_distance in &dist_limits {
                result.push(ScoreLimits {
                    min_top_score,
                    min_margin_gap,
                    max_ood_z_distance,
                });
            }
        }
    }
    result
}

/// More worth wins, then fewer outsiders named, then more right names, then stricter limits.
fn better(new: (&ScoreLimits, Named), old: (&ScoreLimits, Named)) -> bool {
    let counts = |n: Named| (n.worth(), std::cmp::Reverse(n.outsiders_named), n.correct);
    let (a, b) = (counts(new.1), counts(old.1));
    a.cmp(&b)
        .then(new.0.min_top_score.total_cmp(&old.0.min_top_score))
        .then(
            old.0
                .max_ood_z_distance
                .total_cmp(&new.0.max_ood_z_distance),
        )
        .is_gt()
}
