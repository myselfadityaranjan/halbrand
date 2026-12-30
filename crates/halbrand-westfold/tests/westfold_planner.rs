use halbrand_westfold::{
    analyze_coverage, assign_grouped_splits, verify_disjoint_splits, CoverageStatus, ObservedSlot,
    SplitFraction, SplitRole, TrialSplitRow, WestfoldError,
};

#[test]
fn detects_diagonal_runner_confounding_and_recommends_missing_corners() {
    let observed = vec![
        ObservedSlot {
            block_id: "b-00".into(),
            candidate: "A".into(),
            runner: "X".into(),
            condition: "default".into(),
            completed: true,
        },
        ObservedSlot {
            block_id: "b-00".into(),
            candidate: "B".into(),
            runner: "Y".into(),
            condition: "default".into(),
            completed: true,
        },
    ];
    let plan = analyze_coverage(
        &observed,
        &["A".into(), "B".into()],
        &["X".into(), "Y".into()],
        &["default".into()],
        1.0,
    )
    .unwrap();
    assert_eq!(plan.status, CoverageStatus::ConfoundedNoOverlap);
    assert!(!plan.has_cross_runner_overlap);
    assert_eq!(plan.missing_count, 2);
    assert!(plan.warning.is_some());
    assert_eq!(plan.next_block_missing.len(), 2);
    // Adding A on Y or B on X completes 2 contrasts (1 agent + 1 runner)
    assert_eq!(plan.recommendations[0].total_new_contrasts, 2);
}

#[test]
fn blueprint_p18_missing_corner_ranks_highest_leverage_slot() {
    // AX, AY, BX present; BY missing -> BY completes 1 agent contrast (on Y) + 1 runner contrast (for B)
    let observed = vec![
        ObservedSlot {
            block_id: "b-01".into(),
            candidate: "A".into(),
            runner: "X".into(),
            condition: "default".into(),
            completed: true,
        },
        ObservedSlot {
            block_id: "b-01".into(),
            candidate: "A".into(),
            runner: "Y".into(),
            condition: "default".into(),
            completed: true,
        },
        ObservedSlot {
            block_id: "b-01".into(),
            candidate: "B".into(),
            runner: "X".into(),
            condition: "default".into(),
            completed: true,
        },
    ];
    let plan = analyze_coverage(
        &observed,
        &["A".into(), "B".into()],
        &["X".into(), "Y".into()],
        &["default".into()],
        1.0,
    )
    .unwrap();
    assert_eq!(plan.status, CoverageStatus::Collect);
    assert_eq!(plan.recommendations[0].slots[0].candidate, "B");
    assert_eq!(plan.recommendations[0].slots[0].runner, "Y");
    assert_eq!(plan.recommendations[0].newly_completed_agent_contrasts, 1);
    assert_eq!(plan.recommendations[0].newly_completed_runner_contrasts, 1);
}

#[test]
fn generalized_nine_agent_three_runner_crossed_design() {
    let candidates: Vec<String> = (1..=9).map(|i| format!("agent-{i}")).collect();
    let runners: Vec<String> = vec!["r1".into(), "r2".into(), "r3".into()];
    let conditions: Vec<String> = vec!["short".into()];
    let mut observed = Vec::new();
    for b in ["b1", "b2", "b3"] {
        for c in &candidates {
            for r in &runners {
                observed.push(ObservedSlot {
                    block_id: b.into(),
                    candidate: c.clone(),
                    runner: r.clone(),
                    condition: "short".into(),
                    completed: true,
                });
            }
        }
    }
    let plan = analyze_coverage(&observed, &candidates, &runners, &conditions, 1.0).unwrap();
    assert_eq!(plan.status, CoverageStatus::Crossed);
    assert_eq!(plan.complete_blocks, 3);
    assert_eq!(plan.missing_count, 0);
}

#[test]
fn lineage_splits_are_deterministic_and_catch_leakage() {
    let mut trials = Vec::new();
    for g in 0..30 {
        for r in 0..4 {
            trials.push((format!("t-{g}-{r}"), format!("lineage-{g:02}")));
        }
    }
    let s1 = assign_grouped_splits(&trials, SplitFraction::default(), 111).unwrap();
    let s2 = assign_grouped_splits(&trials, SplitFraction::default(), 111).unwrap();
    assert_eq!(s1, s2);
    verify_disjoint_splits(&s1).unwrap();

    // Inject split leakage: move one retry of lineage-00 to Test when lineage-00 is elsewhere
    let mut leaked = s1.clone();
    let other_role = if leaked[0].role == SplitRole::Test {
        SplitRole::Fit
    } else {
        SplitRole::Test
    };
    leaked.push(TrialSplitRow {
        trial_id: "t-leak".into(),
        group_id: leaked[0].group_id.clone(),
        role: other_role,
        excluded_reason: None,
    });
    let err = verify_disjoint_splits(&leaked).unwrap_err();
    assert!(matches!(err, WestfoldError::SplitLeakage { .. }));
}

#[test]
fn repeated_runs_fill_their_slot_once() {
    let slot = |candidate: &str, completed| ObservedSlot {
        block_id: "t1".into(),
        candidate: candidate.into(),
        runner: "x".into(),
        condition: "default".into(),
        completed,
    };
    let once = [slot("a", true), slot("b", true)];
    let repeated = [
        slot("a", true),
        slot("a", true),
        slot("a", false),
        slot("b", true),
    ];
    let plan = |observed: &[ObservedSlot]| {
        let names = ["a".to_string(), "b".to_string()];
        analyze_coverage(observed, &names, &["x".into()], &["default".into()], 1.0).unwrap()
    };
    let (once, repeated) = (plan(&once), plan(&repeated));
    assert_eq!(once.status, repeated.status);
    assert_eq!(repeated.complete_blocks, 1);
    assert!(repeated.missing_slots.is_empty());
}
