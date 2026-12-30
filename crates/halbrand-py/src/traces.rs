//! Traces of agents.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use halbrand_traces::{
    read_folder_until, read_traces, shell_action, ImportError, Layout, ToolMap, UnknownTools,
};
use pyo3::prelude::*;

use crate::convert::{argument, to_json};
use crate::errors::{broken_trace as broken, detached, interruptible, raise};

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(shell_action_py, m)?)?;
    m.add_function(wrap_pyfunction!(read_trace_json, m)?)?;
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
    detached(py, || {
        let tools = tool_map(tools.as_deref())?;
        let mut traces = read_traces(trace, &tools, None).map_err(broken)?;
        let count = traces.len();
        if count > 1 {
            return Err(broken(format!(
                "it holds {count} runs. Import the file to read all of them"
            )));
        }
        let Some(trace) = traces.pop() else {
            return Ok(None);
        };
        let actions = trace.actions.map_err(broken)?;
        if let Some(unknown) = UnknownTools::in_trace(&trace.origin, &actions) {
            return Err(raise(ImportError::UnknownTools(unknown)));
        }
        to_json(&actions).map(Some)
    })
}

pub(crate) fn tool_map(path: Option<&Path>) -> PyResult<ToolMap> {
    let map = path.map(ToolMap::from_file).transpose().map_err(raise)?;
    Ok(map.unwrap_or_default())
}

/// The tools that the traces in a folder use, as the text of a tool map.
#[pyfunction]
fn list_tools(
    py: Python<'_>,
    folder: &Bound<'_, PyAny>,
    layout: &Bound<'_, PyAny>,
    tools: Option<PathBuf>,
) -> PyResult<String> {
    let folder: PathBuf = argument("folder", folder)?;
    let layout: String = argument("layout", layout)?;
    let layout: Layout = layout.parse().map_err(raise)?;
    let tools = tool_map(tools.as_deref())?;
    let stop = AtomicBool::new(false);
    let read = || {
        let found = read_folder_until(&folder, &layout, &tools, &stop).map_err(raise)?;
        Ok(found.tools().to_string())
    };
    interruptible(py, || stop.store(true, Ordering::Relaxed), read)
}
