//! Compares two tested runs on the trials that they share.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use halbrand_anor::{shortened, stored_json_problem};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{HollinError, HollinResult};
use crate::estimator::EstimatorName;
use crate::scorecard::Outcome;
use crate::study::{EvaluationReport, ModelResult, Prediction};

/// How many disagreements are listed by name.
const MOST_LISTED: usize = 25;

/// Two runs side by side, on known trials that both of them tested in the same form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComparisonReport {
    /// The folder of the first study.
    pub run_a: String,
    /// The folder of the second.
    pub run_b: String,
    /// The model of the first study whose result counts.
    pub model_a: EstimatorName,
    /// The same for the second.
    pub model_b: EstimatorName,
    /// Only the settings that differ, by name.
    pub changed_settings: BTreeMap<String, Change>,
    /// Whether both models learned from the same runs.
    pub training_data: TrainingData,
    /// Whether agents shared no runner in training, so that a model could learn the runner.
    pub negative_control_a: bool,
    /// The same for the second.
    pub negative_control_b: bool,
    /// Known test trials that both runs have, by trial ID.
    pub common_assigned_trials: usize,
    /// Known test runs that only the first study has.
    pub only_in_a: usize,
    /// Known test runs that only the second study has.
    pub only_in_b: usize,
    /// Shared runs that cannot be compared.
    pub left_out: LeftOut,
    /// Known runs that were compared.
    pub compared_trials: usize,
    /// Independent groups of these runs.
    pub independent_groups: usize,
    /// What the first model did with them.
    pub counts_a: Counts,
    /// What the second model did with them.
    pub counts_b: Counts,
    /// Runs that both named correctly.
    pub both_correct: usize,
    /// Runs that only the first named correctly.
    pub only_a_correct: usize,
    /// Runs that only the second named correctly.
    pub only_b_correct: usize,
    /// Runs that neither named correctly.
    pub neither_correct: usize,
    /// Whether chance explains the difference in right names.
    pub right_names: PairedTest,
    /// Whether chance explains the difference in wrong names.
    pub wrong_names: PairedTest,
    /// The runs of outsiders that both studies have.
    pub outsiders: OutsiderComparison,
    /// Runs for which the models gave different answers.
    pub disagreement_count: usize,
    /// The first 25 of these.
    pub disagreement_trials: Vec<String>,
}

/// Whether both models come from the same trials, with the same labels, conditions and splits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainingData {
    /// The same runs, with the same labels.
    Same,
    /// Other runs or labels.
    Different,
    /// An earlier version trained at least one of them, and did not record it.
    Unknown,
}

/// A setting that has two values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// The value in the first study.
    pub a: Value,
    /// The value in the second.
    pub b: Value,
}

/// The most characters of a setting that a message shows.
pub(crate) const LONGEST_SETTING: usize = 1000;

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b] = [&self.a, &self.b].map(|v| shortened(&v.to_string(), LONGEST_SETTING));
        write!(f, "from {a} to {b}")
    }
}

/// Trials that share an ID in both runs, but cannot be compared.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    /// Runs with the same id but another recording.
    pub different_recordings: usize,
    /// Runs with another label.
    pub different_labels: usize,
    /// Runs without a label.
    pub unlabelled: usize,
    /// One run treats the agent as known, the other as an outsider.
    pub known_in_one_run_only: usize,
}

/// What a model did with some known runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// Runs that got their right name.
    pub correct: usize,
    /// Runs that got a wrong name.
    pub wrong: usize,
    /// Runs that got no name.
    pub silent: usize,
}

/// Tests whether one run had more such names than the other, beyond chance.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PairedTest {
    /// Groups of related trials in which the runs have different counts.
    pub groups_that_differ: usize,
    /// How often a difference at least this large appears if both runs are equally good.
    pub p_value: f64,
}

/// What both models did with the runs of outsiders.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutsiderComparison {
    /// Runs of outsiders that were compared.
    pub compared_trials: usize,
    /// How many agents they are from.
    pub agents: usize,
    /// Runs that the first model gave a name.
    pub named_a: usize,
    /// Runs that the second model gave a name.
    pub named_b: usize,
}

/// A tested run and the name to show for it.
pub struct Run<'a> {
    /// The name to show.
    pub name: &'a str,
    /// The result of its test.
    pub report: &'a EvaluationReport,
}

impl<'a> Run<'a> {
    /// Reads `evaluation.json`.
    pub fn read(name: &str, evaluation: Value) -> HollinResult<EvaluationReport> {
        serde_json::from_value(evaluation).map_err(|e| HollinError::MalformedEvaluation {
            run: name.to_string(),
            detail: stored_json_problem(&e),
        })
    }

    fn selected(&self) -> HollinResult<&'a ModelResult> {
        let name = &self.report.selected_model;
        self.report
            .models
            .get(name)
            .ok_or_else(|| HollinError::MalformedEvaluation {
                run: self.name.to_string(),
                detail: format!("it has no results for its selected model {name}"),
            })
    }
}

/// Compares the selected models of two runs.
pub fn compare_runs(a: &Run, b: &Run) -> HollinResult<ComparisonReport> {
    let (model_a, model_b) = (a.selected()?, b.selected()?);
    let mut left_out = LeftOut::default();
    let known_a = by_trial(&model_a.known_predictions);
    let known_b = by_trial(&model_b.known_predictions);
    let outsiders_a = by_trial(&model_a.outsider_predictions);
    let outsiders_b = by_trial(&model_b.outsider_predictions);

    let common = pairs(&known_a, &known_b);
    let common_assigned_trials = common.len();
    let mut compared = same_trials(common, &mut left_out);
    compared.retain(|(a, _)| {
        let labelled = a.scored.true_label.is_some();
        left_out.unlabelled += usize::from(!labelled);
        labelled
    });
    left_out.known_in_one_run_only =
        pairs(&known_a, &outsiders_b).len() + pairs(&outsiders_a, &known_b).len();
    let outsiders = same_trials(pairs(&outsiders_a, &outsiders_b), &mut left_out);

    let mut table = [[0; 2]; 2];
    for (a, b) in &compared {
        table[usize::from(is(a, Outcome::Correct))][usize::from(is(b, Outcome::Correct))] += 1;
    }
    let groups = related(&compared);
    let test = |outcome| {
        let differences = groups.iter().map(|trials| {
            let difference = |i: &usize| {
                let (a, b) = compared[*i];
                i64::from(is(a, outcome)) - i64::from(is(b, outcome))
            };
            trials.iter().map(difference).sum()
        });
        sign_flip_test(&differences.collect::<Vec<i64>>())
    };
    let disagreements: Vec<String> = compared
        .iter()
        .filter(|(a, b)| a.scored.name() != b.scored.name())
        .map(|(a, _)| a.scored.trial_id.clone())
        .collect();
    let agents: BTreeSet<_> = outsiders
        .iter()
        .filter_map(|(a, _)| a.scored.true_label.as_ref())
        .collect();
    let named_a = outsiders
        .iter()
        .filter(|(a, _)| a.scored.is_named())
        .count();
    let named_b = outsiders
        .iter()
        .filter(|(_, b)| b.scored.is_named())
        .count();

    Ok(ComparisonReport {
        run_a: a.name.to_string(),
        run_b: b.name.to_string(),
        model_a: a.report.selected_model,
        model_b: b.report.selected_model,
        changed_settings: changes(&settings(a.report), &settings(b.report)),
        training_data: match [a, b].map(|run| run.report.training_records_sha256.as_ref()) {
            [Some(a), Some(b)] if a == b => TrainingData::Same,
            [Some(_), Some(_)] => TrainingData::Different,
            _ => TrainingData::Unknown,
        },
        negative_control_a: a.report.negative_control,
        negative_control_b: b.report.negative_control,
        common_assigned_trials,
        only_in_a: in_neither(&known_a, [&known_b, &outsiders_b]),
        only_in_b: in_neither(&known_b, [&known_a, &outsiders_a]),
        left_out,
        compared_trials: compared.len(),
        independent_groups: groups.len(),
        counts_a: count(compared.iter().map(|(a, _)| *a)),
        counts_b: count(compared.iter().map(|(_, b)| *b)),
        both_correct: table[1][1],
        only_a_correct: table[1][0],
        only_b_correct: table[0][1],
        neither_correct: table[0][0],
        right_names: test(Outcome::Correct),
        wrong_names: test(Outcome::Wrong),
        outsiders: OutsiderComparison {
            compared_trials: outsiders.len(),
            agents: agents.len(),
            named_a,
            named_b,
        },
        disagreement_count: disagreements.len(),
        disagreement_trials: disagreements.into_iter().take(MOST_LISTED).collect(),
    })
}

type Pair<'a> = (&'a Prediction, &'a Prediction);
type ByTrial<'a> = BTreeMap<&'a str, &'a Prediction>;

fn by_trial(predictions: &[Prediction]) -> ByTrial<'_> {
    predictions
        .iter()
        .map(|p| (p.scored.trial_id.as_str(), p))
        .collect()
}

fn pairs<'a>(a: &ByTrial<'a>, b: &ByTrial<'a>) -> Vec<Pair<'a>> {
    a.iter()
        .filter_map(|(id, a)| Some((*a, *b.get(id)?)))
        .collect()
}

fn in_neither(trials: &ByTrial, others: [&ByTrial; 2]) -> usize {
    let is_missing = |id: &&&str| others.iter().all(|other| !other.contains_key(**id));
    trials.keys().filter(is_missing).count()
}

/// Drops pairs that share an ID but are not the same trial, and counts them.
fn same_trials<'a>(pairs: Vec<Pair<'a>>, left_out: &mut LeftOut) -> Vec<Pair<'a>> {
    let mut same = pairs;
    same.retain(|(a, b)| {
        if a.recording_sha256 != b.recording_sha256 {
            left_out.different_recordings += 1;
            false
        } else if a.scored.true_label != b.scored.true_label {
            left_out.different_labels += 1;
            false
        } else {
            true
        }
    });
    same
}

fn is(prediction: &Prediction, outcome: Outcome) -> bool {
    prediction.scored.outcome() == outcome
}

fn count<'a>(predictions: impl Iterator<Item = &'a Prediction>) -> Counts {
    let mut counts = Counts::default();
    for prediction in predictions {
        match prediction.scored.outcome() {
            Outcome::Correct => counts.correct += 1,
            Outcome::Wrong => counts.wrong += 1,
            Outcome::Silent | Outcome::Unlabelled => counts.silent += 1,
        }
    }
    counts
}

/// Groups the pairs, by position, so that trials related in either run are in one group.
fn related(pairs: &[Pair]) -> Vec<Vec<usize>> {
    // Every pair links the first pairs seen with its group in A and with its group in B.
    let mut leader: Vec<usize> = (0..pairs.len()).collect();
    let mut first_a = BTreeMap::new();
    let mut first_b = BTreeMap::new();
    for (i, (a, b)) in pairs.iter().enumerate() {
        let in_a = *first_a.entry(a.scored.group()).or_insert(i);
        let in_b = *first_b.entry(b.scored.group()).or_insert(i);
        let (one, other) = (find(&leader, in_a), find(&leader, in_b));
        leader[one.max(other)] = one.min(other);
        leader[i] = one.min(other);
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..pairs.len() {
        groups.entry(find(&leader, i)).or_default().push(i);
    }
    groups.into_values().collect()
}

/// Follows the links to the pair that stands for the whole group.
fn find(leader: &[usize], mut i: usize) -> usize {
    while leader[i] != i {
        i = leader[i];
    }
    i
}

/// If both runs are equally good, each group could as well have come out the other way round.
/// This counts the share of all such swaps whose total is at least as far from zero.
fn sign_flip_test(differences: &[i64]) -> PairedTest {
    let sizes: Vec<usize> = differences
        .iter()
        .filter(|d| **d != 0)
        .map(|d| d.unsigned_abs() as usize)
        .collect();
    let most: usize = sizes.iter().sum();
    // chances[i] is the chance that the swapped total is i - most.
    let mut chances = vec![0.0; 2 * most + 1];
    chances[most] = 1.0;
    for size in &sizes {
        let half = |i: Option<usize>, chances: &[f64]| {
            i.and_then(|i| chances.get(i)).copied().unwrap_or(0.0) / 2.0
        };
        chances = (0..chances.len())
            .map(|i| half(i.checked_sub(*size), &chances) + half(i.checked_add(*size), &chances))
            .collect();
    }
    let found = differences.iter().sum::<i64>().unsigned_abs() as usize;
    let extreme = chances
        .iter()
        .enumerate()
        .filter(|(i, _)| i.abs_diff(most) >= found);
    PairedTest {
        groups_that_differ: sizes.len(),
        p_value: extreme.map(|(_, chance)| chance).sum::<f64>().min(1.0),
    }
}

/// Everything that shaped a run, apart from its trials.
fn settings(report: &EvaluationReport) -> Value {
    let mut settings = json!(report.settings);
    for (name, value) in [
        ("model", json!(report.selected_model)),
        ("claim", json!(report.claim)),
        ("vary", json!(report.vary)),
        ("negative_control", json!(report.negative_control)),
        ("view", json!(report.cutoff.view)),
        ("cutoff_ms", json!(report.cutoff.cutoff_ms)),
        ("cutoff_unit", json!(report.cutoff.cutoff_unit)),
    ] {
        settings[name] = value;
    }
    // The view and the cutoff together say the same.
    if let Some(settings) = settings.as_object_mut() {
        settings.remove("primary");
    }
    settings
}

/// The settings that differ. Settings in tables are named like `gate.max_outsider_naming_rate`.
pub fn changes(a: &Value, b: &Value) -> BTreeMap<String, Change> {
    let empty = serde_json::Map::new();
    let (table_a, table_b) = (
        a.as_object().unwrap_or(&empty),
        b.as_object().unwrap_or(&empty),
    );
    let names: BTreeSet<&String> = table_a.keys().chain(table_b.keys()).collect();
    let mut found = BTreeMap::new();
    for name in names {
        let value = |table: &serde_json::Map<String, Value>| table.get(name).cloned();
        let a = value(table_a).unwrap_or(Value::Null);
        let b = value(table_b).unwrap_or(Value::Null);
        if a.is_object() && b.is_object() {
            let inner = changes(&a, &b).into_iter();
            found.extend(inner.map(|(inner, change)| (format!("{name}.{inner}"), change)));
        } else if a != b {
            found.insert(name.clone(), Change { a, b });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Tries every way to swap the signs.
    fn by_enumeration(differences: &[i64]) -> f64 {
        let found = differences.iter().sum::<i64>().abs();
        let ways = 1_u32 << differences.len();
        let extreme = (0..ways).filter(|way| {
            let signed = differences.iter().enumerate();
            let total: i64 = signed
                .map(|(i, d)| if way >> i & 1 == 1 { *d } else { -d })
                .sum();
            total.abs() >= found
        });
        extreme.count() as f64 / f64::from(ways)
    }

    proptest! {
        #[test]
        fn p_value_is_the_share_of_all_swaps(differences in prop::collection::vec(-5_i64..=5, 0..10)) {
            let test = sign_flip_test(&differences);
            prop_assert!((test.p_value - by_enumeration(&differences)).abs() < 1e-12);
            prop_assert_eq!(test.groups_that_differ, differences.iter().filter(|d| **d != 0).count());
        }
    }

    #[test]
    fn p_value_of_known_cases() {
        assert_eq!(sign_flip_test(&[]).p_value, 1.0);
        // Six groups that all favour one run: 2 of 64 ways are this extreme.
        assert_eq!(sign_flip_test(&[1, 2, 1, 3, 1, 1]).p_value, 2.0 / 64.0);
        assert_eq!(sign_flip_test(&[4, -4]).p_value, 1.0);
    }

    #[test]
    fn only_changed_settings_are_listed() {
        let a = json!({"seed": 1, "gate": {"limit": 0.1, "other": 2}, "same": [1, 2]});
        let b = json!({"seed": 2, "gate": {"limit": 0.2, "other": 2}, "same": [1, 2]});
        let found = changes(&a, &b);
        let names: Vec<&str> = found.keys().map(String::as_str).collect();
        assert_eq!(names, ["gate.limit", "seed"]);
        assert_eq!(
            found["seed"],
            Change {
                a: json!(1),
                b: json!(2)
            }
        );
        // A table that only one side has is one change.
        let gate = json!({"limit": 0.1});
        let found = changes(&json!({"gate": gate}), &json!({}));
        let (a, b) = (gate, Value::Null);
        assert_eq!(found, BTreeMap::from([("gate".into(), Change { a, b })]));
    }
}
