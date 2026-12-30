//! The feasibility solver.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

use halbrand_anor::{AuditConfig, MAX_SOLVER_WIDTH_CAP};
use halbrand_estel::audit::{self, AuditInput, AuditReport, Request, SolverSettings, TrialView};
use halbrand_estel::{
    compute_frontier, empirical_ceiling, profile_threshold_gap, zero_budget_intersection,
    FrontierTable, Limits, SolverConfig, MAX_ENUM_WIDTH,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(compute_frontier_json, m)?)?;
    m.add_function(wrap_pyfunction!(zero_budget_intersection_json, m)?)?;
    m.add_function(wrap_pyfunction!(empirical_ceiling_json, m)?)?;
    m.add_function(wrap_pyfunction!(profile_threshold_gap_json, m)?)?;
    m.add_function(wrap_pyfunction!(audit_settings_json, m)?)?;
    m.add_function(wrap_pyfunction!(audit_json, m)?)?;
    m.add_function(wrap_pyfunction!(audit_text, m)?)?;
    m.add_function(wrap_pyfunction!(audit_answer, m)?)?;
    m.add_function(wrap_pyfunction!(why_unusable, m)?)?;
    Ok(())
}

// The study file refuses exactly the widths that the solver would refuse.
const _: () = assert!(MAX_SOLVER_WIDTH_CAP == MAX_ENUM_WIDTH);

/// Runs a solve on a thread of its own, so that Ctrl-C can stop it.
fn interruptible<T: Send>(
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
fn count(name: &str, value: i64) -> PyResult<usize> {
    usize::try_from(value)
        .map_err(|_| PyValueError::new_err(format!("{name} cannot be negative (got {value})")))
}

fn seconds(name: &str, value: Option<f64>) -> PyResult<Option<Duration>> {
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

/// The [audit] settings of a study, with the given ones changed. All are checked the same way.
#[pyfunction]
fn audit_settings_json(
    settings_json: &str,
    target: Option<i64>,
    budget: Option<i64>,
    max_known_errors: Option<i64>,
) -> PyResult<String> {
    let mut settings: AuditConfig = serde_json::from_str(settings_json).map_err(to_py_err)?;
    if let Some(target) = target {
        settings.min_complete_blocks = count("target", target)?;
    }
    if let Some(budget) = budget {
        settings.max_outside_names = count("budget", budget)?;
    }
    if let Some(errors) = max_known_errors {
        settings.max_known_errors = count("max_known_errors", errors)?;
    }
    settings.check().map_err(PyValueError::new_err)?;
    serde_json::to_string(&settings).map_err(to_py_err)
}

/// Audits the development trials of a study.
#[pyfunction]
fn audit_json(py: Python<'_>, input_json: &str, settings_json: &str) -> PyResult<String> {
    let settings: AuditConfig = serde_json::from_str(settings_json).map_err(to_py_err)?;
    settings.check().map_err(PyValueError::new_err)?;
    let input: AuditInput = serde_json::from_str(input_json).map_err(to_py_err)?;
    let request = Request {
        target: settings.min_complete_blocks,
        budget: settings.max_outside_names,
        max_known_errors: settings.max_known_errors,
    };
    let report = interruptible(py, |cancel| {
        let solver = SolverSettings {
            width_cap: settings.solver_width_cap,
            limits: Limits {
                work: settings.solver_work_limit,
                time: Some(Duration::from_secs(settings.solver_time_limit_s)),
                cancel: Some(cancel),
            },
        };
        audit::audit(&input, request, solver)
    })?
    .map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}

fn read_report(report_json: &str) -> PyResult<AuditReport> {
    serde_json::from_str(report_json).map_err(|e| {
        let detail = "this audit report is from another version of Halbrand; run the audit again";
        PyValueError::new_err(format!("{detail} ({e})"))
    })
}

/// The audit report on one screen.
#[pyfunction]
fn audit_text(report_json: &str) -> PyResult<String> {
    Ok(read_report(report_json)?.to_string())
}

/// The answer of an audit report in a sentence or two.
#[pyfunction]
fn audit_answer(report_json: &str) -> PyResult<String> {
    Ok(read_report(report_json)?.answer())
}

#[pyfunction]
fn why_unusable(
    terminal_status: &str,
    dropped_events: u64,
    state: String,
    reason: Option<String>,
    exact_key: Option<String>,
) -> Option<String> {
    let view = TrialView {
        state,
        reason,
        exact_key,
        input_key: None,
    };
    audit::why_unusable(terminal_status, dropped_events, &view)
}
