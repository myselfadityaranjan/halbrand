//! The feasibility solver.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_estel::{
    compute_frontier_partial, empirical_ceiling, profile_threshold_gap,
    zero_budget_intersection_partial, SolverConfig,
};
use pyo3::prelude::*;

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(compute_frontier_json, m)?)?;
    m.add_function(wrap_pyfunction!(zero_budget_intersection_json, m)?)?;
    m.add_function(wrap_pyfunction!(empirical_ceiling_json, m)?)?;
    m.add_function(wrap_pyfunction!(profile_threshold_gap_json, m)?)?;
    Ok(())
}

#[pyfunction]
#[pyo3(signature = (groups_json, outsiders_json, enum_width_limit=16, allow_branch_and_bound=true, bnb_width_limit=64, bnb_node_budget=500000, incomplete_groups=Vec::new()))]
#[allow(clippy::too_many_arguments)]
fn compute_frontier_json(
    py: Python<'_>,
    groups_json: &str,
    outsiders_json: &str,
    enum_width_limit: usize,
    allow_branch_and_bound: bool,
    bnb_width_limit: usize,
    bnb_node_budget: usize,
    incomplete_groups: Vec<String>,
) -> PyResult<String> {
    let groups: BTreeMap<String, Vec<(String, String)>> =
        serde_json::from_str(groups_json).map_err(to_py_err)?;
    let outsiders: BTreeMap<String, Option<String>> =
        serde_json::from_str(outsiders_json).map_err(to_py_err)?;
    let incomplete: BTreeSet<String> = incomplete_groups.into_iter().collect();
    let cfg = SolverConfig {
        enum_width_limit,
        allow_branch_and_bound,
        bnb_width_limit,
        bnb_node_budget,
    };
    let report = py
        .detach(|| compute_frontier_partial(&groups, &incomplete, &outsiders, cfg))
        .map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}

#[pyfunction]
#[pyo3(signature = (groups_json, outsiders_json, incomplete_groups=Vec::new()))]
fn zero_budget_intersection_json(
    groups_json: &str,
    outsiders_json: &str,
    incomplete_groups: Vec<String>,
) -> PyResult<String> {
    let groups: BTreeMap<String, Vec<(String, String)>> =
        serde_json::from_str(groups_json).map_err(to_py_err)?;
    let outsiders: BTreeMap<String, String> =
        serde_json::from_str(outsiders_json).map_err(to_py_err)?;
    let incomplete: BTreeSet<String> = incomplete_groups.into_iter().collect();
    let report =
        zero_budget_intersection_partial(&groups, &incomplete, &outsiders).map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}

#[pyfunction]
fn empirical_ceiling_json(rows: Vec<(String, String)>) -> PyResult<String> {
    let report = empirical_ceiling(&rows).map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}

#[pyfunction]
fn profile_threshold_gap_json(
    py: Python<'_>,
    genuine_json: &str,
    nonmates_json: &str,
    assigned_pairs: usize,
    assigned_nonmates: usize,
    targets: Vec<usize>,
) -> PyResult<String> {
    let genuine: BTreeMap<String, Vec<i64>> =
        serde_json::from_str(genuine_json).map_err(to_py_err)?;
    let nonmates: BTreeMap<String, i64> = serde_json::from_str(nonmates_json).map_err(to_py_err)?;
    let report = py
        .detach(|| {
            profile_threshold_gap(
                &genuine,
                &nonmates,
                assigned_pairs,
                assigned_nonmates,
                &targets,
                SolverConfig::default(),
            )
        })
        .map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}
