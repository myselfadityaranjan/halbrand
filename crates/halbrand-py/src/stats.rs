//! Error bounds and calibration.

use halbrand_estel::{
    brier_calibration, clopper_pearson_ci, grouped_bootstrap_ci, grouped_interval,
    zero_error_upper_bound, EstelResult,
};
use pyo3::prelude::*;
use serde::Serialize;

use crate::convert::{count, to_json};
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
fn zero_error_upper_bound_py(py: Python<'_>, n: &Bound<'_, PyAny>, alpha: f64) -> PyResult<f64> {
    let n = count("n", n)?;
    detached(py, || zero_error_upper_bound(n, alpha).map_err(to_py_err))
}

/// Does the work, and gives its result as JSON.
fn as_json<T: Serialize>(
    py: Python<'_>,
    work: impl FnOnce() -> EstelResult<T> + Send,
) -> PyResult<String> {
    detached(py, || to_json(&work().map_err(to_py_err)?))
}

#[pyfunction]
fn clopper_pearson_ci_json(
    py: Python<'_>,
    k: &Bound<'_, PyAny>,
    n: &Bound<'_, PyAny>,
    alpha: f64,
) -> PyResult<String> {
    let (k, n) = (count("k", k)?, count("n", n)?);
    as_json(py, || clopper_pearson_ci(k, n, alpha))
}

#[pyfunction]
fn grouped_interval_json(
    py: Python<'_>,
    groups: Vec<(Bound<'_, PyAny>, Bound<'_, PyAny>)>,
    alpha: f64,
) -> PyResult<String> {
    let groups = groups
        .iter()
        .map(|(successes, trials)| Ok((count("successes", successes)?, count("trials", trials)?)));
    let groups: Vec<(usize, usize)> = groups.collect::<PyResult<_>>()?;
    as_json(py, || grouped_interval(&groups, alpha))
}

#[pyfunction]
fn grouped_bootstrap_ci_json(
    py: Python<'_>,
    clusters: Vec<(f64, f64)>,
    n_resamples: &Bound<'_, PyAny>,
    alpha: f64,
    seed: u64,
) -> PyResult<String> {
    let n_resamples = count("n_resamples", n_resamples)?;
    as_json(py, || {
        grouped_bootstrap_ci(&clusters, n_resamples, alpha, seed)
    })
}

#[pyfunction]
fn brier_calibration_json(
    py: Python<'_>,
    probs: Vec<f64>,
    outcomes: Vec<bool>,
    num_bins: &Bound<'_, PyAny>,
) -> PyResult<String> {
    let num_bins = count("num_bins", num_bins)?;
    as_json(py, || brier_calibration(&probs, &outcomes, num_bins))
}
