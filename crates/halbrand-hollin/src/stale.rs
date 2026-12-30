//! Whether an evaluation still belongs to the training that is reported beside it.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use crate::estimator::EstimatorName;
use crate::study::{EvaluationReport, FitReport, ModelResult, SelectedBecause};

/// Why `evaluation.json` must not be shown beside `fit.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stale {
    EarlierVersion,
    NoTraining,
    OtherModels,
    OtherSettings,
    OtherData,
    OtherSelection,
}

impl fmt::Display for Stale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EarlierVersion => {
                "report/evaluation.json was made by an earlier version of Halbrand, which did not \
                 record which models it tested; run test again"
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
        })
    }
}

/// Compares an evaluation with the latest training. `checksums` holds those of all files of the
/// study as they are now, by path.
pub fn why_stale(
    evaluation: Value,
    fit: Value,
    checksums: &BTreeMap<String, String>,
) -> Option<Stale> {
    let Ok(tested) = serde_json::from_value::<EvaluationReport>(evaluation) else {
        return Some(Stale::EarlierVersion);
    };
    let Ok(fit) = serde_json::from_value::<FitReport>(fit) else {
        return Some(Stale::NoTraining);
    };
    // Earlier versions did not write the checksum of a model into `fit.json`.
    let is_current = |(name, result): (&EstimatorName, &ModelResult)| {
        fit.models.get(name).is_some_and(|trained| {
            let recorded = trained.sha256.as_ref().unwrap_or(&result.sha256);
            [checksums.get(&trained.artifact), Some(recorded)] == [Some(&result.sha256); 2]
        })
    };
    let selection = (tested.selected_model, tested.selected_because);
    if !tested.models.iter().all(is_current) {
        Some(Stale::OtherModels)
    } else if tested.settings != fit.settings {
        Some(Stale::OtherSettings)
    } else if tested.training_records_sha256 != fit.training_records_sha256 {
        Some(Stale::OtherData)
    } else if selection.1 != Some(SelectedBecause::ChosenForTest)
        && selection != (fit.selected_model, fit.selected_because)
    {
        Some(Stale::OtherSelection)
    } else {
        None
    }
}
