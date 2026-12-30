//! Whether a comparison between agents could be about their harness.

use std::sync::atomic::{AtomicBool, Ordering};

use halbrand_check::{check_watched, Effort, Trials, Watch};
use pyo3::prelude::*;

use crate::convert::{read, to_json};
use crate::errors::{interruptible, to_py_err};

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(check_trials_json, m)?)
}

/// Returns the report as JSON and as text.
#[pyfunction]
fn check_trials_json(py: Python<'_>, trials_json: &str) -> PyResult<(String, String)> {
    let stop = AtomicBool::new(false);
    let check = || {
        let trials: Trials = read("trials", trials_json)?;
        let study = trials.measure().map_err(to_py_err)?;
        let watch = Watch {
            stop: &stop,
            progress: &|_| (),
        };
        let report = check_watched(study, Effort::default(), watch).map_err(to_py_err)?;
        Ok((to_json(&report)?, report.to_string()))
    };
    interruptible(py, || stop.store(true, Ordering::Relaxed), check)
}
