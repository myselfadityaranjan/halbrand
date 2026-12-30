//! Replay and feature extraction.

use halbrand_anor::ObservationRecord;
use halbrand_gil::{
    descriptor_for_view, ExtractOptions, ExtractRequest, Extraction, GilResult, TrialEvents,
    ViewKind,
};
use halbrand_ithil::{to_server_clock, BatchClock, BoundedIngestionQueue, ReplayConfig};
use pyo3::prelude::*;
use rayon::prelude::*;
use serde::Serialize;

use crate::errors::{detached, raise, to_py_err};

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(descriptor_for_view_json, m)?)?;
    m.add_function(wrap_pyfunction!(extract_features_json, m)?)?;
    m.add_function(wrap_pyfunction!(replay_and_extract_json, m)?)?;
    m.add_function(wrap_pyfunction!(replay_bounded_queue_json, m)?)?;
    m.add_function(wrap_pyfunction!(to_server_clock_json, m)?)?;
    Ok(())
}

#[pyfunction]
#[pyo3(signature = (view, options_json=None))]
fn descriptor_for_view_json(
    py: Python<'_>,
    view: &str,
    options_json: Option<&str>,
) -> PyResult<String> {
    detached(py, || {
        let kind = ViewKind::parse(view).map_err(raise)?;
        let options: ExtractOptions = match options_json {
            Some(raw) => serde_json::from_str(raw).map_err(to_py_err)?,
            None => ExtractOptions::default(),
        };
        let descriptor = descriptor_for_view(kind, &options).map_err(raise)?;
        serde_json::to_string(&descriptor).map_err(to_py_err)
    })
}

/// Extracts every view at every cutoff, with one table for each pair and no events.
#[pyfunction]
fn extract_features_json(
    py: Python<'_>,
    trials_json: &str,
    request_json: &str,
) -> PyResult<String> {
    detached(py, || {
        let (extraction, trials) = read_request(trials_json, request_json)?;
        let rows = for_each_trial(&trials, |trial| extraction.rows(trial))?;
        serde_json::to_string(&extraction.tables(rows)).map_err(to_py_err)
    })
}

/// Like `extract_features_json`, but returns every result with the replay it was measured on.
#[pyfunction]
fn replay_and_extract_json(
    py: Python<'_>,
    trials_json: &str,
    request_json: &str,
) -> PyResult<String> {
    detached(py, || {
        let (extraction, trials) = read_request(trials_json, request_json)?;
        let found = for_each_trial(&trials, |trial| extraction.with_replays(trial))?;
        serde_json::to_string(&found.concat()).map_err(to_py_err)
    })
}

fn read_request(trials_json: &str, request_json: &str) -> PyResult<(Extraction, Vec<TrialEvents>)> {
    let request: ExtractRequest = serde_json::from_str(request_json).map_err(to_py_err)?;
    let extraction = Extraction::new(&request).map_err(raise)?;
    let trials = serde_json::from_str(trials_json).map_err(to_py_err)?;
    Ok((extraction, trials))
}

/// Spreads the trials over all cores and keeps their order. The first bad trial is the one named.
fn for_each_trial<T: Send>(
    trials: &[TrialEvents],
    extract: impl Fn(&TrialEvents) -> GilResult<T> + Send + Sync,
) -> PyResult<Vec<T>> {
    let found: Vec<GilResult<T>> = trials.par_iter().map(extract).collect();
    found.into_iter().collect::<GilResult<_>>().map_err(raise)
}

/// Converts one received batch of device events to the server's clock.
#[pyfunction]
fn to_server_clock_json(py: Python<'_>, records_json: &str, clock_json: &str) -> PyResult<String> {
    detached(py, || {
        let records: Vec<ObservationRecord> =
            serde_json::from_str(records_json).map_err(to_py_err)?;
        let clock: BatchClock = serde_json::from_str(clock_json).map_err(to_py_err)?;
        let converted = to_server_clock(records, clock).map_err(to_py_err)?;
        serde_json::to_string(&converted).map_err(to_py_err)
    })
}

#[pyfunction]
fn replay_bounded_queue_json(
    py: Python<'_>,
    trial_id: &str,
    observations_json: &str,
    capacity: usize,
    cutoff_ms: i64,
) -> PyResult<String> {
    #[derive(Serialize)]
    struct Output {
        ingestion: halbrand_ithil::IngestionReport,
        replay: halbrand_ithil::ReplaySummary,
    }
    detached(py, || {
        let observations: Vec<ObservationRecord> =
            serde_json::from_str(observations_json).map_err(to_py_err)?;
        let mut queue = BoundedIngestionQueue::new(capacity);
        queue.push_batch(observations);
        let output = Output {
            ingestion: queue.report(),
            replay: queue
                .replay_trial_checked(trial_id, &ReplayConfig::at_cutoff(cutoff_ms))
                .map_err(to_py_err)?,
        };
        serde_json::to_string(&output).map_err(to_py_err)
    })
}
