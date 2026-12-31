//! `halbrand-wasm`: the replay and feature extraction of `ithil` and `gil`, for browsers and Node.js.
//!
//! Requests and results are the same JSON as in the Python module, so both return the same text for
//! the same recording.

use halbrand_anor::{
    read_json, verify_bundle_compatibility, BundleCompatibilitySpec, ObservationRecord,
};
use halbrand_gil::{
    descriptor_for_view, ExtractOptions, ExtractRequest, Extraction, GilResult, TrialEvents,
    ViewKind,
};
use halbrand_ithil::{to_server_clock, BatchClock};
use wasm_bindgen::prelude::*;

type JsResult<T> = Result<T, JsError>;

#[wasm_bindgen]
pub fn wasm_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[wasm_bindgen]
pub fn descriptor_for_view_json(view_name: &str, options_json: Option<String>) -> JsResult<String> {
    let options: ExtractOptions = match options_json {
        Some(raw) => read_json("options", &raw)?,
        None => ExtractOptions::default(),
    };
    let descriptor = descriptor_for_view(ViewKind::parse(view_name)?, &options)?;
    Ok(serde_json::to_string(&descriptor)?)
}

#[wasm_bindgen]
pub fn verify_bundle_compatibility_json(expected_json: &str, actual_json: &str) -> JsResult<bool> {
    let expected: BundleCompatibilitySpec = read_json("expected", expected_json)?;
    let actual: BundleCompatibilitySpec = read_json("actual", actual_json)?;
    verify_bundle_compatibility(&expected, &actual)?;
    Ok(true)
}

/// Extracts every view at every cutoff, with one table for each pair and no events.
#[wasm_bindgen]
pub fn extract_features_json(trials_json: &str, request_json: &str) -> JsResult<String> {
    let (extraction, trials) = read_request(trials_json, request_json)?;
    let rows = trials
        .iter()
        .map(|trial| extraction.rows(trial))
        .collect::<GilResult<_>>()?;
    extraction.check_vocabulary(&trials)?;
    Ok(serde_json::to_string(&extraction.tables(rows))?)
}

/// Like `extract_features_json`, but returns every result with the replay it was measured on.
#[wasm_bindgen]
pub fn replay_and_extract_json(trials_json: &str, request_json: &str) -> JsResult<String> {
    let (extraction, trials) = read_request(trials_json, request_json)?;
    let found = trials
        .iter()
        .map(|trial| extraction.with_replays(trial))
        .collect::<GilResult<Vec<_>>>()?;
    extraction.check_vocabulary(&trials)?;
    Ok(serde_json::to_string(&found.concat())?)
}

fn read_request(trials_json: &str, request_json: &str) -> JsResult<(Extraction, Vec<TrialEvents>)> {
    let request: ExtractRequest = read_json("request", request_json)?;
    let extraction = Extraction::new(&request)?;
    Ok((extraction, read_json("trials", trials_json)?))
}

/// Converts one received batch of device events to the server's clock.
#[wasm_bindgen]
pub fn to_server_clock_json(records_json: &str, clock_json: &str) -> JsResult<String> {
    let records: Vec<ObservationRecord> = read_json("records", records_json)?;
    let clock: BatchClock = read_json("clock", clock_json)?;
    Ok(serde_json::to_string(&to_server_clock(records, clock)?)?)
}
