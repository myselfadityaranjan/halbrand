//! The page that explains the features must agree with the code, number by number.

use halbrand_anor::{AssessmentState, InputMode, ObservationRecord};
use halbrand_gil::{descriptor_for_view, extract_view, ExtractOptions, ViewKind};
use halbrand_ithil::{replay_trial, ReplayConfig, ReplaySummary};

const PAGE: &str = include_str!("../../../docs/features.md");

/// The cells of the first table whose heading starts with `first_column`.
fn table(first_column: &str) -> Vec<Vec<&'static str>> {
    PAGE.lines()
        .skip_while(|line| !line.starts_with(&format!("| {first_column} |")))
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .map(|line| {
            let cells = line.trim_matches('|').split('|');
            cells.map(str::trim).collect()
        })
        .collect()
}

fn example() -> Vec<ObservationRecord> {
    let number = |cell: &str| (!cell.is_empty()).then(|| cell.parse::<f64>().unwrap());
    table("seq")
        .into_iter()
        .map(|row| {
            let mut event: ObservationRecord = serde_json::from_value(serde_json::json!({
                "trial_id": "t",
                "stream_id": "main",
                "seq": row[0].parse::<u64>().unwrap(),
                "event_kind": row[1],
                "occurred_ms": row[2].parse::<i64>().unwrap(),
                "available_ms": row[2].parse::<i64>().unwrap(),
                "clock_domain": "service_availability",
                "unit": "count",
                "segment_id": 0,
                "input_mode": "mouse_keyboard",
                "quality_flags": [],
                "revision": 1,
            }))
            .unwrap();
            [event.value, event.dx, event.dy] = [3, 4, 5].map(|i| number(row[i]));
            event
        })
        .collect()
}

fn replay(events: &[ObservationRecord]) -> ReplaySummary {
    replay_trial("t", events, &ReplayConfig::at_cutoff(5000)).unwrap()
}

#[test]
fn every_table_shows_the_names_units_meanings_and_values_of_its_view() {
    let events = example();
    assert_eq!(events.len(), 12);
    let options = ExtractOptions {
        vocabulary: vec!["read".into(), "open".into()],
        ..ExtractOptions::default()
    };
    for view in ViewKind::ALL {
        let descriptor = descriptor_for_view(view, &options).unwrap();
        let found = extract_view(&replay(&events), view, &options).unwrap();
        assert!(found.validity_mask.iter().all(|valid| *valid));
        let mut expected = String::from(
            "\n| Name | Unit | What it measures | Example |\n| --- | --- | --- | --- |\n",
        );
        for (i, name) in descriptor.feature_names.iter().enumerate() {
            let unit = serde_json::to_value(descriptor.units[i]).unwrap();
            let unit = unit.as_str().unwrap();
            let meaning = &descriptor.feature_meanings[i];
            let value = (found.values[i] * 1000.0).round() / 1000.0;
            expected += &format!("| `{name}` | {unit} | {meaning} | {value} |\n");
        }
        let heading = format!("\n## `{}`\n", view.canonical_name());
        let section = PAGE
            .split_once(&heading)
            .expect("a section for each view")
            .1;
        let section = section.split("\n## ").next().unwrap();
        assert!(
            section.contains(&expected),
            "{view:?} needs this table:\n{expected}"
        );
    }
}

#[test]
fn every_reason_for_a_missing_result_is_explained() {
    let mut events = example();
    events
        .iter_mut()
        .for_each(|e| e.input_mode = InputMode::Unknown);
    for view in ViewKind::ALL {
        let descriptor = descriptor_for_view(view, &ExtractOptions::default()).unwrap();
        for trial in [&[][..], &events] {
            let found = extract_view(&replay(trial), view, &ExtractOptions::default()).unwrap();
            if let Some(reason) = found.reason {
                assert!(PAGE.contains(&format!("`{reason}`")), "{view:?}: {reason}");
            } else {
                assert!(descriptor
                    .supported_input_modes
                    .contains(&InputMode::Unknown));
            }
        }
    }
}

#[test]
fn only_conflicting_versions_degrade_a_result() {
    for sentence in [
        "If an event arrived in conflicting versions, it is `degraded`, whatever the numbers say.",
        "Lost events alone never make a result `degraded`, and events lost at the end of a \
         recording do not even leave a gap.",
    ] {
        assert!(PAGE.contains(sentence), "{sentence}");
    }
    let whole = example();
    let lost = [&whole[..3], &whole[5..]].concat();
    let cut_off = whole[..9].to_vec();
    let mut conflict = whole.clone();
    conflict.push(ObservationRecord {
        event_kind: "wait".into(),
        ..whole[0].clone()
    });
    for (events, gaps, degraded) in [(lost, 1, false), (cut_off, 0, false), (conflict, 1, true)] {
        let replay = replay(&events);
        assert_eq!(replay.gaps.len(), gaps);
        for view in ViewKind::ALL {
            let found = extract_view(&replay, view, &ExtractOptions::default()).unwrap();
            assert_eq!(
                found.state == AssessmentState::Degraded,
                degraded,
                "{view:?}"
            );
        }
    }
}

#[test]
fn the_settings_and_their_defaults_are_listed() {
    let defaults = serde_json::to_value(ExtractOptions::default()).unwrap();
    let defaults = defaults.as_object().unwrap();
    let listed = table("Setting");
    assert_eq!(listed.len(), defaults.len());
    for row in listed {
        let default = &defaults[row[0].trim_matches('`')];
        assert_eq!(row[1].trim_matches('`'), default.to_string(), "{}", row[0]);
    }
}
