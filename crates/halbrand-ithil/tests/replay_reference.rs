//! Replay of random recordings, checked against a slow version written straight from the rules.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::{
    AssessmentState, ClockDomain, InputMode, ObservationRecord, PhysicalUnit, QualityFlag,
};
use halbrand_ithil::{replay_trial, IthilError, QuarantinePolicy, ReplayConfig, ReplaySummary};
use proptest::option::weighted;
use proptest::prelude::*;
use proptest::sample::select;

const INTERRUPTIONS: [QualityFlag; 4] = [
    QualityFlag::PrivacyBoundary,
    QualityFlag::PrivacyInterruption,
    QualityFlag::CollectionGap,
    QualityFlag::SegmentReset,
];

/// Few values for everything, so that copies, conflicts and gaps are common.
fn record() -> impl Strategy<Value = ObservationRecord> {
    let flag = select(vec![
        QualityFlag::PrivacyBoundary,
        QualityFlag::PrivacyInterruption,
        QualityFlag::CollectionGap,
        QualityFlag::SegmentReset,
        QualityFlag::AutomatedInsert,
    ]);
    (
        (select(vec!["main", "side"]), 0..7u64, 1..4u32),
        (select(vec!["read", "open"]), weighted(0.2, -1..2i32)),
        (0..5i64, 0..5i64, weighted(0.3, 0..3i64)),
        (weighted(0.1, Just(1u32)), weighted(0.1, flag)),
    )
        .prop_map(
            |(place, what, (occurred, delay, device_ms), (segment, flag))| ObservationRecord {
                trial_id: "t".into(),
                stream_id: place.0.into(),
                seq: place.1,
                event_kind: what.0.into(),
                occurred_ms: 100 * occurred,
                available_ms: 100 * (occurred + delay),
                device_ms,
                clock_domain: match device_ms {
                    Some(_) => ClockDomain::MappedCrossClock,
                    None => ClockDomain::ServiceAvailability,
                },
                unit: PhysicalUnit::Count,
                value: what.1.map(f64::from),
                dx: None,
                dy: None,
                segment_id: segment.unwrap_or(0),
                input_mode: InputMode::MouseKeyboard,
                quality_flags: flag.into_iter().collect(),
                revision: place.2,
            },
        )
}

fn recording() -> impl Strategy<Value = Vec<ObservationRecord>> {
    prop::collection::vec(record(), 0..25)
}

fn config() -> impl Strategy<Value = ReplayConfig> {
    (0..10i64, any::<bool>()).prop_map(|(step, require_zero_origin)| ReplayConfig {
        require_zero_origin,
        ..ReplayConfig::at_cutoff(100 * step)
    })
}

/// Everything two copies of one event share, as text.
fn identity(event: &ObservationRecord) -> String {
    let mut event = event.clone();
    event.available_ms = 0;
    if event.device_ms.is_some() {
        event.occurred_ms = 0;
    }
    format!("{event:?}")
}

type Gap = (String, u64, u64, &'static str);

#[derive(Debug, Default, PartialEq)]
struct Expected {
    runs: BTreeMap<String, Vec<Vec<ObservationRecord>>>,
    gaps: Vec<Gap>,
    duplicates: usize,
    superseded: usize,
    quarantined: Vec<(String, u64, u32)>,
}

fn reference(records: &[ObservationRecord], config: &ReplayConfig) -> Expected {
    let arrived: Vec<_> = records
        .iter()
        .filter(|r| r.available_ms <= config.cutoff_ms)
        .collect();
    let mut expected = Expected {
        duplicates: arrived.len()
            - arrived
                .iter()
                .map(|r| identity(r))
                .collect::<BTreeSet<_>>()
                .len(),
        ..Expected::default()
    };
    for stream in ["main", "side"] {
        if !arrived.iter().any(|r| r.stream_id == stream) {
            continue;
        }
        let mut runs: Vec<Vec<ObservationRecord>> = Vec::new();
        let mut last: Option<ObservationRecord> = None;
        for seq in 0..7 {
            let copies: Vec<_> = arrived
                .iter()
                .filter(|r| r.stream_id == stream && r.seq == seq)
                .collect();
            let Some(newest) = copies.iter().map(|r| r.revision).max() else {
                continue;
            };
            let distinct = |newest_only: bool| {
                copies
                    .iter()
                    .filter(|r| (r.revision == newest) == newest_only)
                    .map(|r| identity(r))
                    .collect::<BTreeSet<_>>()
                    .len()
            };
            expected.superseded += distinct(false);
            if distinct(true) > 1 {
                expected.quarantined.push((stream.into(), seq, newest));
                continue;
            }
            let event = copies
                .iter()
                .filter(|r| r.revision == newest)
                .min_by_key(|r| (r.available_ms, r.occurred_ms))
                .map(|r| (**r).clone())
                .unwrap();

            let mut gaps: Vec<Gap> = Vec::new();
            let next = last.as_ref().map_or(0, |e| e.seq + 1);
            if seq != next && last.is_some() {
                gaps.push((stream.into(), next, seq, "missing_sequence_gap"));
            }
            if seq != next && last.is_none() && config.require_zero_origin {
                gaps.push((stream.into(), 0, seq, "missing_initial_predecessor"));
            }
            let flagged = INTERRUPTIONS
                .iter()
                .any(|flag| event.quality_flags.contains(flag));
            if flagged {
                gaps.push((stream.into(), seq, seq, "privacy_or_collection_boundary"));
            } else if last
                .as_ref()
                .is_some_and(|e| e.segment_id != event.segment_id)
            {
                gaps.push((stream.into(), seq, seq, "segment_changed"));
            }
            if runs.is_empty() || !gaps.is_empty() {
                runs.push(Vec::new());
            }
            runs.last_mut().unwrap().push(event.clone());
            expected.gaps.append(&mut gaps);
            last = Some(event);
        }
        expected.runs.insert(stream.into(), runs);
    }
    expected
}

fn found(summary: &ReplaySummary) -> Expected {
    let reasons = [
        "missing_sequence_gap",
        "missing_initial_predecessor",
        "privacy_or_collection_boundary",
        "segment_changed",
    ];
    Expected {
        runs: summary
            .streams
            .iter()
            .map(|(id, stream)| {
                let runs = stream.segments.iter().map(|run| run.events.clone());
                (id.clone(), runs.collect())
            })
            .collect(),
        gaps: summary
            .gaps
            .iter()
            .map(|g| {
                let reason = reasons.into_iter().find(|r| *r == g.reason).unwrap();
                (g.stream_id.clone(), g.expected_seq, g.observed_seq, reason)
            })
            .collect(),
        duplicates: summary.duplicates_deduplicated,
        superseded: summary.superseded_revisions,
        quarantined: summary
            .quarantined
            .iter()
            .map(|q| (q.stream_id.clone(), q.seq, q.revision))
            .collect(),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn replay_follows_the_rules(records in recording(), config in config()) {
        let summary = replay_trial("t", &records, &config).unwrap();
        let expected = reference(&records, &config);
        prop_assert_eq!(&found(&summary), &expected);

        let used: Vec<_> = expected.runs.values().flatten().flatten().collect();
        prop_assert_eq!(summary.visible_events(), used.clone());
        prop_assert_eq!(summary.total_visible_events, used.len());
        prop_assert_eq!(summary.max_available_ms, used.iter().map(|e| e.available_ms).max().unwrap_or(0));
        prop_assert_eq!(summary.total_input_events, records.len());
        let late = records.iter().filter(|r| r.available_ms > config.cutoff_ms).count();
        prop_assert_eq!(summary.late_excluded_events, late);
        let state = match (expected.quarantined.len(), used.len()) {
            (0, 0) => AssessmentState::Insufficient,
            (0, _) => AssessmentState::Issued,
            _ => AssessmentState::Degraded,
        };
        prop_assert_eq!(summary.state, state);

        let strict = ReplayConfig { quarantine_policy: QuarantinePolicy::FailFast, ..config };
        match replay_trial("t", &records, &strict) {
            Ok(same) => prop_assert_eq!(same, summary),
            Err(IthilError::ConflictingDuplicate { stream_id, seq, revision, .. }) => {
                prop_assert_eq!(Some(&(stream_id, seq, revision)), expected.quarantined.first());
            }
            Err(other) => prop_assert!(false, "{}", other),
        }
    }

    #[test]
    fn input_order_does_not_matter(
        (records, shuffled) in recording().prop_flat_map(|r| (Just(r.clone()), Just(r).prop_shuffle())),
        config in config(),
    ) {
        prop_assert_eq!(replay_trial("t", &shuffled, &config), replay_trial("t", &records, &config));
    }

    #[test]
    fn records_that_have_not_arrived_change_nothing(records in recording(), config in config()) {
        let mut arrived = records.clone();
        arrived.retain(|r| r.available_ms <= config.cutoff_ms);
        let mut online = replay_trial("t", &arrived, &config).unwrap();
        let later = replay_trial("t", &records, &config).unwrap();
        online.total_input_events = later.total_input_events;
        online.late_excluded_events = later.late_excluded_events;
        prop_assert_eq!(online, later);
    }

    /// `resent` picks events to send again, how much later they arrive, and how much later the new
    /// estimate places them.
    #[test]
    fn sending_events_again_changes_only_the_number_of_copies(
        records in recording(),
        resent in prop::collection::vec((any::<prop::sample::Index>(), 0..600i64, 0..600i64), 0..10),
        config in config(),
    ) {
        let mut all = records.clone();
        if !records.is_empty() {
            for (index, delay, shift) in resent {
                let mut copy = index.get(&records).clone();
                copy.available_ms += delay;
                if copy.device_ms.is_some() {
                    copy.occurred_ms += shift.min(delay);
                }
                all.push(copy);
            }
        }
        let once = replay_trial("t", &records, &config).unwrap();
        let mut again = replay_trial("t", &all, &config).unwrap();
        let copies = all[records.len()..].iter().filter(|r| r.available_ms <= config.cutoff_ms);
        prop_assert_eq!(again.duplicates_deduplicated, once.duplicates_deduplicated + copies.count());
        again.duplicates_deduplicated = once.duplicates_deduplicated;
        again.total_input_events = once.total_input_events;
        again.late_excluded_events = once.late_excluded_events;
        prop_assert_eq!(again, once);
    }
}
