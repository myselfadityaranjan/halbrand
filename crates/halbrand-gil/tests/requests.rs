//! Requests as they come in from Python and from the browser.

use halbrand_anor::{ExtractConfig, SourceGranularity};
use halbrand_gil::{ExtractOptions, ExtractRequest, Extraction, GilError, TrialEvents, ViewKind};
use halbrand_ithil::{IthilError, QuarantinePolicy};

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
        options: ExtractOptions::default(),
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
    assert_eq!(changed.options.min_timing_pairs, 7);
    assert_eq!(changed.options.vocabulary, full.options.vocabulary);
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
