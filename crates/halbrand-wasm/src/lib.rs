//! `halbrand-wasm` — WebAssembly target compiling `anor`, `ithil`, and `gil`
//! directly for browser and Node.js hosts so live client feature extraction
//! matches offline Rust/Python pipelines bit-for-bit.

use halbrand_anor::{
    verify_bundle_compatibility, BundleCompatibilitySpec, ObservationRecord, SourceGranularity,
};
use halbrand_gil::{descriptor_for_view, extract_view, ExtractOptions, ViewKind};
use halbrand_ithil::{replay_trial, QuarantinePolicy, ReplayConfig};
use serde::Serialize;
use wasm_bindgen::prelude::*;

#[derive(Serialize)]
struct WasmReplayExtractOutput {
    trial_id: String,
    replay: halbrand_ithil::ReplaySummary,
    view: halbrand_anor::FeatureView,
}

fn to_js_err<E: std::fmt::Display>(err: E) -> JsValue {
    JsValue::from_str(&err.to_string())
}

#[wasm_bindgen]
pub fn wasm_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[wasm_bindgen]
pub fn descriptor_for_view_json(
    view_name: &str,
    options_json: Option<String>,
) -> Result<String, JsValue> {
    let kind = ViewKind::parse(view_name).map_err(to_js_err)?;
    let opts: ExtractOptions = match options_json {
        Some(raw) if !raw.is_empty() => serde_json::from_str(&raw).map_err(to_js_err)?,
        _ => ExtractOptions::default(),
    };
    let desc = descriptor_for_view(kind, &opts);
    serde_json::to_string(&desc).map_err(to_js_err)
}

#[wasm_bindgen]
pub fn verify_bundle_compatibility_json(
    expected_json: &str,
    actual_json: &str,
) -> Result<bool, JsValue> {
    let expected: BundleCompatibilitySpec =
        serde_json::from_str(expected_json).map_err(to_js_err)?;
    let actual: BundleCompatibilitySpec = serde_json::from_str(actual_json).map_err(to_js_err)?;
    verify_bundle_compatibility(&expected, &actual).map_err(to_js_err)?;
    Ok(true)
}

#[wasm_bindgen]
pub fn replay_and_extract_json(
    trial_id: &str,
    observations_json: &str,
    cutoff_ms: f64,
    view_name: &str,
    options_json: Option<String>,
    source_granularity: &str,
) -> Result<String, JsValue> {
    let obs: Vec<ObservationRecord> = serde_json::from_str(observations_json).map_err(to_js_err)?;
    let kind = ViewKind::parse(view_name).map_err(to_js_err)?;
    let opts: ExtractOptions = match options_json {
        Some(raw) if !raw.is_empty() => serde_json::from_str(&raw).map_err(to_js_err)?,
        _ => ExtractOptions::default(),
    };
    let granularity = match source_granularity {
        "event_stream" => SourceGranularity::EventStream,
        "summary_only" => SourceGranularity::SummaryOnly,
        other => {
            return Err(JsValue::from_str(&format!(
                "invalid source_granularity '{other}'"
            )))
        }
    };
    let cfg = ReplayConfig {
        cutoff_ms: cutoff_ms as i64,
        quarantine_policy: QuarantinePolicy::Quarantine,
        source_granularity: granularity,
        require_zero_origin: true,
    };
    let replay = replay_trial(trial_id, &obs, &cfg).map_err(to_js_err)?;
    let view = extract_view(&replay, kind, &opts).map_err(to_js_err)?;
    let out = WasmReplayExtractOutput {
        trial_id: trial_id.to_string(),
        replay,
        view,
    };
    serde_json::to_string(&out).map_err(to_js_err)
}
