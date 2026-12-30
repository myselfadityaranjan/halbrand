//! Whether an evaluation still describes the study that it is stored in.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;
use serde_json::Value;

use crate::estimator::EstimatorName;
use crate::study::{EvaluationReport, FitReport, ModelResult, SelectedBecause};
use crate::trial::{records_digest, TrialRecord};

/// Why `evaluation.json` must not be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stale {
    EarlierVersion,
    NoTraining,
    OtherModels,
    OtherSettings,
    /// The latest training used other data than the one that was tested.
    OtherData,
    OtherSelection,
    /// The data changed after the latest training.
    TrainingDataChanged,
    TestDataChanged,
}

impl fmt::Display for Stale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EarlierVersion => {
                "report/evaluation.json was made by an earlier version of Halbrand, which did not \
                 record what it tested; run test again"
            }
            Self::NoTraining => {
                "report/evaluation.json belongs to a training whose report is missing or \
                 withheld; run fit and test again"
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
            Self::TrainingDataChanged => {
                "the training data changed after report/evaluation.json was made (recordings, \
                 labels, context or splits); run fit and test again"
            }
            Self::TestDataChanged => {
                "the test data changed after report/evaluation.json was made (recordings, labels, \
                 context or splits); run test again"
            }
        })
    }
}

/// An evaluation, and the study around it as it is now.
#[derive(Debug, Clone, Deserialize)]
pub struct StoredEvaluation {
    pub evaluation: Value,
    /// The report of the latest training, or null if there is none that may be used.
    pub fit: Value,
    /// The checksums of all files of the study, by path.
    pub checksums: BTreeMap<String, String>,
    /// The records of all trials that training could use.
    pub development: Vec<TrialRecord>,
    /// The records of the sealed trials.
    pub test: Vec<TrialRecord>,
}

impl StoredEvaluation {
    pub fn why_stale(self) -> Option<Stale> {
        let Ok(tested) = serde_json::from_value::<EvaluationReport>(self.evaluation) else {
            return Some(Stale::EarlierVersion);
        };
        let Ok(fit) = serde_json::from_value::<FitReport>(self.fit) else {
            return Some(Stale::NoTraining);
        };
        // Earlier versions did not write the checksum of a model into `fit.json`.
        let is_current = |(name, result): (&EstimatorName, &ModelResult)| {
            fit.models.get(name).is_some_and(|trained| {
                let recorded = trained.sha256.as_ref().unwrap_or(&result.sha256);
                let on_disk = self.checksums.get(&trained.artifact);
                [on_disk, Some(recorded)] == [Some(&result.sha256); 2]
            })
        };
        let selection = (tested.selected_model, tested.selected_because);
        let learned_from = &tested.training_records_sha256;
        if !tested.models.iter().all(is_current) {
            Some(Stale::OtherModels)
        } else if tested.settings != fit.settings {
            Some(Stale::OtherSettings)
        } else if *learned_from != fit.training_records_sha256 {
            Some(Stale::OtherData)
        } else if selection.1 != Some(SelectedBecause::ChosenForTest)
            && selection != (fit.selected_model, fit.selected_because)
        {
            Some(Stale::OtherSelection)
        } else if learned_from
            .as_ref()
            .is_some_and(|sha256| *sha256 != records_digest(&self.development))
        {
            Some(Stale::TrainingDataChanged)
        } else if tested.test_records_sha256 != records_digest(&self.test) {
            Some(Stale::TestDataChanged)
        } else {
            None
        }
    }
}
