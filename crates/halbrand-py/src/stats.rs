//! Error bounds and calibration.

use halbrand_estel::{
    brier_calibration, clopper_pearson_ci, grouped_bootstrap_ci, grouped_interval,
    zero_error_upper_bound, EstelResult,
};
use pyo3::prelude::*;
use serde::Serialize;

use crate::errors::{detached, to_py_err};

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(zero_error_upper_bound_py, m)?)?;
    m.add_function(wrap_pyfunction!(clopper_pearson_ci_json, m)?)?;
    m.add_function(wrap_pyfunction!(grouped_interval_json, m)?)?;
    m.add_function(wrap_pyfunction!(grouped_bootstrap_ci_json, m)?)?;
    m.add_function(wrap_pyfunction!(brier_calibration_json, m)?)?;
    Ok(())
}

#[pyfunction]
fn zero_error_upper_bound_py(py: Python<'_>, n: usize, alpha: f64) -> PyResult<f64> {
    detached(py, || zero_error_upper_bound(n, alpha).map_err(to_py_err))
}

/// Does the work, and gives its result as JSON.
fn as_json<T: Serialize>(
    py: Python<'_>,
    work: impl FnOnce() -> EstelResult<T> + Send,
) -> PyResult<String> {
    detached(py, || {
        serde_json::to_string(&work().map_err(to_py_err)?).map_err(to_py_err)
    })
}

#[pyfunction]
fn clopper_pearson_ci_json(py: Python<'_>, k: usize, n: usize, alpha: f64) -> PyResult<String> {
    as_json(py, || clopper_pearson_ci(k, n, alpha))
}

#[pyfunction]
fn grouped_interval_json(
    py: Python<'_>,
    groups: Vec<(usize, usize)>,
    alpha: f64,
) -> PyResult<String> {
    as_json(py, || grouped_interval(&groups, alpha))
}

#[pyfunction]
#[pyo3(signature = (clusters, n_resamples=1000, alpha=0.05, seed=111))]
fn grouped_bootstrap_ci_json(
    py: Python<'_>,
    clusters: Vec<(f64, f64)>,
    n_resamples: usize,
    alpha: f64,
    seed: u64,
) -> PyResult<String> {
    as_json(py, || {
        grouped_bootstrap_ci(&clusters, n_resamples, alpha, seed)
    })
}

#[pyfunction]
#[pyo3(signature = (probs, outcomes, num_bins=10))]
fn brier_calibration_json(
    py: Python<'_>,
    probs: Vec<f64>,
    outcomes: Vec<bool>,
    num_bins: usize,
) -> PyResult<String> {
    as_json(py, || brier_calibration(&probs, &outcomes, num_bins))
}
