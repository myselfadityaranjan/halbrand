//! What models learn, how they are stored, and what they refuse.

mod common;

use common::{easy_study, trial, trials, A, B};
use halbrand_anor::{AssessmentState, TerminalStatus};
use halbrand_hollin::{EstimatorName, FitTrials, GateRules, GateStatus, HollinError, Model, Trial};
use halbrand_westfold::SplitRole::{Calibration, Fit, Test};
use proptest::prelude::*;
use serde_json::{json, Value};

const OPEN: GateRules = GateRules {
    max_outsider_naming_rate: 1.0,
    require_outsiders: false,
};

fn learn(name: EstimatorName, study: &[Trial]) -> Model {
    let of = |role| {
        study
            .iter()
            .filter(|t| t.record.role == role)
            .collect::<Vec<_>>()
    };
    let mut model = Model::fit(name, &FitTrials::collect(&of(Fit)).unwrap(), 111).unwrap();
    model.calibrate(&of(Calibration), &[], OPEN).unwrap();
    model
}

/// The scores of one trial, by agent.
fn scores(model: &Model, trial: &Trial) -> Vec<f64> {
    model.score(vec![&trial.view]).unwrap().remove(0).scores
}

#[test]
fn every_estimator_learns_what_it_should() {
    let mut study = trials(6, Fit, "A", &A);
    study.extend(trials(3, Fit, "B", &B));
    let probe = trial("probe", Test, "A", &A);
    let of = |name| scores(&learn(name, &study), &probe);

    let third = 1.0 / 3.0;
    assert_eq!(of(EstimatorName::Majority), [2.0 * third, third]);
    assert_eq!(of(EstimatorName::WhiteTree), [1.0, 0.0]);
    assert_eq!(of(EstimatorName::CellPurity), [1.0, 0.0]);
    for name in [EstimatorName::Logistic, EstimatorName::SingleFeature] {
        let found = of(name);
        assert!(found[0] > 0.8 && (found[0] + found[1] - 1.0).abs() < 1e-12);
    }
}

#[test]
fn one_agent_cannot_be_told_from_another() {
    let study = trials(6, Fit, "A", &A);
    let fit: Vec<&Trial> = study.iter().collect();
    let fit = FitTrials::collect(&fit).unwrap();
    for name in [EstimatorName::Logistic, EstimatorName::SingleFeature] {
        let error = Model::fit(name, &fit, 111).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("{name} needs fit trials of at least two agents, but all of them are A")
        );
    }
}

/// Random fit trials of up to four agents, with gaps, plus calibration trials.
fn random_study() -> impl Strategy<Value = Vec<Trial>> {
    let row = (
        0..4_usize,
        prop::collection::vec(prop::option::weighted(0.9, 0..6_i32), 3),
    );
    prop::collection::vec(row, 12..40).prop_map(|rows| {
        let mut study = Vec::new();
        for (i, (agent, values)) in rows.into_iter().enumerate() {
            let agent = ["A", "B", "C", "D"][agent];
            let filled: Vec<f64> = values.iter().map(|v| f64::from(v.unwrap_or(0))).collect();
            let role = if i < 4 || i % 3 > 0 { Fit } else { Calibration };
            // The first two trials make sure that there are two agents.
            let agent = ["A", "B"].get(i).copied().unwrap_or(agent);
            let mut trial = trial(&format!("t{i}"), role, agent, &filled);
            trial.view.validity_mask = values.iter().map(Option::is_some).collect();
            study.push(trial);
        }
        study
    })
}

proptest! {
    #[test]
    fn a_stored_model_decides_exactly_as_before(study in random_study(), name in prop::sample::select(EstimatorName::ALL.to_vec())) {
        let model = learn(name, &study);
        let text = model.to_json().to_string();
        let stored = Model::from_json(serde_json::from_str(&text).unwrap()).unwrap();
        prop_assert_eq!(&stored, &model);
        let all: Vec<&Trial> = study.iter().collect();
        prop_assert_eq!(stored.decide(&all).unwrap(), model.decide(&all).unwrap());
    }

    #[test]
    fn scores_are_shares(study in random_study(), name in prop::sample::select(EstimatorName::ALL.to_vec())) {
        let model = learn(name, &study);
        for trial in &study {
            let scores = scores(&model, trial);
            prop_assert!(scores.iter().all(|s| (0.0..=1.0).contains(s)));
            let total: f64 = scores.iter().sum();
            // Only a key that was never seen in training scores nothing at all.
            prop_assert!((total - 1.0).abs() < 1e-9 || (total == 0.0 && name == EstimatorName::CellPurity));
        }
    }

    /// At the optimum, the average score of each agent is its share of the fit trials.
    #[test]
    fn logistic_regression_reaches_the_optimum(study in random_study()) {
        let model = learn(EstimatorName::Logistic, &study);
        let fit: Vec<&Trial> = study.iter().filter(|t| t.record.role == Fit).collect();
        let mut gap = vec![0.0; model.agents().len()];
        for trial in &fit {
            for (i, score) in scores(&model, trial).iter().enumerate() {
                let is_agent = trial.record.label.as_ref() == Some(&model.agents()[i]);
                gap[i] += score - f64::from(u8::from(is_agent));
            }
        }
        prop_assert!(gap.iter().all(|g| g.abs() < 1e-6), "{:?}", gap);
    }

    #[test]
    fn a_tree_is_small_and_its_leaves_are_not_tiny(study in random_study()) {
        let file = learn(EstimatorName::WhiteTree, &study).to_json();
        let tree = &file["estimator"]["state"]["tree"];
        let children = |side: &str, node: usize| tree[side][node].as_i64().unwrap();
        let fit = study.iter().filter(|t| t.record.role == Fit).count();
        let mut open = vec![(0_usize, 0)];
        let mut leaves = 0;
        while let Some((node, depth)) = open.pop() {
            prop_assert!(depth <= 5);
            let (left, right) = (children("left", node), children("right", node));
            if left < 0 {
                prop_assert_eq!(right, -1);
                leaves += 1;
            } else {
                open.extend([(left as usize, depth + 1), (right as usize, depth + 1)]);
            }
        }
        prop_assert!(leaves == 1 || leaves * 3 <= fit);
    }
}

#[test]
fn silence_has_a_reason() {
    let study = easy_study();
    let model = learn(EstimatorName::Logistic, &study);
    let mut late = trial("late", Test, "A", &A);
    late.record.terminal_status = TerminalStatus::TimedOut;
    let mut lossy = trial("lossy", Test, "A", &A);
    lossy.record.dropped_events = 3;
    let mut empty = trial("empty", Test, "A", &A);
    empty.view.state = AssessmentState::Insufficient;
    let mut keyless = trial("keyless", Test, "A", &A);
    keyless.view.exact_key = None;
    let unusual = trial("unusual", Test, "A", &[300.0, 0.0]);
    let between = trial("between", Test, "A", &[1.5, 1.5]);
    let good = trial("good", Test, "B", &B);

    let decided = model
        .decide(&[&late, &lossy, &empty, &keyless, &unusual, &between, &good])
        .unwrap();
    let found: Vec<(AssessmentState, String)> = decided
        .iter()
        .map(|d| (d.state, d.reason.to_string()))
        .collect();
    use AssessmentState::{Abstain, Degraded, Insufficient, Issued};
    let expected = [
        (Insufficient, "timed_out"),
        (Degraded, "dropped_3_events"),
        (Insufficient, "upstream_insufficient_evidence"),
        (Insufficient, "missing_key"),
        (Abstain, "out_of_distribution_distance"),
        (Abstain, "candidate_ambiguity"),
        (Issued, "passed_frozen_gate"),
    ];
    assert_eq!(
        found,
        expected.map(|(state, reason)| (state, reason.to_string()))
    );
    let names: Vec<_> = decided.iter().map(|d| d.pred_label.as_deref()).collect();
    assert_eq!(names, [None, None, None, None, None, None, Some("B")]);
    // The best guess is kept, so that scores of silent trials can be checked too.
    assert_eq!(decided[0].best_guess.as_deref(), Some("A"));
}

#[test]
fn cell_purity_needs_a_key_that_is_common_and_pure() {
    let mut study = trials(5, Fit, "A", &[1.0]);
    study.extend(trials(4, Fit, "A", &[2.0]));
    study.extend(trials(3, Fit, "A", &[3.0]));
    study.extend(trials(2, Fit, "B", &[3.0]));
    study.extend(trials(3, Calibration, "A", &[1.0]));
    let model = learn(EstimatorName::CellPurity, &study);
    let decide = |value: f64| {
        let probe = trial("probe", Test, "A", &[value]);
        let decision = model.decide(&[&probe]).unwrap().remove(0);
        (decision.pred_label, decision.reason.to_string())
    };
    assert_eq!(
        decide(1.0),
        (Some("A".to_string()), "cell_purity_passed".to_string())
    );
    assert_eq!(decide(2.0), (None, "below_support_or_purity".to_string()));
    assert_eq!(decide(3.0), (None, "below_support_or_purity".to_string()));
    assert_eq!(decide(4.0), (None, "unseen_exact_key".to_string()));
}

#[test]
fn columns_in_another_order_are_refused() {
    let model = learn(EstimatorName::WhiteTree, &easy_study());
    let mut swapped = trial("swapped", Test, "A", &A);
    swapped.view.feature_names.reverse();
    let error = model.decide(&[&swapped]).unwrap_err().to_string();
    assert!(error.contains("column order mismatch"), "{error}");
}

#[test]
fn a_view_with_missing_values_is_refused() {
    let model = learn(EstimatorName::WhiteTree, &easy_study());
    let mut short = trial("short", Test, "A", &A);
    short.view.values.pop();
    assert!(matches!(
        model.decide(&[&short]),
        Err(HollinError::WrongFeatureCount {
            expected: 2,
            found: 1,
            ..
        })
    ));
}

/// Changes one part of a model file, given by its path.
fn broken(name: EstimatorName, path: &str, value: Value) -> String {
    let mut file = learn(name, &easy_study()).to_json();
    *file.pointer_mut(path).unwrap() = value;
    Model::from_json(file).unwrap_err().to_string()
}

#[test]
fn malformed_model_files_are_refused() {
    use EstimatorName::{CellPurity, Logistic, SingleFeature, WhiteTree};
    let state = "/estimator/state";
    for (name, path, value, complaint) in [
        (
            Logistic,
            "/format".to_string(),
            json!("halbrand-model-99"),
            "unsupported model format",
        ),
        (
            Logistic,
            "/estimator/name".to_string(),
            json!("os.system"),
            "unknown variant",
        ),
        (
            Logistic,
            format!("{state}/preprocessor/medians/0"),
            Value::Null,
            "preprocessor",
        ),
        (
            Logistic,
            format!("{state}/preprocessor/scales"),
            json!([1.0]),
            "scales has 1 values",
        ),
        (
            Logistic,
            format!("{state}/classes"),
            json!(["B", "A"]),
            "sorted order",
        ),
        (
            Logistic,
            format!("{state}/classes"),
            json!([]),
            "sorted order",
        ),
        (
            Logistic,
            format!("{state}/linear/weights"),
            json!([[1.0]]),
            "weights",
        ),
        (
            Logistic,
            "/gate/min_top_score".to_string(),
            json!("high"),
            "no limits",
        ),
        (Logistic, "/gate/status".to_string(), json!("ajar"), "gate"),
        (
            SingleFeature,
            format!("{state}/feature"),
            json!("f9"),
            "no feature 'f9'",
        ),
        (WhiteTree, format!("{state}/tree/left/0"), json!(0), "tree"),
        (
            WhiteTree,
            format!("{state}/tree/feature/0"),
            json!(7),
            "tree",
        ),
        (
            CellPurity,
            format!("{state}/cells/0/shares"),
            json!([1.0]),
            "shares has 1 values",
        ),
    ] {
        let error = broken(name, &path, value);
        assert!(error.contains(complaint), "{path}: {error}");
    }
}

#[test]
fn a_cell_purity_file_from_before_its_gate_existed_still_names() {
    let study = easy_study();
    let probe = trial("probe", Test, "A", &A);
    let mut file = learn(EstimatorName::CellPurity, &study).to_json();
    file["gate"] = json!({
        "status": "not_calibrated", "min_top_score": 0.55, "min_margin_gap": 0.1,
        "max_ood_z_distance": 4.5, "calibration": {}, "reference": null,
    });
    let model = Model::from_json(file).unwrap();
    assert_eq!(model.gate().status, GateStatus::NotUsed);
    assert_eq!(
        model.decide(&[&probe]).unwrap()[0].pred_label.as_deref(),
        Some("A")
    );
}

#[test]
fn estimator_names_are_checked() {
    assert_eq!("logistic".parse(), Ok(EstimatorName::Logistic));
    let error = "forest".parse::<EstimatorName>().unwrap_err();
    assert_eq!(
        error.to_string(),
        "unknown estimator 'forest'; expected one of: majority, single_feature, cell_purity, \
         logistic, white_tree"
    );
}
