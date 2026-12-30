//! What models learn, how they are stored, and what they refuse.

mod common;

use std::sync::atomic::AtomicBool;

use common::{easy_study, trial, trials, A, B};
use halbrand_anor::{AssessmentState, FeatureView, PhysicalUnit, TerminalStatus};
use halbrand_hollin::{
    EstimatorName, FitTrials, GateRules, GateStatus, HollinError, Model, ModelInput, Trial,
};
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
    let mut model = Model::fit(name, &FitTrials::collect(&of(Fit)).unwrap(), 111, &GO_ON).unwrap();
    model.calibrate(&of(Calibration), &[], OPEN).unwrap();
    model
}

static GO_ON: AtomicBool = AtomicBool::new(false);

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
        let error = Model::fit(name, &fit, 111, &GO_ON).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("{name} needs fit trials of at least two agents, but all of them are A")
        );
    }
}

#[test]
fn no_estimator_learns_after_it_should_stop() {
    let study = easy_study();
    let fit: Vec<&Trial> = study.iter().filter(|t| t.record.role == Fit).collect();
    let fit = FitTrials::collect(&fit).unwrap();
    for name in EstimatorName::ALL {
        let error = Model::fit(name, &fit, 111, &AtomicBool::new(true)).unwrap_err();
        assert_eq!(error, HollinError::Stopped, "{name}");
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

/// How mixed two groups of rows are, weighted by their size. Lower is better.
fn mix(rows: &[(Vec<f64>, usize)], goes_left: impl Fn(&[f64]) -> bool) -> Option<f64> {
    let (left, right): (Vec<_>, Vec<_>) = rows.iter().partition(|(x, _)| goes_left(x));
    let mixed = |side: &[&(Vec<f64>, usize)]| {
        let same = |a: usize| side.iter().filter(|(_, b)| *b == a).count();
        let squares: usize = side.iter().map(|(_, a)| same(*a)).sum();
        side.len() as f64 - squares as f64 / side.len() as f64
    };
    (left.len() >= 3 && right.len() >= 3).then(|| mixed(&left) + mixed(&right))
}

proptest! {
    #[test]
    fn the_first_split_of_a_tree_is_the_best_one(
        rows in prop::collection::vec((prop::collection::vec(0..6_i32, 3), 0..3_usize), 6..30)
    ) {
        let rows: Vec<(Vec<f64>, usize)> = rows
            .into_iter()
            .map(|(x, agent)| (x.into_iter().map(f64::from).collect(), agent))
            .collect();
        let study: Vec<Trial> = rows
            .iter()
            .enumerate()
            .map(|(i, (x, agent))| trial(&format!("t{i}"), Fit, ["A", "B", "C"][*agent], x))
            .collect();
        let file = learn(EstimatorName::WhiteTree, &study).to_json();
        let state = &file["estimator"]["state"];
        let number = |path: &Value| path.as_f64().unwrap();
        let candidates = (0..3).flat_map(|c| (0..5).map(move |cut| (c, f64::from(cut) + 0.5)));
        let best = candidates
            .filter_map(|(c, cut)| mix(&rows, |x| x[c] <= cut))
            .reduce(f64::min);
        if state["tree"]["left"][0] == -1 {
            let one_agent = rows.iter().all(|(_, a)| *a == rows[0].1);
            prop_assert!(best.is_none() || one_agent);
        } else {
            let column = state["tree"]["feature"][0].as_u64().unwrap() as usize;
            let scaling = &state["preprocessor"];
            let cut = number(&state["tree"]["threshold"][0]) * number(&scaling["scales"][column])
                + number(&scaling["medians"][column]);
            let found = mix(&rows, |x| x[column] <= cut).unwrap();
            prop_assert!((found - best.unwrap()).abs() < 1e-9, "{} {:?}", found, best);
        }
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
    study.extend(trials(6, Fit, "A", &[5.0]));
    study.extend(trials(2, Fit, "B", &[5.0]));
    study.extend(trials(3, Calibration, "A", &[1.0]));
    study.extend(trials(2, Calibration, "A", &[2.0]));
    let model = learn(EstimatorName::CellPurity, &study);
    let calibration = model.gate().calibration;
    let named = calibration.result.unwrap();
    assert_eq!(
        (calibration.known_trials, named.correct, named.wrong),
        (5, 3, 0)
    );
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
    // Six of eight is exactly the least purity.
    assert_eq!(decide(5.0).0.as_deref(), Some("A"));
    let unseen = trial("unseen", Test, "A", &[4.0]);
    let decision = model.decide(&[&unseen]).unwrap().remove(0);
    assert_eq!((decision.best_guess, decision.raw_score), (None, 0.0));
}

#[test]
fn distance_is_measured_in_standard_deviations() {
    // Eight fit trials with the values 0, 0, 0, 8 and four gaps, which are filled with 0.
    let mut study = trials(3, Fit, "A", &[0.0]);
    study.extend(trials(1, Fit, "B", &[8.0]));
    study.extend(trials(4, Fit, "B", &[5.0]));
    for gap in &mut study[4..] {
        gap.view.validity_mask = vec![false];
    }
    let model = learn(EstimatorName::Majority, &study);
    let probe = trial("probe", Test, "A", &[8.0]);
    // The mean is 1 and the standard deviation is the root of 7.
    let distance = model.score(vec![&probe.view]).unwrap()[0].distance;
    assert!((distance - 7.0_f64.sqrt()).abs() < 1e-12, "{distance}");
}

#[test]
fn a_feature_that_never_varies_is_harmless() {
    let mut study = trials(5, Fit, "A", &[0.0, 5.0]);
    study.extend(trials(5, Fit, "B", &[3.0, 5.0]));
    study.extend(trials(5, Calibration, "A", &[0.0, 5.0]));
    let model = learn(EstimatorName::Logistic, &study);
    let scaling = &model.to_json()["estimator"]["state"]["preprocessor"];
    assert_eq!(scaling["scales"], json!([1.5, 1.0]));
    assert_eq!(scaling["expected_spec"]["model_id"], "logistic");
    let probe = trial("probe", Test, "A", &[0.0, 5.0]);
    assert!(scores(&model, &probe)[0] > 0.8);
}

#[test]
fn a_feature_with_small_values_counts_as_much_as_any_other() {
    let mut study = trials(5, Fit, "A", &[0.0002]);
    study.extend(trials(5, Fit, "B", &[0.0]));
    study.extend(trials(5, Calibration, "A", &[0.0002]));
    let model = learn(EstimatorName::Logistic, &study);
    let probe = trial("probe", Test, "A", &[0.0002]);
    let found = model.score(vec![&probe.view]).unwrap().remove(0);
    assert!(found.scores[0] > 0.8 && (found.distance - 1.0).abs() < 1e-9);
}

#[test]
fn rounding_in_a_feature_does_not_make_a_trial_unusual() {
    // The second feature is 0.3 for A and 0.1 + 0.2 for B, which differ in the last digit only.
    let mut study = trials(5, Fit, "A", &[3.0, 0.3]);
    study.extend(trials(5, Fit, "B", &[0.0, 0.1 + 0.2]));
    study.extend(trials(5, Calibration, "A", &[3.0, 0.3]));
    let model = learn(EstimatorName::Logistic, &study);
    let probe = trial("probe", Test, "A", &[3.0, 0.3001]);
    let distance = model.score(vec![&probe.view]).unwrap()[0].distance;
    assert!(distance < 1.0, "{distance}");
}

#[test]
fn a_value_that_is_no_number_is_a_gap() {
    let study = |value: f64, valid: bool| {
        let mut study = easy_study();
        study[0].view.values[0] = value;
        study[0].view.validity_mask[0] = valid;
        study
    };
    let gap = learn(EstimatorName::Logistic, &study(0.0, false));
    for value in [f64::NAN, f64::INFINITY] {
        let odd = learn(EstimatorName::Logistic, &study(value, true));
        assert_eq!(odd.to_json(), gap.to_json());
        let probe = |value, valid| study(value, valid).remove(0);
        assert_eq!(
            scores(&gap, &probe(value, true)),
            scores(&gap, &probe(0.0, false))
        );
    }
}

#[test]
fn the_first_of_equally_good_features_is_used() {
    let model = learn(EstimatorName::SingleFeature, &easy_study()).to_json();
    assert_eq!(model["estimator"]["state"]["feature"], "f0");
}

#[test]
fn the_feature_that_names_the_most_trials_right_is_used() {
    // The first feature is wrong about one trial of B, the last about four.
    let mut study = trials(5, Fit, "A", &[3.0, 3.0, 3.0]);
    study.extend(trials(1, Fit, "B", &[3.0, 0.0, 3.0]));
    study.extend(trials(3, Fit, "B", &[0.0, 0.0, 3.0]));
    study.extend(trials(1, Fit, "B", &[0.0, 0.0, 0.0]));
    study.extend(trials(5, Calibration, "A", &[3.0, 3.0, 3.0]));
    let model = learn(EstimatorName::SingleFeature, &study).to_json();
    assert_eq!(model["estimator"]["state"]["feature"], "f1");
}

#[test]
fn columns_in_another_order_are_refused() {
    let model = learn(EstimatorName::WhiteTree, &easy_study());
    let mut swapped = trial("swapped", Test, "A", &A);
    swapped.view.feature_names.reverse();
    let good = trial("good", Test, "A", &A);
    for trials in [vec![&swapped], vec![&good, &swapped]] {
        let error = model.decide(&trials).unwrap_err().to_string();
        assert!(error.contains("column order mismatch"), "{error}");
    }
}

/// Such a trial used to be scored if one that fits came before it.
#[test]
fn a_trial_that_was_measured_in_another_way_is_refused_wherever_it_stands() {
    let model = learn(EstimatorName::WhiteTree, &easy_study());
    let good = trial("good", Test, "A", &A);
    type Change = fn(&mut FeatureView);
    let changes: [(&str, Change); 4] = [
        ("view_name", |v| v.view_name = "other".into()),
        ("view_revision", |v| v.view_revision = "other".into()),
        ("cutoff_ms", |v| v.cutoff_ms += 1),
        ("units", |v| v.units[1] = PhysicalUnit::Milliseconds),
    ];
    for (field, change) in changes {
        let mut other = trial("other", Test, "A", &A);
        change(&mut other.view);
        for trials in [vec![&other], vec![&good, &other]] {
            let error = model.decide(&trials).unwrap_err().to_string();
            assert!(error.contains(field), "{error}");
        }
    }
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
            "name: this is not what Halbrand stores there",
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
            format!("{state}/preprocessor/scales/0"),
            json!(0.0),
            "scales must be above zero",
        ),
        (
            Logistic,
            "/gate/reference/std/1".to_string(),
            json!(-1.0),
            "std must be above zero",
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
            json!(["A", "A"]),
            "distinct names",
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
            "feature is not one of the names of the preprocessor",
        ),
        (
            SingleFeature,
            format!("{state}/linear/weights"),
            json!([[1.0, 2.0]]),
            "weights has 2 values",
        ),
        (WhiteTree, format!("{state}/tree/left/0"), json!(0), "tree"),
        (
            WhiteTree,
            format!("{state}/tree/feature/0"),
            // The study has the features 0 and 1.
            json!(2),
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
        "max_ood_z_distance": 4.5, "reference": null, "calibration": {
            "known_trials": 16, "outsider_trials": 0, "correct": 0, "wrong": 0, "outsiders_named": 0,
        },
    });
    let model = Model::from_json(file).unwrap();
    assert_eq!(model.gate().status, GateStatus::NotUsed);
    // It never applied the limits that these results come from.
    assert_eq!(
        model.gate().explain(),
        "names agents without having been checked on outsiders, so train it again"
    );
    assert_eq!(
        model.decide(&[&probe]).unwrap()[0].pred_label.as_deref(),
        Some("A")
    );
}

#[test]
fn only_cell_purity_reads_the_exact_key() {
    for name in EstimatorName::ALL {
        let (input, called) = match name {
            EstimatorName::CellPurity => (ModelInput::ExactKey, "exact_key"),
            _ => (ModelInput::FeatureVector, "feature_vector"),
        };
        assert_eq!(name.input(), input, "{name}");
        assert_eq!(input.as_str(), called);
    }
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
