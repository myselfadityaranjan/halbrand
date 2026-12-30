//! Error bounds and calibration.

use halbrand_estel::{
    brier_calibration, clopper_pearson_ci, grouped_bootstrap_ci, grouped_interval,
    zero_error_upper_bound,
};
use pyo3::prelude::*;

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(zero_error_upper_bound_py, m)?)?;
    m.add_function(wrap_pyfunction!(clopper_pearson_ci_json, m)?)?;
    m.add_function(wrap_pyfunction!(grouped_interval_json, m)?)?;
    m.add_function(wrap_pyfunction!(grouped_bootstrap_ci_json, m)?)?;
    m.add_function(wrap_pyfunction!(brier_calibration_json, m)?)?;
    Ok(())
}

#[pyfunction]
fn zero_error_upper_bound_py(n: usize, alpha: f64) -> PyResult<f64> {
    zero_error_upper_bound(n, alpha).map_err(to_py_err)
}

#[pyfunction]
fn clopper_pearson_ci_json(k: usize, n: usize, alpha: f64) -> PyResult<String> {
    let ci = clopper_pearson_ci(k, n, alpha).map_err(to_py_err)?;
    serde_json::to_string(&ci).map_err(to_py_err)
}

#[pyfunction]
fn grouped_interval_json(groups: Vec<(usize, usize)>, alpha: f64) -> PyResult<String> {
    let ci = grouped_interval(&groups, alpha).map_err(to_py_err)?;
    serde_json::to_string(&ci).map_err(to_py_err)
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
    let ci = py
        .detach(|| grouped_bootstrap_ci(&clusters, n_resamples, alpha, seed))
        .map_err(to_py_err)?;
    serde_json::to_string(&ci).map_err(to_py_err)
}

#[pyfunction]
#[pyo3(signature = (probs, outcomes, num_bins=10))]
fn brier_calibration_json(
    probs: Vec<f64>,
    outcomes: Vec<bool>,
    num_bins: usize,
) -> PyResult<String> {
    let cal = brier_calibration(&probs, &outcomes, num_bins).map_err(to_py_err)?;
    serde_json::to_string(&cal).map_err(to_py_err)
}
