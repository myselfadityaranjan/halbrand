//! `silvertine` — Performance benchmark harness for Halbrand's Rust computational core.

use std::collections::BTreeMap;

use halbrand_anor::{ClockDomain, InputMode, ObservationRecord, PhysicalUnit};

/// Generates a deterministic stream of `n_events` content-free behavioral observations.
pub fn synthetic_event_stream(trial_id: &str, n_events: usize) -> Vec<ObservationRecord> {
    let kinds = ["read", "open", "point", "scroll", "wait"];
    (0..n_events)
        .map(|i| {
            let t = (i as i64) * 15;
            ObservationRecord {
                trial_id: trial_id.to_string(),
                stream_id: "main".to_string(),
                seq: i as u64,
                event_kind: kinds[i % kinds.len()].to_string(),
                occurred_ms: t,
                available_ms: t + 10,
                clock_domain: ClockDomain::ServiceAvailability,
                unit: PhysicalUnit::Count,
                value: if kinds[i % kinds.len()] == "scroll" {
                    Some(if i % 2 == 0 { 12.0 } else { -12.0 })
                } else {
                    None
                },
                dx: None,
                dy: None,
                segment_id: 0,
                input_mode: InputMode::Programmatic,
                quality_flags: vec![],
                revision: 1,
            }
        })
        .collect()
}

/// Generates a deterministic Minimum p-Union feasibility panel with `n_groups` viable blocks.
pub fn synthetic_frontier_panel(
    n_groups: usize,
) -> (BTreeMap<String, Vec<(String, String)>>, BTreeMap<String, String>) {
    let mut groups = BTreeMap::new();
    let mut outsiders = BTreeMap::new();
    for i in 0..n_groups {
        let k1 = format!("k{:02}", i);
        let k2 = format!("k{:02}", (i + 1) % n_groups);
        groups.insert(
            format!("blk-{i:02}"),
            vec![(k1.clone(), "A".to_string()), (k2, "B".to_string())],
        );
        if i % 2 == 0 {
            outsiders.insert(format!("out-{i:02}"), k1);
        }
    }
    (groups, outsiders)
}
