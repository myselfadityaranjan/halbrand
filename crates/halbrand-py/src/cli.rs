//! The command line, which is the same as the program `halbrand`.

use std::ffi::OsString;

use halbrand::StopSignal;
use pyo3::exceptions::PyKeyboardInterrupt;
use pyo3::prelude::*;

use crate::errors::interruptible;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(cli, m)?)
}

/// Runs one command, prints what it has to say, and returns its exit code.
#[pyfunction]
fn cli(py: Python<'_>, argv: Vec<OsString>) -> PyResult<u8> {
    let stop = StopSignal::default();
    let before = ["SIGINT", "SIGTERM"].map(|name| stop_on(py, name));
    let done = interruptible(py, || stop.stop(), || Ok(halbrand::cli::run(argv, &stop)));
    for (signal, handler) in before.into_iter().flatten() {
        py.import("signal")?
            .call_method1("signal", (signal, handler))?;
    }
    match done {
        // The command has said so already.
        Err(error) if error.is_instance_of::<PyKeyboardInterrupt>(py) => Ok(halbrand::cli::STOPPED),
        done => done,
    }
}

/// Makes a signal stop the command, as in the program, and returns what it did before. Python
/// allows this in the main thread only. In others, nothing changes.
fn stop_on<'py>(py: Python<'py>, name: &str) -> Option<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
    let signals = py.import("signal").ok()?;
    let signal = signals.getattr(name).ok()?;
    let before = signals.call_method1("getsignal", (&signal,)).ok()?;
    // Python cannot put back a handler that is not its own.
    if before.is_none() {
        return None;
    }
    let handler = signals.getattr("default_int_handler").ok()?;
    signals.call_method1("signal", (&signal, handler)).ok()?;
    Some((signal, before))
}
