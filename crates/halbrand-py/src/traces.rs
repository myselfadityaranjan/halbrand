//! Traces of agents.

use std::collections::BTreeSet;
use std::path::PathBuf;

use halbrand_traces::{parse_json, plan_study, read_folder, read_trace, shell_action, Layout};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(shell_action_py, m)?)?;
    m.add_function(wrap_pyfunction!(read_trace_json, m)?)?;
    m.add_function(wrap_pyfunction!(plan_import_json, m)?)?;
    Ok(())
}

/// The shared action that a shell command counts as.
#[pyfunction(name = "shell_action")]
fn shell_action_py(command: &str) -> &'static str {
    shell_action(command).as_str()
}

/// Reads one trace in any supported format. `None` means that it is something else.
#[pyfunction]
fn read_trace_json(py: Python<'_>, trace_json: &str) -> PyResult<Option<String>> {
    let actions = py.detach(|| {
        let data = parse_json(trace_json).ok_or("not valid JSON")?;
        read_trace(&data).map_err(|e| e.to_string())
    });
    let Some(actions) = actions.map_err(PyValueError::new_err)? else {
        return Ok(None);
    };
    serde_json::to_string(&actions).map(Some).map_err(to_py_err)
}

/// Reads a folder of traces and plans a study of them. Nothing is written.
#[pyfunction]
fn plan_import_json(
    py: Python<'_>,
    folder: PathBuf,
    layout: &str,
    outsiders: BTreeSet<String>,
    cutoffs: Vec<i64>,
) -> PyResult<String> {
    let planned = py.detach(|| {
        let layout: Layout = layout.parse()?;
        plan_study(&read_folder(&folder, &layout)?, &outsiders, &cutoffs)
    });
    let planned = planned.map_err(to_py_err)?;
    let text = planned.report.to_string();
    let out = serde_json::json!({
        "study_toml": planned.study_toml,
        "trials": planned.trials,
        "report": planned.report,
        "text": text,
    });
    Ok(out.to_string())
}
