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
                device_ms: None,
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

/// The `(key, label)` rows of each block, and the key of each outsider.
pub type FrontierPanel = (
    BTreeMap<String, Vec<(String, String)>>,
    BTreeMap<String, String>,
);

/// Generates a solvable Minimum p-Union panel whose width is `n_groups`.
///
/// Neighbouring blocks share a key, and each key has one label, so no block is blocked and the
/// solver has to weigh overlapping outsider costs.
pub fn synthetic_frontier_panel(n_groups: usize) -> FrontierPanel {
    let row = |i: usize| {
        (
            format!("k{i:02}"),
            if i % 2 == 0 { "A" } else { "B" }.to_string(),
        )
    };
    let mut groups = BTreeMap::new();
    let mut outsiders = BTreeMap::new();
    for i in 0..n_groups {
        groups.insert(format!("blk-{i:02}"), vec![row(i), row((i + 1) % n_groups)]);
        for copy in 0..(i * 7) % 4 {
            outsiders.insert(format!("out-{i:02}-{copy}"), row(i).0);
        }
    }
    (groups, outsiders)
}

#[cfg(test)]
mod tests {
    use halbrand_estel::{compute_frontier, FrontierStatus, SolverConfig};

    use super::synthetic_frontier_panel;

    /// A benchmark on an impossible or trivial panel would only time an early exit.
    #[test]
    fn frontier_benchmarks_measure_real_problems() {
        for (n, method, config) in [
            (12, "key_subsets", SolverConfig::lab_strict()),
            (18, "exact_branch_and_bound", SolverConfig::default()),
        ] {
            let (groups, outsiders) = synthetic_frontier_panel(n);
            let report = compute_frontier(&groups, &outsiders, config).unwrap();
            assert_eq!(report.status, FrontierStatus::Exact);
            assert_eq!((report.method.as_str(), report.width), (method, n));
            assert!(report.blocked_groups.is_empty());
            assert!(
                report.subsets_examined >= 4096,
                "{}",
                report.subsets_examined
            );
            assert_eq!(report.curve[n].minimum, Some(outsiders.len()));
        }
    }
}
