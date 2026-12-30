//! Replay and feature extraction.

use halbrand_anor::{FeatureView, ObservationRecord, SourceGranularity};
use halbrand_gil::{descriptor_for_view, extract_view, ExtractOptions, ViewKind};
use halbrand_ithil::{
    replay_trial, to_server_clock, BatchClock, BoundedIngestionQueue, QuarantinePolicy,
    ReplayConfig, ReplaySummary,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(descriptor_for_view_json, m)?)?;
    m.add_function(wrap_pyfunction!(replay_and_extract_batch_json, m)?)?;
    m.add_function(wrap_pyfunction!(replay_bounded_queue_json, m)?)?;
    m.add_function(wrap_pyfunction!(to_server_clock_json, m)?)?;
    Ok(())
}

#[derive(Debug, Deserialize)]
struct TrialEventsInput {
    trial_id: String,
    observations: Vec<ObservationRecord>,
}

#[derive(Debug, Serialize)]
struct ReplayAndExtractItem {
    trial_id: String,
    replay: ReplaySummary,
    view: FeatureView,
}

#[pyfunction]
#[pyo3(signature = (view, options_json=None))]
fn descriptor_for_view_json(view: &str, options_json: Option<&str>) -> PyResult<String> {
    let kind = ViewKind::parse(view).map_err(to_py_err)?;
    let opts: ExtractOptions = match options_json {
        Some(raw) => serde_json::from_str(raw).map_err(to_py_err)?,
        None => ExtractOptions::default(),
    };
    let desc = descriptor_for_view(kind, &opts);
    serde_json::to_string(&desc).map_err(to_py_err)
}

/// Multi-threaded (Rayon) deterministic two-clock replay and feature extraction across a batch of trials.
#[pyfunction]
#[pyo3(signature = (trials_json, cutoff_ms, view, options_json=None, source_granularity="event_stream", quarantine_policy="quarantine", require_zero_origin=true))]
#[allow(clippy::too_many_arguments)]
fn replay_and_extract_batch_json(
    py: Python<'_>,
    trials_json: &str,
    cutoff_ms: i64,
    view: &str,
    options_json: Option<&str>,
    source_granularity: &str,
    quarantine_policy: &str,
    require_zero_origin: bool,
) -> PyResult<String> {
    let trials: Vec<TrialEventsInput> = serde_json::from_str(trials_json).map_err(to_py_err)?;
    let kind = ViewKind::parse(view).map_err(to_py_err)?;
    let opts: ExtractOptions = match options_json {
        Some(raw) => serde_json::from_str(raw).map_err(to_py_err)?,
        None => ExtractOptions::default(),
    };
    let granularity = match source_granularity {
        "event_stream" => SourceGranularity::EventStream,
        "summary_only" => SourceGranularity::SummaryOnly,
        other => {
            return Err(PyValueError::new_err(format!(
                "invalid source_granularity '{other}'"
            )))
        }
    };
    let policy = match quarantine_policy {
        "quarantine" => QuarantinePolicy::Quarantine,
        "fail_fast" => QuarantinePolicy::FailFast,
        other => {
            return Err(PyValueError::new_err(format!(
                "invalid quarantine_policy '{other}'"
            )))
        }
    };

    let cfg = ReplayConfig {
        cutoff_ms,
        quarantine_policy: policy,
        source_granularity: granularity,
        require_zero_origin,
    };

    // Release the Python GIL while Rayon processes trials in parallel.
    let results: Result<Vec<ReplayAndExtractItem>, String> = py.detach(|| {
        trials
            .par_iter()
            .map(|t| {
                let replay =
                    replay_trial(&t.trial_id, &t.observations, &cfg).map_err(|e| e.to_string())?;
                let extracted = extract_view(&replay, kind, &opts).map_err(|e| e.to_string())?;
                Ok(ReplayAndExtractItem {
                    trial_id: t.trial_id.clone(),
                    replay,
                    view: extracted,
                })
            })
            .collect()
    });

    let items = results.map_err(PyValueError::new_err)?;
    serde_json::to_string(&items).map_err(to_py_err)
}

/// Converts one received batch of device events to the server's clock.
#[pyfunction]
fn to_server_clock_json(records_json: &str, clock_json: &str) -> PyResult<String> {
    let records: Vec<ObservationRecord> = serde_json::from_str(records_json).map_err(to_py_err)?;
    let clock: BatchClock = serde_json::from_str(clock_json).map_err(to_py_err)?;
    let converted = to_server_clock(records, clock).map_err(to_py_err)?;
    serde_json::to_string(&converted).map_err(to_py_err)
}

#[pyfunction]
fn replay_bounded_queue_json(
    trial_id: &str,
    observations_json: &str,
    capacity: usize,
    cutoff_ms: i64,
) -> PyResult<String> {
    let obs: Vec<ObservationRecord> = serde_json::from_str(observations_json).map_err(to_py_err)?;
    let mut queue = BoundedIngestionQueue::new(capacity);
    queue.push_batch(obs);
    let summary = queue
        .replay_trial_checked(trial_id, &ReplayConfig::at_cutoff(cutoff_ms))
        .map_err(to_py_err)?;
    let out = serde_json::json!({
        "ingestion": queue.report(),
        "replay": summary,
    });
    serde_json::to_string(&out).map_err(to_py_err)
}
