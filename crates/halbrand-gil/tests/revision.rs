//! Ties the numbers to the revision that is stored with every model.

use halbrand_anor::{sha256_hex, ObservationRecord};
use halbrand_gil::{extract_view, ExtractOptions, ViewKind, GIL_EXTRACTOR_REVISION};
use halbrand_ithil::{replay_trial, ReplayConfig};

/// A plain generator, so that the recordings never depend on the version of a crate.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }

    fn pick(&mut self, items: &[&'static str]) -> &'static str {
        items[self.below(items.len() as u64) as usize]
    }

    fn movement(&mut self) -> f64 {
        (self.below(2001) as f64 - 1000.0) / 7.0
    }
}

fn recording(numbers: &mut Numbers) -> Vec<ObservationRecord> {
    let mut events = Vec::new();
    for stream in ["main", "side"].iter().take(1 + numbers.below(2) as usize) {
        let (mut at, mut seq) = (numbers.below(300), 0);
        for _ in 0..numbers.below(20) {
            at += numbers.below(400);
            let event = serde_json::json!({
                "trial_id": "t",
                "stream_id": stream,
                "seq": seq,
                "event_kind": numbers.pick(&["read", "open", "point", "key_press", "key_press",
                    "scroll", "scroll", "pointer_move", "pointer_move", "other"]),
                "occurred_ms": at,
                "available_ms": at + numbers.below(200),
                "clock_domain": "service_availability",
                "unit": "count",
                "value": numbers.movement(),
                "dx": numbers.movement(),
                "dy": numbers.movement(),
                "segment_id": numbers.below(40) / 39,
                "input_mode": numbers.pick(&["mouse_keyboard", "mouse_keyboard",
                    "mouse_keyboard", "mouse_keyboard", "touch", "programmatic", "assisted"]),
                "quality_flags": [],
                "revision": 1,
            });
            events.push(serde_json::from_value(event).unwrap());
            seq += 1 + numbers.below(20) / 19;
        }
    }
    events
}

#[test]
fn a_changed_number_needs_a_new_revision() {
    let mut numbers = Numbers(111);
    let mut keys = String::new();
    for _ in 0..500 {
        let events = recording(&mut numbers);
        for cutoff_ms in [500, 3000] {
            let replay = replay_trial("t", &events, &ReplayConfig::at_cutoff(cutoff_ms)).unwrap();
            for view in ViewKind::ALL {
                let found = extract_view(&replay, view, &ExtractOptions::default()).unwrap();
                let key = (found.exact_key, found.input_key, found.state, found.reason);
                keys += &format!("{key:?}\n");
            }
        }
    }
    assert_eq!(
        (GIL_EXTRACTOR_REVISION, sha256_hex(keys.as_bytes()).as_str()),
        (
            "gil-1.2.0",
            "96b089bca1ef72a4aa2499ebb336f5d6c66d834149239f38e71bedeaf026522e"
        ),
        "a view returns other numbers or keys than before: raise GIL_EXTRACTOR_REVISION and \
         update this pair"
    );
}
