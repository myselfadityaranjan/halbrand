//! What happens to events between the device and the replay: the clock conversion and the queue.

use halbrand_anor::{
    AssessmentState, ClockDomain, InputMode, ObservationRecord, PhysicalUnit, MAX_EXACT_INTEGER,
};
use halbrand_ithil::{
    replay_trial, to_server_clock, BatchClock, BoundedIngestionQueue, IthilError, ReplayConfig,
};

fn on_device(seq: u64, at_ms: i64) -> ObservationRecord {
    ObservationRecord {
        trial_id: "t".into(),
        stream_id: "page".into(),
        seq,
        event_kind: "read".into(),
        occurred_ms: at_ms,
        available_ms: at_ms,
        device_ms: None,
        clock_domain: ClockDomain::DeviceMonotonic,
        unit: PhysicalUnit::Count,
        value: None,
        dx: None,
        dy: None,
        segment_id: 0,
        input_mode: InputMode::MouseKeyboard,
        quality_flags: vec![],
        revision: 1,
    }
}

fn clock(device_offset_ms: i64, received_ms: i64) -> BatchClock {
    BatchClock {
        device_offset_ms,
        received_ms,
    }
}

#[test]
fn conversion_places_events_on_the_server_clock_and_keeps_device_time() {
    let batch = vec![on_device(0, 100), on_device(1, 150)];
    let converted = to_server_clock(batch.clone(), clock(1000, 1120)).unwrap();
    let expected = [(1100, 100), (1120, 150)]
        .map(|(occurred_ms, device_ms)| (occurred_ms, 1120, Some(device_ms)));
    let times: Vec<_> = converted
        .iter()
        .map(|e| (e.occurred_ms, e.available_ms, e.device_ms))
        .collect();
    assert_eq!(times, expected);

    // Nothing else changes.
    for (before, after) in batch.into_iter().zip(converted) {
        assert_eq!(after.clock_domain, ClockDomain::MappedCrossClock);
        let restored = ObservationRecord {
            occurred_ms: before.occurred_ms,
            available_ms: before.available_ms,
            device_ms: None,
            clock_domain: ClockDomain::DeviceMonotonic,
            ..after
        };
        assert_eq!(restored, before);
    }
}

#[test]
fn an_error_about_a_batch_repeats_no_odd_name() {
    let mut event = on_device(0, 100);
    event.trial_id = "my secret".into();
    event.clock_domain = ClockDomain::ServiceAvailability;
    let error = to_server_clock(vec![event], clock(0, 200)).unwrap_err();
    assert!(error
        .to_string()
        .starts_with("trial_id must be 1 to 64 ASCII letters"));
}

#[test]
fn a_recording_sent_twice_is_not_a_conflict_even_if_the_offset_changed() {
    let page = vec![on_device(0, 100), on_device(1, 150)];
    let mut all = to_server_clock(page.clone(), clock(1000, 1120)).unwrap();
    all.extend(to_server_clock(page.clone(), clock(1007, 2000)).unwrap());
    let summary = replay_trial("t", &all, &ReplayConfig::at_cutoff(5000)).unwrap();
    assert_eq!(summary.state, AssessmentState::Issued);
    assert_eq!(summary.duplicates_deduplicated, 2);
    assert_eq!(summary.max_available_ms, 1120);

    // An event that happened at another moment on the device is a conflict.
    all.extend(to_server_clock(vec![on_device(0, 101)], clock(1000, 2000)).unwrap());
    let summary = replay_trial("t", &all, &ReplayConfig::at_cutoff(5000)).unwrap();
    assert_eq!(summary.quarantined.len(), 1);
}

#[test]
fn an_offset_that_is_a_little_too_small_places_events_at_the_start() {
    let page = vec![on_device(0, 2), on_device(1, 50), on_device(2, 90)];
    let mut all = to_server_clock(page.clone(), clock(0, 100)).unwrap();
    let again = to_server_clock(page, clock(-3, 300)).unwrap();
    let times: Vec<_> = again.iter().map(|e| (e.occurred_ms, e.device_ms)).collect();
    assert_eq!(times, [(0, Some(2)), (47, Some(50)), (87, Some(90))]);

    all.extend(again);
    let summary = replay_trial("t", &all, &ReplayConfig::at_cutoff(5000)).unwrap();
    assert_eq!(summary.state, AssessmentState::Issued);
    assert_eq!(summary.duplicates_deduplicated, 3);

    // More than a second early is no error of an estimate.
    let at = |device_ms, offset| to_server_clock(vec![on_device(0, device_ms)], clock(offset, 10));
    assert_eq!(at(5, -1005).unwrap()[0].occurred_ms, 0);
    let error = at(5, -1006).unwrap_err().to_string();
    let reason = "device time 5 plus offset -1006 is more than 1000 ms below 0; check the offset";
    assert!(error.contains(reason), "{error}");
}

/// Names can come from someone else's files, and an error is often shown in a terminal.
#[test]
fn errors_show_hidden_characters_of_names_as_codes() {
    let (trial_id, stream_id, seq) = ("t\u{202e}".to_owned(), "s\u{202e}".to_owned(), 7);
    for (error, expected) in [
        (
            IthilError::ConflictingDuplicate {
                trial_id: trial_id.clone(),
                stream_id: stream_id.clone(),
                seq,
                revision: 1,
            },
            r"for trial 't\u{202e}' stream 's\u{202e}' seq 7 rev 1",
        ),
        (
            IthilError::NotDeviceTime {
                trial_id: trial_id.clone(),
                stream_id: stream_id.clone(),
                seq,
            },
            r"trial 't\u{202e}' stream 's\u{202e}' seq 7 does not have clock_domain",
        ),
        (
            IthilError::BeforeTrialStart {
                trial_id,
                stream_id,
                seq,
                device_ms: 5,
                device_offset_ms: -2000,
            },
            r"trial 't\u{202e}' stream 's\u{202e}' seq 7 was recorded before the start",
        ),
    ] {
        let error = error.to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn conversion_says_what_is_wrong_with_a_batch() {
    let convert =
        |record, clock| to_server_clock(vec![on_device(0, 5), record], clock).unwrap_err();

    let twice = to_server_clock(vec![on_device(7, 5)], clock(0, 10))
        .unwrap()
        .remove(0);
    let error = convert(twice, clock(0, 10));
    assert!(matches!(error, IthilError::NotDeviceTime { seq: 7, .. }));
    assert!(error.to_string().contains("convert each event once"));

    assert!(matches!(
        convert(on_device(1, 4), clock(-1005, 10)),
        IthilError::BeforeTrialStart {
            seq: 1,
            device_ms: 4,
            device_offset_ms: -1005,
            ..
        }
    ));
    let mut bad = on_device(1, 4);
    bad.value = Some(f64::NAN);
    assert!(matches!(convert(bad, clock(0, 10)), IthilError::Schema(_)));
    for received_ms in [-1, MAX_EXACT_INTEGER + 1] {
        let error = to_server_clock(vec![], clock(0, received_ms)).unwrap_err();
        assert!(error.to_string().contains("received_ms"), "{error}");
    }

    // The largest possible offset cannot overflow.
    let latest =
        to_server_clock(vec![on_device(0, 5)], clock(i64::MAX, MAX_EXACT_INTEGER)).unwrap();
    assert_eq!(latest[0].occurred_ms, MAX_EXACT_INTEGER);
}

fn of_trial(trial_id: &str, seq: u64) -> ObservationRecord {
    ObservationRecord {
        trial_id: trial_id.into(),
        clock_domain: ClockDomain::ServiceAvailability,
        ..on_device(seq, 10)
    }
}

#[test]
fn a_full_queue_counts_what_it_loses_and_degrades_the_trial() {
    let mut queue = BoundedIngestionQueue::new(2);
    let taken = [0, 1, 2, 3].map(|seq| queue.push(of_trial("t", seq)));
    assert_eq!(taken, [true, true, false, false]);

    let report = queue.report();
    assert_eq!(
        (report.capacity, report.accepted_count, report.dropped_count),
        (2, 2, 2)
    );
    assert_eq!(report.state, AssessmentState::Degraded);
    let reason = Some("ingestion_queue_saturated_dropped_2");
    assert_eq!(report.reason.as_deref(), reason);

    let replayed = queue
        .replay_trial_checked("t", &ReplayConfig::at_cutoff(100))
        .unwrap();
    assert_eq!(replayed.state, AssessmentState::Degraded);
    assert_eq!(replayed.degraded_reason.as_deref(), reason);
    assert_eq!(replayed.total_visible_events, 2);
}

#[test]
fn a_queue_that_kept_everything_is_not_degraded() {
    let mut queue = BoundedIngestionQueue::new(2);
    queue.push_batch([of_trial("t", 0), of_trial("t", 1)]);
    let report = queue.report();
    assert!(!queue.is_degraded());
    assert_eq!(
        (report.state, report.reason),
        (AssessmentState::Issued, None)
    );
    let replayed = queue
        .replay_trial_checked("t", &ReplayConfig::at_cutoff(100))
        .unwrap();
    assert_eq!(replayed.state, AssessmentState::Issued);
}

#[test]
fn only_the_trial_that_lost_events_is_degraded() {
    let mut queue = BoundedIngestionQueue::new(2);
    queue.push_batch([of_trial("whole", 0), of_trial("cut", 0), of_trial("cut", 1)]);
    let state = |trial| {
        let config = ReplayConfig::at_cutoff(100);
        queue.replay_trial_checked(trial, &config).unwrap().state
    };
    assert_eq!(state("whole"), AssessmentState::Issued);
    assert_eq!(state("cut"), AssessmentState::Degraded);
    assert_eq!(queue.dropped_events("whole"), 0);
    assert_eq!(queue.dropped_events("cut"), 1);
    let lost: Vec<_> = queue.report().dropped_by_trial.into_iter().collect();
    assert_eq!(lost, [("cut".to_string(), 1)]);
}

#[test]
fn draining_makes_room_and_keeps_the_counts() {
    let mut queue = BoundedIngestionQueue::new(2);
    queue.push_batch([0, 1, 2].map(|seq| of_trial("t", seq)));
    let first: Vec<_> = queue.drain().iter().map(|e| e.seq).collect();
    assert_eq!(first, [0, 1]);
    assert!(queue.drain().is_empty());

    assert!(queue.push(of_trial("t", 3)));
    assert_eq!((queue.accepted_count(), queue.dropped_count()), (3, 1));
    assert!(queue.is_degraded());
    assert_eq!(queue.drain()[0].seq, 3);
}

#[test]
fn a_queue_without_room_loses_everything() {
    let mut queue = BoundedIngestionQueue::new(0);
    assert!(!queue.push(of_trial("t", 0)));
    assert_eq!((queue.accepted_count(), queue.dropped_count()), (0, 1));
}
