//! A model may name an agent only within limits that calibration trials support.

mod common;

use common::{easy_study, fit_request, trials, A, BETWEEN};
use halbrand_hollin::{
    fit_models, EstimatorName, GateRules, GateStatus, LimitCheck, Named, ScoreLimits, Scored,
};
use halbrand_westfold::SplitRole::{Calibration, OutsiderCalibration};
use proptest::prelude::*;

fn scored(top: f64, distance: f64) -> Scored {
    Scored {
        scores: vec![top, 1.0 - top],
        distance,
    }
}

const RULES: GateRules = GateRules {
    max_outsider_naming_rate: 0.10,
    require_outsiders: false,
};

#[test]
fn a_tie_takes_the_strictest_top_score() {
    // Every limit up to 0.8 names both known trials and no outsider.
    let known = [(scored(0.82, 1.0), Some(0)), (scored(0.95, 1.0), Some(0))];
    let outsiders = [scored(0.45, 1.0)];
    let (limits, (status, found)) = ScoreLimits::calibrate(&known, &outsiders, RULES);
    assert_eq!(status, GateStatus::Open);
    assert_eq!(limits.min_top_score, 0.8);
    assert_eq!(
        found,
        Some(Named {
            correct: 2,
            wrong: 0,
            outsiders_named: 0
        })
    );
}

#[test]
fn the_top_score_is_limited_in_steps_from_50_to_90_percent() {
    let calibrate = |top: f64| {
        let rest = (1.0 - top) / 2.0;
        let trial = Scored {
            scores: vec![top, rest, rest],
            distance: 1.0,
        };
        let (limits, (status, _)) = ScoreLimits::calibrate(&[(trial, Some(0))], &[], RULES);
        (status, limits.min_top_score)
    };
    for limit in [0.50, 0.55, 0.60, 0.65, 0.70, 0.75, 0.80, 0.85, 0.90] {
        assert_eq!(calibrate(limit), (GateStatus::Open, limit));
        assert_eq!(calibrate(limit + 0.049), (GateStatus::Open, limit));
    }
    assert_eq!(calibrate(1.0), (GateStatus::Open, 0.90));
    assert_eq!(calibrate(0.499).0, GateStatus::NoThresholdBeatsSilence);
}

#[test]
fn the_distance_is_limited_to_a_share_of_the_known_trials_or_to_4_5() {
    // One trial at each distance from 0 to 100, named right up to one of them and wrong beyond.
    let calibrate = |right_up_to: usize| {
        let known = (0..=100).map(|distance| {
            let truth = usize::from(distance > right_up_to);
            (scored(1.0, distance as f64), Some(truth))
        });
        let known: Vec<_> = known.collect();
        let (limits, _) = ScoreLimits::calibrate(&known, &[], RULES);
        limits.max_ood_z_distance
    };
    for (right_up_to, limit) in [(4, 4.5), (90, 90.0), (95, 95.0), (99, 99.0), (100, 100.0)] {
        assert!((calibrate(right_up_to) - limit).abs() < 1e-9);
    }
}

#[test]
fn a_missing_kind_of_evidence_keeps_the_gate_closed() {
    let known = [(scored(0.9, 1.0), Some(0))];
    let strict = GateRules {
        require_outsiders: true,
        ..RULES
    };
    let status = |known: &[(Scored, Option<usize>)], outsiders: &[Scored], rules| {
        ScoreLimits::calibrate(known, outsiders, rules).1 .0
    };
    assert_eq!(status(&[], &[], RULES), GateStatus::NoCalibrationTrials);
    assert_eq!(
        status(&known, &[], strict),
        GateStatus::NoCalibrationOutsiders
    );
    assert_eq!(status(&known, &[], RULES), GateStatus::Open);
    let far = [scored(0.5, 9.0)];
    assert_eq!(status(&[], &far, RULES), GateStatus::NoCalibrationTrials);
    assert_eq!(status(&known, &far, strict), GateStatus::Open);
    let same = [scored(0.95, 1.0)];
    assert_eq!(
        status(&known, &same, RULES),
        GateStatus::NoThresholdMetOutsiderLimit
    );
    let wrong = [(scored(0.95, 1.0), Some(1))];
    assert_eq!(
        status(&wrong, &[], RULES),
        GateStatus::NoThresholdBeatsSilence
    );
}

#[test]
fn a_name_needs_a_clear_lead() {
    let limits = ScoreLimits::default();
    let check = |scores: [f64; 3]| {
        limits.check(&Scored {
            scores: scores.to_vec(),
            distance: 4.5,
        })
    };
    assert_eq!(check([0.25, 0.625, 0.125]), LimitCheck::Passed { best: 1 });
    assert_eq!(check([0.5, 0.25, 0.25]), LimitCheck::TooClose);
    // The lead is 0.10 here, and 0.09 there.
    assert_eq!(check([0.55, 0.45, 0.0]), LimitCheck::Passed { best: 0 });
    assert_eq!(check([0.56, 0.47, 0.0]), LimitCheck::TooClose);
    let close = ScoreLimits {
        min_top_score: 0.4,
        ..limits
    };
    let duel = Scored {
        scores: vec![0.45, 0.4, 0.15],
        distance: 1.0,
    };
    assert_eq!(close.check(&duel), LimitCheck::TooClose);
    let exact = Scored {
        scores: vec![0.5, 0.25, 0.25],
        distance: 1.0,
    };
    let gap = |min_margin_gap| ScoreLimits {
        min_margin_gap,
        ..close
    };
    assert_eq!(gap(0.25).check(&exact), LimitCheck::Passed { best: 0 });
    assert_eq!(gap(0.26).check(&exact), LimitCheck::TooClose);
    let far = Scored {
        scores: vec![1.0, 0.0],
        distance: 4.6,
    };
    assert_eq!(limits.check(&far), LimitCheck::TooUnusual);
    let alone = Scored {
        scores: vec![1.0],
        distance: 1.0,
    };
    assert_eq!(limits.check(&alone), LimitCheck::Passed { best: 0 });
}

#[test]
fn an_agent_the_model_never_learned_counts_as_a_wrong_name() {
    let known = [(scored(0.9, 1.0), Some(0)), (scored(0.9, 1.0), None)];
    let (_, (status, found)) = ScoreLimits::calibrate(&known, &[], RULES);
    assert_eq!(status, GateStatus::NoThresholdBeatsSilence);
    assert_eq!(found.map(|f| (f.correct, f.wrong)), Some((1, 1)));
}

/// Tries every pair of limits in plain loops.
fn best_by_hand(
    known: &[(Scored, Option<usize>)],
    outsiders: &[Scored],
    distances: &[f64],
    limit: f64,
) -> Option<(f64, f64, Named)> {
    type Value = (i64, i64, i64, f64, f64);
    let mut best: Option<(Value, Named)> = None;
    for top in [0.5, 0.55, 0.6, 0.65, 0.7, 0.75, 0.8, 0.85, 0.9] {
        for &far in distances {
            let named = |t: &Scored| {
                let high = t.scores[0].max(t.scores[1]);
                let low = t.scores[0].min(t.scores[1]);
                t.distance <= far && high >= top && high - low >= 0.10
            };
            let outside = outsiders.iter().filter(|t| named(t)).count() as i64;
            if outside as f64 > limit * outsiders.len() as f64 {
                continue;
            }
            let (mut right, mut wrong) = (0, 0);
            for (trial, truth) in known.iter().filter(|(t, _)| named(t)) {
                let guess = usize::from(trial.scores[1] > trial.scores[0]);
                if Some(guess) == *truth {
                    right += 1;
                } else {
                    wrong += 1;
                }
            }
            let value = (right - 2 * wrong, -outside, right, top, -far);
            if best.is_none_or(|(old, _)| value > old) {
                let [correct, wrong, outsiders_named] = [right, wrong, outside].map(|n| n as usize);
                let found = Named {
                    correct,
                    wrong,
                    outsiders_named,
                };
                best = Some((value, found));
            }
        }
    }
    best.map(|((.., top, far), found)| (top, -far, found))
}

proptest! {
    #[test]
    fn calibration_finds_the_best_limits(
        known in prop::collection::vec((0.0..1.0_f64, 0.0..6.0_f64, prop::option::of(0..2_usize)), 1..12),
        outsiders in prop::collection::vec((0.0..1.0_f64, 0.0..6.0_f64), 0..12),
        limit in 0.1..0.6_f64,
    ) {
        let known: Vec<_> = known.into_iter().map(|(p, d, truth)| (scored(p, d), truth)).collect();
        let outsiders: Vec<_> = outsiders.into_iter().map(|(p, d)| scored(p, d)).collect();
        let mut sorted: Vec<f64> = known.iter().map(|(t, _)| t.distance).collect();
        sorted.sort_by(f64::total_cmp);
        let at = |share: f64| {
            let place = share * (sorted.len() - 1) as f64;
            let (low, high) = (sorted[place.floor() as usize], sorted[place.ceil() as usize]);
            low + (high - low) * place.fract()
        };
        let distances = [at(0.90), at(0.95), at(0.99), at(1.0), 4.5];

        let rules = GateRules { max_outsider_naming_rate: limit, ..RULES };
        let (limits, (status, found)) = ScoreLimits::calibrate(&known, &outsiders, rules);
        match best_by_hand(&known, &outsiders, &distances, limit) {
            None => prop_assert_eq!(status, GateStatus::NoThresholdMetOutsiderLimit),
            Some((top, far, best)) => {
                prop_assert_eq!(limits.min_top_score, top);
                prop_assert!((limits.max_ood_z_distance - far).abs() < 1e-9);
                prop_assert_eq!(found, Some(best));
                let opens = if best.correct > 2 * best.wrong { GateStatus::Open } else { GateStatus::NoThresholdBeatsSilence };
                prop_assert_eq!(status, opens);
            }
        }
    }
}

#[test]
fn the_outsider_limit_holds_for_cell_purity_too() {
    let mut study = easy_study();
    // Half of the outsiders leave exactly the evidence of agent A.
    study.extend(trials(2, OutsiderCalibration, "O", &A));
    study.extend(trials(2, OutsiderCalibration, "O", &BETWEEN));
    let gate = |limit: f64| {
        let mut request = fit_request(&study, EstimatorName::CellPurity);
        request.settings.gate.max_outsider_naming_rate = limit;
        let (report, _) = fit_models(request).unwrap();
        report.models[&EstimatorName::CellPurity].gate.clone()
    };
    assert_eq!(gate(0.10).status, GateStatus::NoThresholdMetOutsiderLimit);
    let open = gate(0.50);
    assert_eq!(open.status, GateStatus::Open);
    let found = Named {
        correct: 16,
        wrong: 0,
        outsiders_named: 2,
    };
    assert_eq!(open.calibration.result, Some(found));
    assert_eq!(open.calibration.outsider_agents, Some(1));
}

#[test]
fn cell_purity_is_held_to_a_share_of_the_outsiders() {
    // There are 16 known calibration trials, and 20 or 21 outsiders of whom some look like A.
    let status = |like_a: usize, unlike: usize| {
        let mut study = easy_study();
        study.extend(trials(like_a, OutsiderCalibration, "O", &A));
        study.extend(trials(unlike, OutsiderCalibration, "O", &BETWEEN));
        let request = fit_request(&study, EstimatorName::CellPurity);
        let (report, _) = fit_models(request).unwrap();
        report.models[&EstimatorName::CellPurity].gate.status
    };
    assert_eq!(status(2, 18), GateStatus::Open);
    assert_eq!(status(3, 18), GateStatus::NoThresholdMetOutsiderLimit);
    // One of five is too many, although it is one of 16 known trials or fewer.
    assert_eq!(status(1, 4), GateStatus::NoThresholdMetOutsiderLimit);
}

#[test]
fn cell_purity_has_to_be_worth_more_than_silence() {
    // The evidence of agent A belongs to B in some calibration trials, which costs twice as much.
    let gate = |wrong: usize| {
        let mut study = easy_study();
        study.retain(|t| t.record.role != Calibration);
        study.extend(trials(4, Calibration, "A", &A));
        study.extend(trials(wrong, Calibration, "B", &A));
        let (report, _) = fit_models(fit_request(&study, EstimatorName::CellPurity)).unwrap();
        report.models[&EstimatorName::CellPurity].gate.clone()
    };
    assert_eq!(gate(1).status, GateStatus::Open);
    let even = gate(2);
    assert_eq!(even.status, GateStatus::NoThresholdBeatsSilence);
    let found = even.calibration.result.unwrap();
    assert_eq!((found.correct, found.wrong), (4, 2));
}

#[test]
fn a_closed_gate_never_names_and_an_open_one_does() {
    use common::run;
    let study = easy_study();
    let (_, open) = run(&study, fit_request(&study, EstimatorName::Logistic)).unwrap();
    assert_eq!(
        open.models[&EstimatorName::Logistic]
            .scorecard
            .known
            .correct,
        12
    );

    let without: Vec<_> = study
        .into_iter()
        .filter(|t| t.record.role != Calibration)
        .collect();
    let (_, closed) = run(&without, fit_request(&without, EstimatorName::Logistic)).unwrap();
    let result = &closed.models[&EstimatorName::Logistic];
    assert_eq!(result.gate.status, GateStatus::NoCalibrationTrials);
    assert_eq!(
        (
            result.scorecard.known.issued,
            result.scorecard.known.abstain
        ),
        (0, 12)
    );
    assert_eq!(
        result.known_predictions[0].reason,
        "gate_closed:no_calibration_trials"
    );
}

#[test]
fn class_conditional_mahalanobis_rejects_outsider_between_known_classes() {
    use halbrand_hollin::Reference;
    use halbrand_math::Matrix;

    // Class 0 tightly around (-4, 0); Class 1 tightly around (+4, 0).
    let rows = vec![
        [-4.1, 0.0],
        [-3.9, 0.1],
        [-4.0, -0.1],
        [-4.0, 0.0],
        [4.1, 0.0],
        [3.9, -0.1],
        [4.0, 0.1],
        [4.0, 0.0],
    ];
    let labels = vec![0, 0, 0, 0, 1, 1, 1, 1];
    let x = Matrix::from_rows(2, rows);
    let reference = Reference::fit_classes(&x, &labels, 2);

    // An outsider sitting directly at the global midpoint (0, 0) looks "close" under pooled distance
    // (0.0) but far under class-conditional Mahalanobis distance!
    let midpoint = [0.0, 0.0];
    let in_class = [4.0, 0.0];
    assert!(reference.pooled_distance(&midpoint) < 1e-9);
    assert!(reference.class_distance(&midpoint) > 1.0);
    assert!(reference.class_distance(&in_class) < 0.1);
    assert!(reference.class_distance(&midpoint) > reference.class_distance(&in_class) * 10.0);
}

#[test]
fn split_conformal_calibration_enforces_finite_sample_outsider_bound() {
    let known: Vec<(Scored, Option<usize>)> = (0..20)
        .map(|i| (scored(0.95 - 0.005 * i as f64, 0.5), Some(0)))
        .collect();
    let outsiders: Vec<Scored> = (0..20)
        .map(|i| scored(0.55 + 0.015 * i as f64, 2.5))
        .collect();
    let rules = GateRules {
        max_outsider_naming_rate: 0.10,
        require_outsiders: true,
    };
    let (q_hat, (status, found)) = ScoreLimits::calibrate_conformal(&known, &outsiders, rules);
    assert_eq!(status, GateStatus::Open);
    let found = found.unwrap();
    // At alpha=0.10 with n=20 outsiders, floor(0.10 * 21) - 1 = 1 outsider may fall below q_hat.
    assert!(found.outsiders_named <= 1);
    assert!(found.correct >= 15);
    assert!(q_hat > 0.0);
}

#[test]
fn adaptive_calibration_separates_high_confidence_knowns_above_ninety_percent() {
    // Outsiders reach 0.92 confidence while known trials sit at 0.97+.
    // Legacy grid stops at 0.90 so it cannot separate them; adaptive grid finds 0.95+.
    let known: Vec<(Scored, Option<usize>)> =
        (0..10).map(|_| (scored(0.97, 1.0), Some(0))).collect();
    let outsiders: Vec<Scored> = (0..10).map(|_| scored(0.92, 1.0)).collect();
    let rules = GateRules {
        max_outsider_naming_rate: 0.10,
        require_outsiders: true,
    };
    let (_, (legacy_status, _)) = ScoreLimits::calibrate(&known, &outsiders, rules);
    assert_eq!(legacy_status, GateStatus::NoThresholdMetOutsiderLimit);

    let (limits, (adaptive_status, found)) =
        ScoreLimits::calibrate_adaptive(&known, &outsiders, rules);
    assert_eq!(adaptive_status, GateStatus::Open);
    assert!(limits.min_top_score > 0.92);
    assert_eq!(found.unwrap().correct, 10);
    assert_eq!(found.unwrap().outsiders_named, 0);
}

#[test]
fn scored_margin_energy_and_nonconformity_behave_monotonically() {
    let confident = Scored {
        scores: vec![0.95, 0.05],
        distance: 0.4,
    };
    let uncertain = Scored {
        scores: vec![0.52, 0.48],
        distance: 2.0,
    };
    assert!(confident.margin() > uncertain.margin());
    assert!(confident.energy() < uncertain.energy());
    assert!(confident.nonconformity() < uncertain.nonconformity());
}

#[test]
fn residual_logistic_trains_serializes_and_neutralizes_runner_shift() {
    use common::run;
    use halbrand_hollin::Model;
    use halbrand_westfold::SplitRole::{Fit, OutsiderTest, Selection, Test};

    let mut study = Vec::new();
    // Runner R1 shifts feature 0 by +10, Runner R2 shifts feature 0 by -10;
    // Feature 1 cleanly separates Agent A (+2) from Agent B (-2) across both runners.
    for (role, count) in [(Fit, 12), (Selection, 6), (Calibration, 6), (Test, 6)] {
        for i in 0..count {
            let is_r1 = i % 2 == 0;
            let shift = if is_r1 { 10.0 } else { -10.0 };
            let runner = if is_r1 { "r1" } else { "r2" };
            let mut ta = common::trial(
                &format!("{role:?}-a-{i}"),
                role,
                "A",
                &[shift + 0.1 * i as f64, 2.0],
            );
            ta.record.context.insert("runner".into(), runner.into());
            let mut tb = common::trial(
                &format!("{role:?}-b-{i}"),
                role,
                "B",
                &[shift - 0.1 * i as f64, -2.0],
            );
            tb.record.context.insert("runner".into(), runner.into());
            study.push(ta);
            study.push(tb);
        }
    }
    // Outsiders sit at the midpoint (0, 0) between classes A and B!
    for role in [OutsiderCalibration, OutsiderTest] {
        for i in 0..6 {
            let mut to = common::trial(
                &format!("{role:?}-o-{i}"),
                role,
                "O",
                &[0.0, 0.01 * i as f64],
            );
            to.record.context.insert("runner".into(), "r1".into());
            study.push(to);
        }
    }

    let (fit_report, eval) = run(&study, fit_request(&study, EstimatorName::ResidualLogistic))
        .expect("residual_logistic fit and eval should succeed");
    assert_eq!(fit_report.models.len(), 1);
    let (_, models) = fit_models(fit_request(&study, EstimatorName::ResidualLogistic)).unwrap();
    let model = Model::from_json(models[&EstimatorName::ResidualLogistic].to_json()).unwrap();
    assert_eq!(model.name(), EstimatorName::ResidualLogistic);
    let res = &eval.models[&EstimatorName::ResidualLogistic];
    assert_eq!(res.gate.status, GateStatus::Open);
    assert_eq!(res.scorecard.known.correct, 12);
    assert_eq!(res.scorecard.known.wrong, 0);
    assert_eq!(res.scorecard.outsider.named_wrongly, 0);
}
