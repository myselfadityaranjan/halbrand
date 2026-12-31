//! Requests as they come in from Python and from the browser.

use halbrand_anor::{ExtractConfig, SourceGranularity, MAX_EXACT_INTEGER};
use halbrand_gil::{ExtractOptions, ExtractRequest, Extraction, GilError, TrialEvents, ViewKind};
use halbrand_ithil::{BatchClock, IthilError, QuarantinePolicy};

const NO_EVENTS: &str = r#"{"trial_id": "t", "observations": []}"#;

fn request(json: &str) -> Result<ExtractRequest, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

fn no_events() -> TrialEvents {
    serde_json::from_str(NO_EVENTS).unwrap()
}

#[test]
fn a_request_needs_only_views_and_cutoffs() {
    let short = request(r#"{"views": ["counts_v1", "path"], "cutoffs_ms": [5]}"#).unwrap();
    let full = ExtractRequest {
        views: vec![ViewKind::CountsV1, ViewKind::PathV1],
        cutoffs_ms: vec![5],
        options: ExtractConfig::default(),
        source_granularity: SourceGranularity::EventStream,
        quarantine_policy: QuarantinePolicy::Quarantine,
        require_zero_origin: true,
    };
    assert_eq!(short, full);

    let changed = request(
        r#"{"views": [], "cutoffs_ms": [], "options": {"min_timing_pairs": 7},
            "source_granularity": "summary_only", "quarantine_policy": "fail_fast",
            "require_zero_origin": false}"#,
    )
    .unwrap();
    let min_timing_pairs = Some(7);
    assert_eq!(
        changed.options,
        ExtractConfig {
            min_timing_pairs,
            ..full.options
        }
    );
    assert_eq!(changed.source_granularity, SourceGranularity::SummaryOnly);
    assert_eq!(changed.quarantine_policy, QuarantinePolicy::FailFast);
    assert!(!changed.require_zero_origin);
}

#[test]
fn a_misspelled_or_missing_part_of_a_request_is_an_error() {
    for (json, reason) in [
        (r#"{"views": ["counts_v1"]}"#, "missing field `cutoffs_ms`"),
        (r#"{"cutoffs_ms": [5]}"#, "missing field `views`"),
        (
            r#"{"views": ["count_v9"], "cutoffs_ms": [5]}"#,
            "unrecognized view name: 'count_v9'",
        ),
        (
            r#"{"views": [], "cutoffs_ms": [null]}"#,
            "invalid type: null",
        ),
        (
            r#"{"views": [], "cutoffs_ms": [1.5]}"#,
            "invalid type: floating point",
        ),
        (
            r#"{"views": [], "cutoffs_ms": [], "cutoff": 5}"#,
            "unknown field `cutoff`",
        ),
        (
            r#"{"views": [], "cutoffs_ms": [], "options": {"vocab": []}}"#,
            "unknown field `vocab`",
        ),
    ] {
        let error = request(json).unwrap_err();
        assert!(error.contains(reason), "{json}: {error}");
    }
}

#[test]
fn the_numbers_of_a_clock_are_rounded_to_the_nearest_millisecond() {
    let clock = |device_offset_ms, received_ms| BatchClock {
        device_offset_ms,
        received_ms,
    };
    let read = |json: &str| serde_json::from_str::<BatchClock>(json).map_err(|e| e.to_string());
    for (json, expected) in [
        (
            r#"{"device_offset_ms": 999.4, "received_ms": 1140.6}"#,
            clock(999, 1141),
        ),
        (
            r#"{"device_offset_ms": 999.6, "received_ms": 1140}"#,
            clock(1000, 1140),
        ),
        (
            r#"{"device_offset_ms": -2.5, "received_ms": 0.5}"#,
            clock(-3, 1),
        ),
        (
            r#"{"device_offset_ms": -9007199254740991, "received_ms": 9007199254740991}"#,
            clock(-MAX_EXACT_INTEGER, MAX_EXACT_INTEGER),
        ),
    ] {
        assert_eq!(read(json), Ok(expected), "{json}");
    }
    for bad in ["1e300", "-1e300", "9007199254740992"] {
        let json = format!(r#"{{"device_offset_ms": {bad}, "received_ms": 5}}"#);
        let expected = "must be from -9007199254740991 to 9007199254740991 at line 1";
        assert!(read(&json).unwrap_err().starts_with(expected), "{bad}");
    }
    assert!(read(r#"{"device_offset_ms": "5", "received_ms": 5}"#).is_err());
}

#[test]
fn settings_are_checked_even_if_there_is_no_trial() {
    let json = r#"{"views": ["timing_v1"], "cutoffs_ms": [5], "options": {"min_timing_pairs": 0}}"#;
    let error = Extraction::new(&request(json).unwrap()).unwrap_err();
    assert!(matches!(error, GilError::InvalidConfig { .. }));
}

#[test]
fn a_source_without_order_has_plain_counts_only() {
    for view in ViewKind::ALL {
        let mut asked = request(r#"{"views": [], "cutoffs_ms": [5]}"#).unwrap();
        asked.views = vec![view];
        asked.source_granularity = SourceGranularity::SummaryOnly;
        let found = Extraction::new(&asked).unwrap().rows(&no_events());
        if view == ViewKind::CountsV1 {
            assert_eq!(found.unwrap().len(), 1);
        } else {
            let error = found.unwrap_err();
            assert!(matches!(
                error,
                GilError::SummaryOnlyForbidsAdjacency { .. }
            ));
            assert!(error.to_string().contains(view.canonical_name()));
            assert!(error.to_string().contains("summary_only"));
        }
    }
}

#[test]
fn a_request_decides_how_trials_are_replayed() {
    let event = |seq: u64, kind: &str| {
        serde_json::json!({
            "trial_id": "t", "stream_id": "s", "seq": seq, "event_kind": kind, "occurred_ms": 1,
            "available_ms": 2, "clock_domain": "service_availability", "unit": "count",
            "segment_id": 0, "input_mode": "programmatic", "quality_flags": [], "revision": 1,
        })
    };
    let trial = |events: &[serde_json::Value]| -> TrialEvents {
        let trial = serde_json::json!({"trial_id": "t", "observations": events});
        serde_json::from_value(trial).unwrap()
    };
    let rows = |trial: &TrialEvents, change: fn(&mut ExtractRequest)| {
        let mut asked = request(r#"{"views": ["path_v1"], "cutoffs_ms": [5]}"#).unwrap();
        change(&mut asked);
        Extraction::new(&asked).unwrap().rows(trial)
    };

    let late_start = trial(&[event(3, "read"), event(4, "open")]);
    let strict = rows(&late_start, |_| {}).unwrap();
    assert_eq!(strict[0].exact_key, None);
    let loose = rows(&late_start, |asked| asked.require_zero_origin = false).unwrap();
    assert_eq!(loose[0].exact_key.as_deref(), Some("read>open"));

    let conflict = trial(&[event(0, "read"), event(0, "open")]);
    assert_eq!(rows(&conflict, |_| {}).unwrap()[0].exact_key, None);
    let fail_fast =
        |asked: &mut ExtractRequest| asked.quarantine_policy = QuarantinePolicy::FailFast;
    let error = rows(&conflict, fail_fast).unwrap_err();
    assert!(matches!(
        error,
        GilError::Replay(IthilError::ConflictingDuplicate { seq: 0, .. })
    ));
}

/// Names can come from someone else's files, and an error is often shown in a terminal.
#[test]
fn errors_show_hidden_characters_of_names_as_codes() {
    let view = ViewKind::parse("v\u{202e}1").unwrap_err().to_string();
    assert!(
        view.starts_with(r"unrecognized view name: 'v\u{202e}1' (the views are counts_v1,"),
        "{view}"
    );
    let trial_id = "\u{1b}[2J".to_owned();
    let trial = GilError::EventsOfAnotherTrial { trial_id }.to_string();
    assert!(trial.starts_with(r"trial '\u{1b}[2J' was given"), "{trial}");
}

#[test]
fn a_default_vocabulary_that_matches_nothing_is_an_error() {
    let recording = |kinds: &[&str]| -> TrialEvents {
        let event = |(seq, kind): (usize, &&str)| {
            serde_json::json!({
                "trial_id": "t", "stream_id": "s", "seq": seq, "event_kind": kind,
                "occurred_ms": 1, "available_ms": 2, "clock_domain": "service_availability",
                "unit": "count",
            })
        };
        let events: Vec<_> = kinds.iter().enumerate().map(event).collect();
        let trial = serde_json::json!({"trial_id": "t", "observations": events});
        serde_json::from_value(trial).unwrap()
    };
    let check_with = |vocabulary: Option<&[&str]>, view: ViewKind, trials: &[&[&str]]| {
        let mut asked = request(r#"{"views": ["timing_v1"], "cutoffs_ms": [5]}"#).unwrap();
        asked.options.vocabulary =
            vocabulary.map(|names| names.iter().map(|n| (*n).into()).collect());
        asked.views.push(view);
        let trials: Vec<TrialEvents> = trials.iter().map(|kinds| recording(kinds)).collect();
        Extraction::new(&asked).unwrap().check_vocabulary(&trials)
    };
    let check = |view, trials: &[&[&str]]| check_with(None, view, trials);
    let default = ["read", "open", "point", "scroll", "wait"];
    for view in ViewKind::ALL {
        let nothing_matches = check(view, &[&["click"], &["key_press", "click"]]);
        if view.uses_vocabulary() {
            assert_eq!(
                nothing_matches.unwrap_err().to_string(),
                "the default vocabulary (read, open, point, scroll, wait) matches none of the \
                 recorded events (click, key_press), so there is nothing to count; list the \
                 actions to count in the setting 'vocabulary'"
            );
        } else {
            assert_eq!(nothing_matches, Ok(()));
        }
        // Whoever names the actions gets their number, which can be zero.
        for named in [&["a", "b"][..], &default] {
            assert_eq!(check_with(Some(named), view, &[&["click"]]), Ok(()));
        }
        if view.uses_vocabulary() {
            let error = check(
                view,
                &[&["my secret", "c", "d", "e", "f", "g", "h", "i", "j"]],
            );
            let error = error.unwrap_err().to_string();
            assert!(error.contains("(c, d, e, f, g, h, i, j)"), "{error}");
            let error = check(view, &[&["my secret", "x"]]).unwrap_err().to_string();
            assert!(error.contains("(an odd name, x)"), "{error}");
        }
        // One action in one trial is enough, and without events nothing is wrong.
        assert_eq!(check(view, &[&["click"], &["key_press", "read"]]), Ok(()));
        assert_eq!(check(view, &[&[]]), Ok(()));
        assert_eq!(check(view, &[]), Ok(()));
    }
}

#[test]
fn a_replay_that_fails_says_why() {
    let asked = request(r#"{"views": ["counts_v1"], "cutoffs_ms": [5, -1]}"#).unwrap();
    let error = Extraction::new(&asked)
        .unwrap()
        .rows(&no_events())
        .unwrap_err();
    assert_eq!(
        error,
        GilError::Replay(IthilError::NegativeCutoff { cutoff_ms: -1 })
    );
}

#[test]
fn events_must_belong_to_their_trial_and_an_odd_name_is_not_repeated() {
    let request = request(r#"{"views": ["timing_v1"], "cutoffs_ms": [100]}"#).unwrap();
    let extraction = Extraction::new(&request).unwrap();
    let problem = |trial_id: &str, event: &str| {
        let observations = vec![serde_json::from_str(event).unwrap()];
        let trial_id = trial_id.to_owned();
        let trial = TrialEvents {
            trial_id,
            observations,
        };
        extraction.rows(&trial).unwrap_err().to_string()
    };
    let event = r#"{"trial_id": "t", "stream_id": "s", "seq": 0, "event_kind": "click",
        "occurred_ms": 1, "available_ms": 1, "clock_domain": "service_availability", "unit": "count"}"#;
    assert_eq!(
        problem("other", event),
        "trial 'other' was given events of another trial; group the events by their trial_id"
    );
    assert_eq!(
        problem("my secret", event),
        "trial_id must be 1 to 64 ASCII letters, digits, '-', '_', '/' or '.'"
    );
}

#[test]
fn what_a_study_leaves_out_has_its_default() {
    let study = |json: &str| {
        let config: ExtractConfig = serde_json::from_str(json).unwrap();
        ExtractOptions::from(&config)
    };
    assert_eq!(study("{}"), ExtractOptions::default());
    let all = r#"{"vocabulary": ["a", "b"], "bit_target_kind": "b", "min_timing_pairs": 1,
        "min_path_actions": 2, "scroll_burst_pause_ms": 3, "allowed_typing_modes": ["touch"],
        "allowed_pointer_modes": ["assisted"]}"#;
    let read: ExtractOptions = serde_json::from_str(all).unwrap();
    assert_eq!(study(all), read);
    assert_ne!(read, ExtractOptions::default());
}
