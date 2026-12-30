use halbrand_anor::{AssessmentState, ClockDomain, InputMode, ObservationRecord, PhysicalUnit};
use halbrand_ithil::{
    replay_trial, BoundedIngestionQueue, IthilError, QuarantinePolicy, ReplayConfig,
};

fn ev(seq: u64, kind: &str, occurred_ms: i64, available_ms: i64) -> ObservationRecord {
    ObservationRecord {
        trial_id: "t-01".into(),
        stream_id: "main".into(),
        seq,
        event_kind: kind.into(),
        occurred_ms,
        available_ms,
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
fn blueprint_p16_two_clock_visibility_excludes_late_arriving_event() {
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
    e2.quality_flags.push("privacy_boundary".into());
    let obs = vec![ev(0, "read", 100, 150), e2, ev(3, "open", 400, 450)];

    let summary = replay_trial("t-01", &obs, &ReplayConfig::at_cutoff(500)).unwrap();
    let stream = summary.streams.get("main").unwrap();
    assert_eq!(stream.segments.len(), 2);
    assert_eq!(stream.segments[0].events.len(), 1);
    assert_eq!(stream.segments[1].events.len(), 2);
    assert!(summary.has_discontinuity());
}

#[test]
fn bounded_queue_saturation_surfaces_explicit_degraded_state() {
    let mut q = BoundedIngestionQueue::new(2);
    q.push_batch(vec![
        ev(0, "read", 10, 20),
        ev(1, "open", 30, 40),
        ev(2, "read", 50, 60),
        ev(3, "open", 70, 80),
    ]);
    assert!(q.is_degraded());
    assert_eq!(q.accepted_count(), 2);
    assert_eq!(q.dropped_count(), 2);

    let report = q.report();
    assert_eq!(report.state, AssessmentState::Degraded);
    assert_eq!(report.dropped_count, 2);

    let replayed = q
        .replay_trial_checked("t-01", &ReplayConfig::at_cutoff(100))
        .unwrap();
    assert_eq!(replayed.state, AssessmentState::Degraded);
    assert_eq!(replayed.total_visible_events, 2);
    assert!(replayed
        .degraded_reason
        .as_deref()
        .unwrap()
        .contains("dropped_2"));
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

#[test]
fn replay_depends_only_on_the_records_that_have_arrived() {
    let mut state: u64 = 111;
    let mut pick = |n: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 33) % n) as usize
    };
    for case in 0..400 {
        let mut obs: Vec<ObservationRecord> = (0..pick(10) + 1)
            .map(|_| ObservationRecord {
                stream_id: ["main", "side"][pick(2)].into(),
                segment_id: pick(2) as u32,
                ..revised(
                    pick(4) as u64,
                    ["read", "open"][pick(2)],
                    100 * (pick(9) as i64 + 1),
                    pick(3) as u32 + 1,
                )
            })
            .collect();
        for cutoff in [300, 600, 900] {
            let config = ReplayConfig::at_cutoff(cutoff);
            let expected = replay_trial("t-01", &obs, &config).unwrap();
            for _ in 0..4 {
                for i in (1..obs.len()).rev() {
                    obs.swap(i, pick(i as u64 + 1));
                }
                assert_eq!(
                    replay_trial("t-01", &obs, &config).unwrap(),
                    expected,
                    "case {case}"
                );
            }
            let arrived: Vec<_> = obs
                .iter()
                .filter(|o| o.available_ms <= cutoff)
                .cloned()
                .collect();
            let mut online = replay_trial("t-01", &arrived, &config).unwrap();
            online.late_excluded_events = expected.late_excluded_events;
            online.total_input_events = expected.total_input_events;
            assert_eq!(online, expected, "case {case}");
        }
    }
}
