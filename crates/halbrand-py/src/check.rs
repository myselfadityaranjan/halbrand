//! Whether a comparison between agents could be about their harness.

use halbrand_check::{check, Effort, Trials};
use pyo3::prelude::*;

use crate::convert::{read, to_json};
use crate::errors::{detached, to_py_err};

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(check_trials_json, m)?)
}

/// Returns the report as JSON and as text.
#[pyfunction]
fn check_trials_json(py: Python<'_>, trials_json: &str) -> PyResult<(String, String)> {
    detached(py, || {
        let trials: Trials = read("trials", trials_json)?;
        let study = trials.measure().map_err(to_py_err)?;
        let report = check(study, Effort::default()).map_err(to_py_err)?;
        Ok((to_json(&report)?, report.to_string()))
    })
}
