//! Values that Python gives to the core or gets back. Everything nested crosses over as JSON text.

use std::time::Duration;

use halbrand_anor::read_json;
use pyo3::prelude::*;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::errors::to_py_err;

/// Reads an argument. An error names the part of it that is wrong.
pub(crate) fn read<T: DeserializeOwned>(argument: &str, json: &str) -> PyResult<T> {
    read_json(argument, json).map_err(to_py_err)
}

pub(crate) fn to_json(value: &impl Serialize) -> PyResult<String> {
    serde_json::to_string(value).map_err(to_py_err)
}

/// A number that Python may have given as a negative one.
pub(crate) fn count(argument: &str, value: i64) -> PyResult<usize> {
    usize::try_from(value)
        .map_err(|_| to_py_err(format!("{argument} cannot be negative (got {value})")))
}

pub(crate) fn seconds(argument: &str, value: f64) -> PyResult<Duration> {
    Duration::try_from_secs_f64(value).map_err(|_| {
        to_py_err(format!(
            "{argument} must be 0 or more seconds (got {value})"
        ))
    })
}
