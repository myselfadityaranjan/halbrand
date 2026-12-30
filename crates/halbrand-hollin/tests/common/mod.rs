//! Small studies made of numbers, without recordings.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::{AssessmentState, ClaimLevel, FeatureView, PhysicalUnit, TerminalStatus};
use halbrand_hollin::{
    fit_models, Cutoff, Design, EstimatorName, EvaluationReport, FitReport, FitRequest,
    GateSettings, HollinResult, Model, SealedTest, Settings, StoredModel, StudySettings,
    TestRequest, TestSet, Trial, TrialRecord,
};
use halbrand_westfold::SplitRole;
use serde_json::json;

/// A completed trial of `agent` in its own block, whose features are `values`.
pub fn trial(id: &str, role: SplitRole, agent: &str, values: &[f64]) -> Trial {
    let words: Vec<String> = values.iter().map(|v| v.to_string()).collect();
    let key = words.join(" ");
    Trial {
        record: TrialRecord {
            trial_id: id.to_string(),
            block_id: format!("block of {id}"),
            group_id: format!("group of {id}"),
            role,
            label: Some(agent.to_string()),
            terminal_status: TerminalStatus::Completed,
            dropped_events: 0,
            context: BTreeMap::from([("runner".to_string(), "X".to_string())]),
            recording_sha256: format!("recording of {id}: {key}"),
        },
        view: FeatureView {
            trial_id: id.to_string(),
            cutoff_ms: 800,
            view_name: "counts_v1".to_string(),
            view_revision: "r1".to_string(),
            feature_names: (0..values.len()).map(|i| format!("f{i}")).collect(),
            units: vec![PhysicalUnit::Count; values.len()],
            values: values.to_vec(),
            validity_mask: vec![true; values.len()],
            coverage: 1.0,
            state: AssessmentState::Issued,
            reason: None,
            exact_key: Some(key.clone()),
            input_key: Some(key),
            available_at_ms: 800,
        },
    }
}

/// `count` trials that differ only in name.
pub fn trials(count: usize, role: SplitRole, agent: &str, values: &[f64]) -> Vec<Trial> {
    let name = |i| format!("{role:?}/{agent}/{i} {values:?}");
    (0..count)
        .map(|i| trial(&name(i), role, agent, values))
        .collect()
}

pub const A: [f64; 2] = [3.0, 0.0];
pub const B: [f64; 2] = [0.0, 3.0];
/// Between A and B, so that no model can be sure.
pub const BETWEEN: [f64; 2] = [1.5, 1.5];

/// Two agents that are easy to tell apart, in every stage of a study, without outsiders.
pub fn easy_study() -> Vec<Trial> {
    use SplitRole::{Calibration, Fit, Selection, Test};
    let mut all = Vec::new();
    for (role, count) in [(Fit, 10), (Selection, 4), (Calibration, 8), (Test, 6)] {
        all.extend(trials(count, role, "A", &A));
        all.extend(trials(count, role, "B", &B));
    }
    all
}

pub fn settings() -> Settings {
    Settings {
        candidates: vec!["A".to_string(), "B".to_string()],
        extract: json!({}),
        gate: GateSettings {
            max_outsider_naming_rate: 0.10,
        },
        group_by: vec!["task_lineage".to_string()],
        outside_candidate_test: false,
        primary: "counts_v1@800".to_string(),
        seed: 111,
    }
}

pub fn fit_request(trials: &[Trial], estimator: EstimatorName) -> FitRequest {
    let is_test = |t: &&Trial| matches!(t.record.role, SplitRole::Test | SplitRole::OutsiderTest);
    FitRequest {
        estimator,
        challenger: None,
        settings: settings(),
        cutoff: Cutoff {
            view: "counts_v1".to_string(),
            cutoff_ms: 800,
            cutoff_unit: "ms".to_string(),
        },
        design: Design::default(),
        allow_negative_control: false,
        trials: trials.iter().filter(|t| !is_test(t)).cloned().collect(),
    }
}

/// What a caller does between training and testing: writes the files and notes their checksums.
pub fn test_request(
    trials: &[Trial],
    mut fit: FitReport,
    models: &BTreeMap<EstimatorName, Model>,
) -> TestRequest {
    let sealed = |t: &Trial| matches!(t.record.role, SplitRole::Test | SplitRole::OutsiderTest);
    let checksum = |name: &EstimatorName| format!("checksum of {name}");
    for (name, model) in &mut fit.models {
        model.sha256 = Some(checksum(name));
    }
    let stored = models.iter().map(|(name, model)| {
        let file = StoredModel {
            file: model.to_json(),
            sha256: checksum(name),
        };
        (*name, file)
    });
    TestRequest {
        settings: StudySettings {
            model: fit.settings.clone(),
            claim: ClaimLevel::ModelFamily,
            vary: vec!["runner".to_string()],
        },
        fit,
        design: Design::default(),
        models: stored.collect(),
        chosen: None,
        trials: trials.iter().filter(|t| sealed(t)).cloned().collect(),
        withdrawn: Vec::new(),
        development: trials
            .iter()
            .filter(|t| !sealed(t))
            .map(|t| t.record.clone())
            .collect(),
        made_from: trials
            .iter()
            .filter(|t| t.shapes_models())
            .map(|t| t.record.trial_id.clone())
            .collect::<BTreeSet<_>>(),
    }
}

pub const FIRST_LOOK: TestSet = TestSet {
    times_opened: 1,
    other_models_tested_before: 0,
    excluded: 0,
    left_out: Vec::new(),
    added: Vec::new(),
};

/// Trains with a request and tests at once.
pub fn run(trials: &[Trial], request: FitRequest) -> HollinResult<(FitReport, EvaluationReport)> {
    let (fit, models) = fit_models(request)?;
    let report = SealedTest::new(test_request(trials, fit.clone(), &models))?.run(FIRST_LOOK)?;
    Ok((fit, report))
}
