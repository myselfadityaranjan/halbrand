use halbrand_anor::{
    AssessmentState, ClockDomain, FeatureView, InputMode, ObservationRecord, PhysicalUnit,
    QualityFlag, SourceGranularity, MAX_EXACT_INTEGER,
};
use halbrand_gil::{descriptor_for_view, extract_view, ExtractOptions, GilError, ViewKind};
use halbrand_ithil::{replay_trial, ReplayConfig};
use serde_json::json;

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
fn a_gap_removes_the_transition_across_it() {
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
    let mk_key = |seq, t, mode, flags: Vec<QualityFlag>| {
        let mut e = action(seq, "key_press", t);
        e.input_mode = mode;
        e.quality_flags = flags;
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

/// One view of a recording, long after its last event, under changed settings.
fn view_with(
    events: &[ObservationRecord],
    kind: ViewKind,
    change: impl Fn(&mut ExtractOptions),
) -> FeatureView {
    let mut options = ExtractOptions::default();
    change(&mut options);
    let replay = replay_trial("t-1", events, &ReplayConfig::at_cutoff(100_000)).unwrap();
    extract_view(&replay, kind, &options).unwrap()
}

fn view(events: &[ObservationRecord], kind: ViewKind) -> FeatureView {
    view_with(events, kind, |_| {})
}

fn scrolls(events: &[(i64, f64)]) -> Vec<ObservationRecord> {
    (0..)
        .zip(events)
        .map(|(seq, &(at, delta))| ObservationRecord {
            value: Some(delta),
            ..action(seq, "scroll", at)
        })
        .collect()
}

fn moves(events: &[(f64, f64)]) -> Vec<ObservationRecord> {
    (0..)
        .zip(events)
        .map(|(seq, &(dx, dy))| ObservationRecord {
            dx: Some(dx),
            dy: Some(dy),
            ..action(seq, "pointer_move", 10 * seq as i64)
        })
        .collect()
}

fn keys(times: &[i64]) -> Vec<ObservationRecord> {
    (0..)
        .zip(times)
        .map(|(seq, &at)| ObservationRecord {
            input_mode: InputMode::MouseKeyboard,
            ..action(seq, "key_press", at)
        })
        .collect()
}

/// The values a model may use, and why the view has no result.
fn seen(view: &FeatureView) -> (Vec<Option<f64>>, AssessmentState, Option<&str>) {
    let values = view.values.iter().zip(&view.validity_mask);
    (
        values.map(|(v, valid)| valid.then_some(*v)).collect(),
        view.state,
        view.reason.as_deref(),
    )
}

const ISSUED: AssessmentState = AssessmentState::Issued;
const INSUFFICIENT: AssessmentState = AssessmentState::Insufficient;
const UNSUPPORTED: AssessmentState = AssessmentState::Unsupported;

#[test]
fn a_scroll_burst_lasts_up_to_the_pause_and_never_runs_backwards() {
    let reversals = |second_at| {
        let events = scrolls(&[(1000, 10.0), (second_at, -10.0)]);
        view(&events, ViewKind::ScrollV1).values
    };
    assert_eq!(reversals(1500), [1.0, 1.0]);
    assert_eq!(reversals(1501), [0.0, 0.0]);
    assert_eq!(reversals(1000), [1.0, 1.0]);
    assert_eq!(reversals(999), [0.0, 0.0]);

    let events = scrolls(&[(1000, 10.0), (1501, -10.0)]);
    let longer = view_with(&events, ViewKind::ScrollV1, |o| {
        o.scroll_burst_pause_ms = 501
    });
    assert_eq!(longer.values, [1.0, 1.0]);
}

#[test]
fn a_scroll_that_moved_nothing_is_skipped() {
    let events = scrolls(&[(0, 10.0), (300, 0.0), (400, -10.0), (600, 1e-12)]);
    let found = view(&events, ViewKind::ScrollV1);
    assert_eq!(seen(&found), (vec![Some(1.0), Some(1.0)], ISSUED, None));
    assert_eq!(found.exact_key.as_deref(), Some("rev=1|pairs=1"));

    let mut unmeasured = scrolls(&[(0, 10.0), (100, 1.0), (200, 10.0)]);
    unmeasured[1].value = None;
    assert_eq!(view(&unmeasured, ViewKind::ScrollV1).values, [0.0, 1.0]);

    // The pause is measured between the scrolls that did move.
    let apart = scrolls(&[(0, 10.0), (300, 0.0), (600, -10.0)]);
    let reason = Some("single_or_zero_scroll_deltas_in_burst");
    let nothing = (vec![None, Some(0.0)], INSUFFICIENT, reason);
    assert_eq!(seen(&view(&apart, ViewKind::ScrollV1)), nothing);
}

#[test]
fn scrolls_of_an_unknown_origin_end_the_burst() {
    for (mode, supported) in [
        (InputMode::MouseKeyboard, true),
        (InputMode::Touch, true),
        (InputMode::Pen, true),
        (InputMode::Programmatic, true),
        (InputMode::Assisted, false),
        (InputMode::Unknown, false),
    ] {
        let mut events = scrolls(&[(0, 1.0), (10, -1.0), (20, 1.0)]);
        events[1].input_mode = mode;
        let found = view(&events, ViewKind::ScrollV1);
        let expected = if supported {
            (vec![Some(1.0), Some(2.0)], ISSUED, None)
        } else {
            let reason = Some("unsupported_scroll_input_mode");
            (vec![None, Some(0.0)], UNSUPPORTED, reason)
        };
        assert_eq!(seen(&found), expected, "{mode:?}");
    }
}

#[test]
fn pointer_efficiency_is_the_mean_over_paths() {
    // One path is straight and the other returns to where it began.
    let mut events = moves(&[(3.0, 4.0), (6.0, 8.0), (1.0, 0.0), (-1.0, 0.0)]);
    for event in &mut events[2..] {
        event.seq += 1;
    }
    let found = view(&events, ViewKind::PointerV1);
    assert_eq!(seen(&found), (vec![Some(0.5), Some(2.0)], ISSUED, None));
    assert_eq!(found.exact_key.as_deref(), Some("eff=0.5|segs=2"));
}

#[test]
fn a_pointer_that_did_not_move_has_no_path() {
    let nothing = (
        vec![None, None],
        INSUFFICIENT,
        Some("no_nonzero_pointer_paths"),
    );
    for steps in [vec![], vec![(0.0, 0.0), (0.0, 0.0)], vec![(1e-10, 0.0)]] {
        assert_eq!(
            seen(&view(&moves(&steps), ViewKind::PointerV1)),
            nothing,
            "{steps:?}"
        );
    }

    // Rounding must not make a straight line more than straight.
    let straight = moves(&[(0.8, 1.5), (0.8, 1.5), (0.8, 1.5)]);
    assert_eq!(view(&straight, ViewKind::PointerV1).values, [1.0, 1.0]);

    // The largest movement a record may hold can still be measured.
    let most = MAX_EXACT_INTEGER as f64;
    let out_and_back = moves(&[(most, most), (-most, -most)]);
    assert_eq!(view(&out_and_back, ViewKind::PointerV1).values, [0.0, 1.0]);
    let onwards = moves(&[(most, 0.0); 9]);
    assert_eq!(view(&onwards, ViewKind::PointerV1).values, [1.0, 1.0]);

    // A move without a direction adds nothing, and does not end the path.
    let mut events = moves(&[(3.0, 0.0), (9.0, 9.0), (9.0, 9.0), (0.0, 4.0)]);
    events[1].dx = None;
    events[2].dy = None;
    assert_eq!(view(&events, ViewKind::PointerV1).values, [5.0 / 7.0, 1.0]);
}

#[test]
fn a_pointer_move_of_another_mode_ends_the_path() {
    let mut events = moves(&[(3.0, 0.0), (5.0, 5.0), (0.0, 4.0)]);
    events[1].input_mode = InputMode::Touch;
    assert_eq!(view(&events, ViewKind::PointerV1).values, [1.0, 2.0]);

    let touch = view_with(&events, ViewKind::PointerV1, |o| {
        o.allowed_pointer_modes = vec![InputMode::Touch];
    });
    assert_eq!(touch.values, [1.0, 1.0]);

    for event in &mut events {
        event.input_mode = InputMode::Touch;
    }
    let reason = Some("unsupported_pointer_input_mode");
    let found = view(&events, ViewKind::PointerV1);
    assert_eq!(seen(&found), (vec![None, None], UNSUPPORTED, reason));
}

#[test]
fn inserted_text_and_other_modes_interrupt_typing() {
    let times = [0, 100, 150, 250, 400];
    let typed = view(&keys(&times), ViewKind::TypingV1);
    assert_eq!(seen(&typed), (vec![Some(100.0), Some(4.0)], ISSUED, None));
    assert_eq!(typed.exact_key.as_deref(), Some("key_med=100|n=4"));

    for flag in [QualityFlag::AutomatedInsert, QualityFlag::CompositionSpan] {
        let mut events = keys(&times);
        events[2].quality_flags = vec![flag];
        // Only 0 to 100 and 250 to 400 are left.
        assert_eq!(
            view(&events, ViewKind::TypingV1).values,
            [125.0, 2.0],
            "{flag:?}"
        );

        // Nothing but inserted text is a lack of evidence, not an unsupported device.
        for event in &mut events {
            event.quality_flags = vec![flag];
        }
        let reason = Some("valid_key_pairs_0_below_min_2");
        let found = view(&events, ViewKind::TypingV1);
        assert_eq!(seen(&found), (vec![None, Some(0.0)], INSUFFICIENT, reason));
    }

    let mut events = keys(&times);
    events[2].input_mode = InputMode::Touch;
    assert_eq!(view(&events, ViewKind::TypingV1).values, [125.0, 2.0]);
    let touch_too = view_with(&events, ViewKind::TypingV1, |o| {
        o.allowed_typing_modes = vec![InputMode::Touch, InputMode::MouseKeyboard];
    });
    assert_eq!(touch_too.values, [100.0, 4.0]);
}

#[test]
fn the_median_needs_enough_gaps_and_ignores_a_clock_that_ran_backwards() {
    let timing = |times: &[i64], minimum| {
        let found = view_with(&keys(times), ViewKind::TimingV1, |o| {
            o.min_timing_pairs = minimum
        });
        let typing = view_with(&keys(times), ViewKind::TypingV1, |o| {
            o.min_timing_pairs = minimum
        });
        assert_eq!(typing.values, found.values);
        assert_eq!(typing.validity_mask, found.validity_mask);
        found
    };
    assert_eq!(
        timing(&[0, 10, 40], 2).exact_key.as_deref(),
        Some("med=20|n=2")
    );
    assert_eq!(
        timing(&[0, 10, 15, 40], 2).exact_key.as_deref(),
        Some("med=10|n=3")
    );
    assert_eq!(
        timing(&[0, 1, 4], 2).exact_key.as_deref(),
        Some("med=2|n=2")
    );
    assert_eq!(
        timing(&[0, 1, 3], 2).exact_key.as_deref(),
        Some("med=1.5|n=2")
    );
    assert_eq!(
        timing(&[5, 5, 5], 2).exact_key.as_deref(),
        Some("med=0|n=2")
    );

    let short = timing(&[0, 10, 40], 3);
    let reason = Some("valid_pairs_2_below_min_3");
    assert_eq!(seen(&short), (vec![None, Some(2.0)], INSUFFICIENT, reason));

    // 50 to 20 is not a time that passed.
    assert_eq!(
        timing(&[0, 50, 20, 30], 2).exact_key.as_deref(),
        Some("med=30|n=2")
    );
}

#[test]
fn times_come_from_the_device_when_it_recorded_them() {
    let mut events = keys(&[1000, 1100, 1140]);
    for (event, device_ms) in events.iter_mut().zip([0, 100, 150]) {
        event.clock_domain = ClockDomain::MappedCrossClock;
        event.device_ms = Some(device_ms);
    }
    for kind in [ViewKind::TimingV1, ViewKind::TypingV1] {
        assert_eq!(view(&events, kind).values, [75.0, 2.0]);
    }
    // When an event arrived says nothing about the pace of a trial.
    let mut late = events.clone();
    late[1].available_ms = 5000;
    late[1].device_ms = None;
    assert_eq!(view(&late, ViewKind::TimingV1).values, [70.0, 2.0]);

    // One event without a device time can only be compared on the server's clock.
    events[2].device_ms = None;
    assert_eq!(view(&events, ViewKind::TimingV1).values, [70.0, 2.0]);
}

#[test]
fn a_path_needs_a_whole_recording_and_leaves_out_points() {
    let events = ["read", "point", "open", "point"];
    let recording = |step: u64| -> Vec<_> {
        (0..)
            .zip(events)
            .map(|(i, kind)| action(i * step, kind, 10 * i as i64))
            .collect()
    };
    let whole = recording(1);
    let path = view(&whole, ViewKind::PathV1);
    assert_eq!(path.exact_key.as_deref(), Some("read>open"));
    assert_eq!(path.state, ISSUED);
    let read_to_open = path
        .feature_names
        .iter()
        .position(|n| n == "trans_read_to_open");
    assert_eq!(path.values[read_to_open.unwrap()], 1.0);
    assert_eq!(path.values.last(), Some(&1.0));
    let order = view(&whole, ViewKind::OrderV1);
    assert_eq!(order.exact_key.as_deref(), Some("read>point>open>point"));
    assert_eq!(order.values.last(), Some(&3.0));

    let three = view_with(&whole, ViewKind::PathV1, |o| o.min_path_actions = 3);
    assert_eq!((three.state, three.exact_key), (INSUFFICIENT, None));

    let broken = recording(2);
    let path = view(&broken, ViewKind::PathV1);
    let reason = Some("insufficient_uninterrupted_actions");
    assert_eq!((path.state, path.reason.as_deref()), (INSUFFICIENT, reason));
    assert_eq!(path.exact_key, None);
    let order = view(&broken, ViewKind::OrderV1);
    assert_eq!(order.exact_key.as_deref(), Some("read||point||open||point"));
    // Without a pair there is nothing to say about any transition, but zero pairs is a fact.
    assert_eq!(
        order.validity_mask.iter().filter(|valid| **valid).count(),
        1
    );
    assert_eq!(order.coverage, 1.0 / 26.0);
    assert_eq!(order.values.last(), Some(&0.0));
}

#[test]
fn a_new_segment_and_a_privacy_flag_have_the_same_effect() {
    let kinds = [
        "read",
        "open",
        "key_press",
        "key_press",
        "key_press",
        "scroll",
        "scroll",
    ];
    let recording: Vec<_> = (0..)
        .zip(kinds)
        .map(|(seq, kind)| ObservationRecord {
            value: Some(1.0),
            input_mode: InputMode::MouseKeyboard,
            ..action(seq, kind, 90 * seq as i64)
        })
        .collect();
    for cut in 1..recording.len() {
        let mut flagged = recording.clone();
        flagged[cut].quality_flags = vec![QualityFlag::PrivacyBoundary];
        let mut split = recording.clone();
        split[cut..].iter_mut().for_each(|e| e.segment_id = 1);
        for kind in ViewKind::ALL {
            assert_eq!(
                view(&flagged, kind),
                view(&split, kind),
                "{kind:?} cut at {cut}"
            );
        }
        assert_eq!(view(&split, ViewKind::PathV1).state, INSUFFICIENT);
    }
}

#[test]
fn the_second_action_is_known_only_if_the_start_is_whole() {
    let options = |o: &mut ExtractOptions| o.bit_target_kind = "open".into();
    let bit = |events: &[ObservationRecord]| {
        let found = view_with(events, ViewKind::CountsBitV1, options);
        let bit = found
            .exact_key
            .as_deref()
            .unwrap()
            .split_once('|')
            .unwrap()
            .1;
        let expected = match bit {
            "1" => (1.0, true),
            "0" => (0.0, true),
            _ => (0.0, false),
        };
        let last = found.values.last().zip(found.validity_mask.last()).unwrap();
        assert_eq!((*last.0, *last.1), expected);
        bit.to_string()
    };
    let start = [
        action(0, "read", 10),
        action(1, "open", 20),
        action(2, "read", 30),
    ];
    assert_eq!(bit(&start), "1");
    assert_eq!(bit(&[action(0, "open", 10), action(1, "read", 20)]), "0");
    assert_eq!(bit(&start[..1]), "?");
    assert_eq!(bit(&start[1..]), "?");
    assert_eq!(bit(&[action(0, "read", 10), action(2, "open", 20)]), "?");
    // A gap after the second action changes nothing about it.
    assert_eq!(
        bit(&[start[0].clone(), start[1].clone(), action(5, "read", 40)]),
        "1"
    );
    let mut flagged = start.clone();
    flagged[1].quality_flags = vec![QualityFlag::CollectionGap];
    assert_eq!(bit(&flagged), "?");

    // Nothing says which of two streams acted first.
    let mut other_stream = action(0, "read", 15);
    other_stream.stream_id = "s1".into();
    assert_eq!(
        bit(&[start[0].clone(), start[1].clone(), other_stream]),
        "?"
    );
}

#[test]
fn a_trial_without_events_has_no_value_in_any_view() {
    for kind in ViewKind::ALL {
        let found = view(&[], kind);
        assert_eq!(found.state, INSUFFICIENT, "{kind:?}");
        assert_eq!(found.exact_key, None, "{kind:?}");
        assert!(found.reason.is_some(), "{kind:?}");
    }
    let counts = view(&[], ViewKind::CountsV1);
    assert_eq!(counts.coverage, 0.0);
    assert_eq!(
        counts.reason.as_deref(),
        Some("no_visible_events_at_cutoff")
    );
}

#[test]
fn a_degraded_replay_degrades_every_view_and_keeps_its_numbers() {
    let mut events = keys(&[0, 100, 150]);
    let mut conflict = events[0].clone();
    conflict.stream_id = "s1".into();
    events.push(conflict.clone());
    conflict.occurred_ms += 1;
    events.push(conflict);
    let reason = Some("quarantined_1_conflicting_duplicates");
    for kind in ViewKind::ALL {
        let found = view(&events, kind);
        assert_eq!(found.state, AssessmentState::Degraded, "{kind:?}");
        assert_eq!(found.reason.as_deref(), reason, "{kind:?}");
    }
    assert_eq!(view(&events, ViewKind::TimingV1).values, [75.0, 2.0]);
}

type Change = fn(&mut ExtractOptions);

#[test]
fn settings_under_which_no_view_could_work_are_refused() {
    let changes: [(Change, &str); 9] = [
        (|o| o.vocabulary.clear(), "vocabulary"),
        (
            |o| o.vocabulary.push("read".into()),
            "extract.vocabulary[5] is listed twice",
        ),
        (
            |o| o.vocabulary.push("two words".into()),
            "extract.vocabulary[5] must be 1 to 48 ASCII letters",
        ),
        (|o| o.bit_target_kind.clear(), "bit_target_kind"),
        (
            |o| o.min_timing_pairs = 0,
            "min_timing_pairs must be at least 1",
        ),
        (
            |o| o.min_path_actions = 0,
            "min_path_actions must be at least 1",
        ),
        (
            |o| o.scroll_burst_pause_ms = -1,
            "scroll_burst_pause_ms cannot be negative",
        ),
        (
            |o| o.allowed_typing_modes.clear(),
            "allowed_typing_modes needs",
        ),
        (
            |o| o.allowed_pointer_modes.clear(),
            "allowed_pointer_modes needs",
        ),
    ];
    let replay = replay_trial("t-1", &[], &ReplayConfig::at_cutoff(1)).unwrap();
    for (i, (change, reason)) in changes.into_iter().enumerate() {
        let mut options = ExtractOptions::default();
        change(&mut options);
        for kind in ViewKind::ALL {
            let error = extract_view(&replay, kind, &options).unwrap_err();
            assert!(matches!(error, GilError::InvalidConfig { .. }), "case {i}");
            assert!(error.to_string().contains(reason), "case {i}: {error}");
            assert_eq!(descriptor_for_view(kind, &options), Err(error));
        }
    }
    let smallest = ExtractOptions {
        min_timing_pairs: 1,
        min_path_actions: 1,
        scroll_burst_pause_ms: 0,
        ..ExtractOptions::default()
    };
    assert!(extract_view(&replay, ViewKind::PathV1, &smallest).is_ok());
}

#[test]
fn a_descriptor_has_one_name_unit_and_meaning_for_each_value() {
    for kind in ViewKind::ALL {
        let descriptor = descriptor_for_view(kind, &ExtractOptions::default()).unwrap();
        let found = view(&[action(0, "read", 10)], kind);
        assert_eq!(descriptor.name, kind.canonical_name());
        assert_eq!(found.view_name, descriptor.name);
        assert_eq!(found.view_revision, descriptor.revision);
        assert_eq!(found.feature_names, descriptor.feature_names);
        assert_eq!(found.units, descriptor.units);
        let n = found.values.len();
        assert_eq!(descriptor.feature_names.len(), n);
        assert_eq!(descriptor.feature_meanings.len(), n);
        assert_eq!(found.validity_mask.len(), n);
        assert_eq!(descriptor.requires_adjacency, kind != ViewKind::CountsV1);
    }
}

#[test]
fn descriptors_list_the_input_modes_that_each_view_accepts() {
    use InputMode::{Assisted, MouseKeyboard, Pen, Programmatic, Touch, Unknown};
    let options = ExtractOptions {
        allowed_typing_modes: vec![Touch],
        allowed_pointer_modes: vec![Assisted, Touch],
        ..ExtractOptions::default()
    };
    for kind in ViewKind::ALL {
        let expected = match kind {
            ViewKind::TypingV1 => vec![Touch],
            ViewKind::PointerV1 => vec![Assisted, Touch],
            ViewKind::ScrollV1 => vec![MouseKeyboard, Touch, Pen, Programmatic],
            _ => vec![MouseKeyboard, Touch, Pen, Assisted, Programmatic, Unknown],
        };
        let descriptor = descriptor_for_view(kind, &options).unwrap();
        assert_eq!(descriptor.supported_input_modes, expected, "{kind:?}");
    }
}

#[test]
fn some_views_need_real_times_and_some_the_vocabulary() {
    let those_that = |rule: fn(ViewKind) -> bool| {
        let views = ViewKind::ALL.into_iter().filter(|kind| rule(*kind));
        serde_json::to_value(views.collect::<Vec<_>>()).unwrap()
    };
    let timed = ["timing_v1", "scroll_v1", "typing_v1"];
    assert_eq!(those_that(ViewKind::measures_time), json!(timed));
    let listed = ["counts_v1", "counts_bit_v1", "order_v1", "path_v1"];
    assert_eq!(those_that(ViewKind::uses_vocabulary), json!(listed));
}

#[test]
fn view_names_can_be_given_without_their_version() {
    for kind in ViewKind::ALL {
        let name = kind.canonical_name();
        assert_eq!(ViewKind::parse(name), Ok(kind));
        assert_eq!(ViewKind::parse(name.strip_suffix("_v1").unwrap()), Ok(kind));
    }
    for unknown in ["", "counts_v2", "_v1", "Counts", "counts_v1 "] {
        let error = ViewKind::parse(unknown).unwrap_err();
        assert!(matches!(error, GilError::UnknownView { .. }));
        assert!(error
            .to_string()
            .contains("counts_v1, counts_bit_v1, order_v1"));
    }
}

/// It can come from a report that someone changed.
#[test]
fn an_unknown_view_does_not_fill_the_screen() {
    let error = ViewKind::parse(&"\u{1b}[2J".repeat(20_000)).unwrap_err();
    let message = error.to_string();
    assert!(message.len() < 400 && message.contains("..."), "{message}");
    assert!(!message.contains('\u{1b}'));
}
