//! An evaluation is shown only beside the training that it belongs to.

mod common;

use std::collections::BTreeMap;

use common::{easy_study, fit_request, test_request, trials, A, FIRST_LOOK};
use halbrand_hollin::{
    fit_models, why_stale, EstimatorName, EvaluationReport, FitReport, FitRequest, SealedTest,
    Stale,
};
use halbrand_westfold::SplitRole::Selection;
use serde_json::{json, Value};
use EstimatorName::{Logistic, WhiteTree};

/// A training and its test, with the checksums of the model files.
struct Tested {
    fit: FitReport,
    evaluation: EvaluationReport,
    checksums: BTreeMap<String, String>,
}

fn tested(chosen: Option<EstimatorName>, change: fn(&mut FitReport)) -> Tested {
    let study = easy_study();
    let request = FitRequest {
        challenger: Some(WhiteTree),
        ..fit_request(&study, Logistic)
    };
    let (fit, models) = fit_models(request).unwrap();
    let mut request = test_request(&study, fit, &models);
    change(&mut request.fit);
    request.chosen = chosen;
    let checksums = request.models.iter();
    let checksums = checksums.map(|(name, m)| (format!("model/{name}.json"), m.sha256.clone()));
    let checksums = checksums.collect();
    let fit = request.fit.clone();
    let evaluation = SealedTest::new(request).unwrap().run(FIRST_LOOK).unwrap();
    Tested {
        fit,
        evaluation,
        checksums,
    }
}

impl Tested {
    fn why(&self) -> Option<Stale> {
        why_stale(json!(self.evaluation), json!(self.fit), &self.checksums)
    }
}

/// What a later training or a later file does to a study whose test was up to date.
fn after(change: fn(&mut Tested)) -> Option<Stale> {
    let mut study = tested(None, |_| {});
    assert_eq!(study.why(), None);
    change(&mut study);
    study.why()
}

#[test]
fn a_test_of_other_models_is_stale() {
    fn path() -> String {
        "model/logistic.json".to_string()
    }
    fn other() -> String {
        "another checksum".to_string()
    }
    // The file was replaced, removed, or belongs to another training than the report.
    let replaced = after(|s| drop(s.checksums.insert(path(), other())));
    let removed = after(|s| drop(s.checksums.remove(&path())));
    let unrelated = after(|s| s.fit.models.get_mut(&Logistic).unwrap().sha256 = Some(other()));
    // A file from an earlier training stays on disk, but `fit.json` no longer lists it.
    let left_over = after(|s| drop(s.fit.models.remove(&WhiteTree)));
    for found in [replaced, removed, unrelated, left_over] {
        assert_eq!(found, Some(Stale::OtherModels));
    }
}

#[test]
fn a_test_under_other_settings_is_stale() {
    let found = after(|s| s.fit.settings.gate.max_outsider_naming_rate = 0.5);
    assert_eq!(found, Some(Stale::OtherSettings));
}

#[test]
fn a_test_of_models_from_other_data_is_stale() {
    // The models never see selection trials, so their files stay the same.
    let found = after(|s| {
        let mut study = easy_study();
        study.extend(trials(1, Selection, "A", &A));
        let (fit, _) = fit_models(fit_request(&study, Logistic)).unwrap();
        s.fit.training_records_sha256 = fit.training_records_sha256;
    });
    assert_eq!(found, Some(Stale::OtherData));
}

#[test]
fn a_test_before_another_selection_is_stale_unless_the_user_chose_the_model() {
    let select_tree = |s: &mut Tested| s.fit.selected_model = WhiteTree;
    assert_eq!(after(select_tree), Some(Stale::OtherSelection));
    let found = after(|s| s.fit.selected_because = None);
    assert_eq!(found, Some(Stale::OtherSelection));
    let mut chosen = tested(Some(Logistic), |_| {});
    select_tree(&mut chosen);
    assert_eq!(chosen.why(), None);
}

#[test]
fn models_from_before_checksums_were_recorded_can_be_tested_and_shown() {
    let mut old = tested(None, |fit| {
        fit.models.values_mut().for_each(|m| m.sha256 = None);
        fit.training_records_sha256 = None;
        fit.selected_because = None;
    });
    assert_eq!(
        old.evaluation.models[&Logistic].sha256,
        "checksum of logistic"
    );
    assert_eq!(old.why(), None);
    let path = "model/logistic.json".to_string();
    old.checksums.insert(path, "another checksum".to_string());
    assert_eq!(old.why(), Some(Stale::OtherModels));
}

#[test]
fn a_report_that_is_missing_or_too_old_says_what_to_do() {
    let study = tested(None, |_| {});
    let why = |evaluation, fit| {
        let found = why_stale(evaluation, fit, &study.checksums);
        found.unwrap().to_string()
    };
    let (evaluation, fit) = (json!(study.evaluation), json!(study.fit));
    assert!(why(evaluation, Value::Null).ends_with("missing or withheld; run fit and test again"));
    let old = json!({ "models": { "logistic": {} } });
    assert!(why(old, fit).contains("made by an earlier version of Halbrand"));
}
