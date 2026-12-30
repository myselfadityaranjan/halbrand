//! Whether a comparison between agents could be about their harness.

use halbrand_check::{check, Effort, Trials};
use pyo3::prelude::*;

use crate::errors::{detached, to_py_err};

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(check_trials_json, m)?)
}

/// Returns the report as JSON and as text.
#[pyfunction]
fn check_trials_json(py: Python<'_>, trials_json: &str) -> PyResult<(String, String)> {
    detached(py, || {
        let trials: Trials = serde_json::from_str(trials_json).map_err(to_py_err)?;
        let study = trials.measure().map_err(to_py_err)?;
        let report = check(study, Effort::default()).map_err(to_py_err)?;
        let json = serde_json::to_string(&report).map_err(to_py_err)?;
        Ok((json, report.to_string()))
    })
}
