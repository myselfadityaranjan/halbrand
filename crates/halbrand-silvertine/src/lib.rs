//! `silvertine`: made-up inputs for the benchmarks of Halbrand's Rust core.

use std::collections::BTreeSet;

use halbrand_anor::{ClockDomain, InputMode, ObservationRecord, PhysicalUnit};
use halbrand_estel::FrontierTable;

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

/// A frontier table with `n_groups` groups, each with a key of its own and `shared` others.
///
/// The keys overlap at random, each has one label, and half of them belong to an outsider. So no
/// group is impossible or free of charge by design, and the solver has to weigh overlapping costs.
pub fn synthetic_frontier_table(n_groups: usize, shared: usize) -> FrontierTable {
    // A linear congruential generator, so that every run measures the same table.
    let mut state = 111u64;
    let mut draw = |bound: usize| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 33) % bound as u64) as usize
    };
    let keys = n_groups * 2;
    let row = |k: usize| (format!("k{k:04}"), ["A", "B"][k % 2].to_string());
    let groups = (0..n_groups)
        .map(|g| {
            let others: Vec<_> = (0..shared).map(|_| row(draw(keys))).collect();
            (format!("g{g:04}"), [vec![row(g)], others].concat())
        })
        .collect();
    let outsiders = (0..keys)
        .step_by(2)
        .map(|k| (format!("o{k:04}"), Some(row(k).0)))
        .collect();
    FrontierTable::new(groups, BTreeSet::new(), outsiders).expect("every group has rows")
}

#[cfg(test)]
mod tests {
    use halbrand_estel::{compute_frontier, FrontierMethod, FrontierStatus, Limits, SolverConfig};

    use super::synthetic_frontier_table;

    /// A benchmark on an impossible or trivial table would only time an early exit.
    #[test]
    fn frontier_benchmarks_measure_real_problems() {
        for (n, method) in [
            (12, FrontierMethod::GroupUnions),
            (50, FrontierMethod::ExactBranchAndBound),
            (175, FrontierMethod::ExactBranchAndBound),
        ] {
            let table = synthetic_frontier_table(n, 2);
            let report =
                compute_frontier(&table, &SolverConfig::default(), Limits::default()).unwrap();
            assert_eq!(report.status, FrontierStatus::Exact);
            assert_eq!((report.method, report.groups), (method, n));
            assert!(report.blocked_groups.is_empty());
            assert!(report.curve[1].minimum < report.curve[n].minimum);
        }
    }
}
