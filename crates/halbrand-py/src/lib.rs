//! `halbrand-py`: the extension module `halbrand._core`, through which Python reaches the Rust core.

mod bundle;
mod check;
mod cli;
mod continuity;
mod convert;
mod demo;
mod design;
mod errors;
mod models;
mod records;
mod replay;
mod solver;
mod stats;
mod study;
mod traces;

use halbrand_anor::sha256_hex;
use pyo3::prelude::*;

#[pyfunction]
fn core_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[pyfunction]
fn sha256_hex_bytes(data: &[u8]) -> String {
    sha256_hex(data)
}

/// Fails on purpose, so that a test can see what a bug in the core looks like from Python, in a call
/// that Ctrl-C can stop or in another one.
#[pyfunction]
fn panic_on_purpose(py: Python<'_>, message: &str, can_stop: bool) -> PyResult<()> {
    let work = || panic!("{message}");
    if can_stop {
        errors::interruptible(py, || (), work)
    } else {
        errors::detached(py, work)
    }
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(core_version, m)?)?;
    m.add_function(wrap_pyfunction!(sha256_hex_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(panic_on_purpose, m)?)?;
    bundle::add_to(m)?;
    check::add_to(m)?;
    cli::add_to(m)?;
    continuity::add_to(m)?;
    demo::add_to(m)?;
    design::add_to(m)?;
    models::add_to(m)?;
    records::add_to(m)?;
    replay::add_to(m)?;
    solver::add_to(m)?;
    stats::add_to(m)?;
    study::add_to(m)?;
    traces::add_to(m)
}
