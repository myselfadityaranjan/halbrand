//! Coverage and splits.

use halbrand_westfold::{
    analyze_coverage, assign_grouped_splits, verify_disjoint_splits, ObservedSlot, SplitFraction,
    TrialSplitRow,
};
use pyo3::prelude::*;

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(analyze_coverage_json, m)?)?;
    m.add_function(wrap_pyfunction!(assign_grouped_splits_json, m)?)?;
    m.add_function(wrap_pyfunction!(verify_disjoint_splits_json, m)?)?;
    Ok(())
}

#[pyfunction]
#[pyo3(signature = (observed_json, candidates, runners, conditions, unit_cost=1.0))]
fn analyze_coverage_json(
    observed_json: &str,
    candidates: Vec<String>,
    runners: Vec<String>,
    conditions: Vec<String>,
    unit_cost: f64,
) -> PyResult<String> {
    let observed: Vec<ObservedSlot> = serde_json::from_str(observed_json).map_err(to_py_err)?;
    let plan = analyze_coverage(&observed, &candidates, &runners, &conditions, unit_cost)
        .map_err(to_py_err)?;
    serde_json::to_string(&plan).map_err(to_py_err)
}

#[pyfunction]
#[pyo3(signature = (trials, fit, selection, calibration, test, seed=111))]
fn assign_grouped_splits_json(
    trials: Vec<(String, String)>,
    fit: f64,
    selection: f64,
    calibration: f64,
    test: f64,
    seed: u64,
) -> PyResult<String> {
    let frac = SplitFraction {
        fit,
        selection,
        calibration,
        test,
    };
    let rows = assign_grouped_splits(&trials, frac, seed).map_err(to_py_err)?;
    serde_json::to_string(&rows).map_err(to_py_err)
}

#[pyfunction]
fn verify_disjoint_splits_json(rows_json: &str) -> PyResult<bool> {
    let rows: Vec<TrialSplitRow> = serde_json::from_str(rows_json).map_err(to_py_err)?;
    verify_disjoint_splits(&rows).map_err(to_py_err)?;
    Ok(true)
}
