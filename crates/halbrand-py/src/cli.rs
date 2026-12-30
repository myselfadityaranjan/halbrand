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
    let before = stop_on_sigterm(py);
    let done = interruptible(py, || stop.stop(), || Ok(halbrand::cli::run(argv, &stop)));
    if let Some((signal, handler)) = before {
        signal.call_method1("signal", (signal.getattr("SIGTERM")?, handler))?;
    }
    match done {
        // The command has said so already.
        Err(error) if error.is_instance_of::<PyKeyboardInterrupt>(py) => Ok(halbrand::cli::STOPPED),
        done => done,
    }
}

/// Makes SIGTERM do the same as Ctrl-C, and returns what it did before. Python allows this in the
/// main thread only. In others, nothing changes.
fn stop_on_sigterm(py: Python<'_>) -> Option<(Bound<'_, PyModule>, Bound<'_, PyAny>)> {
    let signal = py.import("signal").ok()?;
    let sigterm = signal.getattr("SIGTERM").ok()?;
    let before = signal.call_method1("getsignal", (&sigterm,)).ok()?;
    let handler = signal.getattr("default_int_handler").ok()?;
    // Python cannot put back a handler that is not its own.
    if before.is_none() {
        return None;
    }
    signal.call_method1("signal", (sigterm, handler)).ok()?;
    Some((signal, before))
}
