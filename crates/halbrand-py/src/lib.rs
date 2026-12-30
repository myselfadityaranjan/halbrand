//! `halbrand-py`: the extension module `halbrand._core`, through which Python reaches the Rust core.

mod bundle;
mod check;
mod continuity;
mod demo;
mod design;
mod models;
mod records;
mod replay;
mod solver;
mod stats;
mod traces;

use halbrand_anor::sha256_hex;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

pub(crate) fn to_py_err<E: std::fmt::Display>(err: E) -> PyErr {
    PyValueError::new_err(err.to_string())
}

#[pyfunction]
fn core_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[pyfunction]
fn sha256_hex_bytes(data: &[u8]) -> String {
    sha256_hex(data)
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(core_version, m)?)?;
    m.add_function(wrap_pyfunction!(sha256_hex_bytes, m)?)?;
    bundle::add_to(m)?;
    check::add_to(m)?;
    continuity::add_to(m)?;
    demo::add_to(m)?;
    design::add_to(m)?;
    models::add_to(m)?;
    records::add_to(m)?;
    replay::add_to(m)?;
    solver::add_to(m)?;
    stats::add_to(m)?;
    traces::add_to(m)
}
