//! Values that Python gives to the core or gets back. Everything nested crosses over as JSON text.

use std::fmt::Display;
use std::ops::RangeInclusive;
use std::time::Duration;

use halbrand_anor::read_json;
use pyo3::conversion::FromPyObjectOwned;
use pyo3::exceptions::{PyOverflowError, PyTypeError};
use pyo3::prelude::*;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::errors::{to_py_err, wrong_type};

/// Reads an argument. An error names the part of it that is wrong.
pub(crate) fn read<T: DeserializeOwned>(argument: &str, json: &str) -> PyResult<T> {
    read_json(argument, json).map_err(to_py_err)
}

pub(crate) fn to_json(value: &impl Serialize) -> PyResult<String> {
    serde_json::to_string(value).map_err(to_py_err)
}

/// Reads a whole number, which can be negative or of any size in Python.
pub(crate) fn whole<'py, T>(
    name: &str,
    given: &Bound<'py, PyAny>,
    range: RangeInclusive<T>,
) -> PyResult<T>
where
    T: FromPyObjectOwned<'py> + PartialOrd + Display,
{
    let number: PyResult<T> = given.extract().map_err(Into::into);
    let error = match &number {
        Err(error) if error.is_instance_of::<PyTypeError>(given.py()) => wrong_type,
        _ => to_py_err,
    };
    number.ok().filter(|n| range.contains(n)).ok_or_else(|| {
        let (least, most) = range.into_inner();
        error(format!(
            "{name} is a whole number from {least} to {most} (got {given:?})"
        ))
    })
}

/// Reads how many there are of something.
pub(crate) fn count(argument: &str, value: &Bound<'_, PyAny>) -> PyResult<usize> {
    count_from(0, argument, value)
}

/// Reads how many there are of something of which there must be some.
pub(crate) fn count_from(least: usize, name: &str, value: &Bound<'_, PyAny>) -> PyResult<usize> {
    whole(name, value, least..=isize::MAX.unsigned_abs())
}

/// An argument that Python did not look at. An error names it, which PyO3 would only do in a note.
pub(crate) fn argument<'py, T: FromPyObjectOwned<'py>>(
    name: &str,
    value: &Bound<'py, PyAny>,
) -> PyResult<T> {
    let py = value.py();
    value.extract::<T>().map_err(Into::into).map_err(|error| {
        if error.is_instance_of::<PyOverflowError>(py) {
            to_py_err(format!("{name} is out of range (got {value})"))
        } else if error.is_instance_of::<PyTypeError>(py) {
            wrong_type(format!("{name}: {}", error.value(py)))
        } else {
            error
        }
    })
}

pub(crate) fn seconds(argument: &str, value: f64) -> PyResult<Duration> {
    Duration::try_from_secs_f64(value).map_err(|_| {
        to_py_err(format!(
            "{argument} must be 0 or more seconds (got {value})"
        ))
    })
}
