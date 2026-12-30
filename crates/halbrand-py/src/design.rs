//! The design of a study: which runs are missing, and which trials are for what.

use halbrand_westfold::{
    analyze_coverage, assign_grouped_splits, verify_disjoint_splits, ObservedSlot, SplitFraction,
    TrialSplitRow,
};
use pyo3::prelude::*;

use crate::convert::{read, to_json};
use crate::errors::{detached, raise};

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(analyze_coverage_json, m)?)?;
    m.add_function(wrap_pyfunction!(assign_grouped_splits_json, m)?)?;
    m.add_function(wrap_pyfunction!(verify_disjoint_splits_json, m)?)?;
    m.add_function(wrap_pyfunction!(printable_lines, m)?)?;
    Ok(())
}

#[pyfunction]
#[pyo3(signature = (observed_json, candidates, runners, conditions, unit_cost=1.0))]
fn analyze_coverage_json(
    py: Python<'_>,
    observed_json: &str,
    candidates: Vec<String>,
    runners: Vec<String>,
    conditions: Vec<String>,
    unit_cost: f64,
) -> PyResult<String> {
    detached(py, || {
        let observed: Vec<ObservedSlot> = read("observed", observed_json)?;
        let plan = analyze_coverage(&observed, &candidates, &runners, &conditions, unit_cost);
        to_json(&plan.map_err(raise)?)
    })
}

#[pyfunction]
#[pyo3(signature = (trials, fit, selection, calibration, test, seed=111))]
fn assign_grouped_splits_json(
    py: Python<'_>,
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
    detached(py, || {
        let rows = assign_grouped_splits(&trials, frac, seed).map_err(raise)?;
        to_json(&rows)
    })
}

#[pyfunction]
fn verify_disjoint_splits_json(py: Python<'_>, rows_json: &str) -> PyResult<bool> {
    detached(py, || {
        let rows: Vec<TrialSplitRow> = read("rows", rows_json)?;
        verify_disjoint_splits(&rows).map_err(raise)?;
        Ok(true)
    })
}

/// A message that may hold names from a study, made safe to print in a terminal.
#[pyfunction]
fn printable_lines(text: &str) -> String {
    halbrand_anor::printable_lines(text)
}
