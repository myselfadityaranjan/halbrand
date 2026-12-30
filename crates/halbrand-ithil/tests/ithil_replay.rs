use halbrand_anor::{
    AssessmentState, ClockDomain, InputMode, ObservationRecord, PhysicalUnit, QualityFlag,
    MAX_EXACT_INTEGER,
};
use halbrand_ithil::{replay_trial, IthilError, QuarantinePolicy, ReplayConfig, ReplaySummary};

fn ev(seq: u64, kind: &str, occurred_ms: i64, available_ms: i64) -> ObservationRecord {
    ObservationRecord {
        trial_id: "t-01".into(),
        stream_id: "main".into(),
        seq,
        event_kind: kind.into(),
        occurred_ms,
        available_ms,
        device_ms: None,
        clock_domain: ClockDomain::ServiceAvailability,
        unit: PhysicalUnit::Count,
        value: None,
        dx: None,
        dy: None,
        segment_id: 0,
        input_mode: InputMode::Programmatic,
        quality_flags: vec![],
        revision: 1,
    }
}

#[test]
fn an_event_that_arrives_after_the_cutoff_is_left_out() {
    let obs = vec![ev(0, "read", 170, 390), ev(1, "open", 620, 930)];

    let at_800 = replay_trial("t-01", &obs, &ReplayConfig::at_cutoff(800)).unwrap();
    assert_eq!(at_800.total_visible_events, 1);
    assert_eq!(at_800.late_excluded_events, 1);
    assert_eq!(at_800.visible_events()[0].event_kind, "read");

    let at_1000 = replay_trial("t-01", &obs, &ReplayConfig::at_cutoff(1000)).unwrap();
    assert_eq!(at_1000.total_visible_events, 2);
    assert_eq!(at_1000.late_excluded_events, 0);
    assert_eq!(
        at_1000
            .visible_events()
            .iter()
            .map(|e| e.event_kind.as_str())
            .collect::<Vec<_>>(),
        vec!["read", "open"]
    );
}

#[test]
fn deduplicates_identical_repeats_and_orders_independently_of_arrival() {
    let a = ev(0, "open", 10, 30);
    let b = ev(1, "read", 40, 50);
    let summary = replay_trial(
        "t-01",
        &[b.clone(), a.clone(), a],
        &ReplayConfig::at_cutoff(100),
    )
    .unwrap();
    assert_eq!(summary.duplicates_deduplicated, 1);
    assert_eq!(
        summary
            .visible_events()
            .iter()
            .map(|e| e.event_kind.as_str())
            .collect::<Vec<_>>(),
        vec!["open", "read"]
    );
}

#[test]
fn quarantines_or_fails_on_conflicting_duplicates() {
    let a1 = ev(0, "open", 10, 30);
    let a2 = ev(0, "read", 10, 30);

    let mut strict = ReplayConfig::at_cutoff(100);
    strict.quarantine_policy = QuarantinePolicy::FailFast;
    assert!(matches!(
        replay_trial("t-01", &[a1.clone(), a2.clone()], &strict),
        Err(IthilError::ConflictingDuplicate { seq: 0, .. })
    ));

    let quarantine = ReplayConfig::at_cutoff(100);
    let summary = replay_trial("t-01", &[a1, a2, ev(1, "read", 40, 50)], &quarantine).unwrap();
    assert_eq!(summary.quarantined.len(), 1);
    assert_eq!(summary.state, AssessmentState::Degraded);
    assert!(summary.has_discontinuity());
}

#[test]
fn late_corrections_never_leak_backward_into_earlier_cutoffs() {
    let rev1 = ev(0, "open", 100, 300);
    let mut rev2 = ev(0, "read", 100, 900);
    rev2.revision = 2;

    let early = replay_trial(
        "t-01",
        &[rev1.clone(), rev2.clone()],
        &ReplayConfig::at_cutoff(500),
    )
    .unwrap();
    assert_eq!(early.visible_events()[0].event_kind, "open");

    let late = replay_trial("t-01", &[rev1, rev2], &ReplayConfig::at_cutoff(1000)).unwrap();
    assert_eq!(late.visible_events()[0].event_kind, "read");
    assert_eq!(late.superseded_revisions, 1);
}

#[test]
fn sequence_gap_and_privacy_boundary_split_segments() {
    let mut e2 = ev(2, "read", 300, 350);
    e2.quality_flags.push(QualityFlag::PrivacyBoundary);
    let obs = vec![ev(0, "read", 100, 150), e2, ev(3, "open", 400, 450)];

    let summary = replay_trial("t-01", &obs, &ReplayConfig::at_cutoff(500)).unwrap();
    let stream = summary.streams.get("main").unwrap();
    assert_eq!(stream.segments.len(), 2);
    assert_eq!(stream.segments[0].events.len(), 1);
    assert_eq!(stream.segments[1].events.len(), 2);
    assert!(summary.has_discontinuity());
}

fn revised(seq: u64, kind: &str, available_ms: i64, revision: u32) -> ObservationRecord {
    ObservationRecord {
        revision,
        ..ev(seq, kind, 10, available_ms)
    }
}

#[test]
fn newer_revision_settles_a_conflict_in_any_order() {
    let records = [
        revised(0, "open", 30, 1),
        revised(0, "read", 30, 1),
        revised(0, "wait", 40, 2),
    ];
    for order in [
        [0, 1, 2],
        [2, 0, 1],
        [0, 2, 1],
        [1, 2, 0],
        [1, 0, 2],
        [2, 1, 0],
    ] {
        let obs = order.map(|i| records[i].clone());
        let got = replay_trial("t-01", &obs, &ReplayConfig::at_cutoff(100)).unwrap();
        assert_eq!(got.state, AssessmentState::Issued, "{order:?}");
        assert_eq!(got.visible_events()[0].event_kind, "wait");

        // Before the correction arrives, nothing says which version is right.
        let early = replay_trial("t-01", &obs, &ReplayConfig::at_cutoff(35)).unwrap();
        assert_eq!(early.total_visible_events, 0);
        assert_eq!(early.quarantined.len(), 1);
    }
}

#[test]
fn resent_event_keeps_its_first_arrival() {
    let first = ev(0, "read", 10, 200);
    let again = ev(0, "read", 10, 700);
    for obs in [[first.clone(), again.clone()], [again, first]] {
        for cutoff in [200, 800] {
            let got = replay_trial("t-01", &obs, &ReplayConfig::at_cutoff(cutoff)).unwrap();
            assert_eq!(got.state, AssessmentState::Issued);
            assert_eq!(got.max_available_ms, 200);
            assert_eq!(got.duplicates_deduplicated, usize::from(cutoff == 800));
        }
    }
}

#[test]
fn malformed_late_record_cannot_change_an_earlier_cutoff() {
    let mut bad = ev(1, "open", 950, 900);
    let obs = [ev(0, "read", 10, 30), bad.clone()];
    let early = replay_trial("t-01", &obs, &ReplayConfig::at_cutoff(500)).unwrap();
    assert_eq!(
        (early.total_visible_events, early.late_excluded_events),
        (1, 1)
    );
    assert!(replay_trial("t-01", &obs, &ReplayConfig::at_cutoff(1000)).is_err());

    bad = ev(1, "open", 40, 50);
    bad.dx = Some(f64::NAN);
    assert!(replay_trial("t-01", &[bad], &ReplayConfig::at_cutoff(500)).is_err());
}

/// Changes one record of a recording.
type Change = fn(&mut ObservationRecord);

/// The sequence numbers of each run, and the expected and observed number and reason of each gap.
#[allow(clippy::type_complexity)]
fn runs_and_gaps(summary: &ReplaySummary) -> (Vec<Vec<u64>>, Vec<(u64, u64, &str)>) {
    let stream = &summary.streams["main"];
    let runs = stream
        .segments
        .iter()
        .map(|run| run.events.iter().map(|e| e.seq).collect())
        .collect();
    let gaps = summary
        .gaps
        .iter()
        .map(|g| (g.expected_seq, g.observed_seq, g.reason.as_str()))
        .collect();
    (runs, gaps)
}

#[test]
fn every_kind_of_interruption_splits_a_stream_and_is_reported() {
    let with = |change: Change| {
        let mut events = [0, 1, 2, 3].map(|seq| ev(seq, "read", 10, 20));
        change(&mut events[2]);
        replay_trial("t-01", &events, &ReplayConfig::at_cutoff(100)).unwrap()
    };
    let boundary = "privacy_or_collection_boundary";
    let cases: [(Change, &str); 4] = [
        (
            |e| e.quality_flags = vec![QualityFlag::PrivacyBoundary],
            boundary,
        ),
        (
            |e| e.quality_flags = vec![QualityFlag::PrivacyInterruption],
            boundary,
        ),
        (
            |e| e.quality_flags = vec![QualityFlag::CollectionGap],
            boundary,
        ),
        (
            |e| e.quality_flags = vec![QualityFlag::AutomatedInsert, QualityFlag::SegmentReset],
            boundary,
        ),
    ];
    for (change, reason) in cases {
        let summary = with(change);
        let expected = (vec![vec![0, 1], vec![2, 3]], vec![(2, 2, reason)]);
        assert_eq!(runs_and_gaps(&summary), expected);
        assert!(summary.has_discontinuity());
    }

    // A flag that says something else interrupts nothing.
    let other = with(|e| e.quality_flags = vec![QualityFlag::AutomatedInsert]);
    assert_eq!(runs_and_gaps(&other), (vec![vec![0, 1, 2, 3]], vec![]));
    assert!(!other.has_discontinuity());
}

#[test]
fn a_new_segment_is_reported_as_a_gap() {
    let segments = |ids: [u32; 4]| {
        let events: Vec<_> = (0..)
            .zip(ids)
            .map(|(seq, segment_id)| ObservationRecord {
                segment_id,
                ..ev(seq, "read", 10, 20)
            })
            .collect();
        replay_trial("t-01", &events, &ReplayConfig::at_cutoff(100)).unwrap()
    };
    assert_eq!(
        runs_and_gaps(&segments([0, 0, 1, 1])),
        (
            vec![vec![0, 1], vec![2, 3]],
            vec![(2, 2, "segment_changed")]
        )
    );
    // Where a recording starts counting its segments does not matter.
    assert_eq!(
        runs_and_gaps(&segments([7, 7, 7, 7])),
        (vec![vec![0, 1, 2, 3]], vec![])
    );
}

#[test]
fn a_missing_event_and_a_flag_at_one_place_are_both_reported() {
    let mut flagged = ev(3, "read", 30, 40);
    flagged.quality_flags = vec![QualityFlag::CollectionGap];
    flagged.segment_id = 1;
    let events = [ev(0, "read", 10, 20), flagged];
    let summary = replay_trial("t-01", &events, &ReplayConfig::at_cutoff(100)).unwrap();
    assert_eq!(
        runs_and_gaps(&summary),
        (
            vec![vec![0], vec![3]],
            vec![
                (1, 3, "missing_sequence_gap"),
                (3, 3, "privacy_or_collection_boundary"),
            ]
        )
    );
}

#[test]
fn a_lost_start_is_a_gap_unless_streams_may_start_anywhere() {
    let events = [ev(5, "read", 10, 20), ev(6, "open", 30, 40)];
    let mut config = ReplayConfig::at_cutoff(100);
    assert_eq!(
        runs_and_gaps(&replay_trial("t-01", &events, &config).unwrap()),
        (
            vec![vec![5, 6]],
            vec![(0, 5, "missing_initial_predecessor")]
        )
    );
    config.require_zero_origin = false;
    assert_eq!(
        runs_and_gaps(&replay_trial("t-01", &events, &config).unwrap()),
        (vec![vec![5, 6]], vec![])
    );
}

#[test]
fn the_latest_arrival_counts_only_events_that_were_used() {
    let events = [
        revised(0, "read", 60, 1),
        revised(0, "open", 40, 2),
        ev(1, "read", 10, 50),
        ev(2, "read", 10, 900),
    ];
    let summary = replay_trial("t-01", &events, &ReplayConfig::at_cutoff(100)).unwrap();
    assert_eq!(summary.max_available_ms, 50);
    assert_eq!(summary.superseded_revisions, 1);
}

#[test]
fn a_trial_with_nothing_but_conflicts_is_degraded_and_one_without_events_is_not() {
    let conflict = [ev(0, "open", 10, 30), ev(0, "read", 10, 30)];
    let config = ReplayConfig::at_cutoff(100);
    let summary = replay_trial("t-01", &conflict, &config).unwrap();
    assert_eq!(summary.total_visible_events, 0);
    assert_eq!(summary.state, AssessmentState::Degraded);
    assert_eq!(
        summary.degraded_reason.as_deref(),
        Some("quarantined_1_conflicting_duplicates")
    );

    let two = [
        &conflict[..],
        &[ev(1, "open", 10, 30), ev(1, "read", 10, 30)],
    ]
    .concat();
    assert_eq!(
        replay_trial("t-01", &two, &config)
            .unwrap()
            .degraded_reason
            .as_deref(),
        Some("quarantined_2_conflicting_duplicates")
    );

    let silent = replay_trial("t-01", &[], &config).unwrap();
    assert_eq!(silent.state, AssessmentState::Insufficient);
    assert_eq!(silent.degraded_reason, None);
}

#[test]
fn copies_must_agree_in_everything_but_their_arrival() {
    let original = ObservationRecord {
        value: Some(1.0),
        dx: Some(2.0),
        dy: Some(3.0),
        ..ev(0, "read", 10, 20)
    };
    let changes: [Change; 10] = [
        |e| e.event_kind = "open".into(),
        |e| e.occurred_ms = 11,
        |e| e.clock_domain = ClockDomain::StepOrder,
        |e| e.unit = PhysicalUnit::Pixels,
        |e| e.value = None,
        |e| e.dx = Some(2.5),
        |e| e.dy = Some(-3.0),
        |e| e.segment_id = 1,
        |e| e.input_mode = InputMode::Touch,
        |e| e.quality_flags = vec![QualityFlag::AutomatedInsert],
    ];
    let config = ReplayConfig::at_cutoff(100);
    for (i, change) in changes.into_iter().enumerate() {
        let mut changed = original.clone();
        changed.available_ms = 50;
        let copy = replay_trial("t-01", &[original.clone(), changed.clone()], &config).unwrap();
        assert_eq!(
            (copy.duplicates_deduplicated, copy.quarantined.len()),
            (1, 0)
        );

        change(&mut changed);
        let conflict = replay_trial("t-01", &[original.clone(), changed], &config).unwrap();
        assert_eq!(conflict.duplicates_deduplicated, 0, "change {i}");
        assert_eq!(conflict.quarantined.len(), 1, "change {i}");
    }
}

#[test]
fn copies_that_arrive_together_give_the_same_replay_in_any_order() {
    let mapped = |occurred_ms, device_ms, value| ObservationRecord {
        clock_domain: ClockDomain::MappedCrossClock,
        device_ms,
        value: Some(value),
        ..ev(0, "read", occurred_ms, 50)
    };
    let replay = |a: &ObservationRecord, b: &ObservationRecord| {
        replay_trial(
            "t-01",
            &[a.clone(), b.clone()],
            &ReplayConfig::at_cutoff(100),
        )
        .unwrap()
    };
    // Two estimates of one device time: the earlier one is kept.
    let (early, late) = (mapped(10, Some(5), 1.0), mapped(12, Some(5), 1.0));
    assert_eq!(replay(&early, &late).visible_events(), vec![&early]);
    assert_eq!(replay(&late, &early), replay(&early, &late));

    // Zero and minus zero are equal, but they are written differently.
    let (zero, minus_zero) = (mapped(10, Some(5), 0.0), mapped(10, Some(5), -0.0));
    let kept = |summary: ReplaySummary| summary.visible_events()[0].value.map(f64::to_bits);
    assert_eq!(kept(replay(&zero, &minus_zero)), Some(0));
    assert_eq!(kept(replay(&minus_zero, &zero)), Some(0));

    // Without its device time, nothing says that this is the same event.
    for occurred_ms in [5, 10] {
        let unknown = mapped(occurred_ms, None, 1.0);
        assert_eq!(replay(&early, &unknown).quarantined.len(), 1);
    }
}

#[test]
fn many_versions_of_one_event_take_no_longer_than_many_events() {
    let records: Vec<_> = (0..60_000)
        .map(|i| ObservationRecord {
            value: Some(f64::from(i / 2)),
            revision: 1 + u32::from(i < 40_000),
            ..ev(0, "read", 10, 20)
        })
        .collect();
    let started = std::time::Instant::now();
    let summary = replay_trial("t-01", &records, &ReplayConfig::at_cutoff(100)).unwrap();
    assert_eq!(summary.quarantined.len(), 1);
    assert_eq!(summary.duplicates_deduplicated, 30_000);
    assert_eq!(summary.superseded_revisions, 10_000);
    // This takes a fraction of a second, but half a minute if all versions are compared in pairs.
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
}

#[test]
fn malformed_records_are_refused_with_a_reason() {
    let too_big = MAX_EXACT_INTEGER + 1;
    let cases: [(Change, &str); 18] = [
        (|e| e.revision = 0, "revision must be at least 1"),
        (|e| e.occurred_ms = -1, "occurred_ms cannot be negative"),
        (
            |e| e.occurred_ms = 21,
            "available_ms cannot be before occurred_ms",
        ),
        (|e| e.value = Some(f64::NAN), "must be a finite number"),
        (|e| e.value = Some(f64::INFINITY), "must be a finite number"),
        (|e| e.dx = Some(f64::INFINITY), "must be a finite number"),
        (
            |e| e.dx = Some(MAX_EXACT_INTEGER as f64 + 1.0),
            "dx must be from -9007199254740991 to 9007199254740991",
        ),
        (|e| e.dy = Some(-1e160), "dy must be from"),
        (
            |e| e.dy = Some(f64::NEG_INFINITY),
            "must be a finite number",
        ),
        (|e| e.stream_id = String::new(), "1 to 64"),
        (|e| e.stream_id = "s".repeat(65), "1 to 64"),
        (|e| e.stream_id = "two words".into(), "ASCII letters"),
        (|e| e.event_kind = "k".repeat(49), "1 to 48"),
        (|e| e.event_kind = "caf\u{e9}".into(), "ASCII letters"),
        (
            |e| e.seq = MAX_EXACT_INTEGER as u64 + 1,
            "must be at most 9007199254740991",
        ),
        (
            |e| e.device_ms = Some(5),
            "device_ms goes with clock_domain 'mapped_cross_clock'",
        ),
        (
            |e| {
                e.clock_domain = ClockDomain::MappedCrossClock;
                e.device_ms = Some(-1);
            },
            "must be from 0 to",
        ),
        (
            |e| {
                e.clock_domain = ClockDomain::MappedCrossClock;
                e.device_ms = Some(MAX_EXACT_INTEGER + 1);
            },
            "must be from 0 to",
        ),
    ];
    for (i, (change, reason)) in cases.into_iter().enumerate() {
        let mut record = ev(0, "read", 10, 20);
        change(&mut record);
        let error = replay_trial("t-01", &[record], &ReplayConfig::at_cutoff(100)).unwrap_err();
        assert!(error.to_string().contains(reason), "case {i}: {error}");
    }

    let at_limit = ObservationRecord {
        seq: MAX_EXACT_INTEGER as u64,
        stream_id: "s".repeat(64),
        event_kind: "A-z_0/9.".repeat(6),
        value: Some(f64::MAX),
        dx: Some(MAX_EXACT_INTEGER as f64),
        dy: Some(-MAX_EXACT_INTEGER as f64),
        ..ev(0, "read", 10, MAX_EXACT_INTEGER)
    };
    let latest = ReplayConfig::at_cutoff(i64::MAX);
    assert!(replay_trial("t-01", &[at_limit], &latest).is_ok());
    let too_late = replay_trial("t-01", &[ev(0, "read", 10, too_big)], &latest).unwrap_err();
    assert!(
        too_late.to_string().contains("must be at most"),
        "{too_late}"
    );
}

#[test]
fn only_converted_events_have_a_device_time() {
    let with = |clock_domain| ObservationRecord {
        clock_domain,
        device_ms: Some(5),
        ..ev(0, "read", 10, 20)
    };
    let replay = |event| replay_trial("t-01", &[event], &ReplayConfig::at_cutoff(100));
    assert!(replay(with(ClockDomain::MappedCrossClock)).is_ok());
    for other in [
        ClockDomain::ServiceAvailability,
        ClockDomain::StepOrder,
        ClockDomain::DeviceMonotonic,
    ] {
        let error = replay(with(other)).unwrap_err().to_string();
        assert!(error.contains("device_ms"), "{other:?}: {error}");
    }
}

#[test]
fn a_cutoff_before_the_start_is_refused() {
    let refused = replay_trial("t-01", &[], &ReplayConfig::at_cutoff(-1));
    assert_eq!(refused, Err(IthilError::NegativeCutoff { cutoff_ms: -1 }));
    assert!(replay_trial("t-01", &[], &ReplayConfig::at_cutoff(0)).is_ok());
}

#[test]
fn records_of_other_trials_are_not_even_counted() {
    let mut other = ev(0, "open", 10, 20);
    other.trial_id = "t-02".into();
    let mine = ev(0, "read", 10, 20);
    let summary = replay_trial(
        "t-01",
        &[other, mine.clone()],
        &ReplayConfig::at_cutoff(100),
    )
    .unwrap();
    assert_eq!(summary.total_input_events, 1);
    assert_eq!(summary.visible_events(), vec![&mine]);
}
