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

use crate::convert::{count, read, to_json};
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
            Some(raw) => read("options", raw)?,
            None => ExtractOptions::default(),
        };
        let descriptor = descriptor_for_view(kind, &options).map_err(raise)?;
        to_json(&descriptor)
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
        extraction.check_vocabulary(&trials).map_err(raise)?;
        to_json(&extraction.tables(rows))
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
        extraction.check_vocabulary(&trials).map_err(raise)?;
        to_json(&found.concat())
    })
}

fn read_request(trials_json: &str, request_json: &str) -> PyResult<(Extraction, Vec<TrialEvents>)> {
    let request: ExtractRequest = read("request", request_json)?;
    let extraction = Extraction::new(&request).map_err(raise)?;
    let trials = read("trials", trials_json)?;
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
        let records: Vec<ObservationRecord> = read("records", records_json)?;
        let clock: BatchClock = read("clock", clock_json)?;
        let converted = to_server_clock(records, clock).map_err(to_py_err)?;
        to_json(&converted)
    })
}

#[pyfunction]
fn replay_bounded_queue_json(
    py: Python<'_>,
    trial_id: &str,
    observations_json: &str,
    capacity: &Bound<'_, PyAny>,
    cutoff_ms: i64,
) -> PyResult<String> {
    #[derive(Serialize)]
    struct Output {
        ingestion: halbrand_ithil::IngestionReport,
        replay: halbrand_ithil::ReplaySummary,
    }
    let capacity = count("capacity", capacity)?;
    detached(py, || {
        let observations: Vec<ObservationRecord> = read("observations", observations_json)?;
        let mut queue = BoundedIngestionQueue::new(capacity);
        queue.push_batch(observations);
        let output = Output {
            ingestion: queue.report(),
            replay: queue
                .replay_trial_checked(trial_id, &ReplayConfig::at_cutoff(cutoff_ms))
                .map_err(to_py_err)?,
        };
        to_json(&output)
    })
}
