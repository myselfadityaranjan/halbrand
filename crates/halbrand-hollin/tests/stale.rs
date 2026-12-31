//! An evaluation is shown only beside the training and the data that it belongs to.

mod common;

use common::{easy_study, fit_request, test_request, trials, A, BETWEEN, FIRST_LOOK};
use halbrand_anor::ClaimLevel;
use halbrand_hollin::{
    fit_models, EstimatorName, EvaluationReport, FitReport, FitRequest, ModelResult, SealedTest,
    Stale, StoredEvaluation, StudySettings, TrialRecord,
};
use halbrand_westfold::SplitRole::{OutsiderTest, Selection, Test};
use serde_json::{json, Value};
use EstimatorName::{Logistic, WhiteTree};

/// A training and its test, and the rest of the study as it is now.
struct Tested {
    fit: FitReport,
    evaluation: EvaluationReport,
    study: StoredEvaluation,
}

fn tested(chosen: Option<EstimatorName>, change: fn(&mut FitReport)) -> Tested {
    let mut study = easy_study();
    study.extend(trials(2, OutsiderTest, "O", &BETWEEN));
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
    let study = StoredEvaluation {
        evaluation: Value::Null,
        fit: Value::Null,
        settings: request.settings.clone(),
        checksums: checksums.collect(),
        development: request.development.clone(),
        test: request.trials.iter().map(|t| t.record.clone()).collect(),
    };
    let fit = request.fit.clone();
    let evaluation = SealedTest::new(request).unwrap().run(FIRST_LOOK).unwrap();
    Tested {
        fit,
        evaluation,
        study,
    }
}

impl Tested {
    fn why(&self) -> Option<Stale> {
        self.why_with(json!(self.evaluation), json!(self.fit))
    }

    fn why_with(&self, evaluation: Value, fit: Value) -> Option<Stale> {
        let study = self.study.clone();
        StoredEvaluation {
            evaluation,
            fit,
            ..study
        }
        .why_stale()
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
    let replaced = after(|s| drop(s.study.checksums.insert(path(), other())));
    let removed = after(|s| drop(s.study.checksums.remove(&path())));
    let unrelated = after(|s| s.fit.models.get_mut(&Logistic).unwrap().sha256 = Some(other()));
    // A file from an earlier training stays on disk, but `fit.json` no longer lists it.
    let left_over = after(|s| drop(s.fit.models.remove(&WhiteTree)));
    for found in [replaced, removed, unrelated, left_over] {
        assert_eq!(found, Some(Stale::OtherModels));
    }
}

/// What the user reads after a change to `study.toml`.
fn after_editing(change: fn(&mut StudySettings)) -> String {
    let mut study = tested(None, |_| {});
    change(&mut study.study.settings);
    study.why().unwrap().to_string()
}

#[test]
fn a_test_whose_scores_do_not_fit_its_answers_is_not_shown() {
    let edits: [fn(&mut ModelResult); 5] = [
        |model| model.scorecard.known.unlabelled = usize::MAX,
        |model| model.scorecard.known.correct -= 1,
        |model| model.scorecard.known.per_candidate.clear(),
        |model| model.scorecard.outsider.named_wrongly = usize::MAX,
        |model| drop(model.known_predictions.pop()),
    ];
    for edit in edits {
        for name in [Logistic, WhiteTree] {
            let mut study = tested(None, |_| {});
            edit(study.evaluation.models.get_mut(&name).unwrap());
            assert_eq!(study.why(), Some(Stale::DoesNotAddUp));
        }
    }
}

#[test]
fn a_setting_with_an_odd_name_is_shown_in_print() {
    let odd = "a\u{1b}[2J".to_owned();
    let why = after(|study| study.fit.settings.extract = json!({ "a\u{1b}[2J": 1 }));
    let Some(Stale::ModelSettingChanged(name, _)) = &why else {
        panic!("{why:?}");
    };
    assert!(name.contains(&odd));
    assert!(!why.unwrap().to_string().contains('\u{1b}'));
}

#[test]
fn an_edit_of_study_toml_makes_a_test_stale_and_is_named() {
    assert_eq!(
        after_editing(|now| now.model.gate.max_outsider_naming_rate = 0.5),
        "report/evaluation.json is out of date: gate.max_outsider_naming_rate in study.toml \
         changed since training, from 0.1 to 0.5; run fit and test again"
    );
    assert_eq!(
        after_editing(|now| now.claim = ClaimLevel::ModelRelease),
        "report/evaluation.json is out of date: claim in study.toml changed since the test, from \
         \"model_family\" to \"model_release\"; run test again"
    );
    assert_eq!(
        after_editing(|now| now.vary.push("platform".to_string())),
        "report/evaluation.json is out of date: vary in study.toml changed since the test, from \
         [\"runner\"] to [\"runner\",\"platform\"]; run test again"
    );
}

#[test]
fn a_test_from_before_a_training_with_other_settings_is_stale() {
    let limit = |s: &mut Tested, in_training: f64, now: f64| {
        s.fit.settings.gate.max_outsider_naming_rate = in_training;
        s.study.settings.model.gate.max_outsider_naming_rate = now;
    };
    let mut study = tested(None, |_| {});
    limit(&mut study, 0.5, 0.5);
    assert_eq!(study.why(), Some(Stale::OtherSettings));
    // Going back to the settings of the test is not enough, because the models are newer.
    limit(&mut study, 0.5, 0.1);
    let why = study.why().unwrap().to_string();
    assert!(why.ends_with("changed since training, from 0.5 to 0.1; run fit and test again"));
}

#[test]
fn a_test_of_models_from_other_data_is_stale() {
    // The models never see selection trials, so their files stay the same.
    let found = after(|s| {
        let mut study = easy_study();
        let another = trials(1, Selection, "A", &A).remove(0);
        s.study.development.push(another.record.clone());
        study.push(another);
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
fn a_test_of_data_that_changed_since_is_stale() {
    type Change = fn(&mut Vec<TrialRecord>);
    let changes: [Change; 6] = [
        |all| all[0].label = Some("B".to_string()),
        |all| all[0].recording_sha256 = "another recording".to_string(),
        |all| all[0].group_id = "another group".to_string(),
        |all| drop(all[0].context.insert("runner".to_string(), "Y".to_string())),
        |all| drop(all.pop()),
        |all| all.push(trials(1, Test, "A", &A).remove(0).record),
    ];
    let mut study = tested(None, |_| {});
    let now = study.study.clone();
    for change in changes {
        change(&mut study.study.test);
        assert_eq!(study.why(), Some(Stale::TestDataChanged));
        study.study = now.clone();
        change(&mut study.study.development);
        assert_eq!(study.why(), Some(Stale::TrainingDataChanged));
        study.study = now.clone();
    }
    // The order in which trials are stored means nothing.
    study.study.test.reverse();
    study.study.development.reverse();
    assert_eq!(study.why(), None);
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
    old.study
        .checksums
        .insert(path, "another checksum".to_string());
    assert_eq!(old.why(), Some(Stale::OtherModels));
}

#[test]
fn a_report_that_is_missing_or_too_old_says_what_to_do() {
    let study = tested(None, |_| {});
    let why = |evaluation, fit| study.why_with(evaluation, fit).unwrap().to_string();
    let (evaluation, fit) = (json!(study.evaluation), json!(study.fit));
    assert!(why(evaluation, Value::Null).ends_with("missing or withheld; run fit and test again"));
    let old = json!({ "models": { "logistic": {} } });
    assert!(why(old, fit).contains("made by an earlier version of Halbrand"));
}
