//! When a model may name an agent, and when it has to stay silent.

use halbrand_math::{deviation, largest, mean, quantile, Matrix};
use serde::{Deserialize, Serialize};

const TOP_SCORES: [f64; 9] = [0.5, 0.55, 0.6, 0.65, 0.7, 0.75, 0.8, 0.85, 0.9];
const DISTANCE_SHARES: [f64; 4] = [0.90, 0.95, 0.99, 1.0];
const USUAL_DISTANCE: f64 = 4.5;
/// A column of fit trials that varies less than this is not used to scale distances.
const SMALLEST_SPREAD: f64 = 1e-6;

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
    /// A `cell_purity` model from an earlier version, which named agents without this check.
    NotUsed,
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
            Self::NotUsed => "not_used",
        }
    }

    pub(crate) fn may_name(self) -> bool {
        matches!(self, Self::Open | Self::NotUsed)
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
            Self::NotUsed => {
                "names agents without having been checked on outsiders, so train it again"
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

/// Where the fit trials lie, to tell how unusual another trial is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    pub(crate) centre: Vec<f64>,
    pub(crate) std: Vec<f64>,
}

impl Reference {
    pub fn fit(x: &Matrix) -> Self {
        let (centre, std) = (0..x.columns())
            .map(|column| {
                let values: Vec<f64> = x.column(column).collect();
                let std = deviation(&values);
                let std = if std > SMALLEST_SPREAD { std } else { 1.0 };
                (mean(&values), std)
            })
            .unzip();
        Self { centre, std }
    }

    /// How many standard deviations a trial lies from the centre, on average over the features.
    pub fn distance(&self, features: &[f64]) -> f64 {
        let squares: Vec<f64> = features
            .iter()
            .zip(self.centre.iter().zip(&self.std))
            .map(|(value, (centre, std))| {
                let z = (value - centre) / std;
                z * z
            })
            .collect();
        mean(&squares).sqrt()
    }
}

/// The scores of one trial for every agent, and how unusual the trial is.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    /// The score of each agent, in the order of the names.
    pub scores: Vec<f64>,
    /// How far the run is from those that the model learned from.
    pub distance: f64,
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
