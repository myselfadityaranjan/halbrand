//! The design of a study: coverage, splits and the plan.

use std::collections::BTreeMap;

use halbrand_westfold::{
    analyze_coverage, assign_grouped_splits, check_splits, check_tables, name_groups, plan,
    verify_disjoint_splits, Context, ObservedSlot, PlanReport, SplitFraction, StudyTables,
    TrialSplitRow,
};
use pyo3::prelude::*;
use serde_json::json;

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(analyze_coverage_json, m)?)?;
    m.add_function(wrap_pyfunction!(assign_grouped_splits_json, m)?)?;
    m.add_function(wrap_pyfunction!(verify_disjoint_splits_json, m)?)?;
    m.add_function(wrap_pyfunction!(plan_study_json, m)?)?;
    m.add_function(wrap_pyfunction!(plan_text, m)?)?;
    m.add_function(wrap_pyfunction!(check_splits_json, m)?)?;
    m.add_function(wrap_pyfunction!(check_tables_json, m)?)?;
    m.add_function(wrap_pyfunction!(group_trials_json, m)?)?;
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

/// Plans the study in `tables_json`. `splits` is null if the stored splits stay as they are.
#[pyfunction]
fn plan_study_json(tables_json: &str) -> PyResult<String> {
    let tables: StudyTables = serde_json::from_str(tables_json).map_err(to_py_err)?;
    let plan = plan(&tables).map_err(to_py_err)?;
    let splits = plan.splits.changed.then_some(&plan.splits.rows);
    let answer = json!({
        "report": plan.report,
        "splits": splits,
        "made_with": plan.splits.made_with,
        "trials": plan.trials,
    });
    Ok(answer.to_string())
}

/// What `halbrand plan` prints for the content of `plan.json`.
#[pyfunction]
fn plan_text(report_json: &str) -> PyResult<String> {
    let report: PlanReport = serde_json::from_str(report_json).map_err(to_py_err)?;
    Ok(report.to_string())
}

/// Plans the study again without changing its splits. Fails unless every trial has a part and the
/// splits fit the tables.
#[pyfunction]
fn check_splits_json(tables_json: &str) -> PyResult<String> {
    let tables: StudyTables = serde_json::from_str(tables_json).map_err(to_py_err)?;
    let plan = check_splits(&tables).map_err(to_py_err)?;
    let answer = json!({ "report": plan.report, "trials": plan.trials });
    Ok(answer.to_string())
}

/// Fails if labels contradict the candidates, or if the stored splits do not fit the tables.
#[pyfunction]
fn check_tables_json(tables_json: &str) -> PyResult<()> {
    let tables: StudyTables = serde_json::from_str(tables_json).map_err(to_py_err)?;
    check_tables(&tables).map_err(to_py_err)
}

/// The group of each (trial, block).
#[pyfunction]
fn group_trials_json(
    trials: Vec<(String, String)>,
    context_json: &str,
    group_by: Vec<String>,
) -> PyResult<BTreeMap<String, String>> {
    let context: Context = serde_json::from_str(context_json).map_err(to_py_err)?;
    let ids: Vec<(&str, &str)> = trials.iter().map(|(t, b)| (&**t, &**b)).collect();
    let groups = name_groups(&ids, &context, &group_by).map_err(to_py_err)?;
    Ok(trials.into_iter().map(|(t, _)| t).zip(groups).collect())
}
