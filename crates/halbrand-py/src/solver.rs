//! The feasibility solver.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

use halbrand_estel::{
    compute_frontier, empirical_ceiling, profile_threshold_gap, zero_budget_intersection,
    FrontierTable, Limits, SolverConfig,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(compute_frontier_json, m)?)?;
    m.add_function(wrap_pyfunction!(zero_budget_intersection_json, m)?)?;
    m.add_function(wrap_pyfunction!(empirical_ceiling_json, m)?)?;
    m.add_function(wrap_pyfunction!(profile_threshold_gap_json, m)?)?;
    Ok(())
}

/// Runs a solve on a thread of its own, so that Ctrl-C can stop it.
pub(crate) fn interruptible<T: Send>(
    py: Python<'_>,
    solve: impl FnOnce(&AtomicBool) -> T + Send,
) -> PyResult<T> {
    let cancel = AtomicBool::new(false);
    py.detach(|| {
        std::thread::scope(|scope| {
            let (done, finished) = channel::<()>();
            let worker = scope.spawn(|| {
                let _done = done;
                solve(&cancel)
            });
            // The channel closes when the worker ends.
            while finished.recv_timeout(Duration::from_millis(50)) == Err(RecvTimeoutError::Timeout)
            {
                if let Err(stop) = Python::attach(|py| py.check_signals()) {
                    cancel.store(true, Ordering::Relaxed);
                    return Err(stop);
                }
            }
            match worker.join() {
                Ok(result) => Ok(result),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        })
    })
}

/// A number that Python may have given as a negative one.
pub(crate) fn count(name: &str, value: i64) -> PyResult<usize> {
    usize::try_from(value)
        .map_err(|_| PyValueError::new_err(format!("{name} cannot be negative (got {value})")))
}

pub(crate) fn seconds(name: &str, value: Option<f64>) -> PyResult<Option<Duration>> {
    let read = |s| {
        Duration::try_from_secs_f64(s).map_err(|_| {
            PyValueError::new_err(format!("{name} must be 0 or more seconds (got {s})"))
        })
    };
    value.map(read).transpose()
}

#[pyfunction]
#[pyo3(signature = (groups_json, outsiders_json, incomplete_groups, max_known_errors, first_target, enum_width_limit, allow_branch_and_bound, work_limit, time_limit_s))]
#[allow(clippy::too_many_arguments)]
fn compute_frontier_json(
    py: Python<'_>,
    groups_json: &str,
    outsiders_json: &str,
    incomplete_groups: Vec<String>,
    max_known_errors: i64,
    first_target: Option<i64>,
    enum_width_limit: i64,
    allow_branch_and_bound: bool,
    work_limit: i64,
    time_limit_s: Option<f64>,
) -> PyResult<String> {
    let table = FrontierTable::new(
        serde_json::from_str(groups_json).map_err(to_py_err)?,
        incomplete_groups.into_iter().collect(),
        serde_json::from_str(outsiders_json).map_err(to_py_err)?,
    )
    .map_err(to_py_err)?;
    let config = SolverConfig {
        enum_width_limit: count("enum_width_limit", enum_width_limit)?,
        allow_branch_and_bound,
        max_known_errors: count("max_known_errors", max_known_errors)?,
        first_target: first_target.map(|t| count("first_target", t)).transpose()?,
    };
    let work = count("work_limit", work_limit)? as u64;
    let time = seconds("time_limit_s", time_limit_s)?;
    let report = interruptible(py, |cancel| {
        let cancel = Some(cancel);
        compute_frontier(&table, &config, Limits { work, time, cancel })
    })?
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
    let outsiders: BTreeMap<String, String> =
        serde_json::from_str(outsiders_json).map_err(to_py_err)?;
    let table = FrontierTable::new(
        serde_json::from_str(groups_json).map_err(to_py_err)?,
        incomplete_groups.into_iter().collect::<BTreeSet<_>>(),
        outsiders
            .into_iter()
            .map(|(id, key)| (id, Some(key)))
            .collect(),
    )
    .map_err(to_py_err)?;
    serde_json::to_string(&zero_budget_intersection(&table)).map_err(to_py_err)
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
    targets: Vec<i64>,
) -> PyResult<String> {
    let genuine: BTreeMap<String, Vec<i64>> =
        serde_json::from_str(genuine_json).map_err(to_py_err)?;
    let nonmates: BTreeMap<String, i64> = serde_json::from_str(nonmates_json).map_err(to_py_err)?;
    let targets = targets
        .into_iter()
        .map(|t| count("a target", t))
        .collect::<PyResult<Vec<usize>>>()?;
    let report = interruptible(py, |cancel| {
        let limits = Limits {
            cancel: Some(cancel),
            ..Limits::default()
        };
        profile_threshold_gap(
            &genuine,
            &nonmates,
            assigned_pairs,
            assigned_nonmates,
            &targets,
            limits,
        )
    })?
    .map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}
