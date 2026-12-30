use halbrand_anor::{
    AssessmentState, ClockDomain, InputMode, ObservationRecord, PhysicalUnit, SourceGranularity,
};
use halbrand_gil::{extract_view, ExtractOptions, GilError, ViewKind};
use halbrand_ithil::{replay_trial, ReplayConfig};

fn action(seq: u64, kind: &str, t: i64) -> ObservationRecord {
    ObservationRecord {
        trial_id: "t-1".into(),
        stream_id: "s0".into(),
        seq,
        event_kind: kind.into(),
        occurred_ms: t,
        available_ms: t + 10,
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
fn blueprint_p15_adapter_gap_fixture_removes_unobservable_transition() {
    let opts = ExtractOptions::default();

    // Path 1: read, open, read -> open->read = 1, eligible_pairs = 2
    let p1 = vec![
        action(0, "read", 10),
        action(1, "open", 20),
        action(2, "read", 30),
    ];
    let r1 = replay_trial("t-1", &p1, &ReplayConfig::at_cutoff(100)).unwrap();
    let v1 = extract_view(&r1, ViewKind::OrderV1, &opts).unwrap();
    let idx_or = v1
        .feature_names
        .iter()
        .position(|n| n == "trans_open_to_read")
        .unwrap();
    let idx_pairs = v1
        .feature_names
        .iter()
        .position(|n| n == "eligible_pair_count")
        .unwrap();
    assert_eq!(v1.values[idx_or], 1.0);
    assert_eq!(v1.values[idx_pairs], 2.0);

    // Path 2: read, read, open -> same counts, open->read = 0
    let p2 = vec![
        action(0, "read", 10),
        action(1, "read", 20),
        action(2, "open", 30),
    ];
    let r2 = replay_trial("t-1", &p2, &ReplayConfig::at_cutoff(100)).unwrap();
    let c1 = extract_view(&r1, ViewKind::CountsV1, &opts).unwrap();
    let c2 = extract_view(&r2, ViewKind::CountsV1, &opts).unwrap();
    assert_eq!(c1.values, c2.values);
    let v2 = extract_view(&r2, ViewKind::OrderV1, &opts).unwrap();
    assert_eq!(v2.values[idx_or], 0.0);
    assert_eq!(v2.values[idx_pairs], 2.0);

    // Insert collection gap after open in path 1 (seq 2 missing, next is seq 3)
    let p1_gap = vec![
        action(0, "read", 10),
        action(1, "open", 20),
        action(3, "read", 30),
    ];
    let r_gap = replay_trial("t-1", &p1_gap, &ReplayConfig::at_cutoff(100)).unwrap();
    let v_gap = extract_view(&r_gap, ViewKind::OrderV1, &opts).unwrap();
    assert_eq!(v_gap.values[idx_or], 0.0);
    assert_eq!(v_gap.values[idx_pairs], 1.0);
}

#[test]
fn summary_only_source_forbids_order_view_but_permits_counts() {
    let opts = ExtractOptions::default();
    let obs = vec![action(0, "read", 10), action(1, "open", 20)];
    let mut cfg = ReplayConfig::at_cutoff(100);
    cfg.source_granularity = SourceGranularity::SummaryOnly;
    let summary = replay_trial("t-1", &obs, &cfg).unwrap();

    let counts = extract_view(&summary, ViewKind::CountsV1, &opts).unwrap();
    assert_eq!(counts.state, AssessmentState::Issued);

    let err = extract_view(&summary, ViewKind::OrderV1, &opts).unwrap_err();
    assert!(matches!(err, GilError::SummaryOnlyForbidsAdjacency { .. }));
}

#[test]
fn counts_bit_respects_cutoff_and_never_leaks_future_second_action() {
    let opts = ExtractOptions {
        vocabulary: vec!["R".into(), "O".into(), "P".into(), "S".into(), "W".into()],
        bit_target_kind: "R".into(),
        ..ExtractOptions::default()
    };
    let a = vec![
        action(0, "O", 190),
        action(1, "R", 540),
        action(2, "O", 750),
    ];
    let b = vec![
        action(0, "O", 190),
        action(1, "O", 540),
        action(2, "R", 750),
    ];

    // At 450 ms only seq 0 (available at 200 ms) is visible
    let ra_early = replay_trial("t-1", &a, &ReplayConfig::at_cutoff(450)).unwrap();
    let rb_early = replay_trial("t-1", &b, &ReplayConfig::at_cutoff(450)).unwrap();
    let va_early = extract_view(&ra_early, ViewKind::CountsBitV1, &opts).unwrap();
    let vb_early = extract_view(&rb_early, ViewKind::CountsBitV1, &opts).unwrap();
    assert_eq!(va_early.exact_key, vb_early.exact_key);
    assert!(!va_early.validity_mask.last().copied().unwrap());

    // At 800 ms counts still match, but the second-action bit separates a from b
    let ra_late = replay_trial("t-1", &a, &ReplayConfig::at_cutoff(800)).unwrap();
    let rb_late = replay_trial("t-1", &b, &ReplayConfig::at_cutoff(800)).unwrap();
    let ca_late = extract_view(&ra_late, ViewKind::CountsV1, &opts).unwrap();
    let cb_late = extract_view(&rb_late, ViewKind::CountsV1, &opts).unwrap();
    assert_eq!(ca_late.exact_key, cb_late.exact_key);

    let va_late = extract_view(&ra_late, ViewKind::CountsBitV1, &opts).unwrap();
    let vb_late = extract_view(&rb_late, ViewKind::CountsBitV1, &opts).unwrap();
    assert_ne!(va_late.exact_key, vb_late.exact_key);
    assert_eq!(*va_late.values.last().unwrap(), 1.0);
    assert_eq!(*vb_late.values.last().unwrap(), 0.0);
}

#[test]
fn pointer_scroll_timing_and_typing_extractors_enforce_guards() {
    let opts = ExtractOptions::default();

    // Pointer: (3, 0) then (0, 4) -> displacement = 5, path_len = 7, eff = 5/7
    let mut p0 = action(0, "pointer_move", 10);
    p0.dx = Some(3.0);
    p0.dy = Some(0.0);
    p0.unit = PhysicalUnit::Pixels;
    let mut p1 = action(1, "pointer_move", 30);
    p1.dx = Some(0.0);
    p1.dy = Some(4.0);
    p1.unit = PhysicalUnit::Pixels;
    let rp = replay_trial("t-1", &[p0, p1], &ReplayConfig::at_cutoff(100)).unwrap();
    let vp = extract_view(&rp, ViewKind::PointerV1, &opts).unwrap();
    assert_eq!(vp.state, AssessmentState::Issued);
    assert!((vp.values[0] - (5.0 / 7.0)).abs() < 1e-9);

    // Scroll: +10, -10, -5 within burst -> 1 reversal out of 2 pairs = 0.5
    let mk_scroll = |seq, t, d| {
        let mut e = action(seq, "scroll", t);
        e.unit = PhysicalUnit::ScrollDelta;
        e.value = Some(d);
        e
    };
    let rs = replay_trial(
        "t-1",
        &[
            mk_scroll(0, 10, 10.0),
            mk_scroll(1, 110, -10.0),
            mk_scroll(2, 210, -5.0),
        ],
        &ReplayConfig::at_cutoff(500),
    )
    .unwrap();
    let vs = extract_view(&rs, ViewKind::ScrollV1, &opts).unwrap();
    assert_eq!(vs.state, AssessmentState::Issued);
    assert!((vs.values[0] - 0.5).abs() < 1e-9);

    // Typing: assisted mode is unsupported; human keyboard mode computes median gap
    let mk_key = |seq, t, mode, flags: Vec<&str>| {
        let mut e = action(seq, "key_press", t);
        e.input_mode = mode;
        e.quality_flags = flags.into_iter().map(String::from).collect();
        e
    };
    let r_assisted = replay_trial(
        "t-1",
        &[
            mk_key(0, 10, InputMode::Assisted, vec![]),
            mk_key(1, 50, InputMode::Assisted, vec![]),
        ],
        &ReplayConfig::at_cutoff(200),
    )
    .unwrap();
    let v_assisted = extract_view(&r_assisted, ViewKind::TypingV1, &opts).unwrap();
    assert_eq!(v_assisted.state, AssessmentState::Unsupported);

    let r_human = replay_trial(
        "t-1",
        &[
            mk_key(0, 100, InputMode::MouseKeyboard, vec![]),
            mk_key(1, 180, InputMode::MouseKeyboard, vec![]),
            mk_key(2, 300, InputMode::MouseKeyboard, vec![]),
        ],
        &ReplayConfig::at_cutoff(500),
    )
    .unwrap();
    let v_human = extract_view(&r_human, ViewKind::TypingV1, &opts).unwrap();
    assert_eq!(v_human.state, AssessmentState::Issued);
    assert!((v_human.values[0] - 100.0).abs() < 1e-9); // median of [80, 120] = 100
}

#[test]
fn keys_separate_everything_the_model_can_see() {
    let opts = ExtractOptions::default();
    let view = |obs: &[ObservationRecord], kind| {
        let replay = replay_trial("t-1", obs, &ReplayConfig::at_cutoff(1000)).unwrap();
        extract_view(&replay, kind, &opts).unwrap()
    };

    // Events outside the vocabulary change the total, so they must change the key.
    let one = view(
        &[action(0, "read", 10), action(1, "click", 20)],
        ViewKind::CountsV1,
    );
    let two = view(
        &[
            action(0, "read", 10),
            action(1, "click", 20),
            action(2, "click", 30),
        ],
        ViewKind::CountsV1,
    );
    assert_ne!(one.exact_key, two.exact_key);
    assert!(one.exact_key.unwrap().ends_with(",(unlisted)=1"));

    // Two streams are not one path: only the second trial has an adjacent pair.
    let mut other_stream = action(0, "open", 20);
    other_stream.stream_id = "s1".into();
    let split = view(&[action(0, "read", 10), other_stream], ViewKind::PathV1);
    let joined = view(
        &[action(0, "read", 10), action(1, "open", 20)],
        ViewKind::PathV1,
    );
    assert_eq!(split.exact_key.as_deref(), Some("read||open"));
    assert_eq!(joined.exact_key.as_deref(), Some("read>open"));

    // The sequence is finer than the vector: one action gives no transitions to count.
    let read = view(&[action(0, "read", 10)], ViewKind::OrderV1);
    let open = view(&[action(0, "open", 10)], ViewKind::OrderV1);
    assert_ne!(read.exact_key, open.exact_key);
    assert_eq!(read.input_key, open.input_key);
    assert!(read.input_key.unwrap().starts_with("_,_,"));
}
