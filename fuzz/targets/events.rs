//! Recorded events and a request for features, as the browser package and Python pass them on. The
//! first line is the request, the rest are the trials.

#![no_main]

use halbrand_anor::read_json;
use halbrand_gil::{ExtractRequest, Extraction, TrialEvents};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let Some((request, trials)) = text.split_once('\n') else {
        return;
    };
    let Ok(request) = read_json::<ExtractRequest>("request", request) else {
        return;
    };
    let Ok(trials) = read_json::<Vec<TrialEvents>>("trials", trials) else {
        return;
    };
    let Ok(extraction) = Extraction::new(&request) else {
        return;
    };
    for trial in &trials {
        let Ok(rows) = extraction.rows(trial) else {
            assert!(extraction.with_replays(trial).is_err());
            continue;
        };
        for row in &rows {
            assert!(row.values.iter().all(|value| value.is_finite()), "{row:?}");
            assert_eq!(row.values.len(), row.validity_mask.len());
        }
        // The order in which events are passed on changes nothing.
        let mut turned = trial.clone();
        turned.observations.reverse();
        assert_eq!(extraction.rows(&turned).unwrap(), rows);
    }
});
