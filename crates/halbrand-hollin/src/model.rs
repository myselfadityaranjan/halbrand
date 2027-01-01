//! A trained model: how it scores trials, when it may name them, and how it is stored.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

use halbrand_anor::text::count;
use halbrand_anor::{
    shown_field, stored_json_problem, AssessmentState, FeatureView, TerminalStatus,
};
use halbrand_math::largest;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{HollinError, HollinResult};
use crate::estimator::{CellAnswer, CellTable, EstimatorName, Scorer};
use crate::features::{check_finite, check_scales, Evidence, Preprocessor};
use crate::gate::{
    check_rule, Calibration, GateRules, GateStatus, LimitCheck, Named, Reference, ScoreLimits,
    Scored,
};
use crate::linear::LinearModel;
use crate::tree::Tree;
use crate::trial::Trial;

const MODEL_FORMAT: &str = "halbrand-model-1";

/// A model with the rule that decides when it may name an agent. Both are frozen after training.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    name: EstimatorName,
    preprocessor: Preprocessor,
    /// The agents it can name, sorted. Scores are in this order.
    agents: Vec<String>,
    rule: Rule,
    status: GateStatus,
    calibration: Calibration,
}

#[derive(Debug, Clone, PartialEq)]
enum Rule {
    /// Names the agent with the best score, if the scores and the evidence are within limits.
    Scores {
        scorer: Scorer,
        limits: ScoreLimits,
        reference: Option<Reference>,
    },
    /// Names the usual agent of an exact key, if that key is common and pure enough.
    Cells(CellTable),
}

/// Why a trial was named or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The run ended like this instead of being completed.
    NotCompleted(TerminalStatus),
    /// The recorder lost this many events.
    DroppedEvents(u64),
    /// The view has no result for the run, but this state.
    NoEvidence(AssessmentState),
    /// The run has no key.
    MissingKey,
    /// The model may not name anyone.
    GateClosed(GateStatus),
    /// The run is too far from those that the model learned from.
    TooUnusual,
    /// The best score is too low, or too close to the second.
    TooClose,
    /// The scores met the limits.
    PassedGate,
    /// No run that the model learned from has this key.
    UnseenKey,
    /// Too few runs had this key, or too many different agents.
    UnreliableKey,
    /// Enough runs had this key, and most of them were from one agent.
    ReliableKey,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotCompleted(TerminalStatus::Completed) => "completed",
            Self::NotCompleted(TerminalStatus::TimedOut) => "timed_out",
            Self::NotCompleted(TerminalStatus::Interrupted) => "interrupted",
            Self::NotCompleted(TerminalStatus::Failed) => "failed",
            Self::NotCompleted(TerminalStatus::NoAction) => "no_action",
            Self::DroppedEvents(events) => return write!(f, "dropped_{events}_events"),
            Self::NoEvidence(AssessmentState::Issued) => "upstream_issued_evidence",
            Self::NoEvidence(AssessmentState::Abstain) => "upstream_abstain_evidence",
            Self::NoEvidence(AssessmentState::Insufficient) => "upstream_insufficient_evidence",
            Self::NoEvidence(AssessmentState::Unsupported) => "upstream_unsupported_evidence",
            Self::NoEvidence(AssessmentState::Degraded) => "upstream_degraded_evidence",
            Self::MissingKey => "missing_key",
            Self::GateClosed(status) => return write!(f, "gate_closed:{}", status.as_str()),
            Self::TooUnusual => "out_of_distribution_distance",
            Self::TooClose => "candidate_ambiguity",
            Self::PassedGate => "passed_frozen_gate",
            Self::UnseenKey => "unseen_exact_key",
            Self::UnreliableKey => "below_support_or_purity",
            Self::ReliableKey => "cell_purity_passed",
        })
    }
}

/// What a model says about one trial.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    /// Whether it gave a name.
    pub state: AssessmentState,
    /// Why it gave a name, or none.
    pub reason: Reason,
    /// The name it gave, which exists only if `state` is `issued`.
    pub pred_label: Option<String>,
    /// The agent with the best score, whether or not the model was allowed to name it.
    pub best_guess: Option<String>,
    /// The best score.
    pub raw_score: f64,
}

impl Decision {
    /// Whether it gave a name.
    pub fn is_named(&self) -> bool {
        self.pred_label.is_some()
    }
}

/// The labelled fit trials that models learn from.
pub struct FitTrials<'a> {
    evidence: Evidence<'a>,
    agents: Vec<String>,
    labels: Vec<usize>,
    runners: Vec<Option<String>>,
}

impl<'a> FitTrials<'a> {
    /// Puts together what a model learns from. Every run needs a label.
    pub fn collect(trials: &[&'a Trial]) -> HollinResult<Self> {
        let named = trials.iter().map(|t| {
            t.record
                .label
                .as_deref()
                .ok_or_else(|| HollinError::NoLabel {
                    trial_id: t.record.trial_id.clone(),
                })
        });
        let names = named.collect::<HollinResult<Vec<&str>>>()?;
        let agents: Vec<&str> = BTreeSet::from_iter(names.iter().copied())
            .into_iter()
            .collect();
        let labels = names
            .iter()
            .filter_map(|n| agents.binary_search(n).ok())
            .collect();
        let runners = trials
            .iter()
            .map(|t| t.record.condition("runner").map(str::to_string))
            .collect();
        let views = trials.iter().map(|t| &t.view).collect();
        Ok(Self {
            evidence: Evidence::collect(views)?.ok_or(HollinError::NoFitTrials)?,
            agents: agents.into_iter().map(str::to_string).collect(),
            labels,
            runners,
        })
    }

    /// How many there are, which is never none.
    pub fn count(&self) -> usize {
        self.labels.len()
    }
}

impl Model {
    /// Learns from the fit trials, unless `stop` becomes true. The model stays silent until it is
    /// calibrated.
    pub fn fit(
        name: EstimatorName,
        trials: &FitTrials,
        seed: u64,
        stop: &AtomicBool,
    ) -> HollinResult<Self> {
        let preprocessor = Preprocessor::fit(name.as_str(), &trials.evidence);
        let x = preprocessor.transform(&trials.evidence)?;
        let (labels, classes) = (&trials.labels, trials.agents.len());
        let scorer = match name {
            EstimatorName::CellPurity => None,
            EstimatorName::Majority => Some(Scorer::majority(labels, classes)),
            EstimatorName::WhiteTree => {
                let tree = Tree::grow(&x, labels, classes, seed, stop);
                Some(Scorer::Tree(tree))
            }
            EstimatorName::SingleFeature
            | EstimatorName::Logistic
            | EstimatorName::ResidualLogistic
                if classes < 2 =>
            {
                return Err(HollinError::OneAgent {
                    estimator: name.as_str(),
                    agent: trials.agents.join(""),
                })
            }
            EstimatorName::SingleFeature => Some(Scorer::one_feature(&x, labels, classes, stop)?),
            EstimatorName::Logistic => {
                let linear = LinearModel::fit(&x, labels, classes, stop)?;
                Some(Scorer::Linear(linear))
            }
            EstimatorName::ResidualLogistic => {
                let residualized = residualize_by_runner(&x, &trials.runners);
                let linear = LinearModel::fit(&residualized, labels, classes, stop)?;
                Some(Scorer::Linear(linear))
            }
        };
        if stop.load(Ordering::Relaxed) {
            return Err(HollinError::Stopped);
        }
        let rule = match scorer {
            Some(scorer) => {
                let reference = match name {
                    EstimatorName::ResidualLogistic => Reference::fit_classes(&x, labels, classes),
                    _ => Reference::fit(&x),
                };
                Rule::Scores {
                    scorer,
                    limits: ScoreLimits::default(),
                    reference: Some(reference),
                }
            }
            None => Rule::Cells(CellTable::count(&trials.evidence, labels, classes)),
        };
        Ok(Self {
            name,
            preprocessor,
            agents: trials.agents.clone(),
            rule,
            status: GateStatus::NotCalibrated,
            calibration: Calibration::default(),
        })
    }

    /// Decides on calibration trials alone whether, and within which limits, names may be given.
    pub fn calibrate(
        &mut self,
        known: &[&Trial],
        outsiders: &[&Trial],
        rules: GateRules,
    ) -> HollinResult<()> {
        let truth = |trial: &Trial| {
            let label = trial.record.label.as_ref()?;
            self.agents.binary_search(label).ok()
        };
        let (status, result) = match &self.rule {
            Rule::Scores { .. } => {
                let scored = self.score(known.iter().map(|t| &t.view).collect())?;
                let truths = known.iter().map(|t| truth(t));
                let known: Vec<_> = scored.into_iter().zip(truths).collect();
                let outsiders = self.score(outsiders.iter().map(|t| &t.view).collect())?;
                let (chosen, verdict) = match self.name {
                    EstimatorName::ResidualLogistic => {
                        ScoreLimits::calibrate_adaptive(&known, &outsiders, rules)
                    }
                    _ => ScoreLimits::calibrate(&known, &outsiders, rules),
                };
                if let Rule::Scores { limits, .. } = &mut self.rule {
                    *limits = chosen;
                }
                verdict
            }
            Rule::Cells(table) => {
                let best = |trial: &&Trial| match table.look_up(trial.view.exact_key.as_deref()?) {
                    CellAnswer::Seen { best, reliable } if reliable => Some(best),
                    _ => None,
                };
                let names: Vec<_> = known
                    .iter()
                    .filter_map(|t| best(t).map(|named| Some(named) == truth(t)))
                    .collect();
                let correct = names.iter().filter(|right| **right).count();
                let found = Named {
                    correct,
                    wrong: names.len() - correct,
                    outsiders_named: outsiders.iter().filter_map(best).count(),
                };
                check_rule(found, known.len(), outsiders.len(), rules)
            }
        };
        self.status = status;
        self.calibration = Calibration {
            known_trials: known.len(),
            outsider_trials: outsiders.len(),
            outsider_agents: Some(count_agents(outsiders)),
            result,
        };
        Ok(())
    }

    /// The score of every agent for each view, in the order of `agents`.
    pub fn score(&self, views: Vec<&FeatureView>) -> HollinResult<Vec<Scored>> {
        let Some(evidence) = Evidence::collect(views)? else {
            return Ok(Vec::new());
        };
        let x = self.preprocessor.transform(&evidence)?;
        Ok(match &self.rule {
            Rule::Scores {
                scorer, reference, ..
            } => x
                .rows()
                .map(|features| Scored {
                    scores: scorer.scores(features),
                    distance: reference.as_ref().map_or(0.0, |r| r.distance(features)),
                })
                .collect(),
            Rule::Cells(table) => evidence
                .keys()
                .map(|key| Scored {
                    scores: table.scores(key, self.agents.len()),
                    distance: 0.0,
                })
                .collect(),
        })
    }

    /// Names each trial or says why not.
    pub fn decide(&self, trials: &[&Trial]) -> HollinResult<Vec<Decision>> {
        let scored = self.score(trials.iter().map(|t| &t.view).collect())?;
        let decide = |(trial, scored): (&&Trial, Scored)| {
            let best = largest(&scored.scores).filter(|(_, score)| *score > 0.0);
            let (state, reason, named) = self.judge(trial, &scored);
            Decision {
                state,
                reason,
                pred_label: named.map(|i| self.agents[i].clone()),
                best_guess: best.map(|(i, _)| self.agents[i].clone()),
                raw_score: best.map_or(0.0, |(_, score)| score),
            }
        };
        Ok(trials.iter().zip(scored).map(decide).collect())
    }

    fn judge(&self, trial: &Trial, scored: &Scored) -> (AssessmentState, Reason, Option<usize>) {
        use AssessmentState::{Abstain, Degraded, Insufficient, Issued};
        if trial.record.terminal_status != TerminalStatus::Completed {
            return (
                Insufficient,
                Reason::NotCompleted(trial.record.terminal_status),
                None,
            );
        }
        if trial.record.dropped_events > 0 {
            return (
                Degraded,
                Reason::DroppedEvents(trial.record.dropped_events),
                None,
            );
        }
        if trial.view.state != Issued {
            return (trial.view.state, Reason::NoEvidence(trial.view.state), None);
        }
        let Some(key) = trial.view.exact_key.as_deref() else {
            return (Insufficient, Reason::MissingKey, None);
        };
        if !self.status.may_name() {
            return (Abstain, Reason::GateClosed(self.status), None);
        }
        match &self.rule {
            Rule::Scores { limits, .. } => match limits.check(scored) {
                LimitCheck::Passed { best } => (Issued, Reason::PassedGate, Some(best)),
                LimitCheck::TooUnusual => (Abstain, Reason::TooUnusual, None),
                LimitCheck::TooClose => (Abstain, Reason::TooClose, None),
            },
            Rule::Cells(table) => match table.look_up(key) {
                CellAnswer::Unseen => (Abstain, Reason::UnseenKey, None),
                CellAnswer::Seen { best, reliable } => {
                    if reliable {
                        (Issued, Reason::ReliableKey, Some(best))
                    } else {
                        (Abstain, Reason::UnreliableKey, None)
                    }
                }
            },
        }
    }

    /// What kind of model it is.
    pub fn name(&self) -> EstimatorName {
        self.name
    }

    /// The agents it can name, sorted by name.
    pub fn agents(&self) -> &[String] {
        &self.agents
    }

    /// When the model gives a name.
    pub fn gate(&self) -> GateReport {
        GateReport {
            status: self.status,
            rule: Some(match &self.rule {
                Rule::Scores { limits, .. } => RuleReport::Scores(*limits),
                Rule::Cells(table) => RuleReport::Cells {
                    min_support: table.min_support,
                    min_purity: table.min_purity,
                },
            }),
            calibration: self.calibration.clone(),
        }
    }

    /// Everything needed to use this model again, as JSON.
    pub fn to_json(&self) -> Value {
        let (mut state, limits, reference) = match &self.rule {
            Rule::Scores {
                scorer,
                limits,
                reference,
            } => {
                let learned = match scorer {
                    Scorer::Priors(priors) => json!({ "priors": priors }),
                    Scorer::OneFeature { column, linear } => {
                        json!({ "feature": self.preprocessor.feature_names()[*column], "linear": linear })
                    }
                    Scorer::Linear(linear) => json!({ "linear": linear }),
                    Scorer::Tree(tree) => json!({ "tree": tree }),
                };
                (learned, Some(*limits), reference.clone())
            }
            Rule::Cells(table) => (json!(table), None, None),
        };
        state["preprocessor"] = json!(self.preprocessor);
        state["classes"] = json!(self.agents);
        json!({
            "format": MODEL_FORMAT,
            "estimator": { "name": self.name, "state": state },
            "gate": GateFile {
                status: self.status,
                limits,
                calibration: self.calibration.clone(),
                reference,
            },
        })
    }

    /// Reads a model back, refusing anything malformed.
    pub fn from_json(mut file: Value) -> HollinResult<Self> {
        match file.get("format") {
            Some(Value::String(format)) if format == MODEL_FORMAT => {}
            found => {
                let name = found.map(|name| name.as_str().unwrap_or_default());
                return Err(HollinError::UnsupportedFormat {
                    found: name.map_or("without a name", shown_field).to_owned(),
                    expected: MODEL_FORMAT,
                });
            }
        }
        let mut estimator: Value = take(&mut file, "estimator")?;
        let name: EstimatorName = take(&mut estimator, "name")?;
        let mut state: Value = take(&mut estimator, "state")?;
        let gate: GateFile = take(&mut file, "gate")?;

        let preprocessor: Preprocessor = take(&mut state, "preprocessor")?;
        preprocessor.check()?;
        let agents: Vec<String> = take(&mut state, "classes")?;
        if agents.is_empty() || !agents.is_sorted_by(|a, b| a < b) {
            return Err(malformed("classes must be distinct names in sorted order"));
        }
        let status = gate.status;
        let rule = if name == EstimatorName::CellPurity {
            let table: CellTable =
                serde_json::from_value(state).map_err(|e| malformed(stored_json_problem(&e)))?;
            table.check(agents.len())?;
            Rule::Cells(table)
        } else {
            let scorer = read_scorer(name, &mut state, preprocessor.feature_names())?;
            scorer.check(preprocessor.feature_names().len(), agents.len())?;
            let columns = preprocessor.feature_names().len();
            if let Some(reference) = &gate.reference {
                check_finite("centre", &reference.centre, columns)?;
                check_scales("std", &reference.std, columns)?;
                for class_ref in &reference.per_class {
                    check_finite("per_class.centre", &class_ref.centre, columns)?;
                    check_scales("per_class.std", &class_ref.std, columns)?;
                }
            }
            Rule::Scores {
                scorer,
                limits: gate
                    .limits
                    .ok_or_else(|| malformed("the gate has no limits"))?,
                reference: gate.reference,
            }
        };
        Ok(Self {
            name,
            preprocessor,
            agents,
            rule,
            status,
            calibration: gate.calibration,
        })
    }
}

fn read_scorer(
    name: EstimatorName,
    state: &mut Value,
    features: &[String],
) -> HollinResult<Scorer> {
    Ok(match name {
        EstimatorName::Majority => Scorer::Priors(take(state, "priors")?),
        EstimatorName::WhiteTree => Scorer::Tree(take(state, "tree")?),
        EstimatorName::SingleFeature => {
            let feature: String = take(state, "feature")?;
            let column = features.iter().position(|name| *name == feature);
            Scorer::OneFeature {
                column: column.ok_or_else(|| {
                    malformed("feature is not one of the names of the preprocessor")
                })?,
                linear: take(state, "linear")?,
            }
        }
        EstimatorName::Logistic | EstimatorName::ResidualLogistic | EstimatorName::CellPurity => {
            Scorer::Linear(take(state, "linear")?)
        }
    })
}

/// Centers each feature within its training runner group (when at least 2 distinct runners with
/// >= 2 fit rows exist) so linear weights emphasize runner-invariant agent differences.
fn residualize_by_runner(
    x: &halbrand_math::Matrix,
    runners: &[Option<String>],
) -> halbrand_math::Matrix {
    use std::collections::BTreeMap;
    let cols = x.columns();
    let mut sums: BTreeMap<&str, (usize, Vec<f64>)> = BTreeMap::new();
    for (row, runner) in x.rows().zip(runners) {
        if let Some(name) = runner.as_deref() {
            let entry = sums.entry(name).or_insert_with(|| (0, vec![0.0; cols]));
            entry.0 += 1;
            for (acc, &v) in entry.1.iter_mut().zip(row) {
                *acc += v;
            }
        }
    }
    let multi_runner = sums.values().filter(|(n, _)| *n >= 2).count() >= 2;
    if !multi_runner {
        return x.clone();
    }
    let means: BTreeMap<&str, Vec<f64>> = sums
        .into_iter()
        .filter(|(_, (n, _))| *n >= 2)
        .map(|(k, (n, s))| (k, s.into_iter().map(|v| v / n as f64).collect()))
        .collect();
    let rows: Vec<Vec<f64>> = x
        .rows()
        .zip(runners)
        .map(
            |(row, runner)| match runner.as_deref().and_then(|r| means.get(r)) {
                Some(mu) => row.iter().zip(mu).map(|(v, m)| v - m).collect(),
                None => row.to_vec(),
            },
        )
        .collect();
    halbrand_math::Matrix::from_rows(cols, rows)
}

/// Moves one field out of a JSON object.
fn take<T: DeserializeOwned>(object: &mut Value, field: &str) -> HollinResult<T> {
    let value = object.get_mut(field).map(Value::take);
    let value = value.ok_or_else(|| malformed(format!("{field} is missing")))?;
    serde_json::from_value(value)
        .map_err(|e| malformed(format!("{field}: {}", stored_json_problem(&e))))
}

fn malformed(detail: impl fmt::Display) -> HollinError {
    HollinError::MalformedModel {
        detail: detail.to_string(),
    }
}

fn count_agents(outsiders: &[&Trial]) -> usize {
    let agents: BTreeSet<_> = outsiders
        .iter()
        .filter_map(|t| t.record.label.as_ref())
        .collect();
    agents.len()
}

/// The gate as reports show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateReport {
    /// Whether the model may give names at all.
    pub status: GateStatus,
    /// Earlier versions left it out for `cell_purity`.
    #[serde(flatten)]
    pub rule: Option<RuleReport>,
    /// The runs that set the limits.
    #[serde(default)]
    pub calibration: Calibration,
}

impl GateReport {
    /// What the model does and why, as the end of a sentence that starts with its name.
    pub fn explain(&self) -> String {
        let meaning = self.status.meaning();
        let Calibration {
            known_trials,
            outsider_trials,
            outsider_agents,
            result,
        } = self.calibration;
        let Some(found) = result else {
            return meaning.to_string();
        };
        let outsiders = match outsider_trials {
            0 => ". There were no outsider trials".to_string(),
            trials => {
                let agents = outsider_agents.map(|n| format!(" by {}", count(n, "agent")));
                format!(
                    ", and {} of {}{}",
                    found.outsiders_named,
                    count(trials, "outsider trial"),
                    agents.unwrap_or_default()
                )
            }
        };
        let tried = if self.status == GateStatus::Open {
            "In calibration it named"
        } else {
            "Its best limits named"
        };
        format!(
            "{meaning}. {tried} {} right and {} wrong of {}{outsiders}",
            found.correct,
            found.wrong,
            count(known_trials, "trial")
        )
    }
}

/// The limits that a run has to meet to get a name.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RuleReport {
    /// Limits for models with scores.
    Scores(ScoreLimits),
    /// Limits for `cell_purity`.
    Cells {
        /// At least this many runs must have had the same key.
        min_support: usize,
        /// At least this share of them must be from one agent, from 0 to 1.
        min_purity: f64,
    },
}

#[derive(Serialize, Deserialize)]
struct GateFile {
    status: GateStatus,
    #[serde(flatten)]
    limits: Option<ScoreLimits>,
    calibration: Calibration,
    #[serde(default)]
    reference: Option<Reference>,
}
