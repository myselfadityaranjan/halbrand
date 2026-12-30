//! Traces of agents.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use halbrand_traces::{
    plan_study, read_folder, read_traces, shell_action, Layout, ToolMap, UnknownTools,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(shell_action_py, m)?)?;
    m.add_function(wrap_pyfunction!(read_trace_json, m)?)?;
    m.add_function(wrap_pyfunction!(plan_import_json, m)?)?;
    m.add_function(wrap_pyfunction!(list_tools, m)?)?;
    Ok(())
}

/// The shared action that a shell command counts as.
#[pyfunction(name = "shell_action")]
fn shell_action_py(command: &str) -> &'static str {
    shell_action(command).as_str()
}

/// Reads a trace of one run in any supported format. `None` means that it is something else.
/// `tools` is the path of a tool map.
#[pyfunction]
#[pyo3(signature = (trace, tools=None))]
fn read_trace_json(
    py: Python<'_>,
    trace: &str,
    tools: Option<PathBuf>,
) -> PyResult<Option<String>> {
    let actions = py.detach(|| {
        let tools = tool_map(tools.as_deref())?;
        let mut traces = read_traces(trace, &tools, None).map_err(|e| e.to_string())?;
        let count = traces.len();
        if count > 1 {
            return Err(format!(
                "it holds {count} runs. Import the file to read all of them"
            ));
        }
        let Some(trace) = traces.pop() else {
            return Ok(None);
        };
        let actions = trace.actions.map_err(|e| e.to_string())?;
        match UnknownTools::in_trace(&trace.origin, &actions) {
            Some(unknown) => Err(unknown.to_string()),
            None => Ok(Some(actions)),
        }
    });
    let Some(actions) = actions.map_err(PyValueError::new_err)? else {
        return Ok(None);
    };
    serde_json::to_string(&actions).map(Some).map_err(to_py_err)
}

fn tool_map(path: Option<&Path>) -> Result<ToolMap, String> {
    let map = path.map_or_else(|| Ok(ToolMap::default()), ToolMap::from_file);
    map.map_err(|problem| problem.to_string())
}

/// Reads a folder of traces and plans a study of them. Nothing is written.
#[pyfunction]
fn plan_import_json(
    py: Python<'_>,
    folder: PathBuf,
    layout: &str,
    outsiders: BTreeSet<String>,
    cutoffs: Vec<i64>,
    tools: Option<PathBuf>,
) -> PyResult<String> {
    let planned = py.detach(|| {
        let layout: Layout = layout.parse().map_err(|e| format!("{e}"))?;
        let found = read_folder(&folder, &layout, &tool_map(tools.as_deref())?);
        let planned = found.and_then(|found| plan_study(&found, &outsiders, &cutoffs));
        planned.map_err(|e| e.to_string())
    });
    let planned = planned.map_err(PyValueError::new_err)?;
    let text = planned.report.to_string();
    let out = serde_json::json!({
        "study_toml": planned.study_toml,
        "trials": planned.trials,
        "report": planned.report,
        "text": text,
    });
    Ok(out.to_string())
}

/// The tools that the traces in a folder use, as the text of a tool map.
#[pyfunction]
fn list_tools(
    py: Python<'_>,
    folder: PathBuf,
    layout: &str,
    tools: Option<PathBuf>,
) -> PyResult<String> {
    let listed = py.detach(|| {
        let layout: Layout = layout.parse().map_err(|e| format!("{e}"))?;
        let found = read_folder(&folder, &layout, &tool_map(tools.as_deref())?);
        let found = found.map_err(|e| e.to_string())?;
        Ok(found.tools().to_string())
    });
    listed.map_err(PyValueError::new_err::<String>)
}
