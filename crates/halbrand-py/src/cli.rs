//! The command line, which is the same as the program `halbrand`.

use std::ffi::OsString;

use halbrand::cli::{on_signal, run};
use halbrand::StopSignal;
use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyTuple};

use crate::errors::interruptible;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(cli, m)?)
}

/// Runs one command, prints what it has to say, and returns its exit code.
#[pyfunction]
fn cli(py: Python<'_>, argv: Vec<OsString>) -> PyResult<u8> {
    // The command does not write through Python, so what was printed before has to go first.
    for name in ["stdout", "stderr"] {
        let _ = py.import("sys")?.getattr(name)?.call_method0("flush");
    }
    let stop = StopSignal::default();
    let before = ["SIGINT", "SIGTERM"].map(|name| take_over(py, name, &stop));
    let done = interruptible(py, || stop.stop(), || Ok(run(argv, &stop)));
    // A signal that came at the last moment was for the command too.
    let late = py.check_signals();
    for (signal, handler) in before.into_iter().flatten() {
        py.import("signal")?
            .call_method1("signal", (signal, handler))?;
    }
    late.and(done)
}

/// Makes a signal act on the command, as in the program, and returns what it did before. Python
/// allows this in the main thread only. In others, nothing changes.
fn take_over<'py>(
    py: Python<'py>,
    name: &str,
    stop: &StopSignal,
) -> Option<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
    let signals = py.import("signal").ok()?;
    let signal = signals.getattr(name).ok()?;
    let before = signals.call_method1("getsignal", (&signal,)).ok()?;
    // Python cannot put back a handler that is not its own.
    if before.is_none() {
        return None;
    }
    let stop = stop.clone();
    let handler = move |_: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| on_signal(&stop);
    let handler = PyCFunction::new_closure(py, None, None, handler).ok()?;
    signals.call_method1("signal", (&signal, handler)).ok()?;
    Some((signal, before))
}
