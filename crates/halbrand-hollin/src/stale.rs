//! Whether an evaluation still describes the study that it is stored in.

use std::collections::BTreeMap;
use std::fmt;

use halbrand_anor::text::printable;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::compare::{changes, Change};
use crate::estimator::EstimatorName;
use crate::study::{EvaluationReport, FitReport, ModelResult, SelectedBecause, StudySettings};
use crate::trial::{records_digest, TrialRecord};

/// Why `evaluation.json` must not be shown.
#[derive(Debug, Clone, PartialEq)]
pub enum Stale {
    /// An earlier version of Halbrand made it, and did not record what it tested.
    EarlierVersion,
    /// The scores are not the ones that the listed answers give.
    DoesNotAddUp,
    /// The study has no training any more that may be used.
    NoTraining,
    /// The models were trained with another value of this setting than `study.toml` has now.
    ModelSettingChanged(String, Change),
    /// The training used other data than the study has now.
    TrainingDataChanged,
    /// It tested other models than the latest training made.
    OtherModels,
    /// The latest training used other settings than the one that was tested.
    OtherSettings,
    /// The latest training used other data than the one that was tested.
    OtherData,
    /// The latest training chose its model in another way.
    OtherSelection,
    /// The test used another value of this setting than `study.toml` has now.
    TestSettingChanged(String, Change),
    /// The test runs are not as they were at the test.
    TestDataChanged,
}

impl fmt::Display for Stale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EarlierVersion => {
                "report/evaluation.json was made by an earlier version of Halbrand, which did not \
                 record what it tested; run test again"
            }
            Self::DoesNotAddUp => {
                "the scores in report/evaluation.json do not fit the answers that it lists; run \
                 test again"
            }
            Self::NoTraining => {
                "report/evaluation.json belongs to a training whose report is missing or \
                 withheld; run fit and test again"
            }
            Self::ModelSettingChanged(name, change) => {
                return write!(
                    f,
                    "report/evaluation.json is out of date: {} in study.toml changed since \
                     training, {change}; run fit and test again",
                    printable(name)
                )
            }
            Self::TrainingDataChanged => {
                "report/evaluation.json is out of date: the training data changed since training \
                 (recordings, labels, context or splits); run fit and test again"
            }
            Self::OtherModels => {
                "report/evaluation.json tested other models than the ones that report/fit.json \
                 describes; run test again"
            }
            Self::OtherSettings => {
                "report/evaluation.json was made with other settings than report/fit.json; run \
                 test again"
            }
            Self::OtherData => {
                "report/evaluation.json belongs to an earlier training, and the data for training \
                 have changed since; run test again"
            }
            Self::OtherSelection => {
                "report/evaluation.json belongs to an earlier training, which selected its model \
                 in another way; run test again"
            }
            Self::TestSettingChanged(name, change) => {
                return write!(
                    f,
                    "report/evaluation.json is out of date: {name} in study.toml changed since \
                     the test, {change}; run test again"
                )
            }
            Self::TestDataChanged => {
                "report/evaluation.json is out of date: the test data changed since the test \
                 (recordings, labels, context or splits); run test again"
            }
        })
    }
}

/// An evaluation, and the study around it as it is now.
#[derive(Debug, Clone, Deserialize)]
pub struct StoredEvaluation {
    /// What `evaluation.json` says.
    pub evaluation: Value,
    /// The report of the latest training, or null if there is none that may be used.
    pub fit: Value,
    /// What `study.toml` says.
    pub settings: StudySettings,
    /// The checksums of all files of the study, by path.
    pub checksums: BTreeMap<String, String>,
    /// The records of all trials that training could use.
    pub development: Vec<TrialRecord>,
    /// The records of the sealed trials.
    pub test: Vec<TrialRecord>,
}

impl StoredEvaluation {
    /// Why the evaluation must not be shown. `None` if it may be.
    pub fn why_stale(self) -> Option<Stale> {
        let Ok(tested) = serde_json::from_value::<EvaluationReport>(self.evaluation) else {
            return Some(Stale::EarlierVersion);
        };
        if !tested.models.values().all(ModelResult::adds_up) {
            return Some(Stale::DoesNotAddUp);
        }
        let Ok(fit) = serde_json::from_value::<FitReport>(self.fit) else {
            return Some(Stale::NoTraining);
        };

        // The training must still fit the study, or a new test would be refused as well.
        let now = &self.settings;
        if let Some((name, change)) = first_change(json!(fit.settings), json!(now.model)) {
            return Some(Stale::ModelSettingChanged(name, change));
        }
        // Earlier versions did not record the data.
        let learned_from = &fit.training_records_sha256;
        let data_now = || records_digest(&self.development);
        if learned_from.as_ref().is_some_and(|d| *d != data_now()) {
            return Some(Stale::TrainingDataChanged);
        }

        // The test must be one of that training.
        let is_current = |(name, result): (&EstimatorName, &ModelResult)| {
            fit.models.get(name).is_some_and(|trained| {
                // Earlier versions did not write the checksum of a model into `fit.json`.
                let recorded = trained.sha256.as_ref().unwrap_or(&result.sha256);
                let on_disk = self.checksums.get(&trained.artifact);
                [on_disk, Some(recorded)] == [Some(&result.sha256); 2]
            })
        };
        if !tested.models.iter().all(is_current) {
            return Some(Stale::OtherModels);
        }
        if tested.settings != fit.settings {
            return Some(Stale::OtherSettings);
        }
        if tested.training_records_sha256 != *learned_from {
            return Some(Stale::OtherData);
        }
        let chosen = tested.selected_because == Some(SelectedBecause::ChosenForTest);
        let selection = (tested.selected_model, tested.selected_because);
        if !chosen && selection != (fit.selected_model, fit.selected_because) {
            return Some(Stale::OtherSelection);
        }

        // The test must still fit the study.
        let as_tested = json!({ "claim": tested.claim, "vary": tested.vary });
        let as_now = json!({ "claim": now.claim, "vary": now.vary });
        if let Some((name, change)) = first_change(as_tested, as_now) {
            return Some(Stale::TestSettingChanged(name, change));
        }
        let test_data_changed = tested.test_records_sha256 != records_digest(&self.test);
        test_data_changed.then_some(Stale::TestDataChanged)
    }
}

fn first_change(before: Value, now: Value) -> Option<(String, Change)> {
    changes(&before, &now).into_iter().next()
}
