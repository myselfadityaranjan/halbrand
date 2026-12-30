//! Made-up studies.

use std::io;
use std::path::PathBuf;

use halbrand::demo::{
    self, Companion, DemoError, MadeUpStudy, NineAgents, Preset, Rhythms, LARGEST_SEED,
};
use halbrand_bundle::{to_table, Record};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

use crate::bundle::{raise as raise_bundle, rows};
use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(write_demo, m)?)?;
    m.add_function(wrap_pyfunction!(write_demo_traces, m)?)?;
    m.add_function(wrap_pyfunction!(demo_study_toml, m)?)?;
    m.add_function(wrap_pyfunction!(harness_study, m)?)?;
    m.add_function(wrap_pyfunction!(companion_study, m)?)?;
    m.add_function(wrap_pyfunction!(nine_agents_study, m)?)?;
    m.add_function(wrap_pyfunction!(archive_study, m)?)?;
    m.add_function(wrap_pyfunction!(east_west_study, m)?)?;
    m.add_function(wrap_pyfunction!(continuity_study, m)?)
}

/// Python numbers can be negative or of any size.
struct Seed(u64);

impl<'py> FromPyObject<'_, 'py> for Seed {
    type Error = PyErr;

    fn extract(given: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        given.extract().map(Self).map_err(|_| {
            PyValueError::new_err(format!(
                "a seed is a whole number from 0 to {LARGEST_SEED} (got {})",
                *given
            ))
        })
    }
}

fn raise(error: DemoError) -> PyErr {
    match error {
        DemoError::Bundle(error) => raise_bundle(error),
        DemoError::Io { error: ref io, .. } => io::Error::new(io.kind(), error.to_string()).into(),
        other => to_py_err(other),
    }
}

/// The file and the tables of a study, as Python writes them into a bundle.
fn tables<'py>(py: Python<'py>, study: &MadeUpStudy) -> PyResult<Bound<'py, PyDict>> {
    fn table<'py, R: Record>(py: Python<'py>, records: &[R]) -> PyResult<Bound<'py, PyList>> {
        rows(py, &to_table(records).map_err(raise_bundle)?)
    }
    let tables = PyDict::new(py);
    tables.set_item("study_toml", &study.study_toml)?;
    tables.set_item("assignments", table(py, &study.assignments)?)?;
    tables.set_item("observations", table(py, &study.observations)?)?;
    tables.set_item("context", table(py, &study.context)?)?;
    tables.set_item("labels", table(py, &study.labels)?)?;
    if !study.splits.is_empty() {
        tables.set_item("splits", table(py, &study.splits)?)?;
    }
    if !study.outcomes.is_empty() {
        tables.set_item("outcomes", table(py, &study.outcomes)?)?;
    }
    Ok(tables)
}

#[pyfunction]
#[pyo3(signature = (folder, preset, seed))]
fn write_demo(py: Python<'_>, folder: PathBuf, preset: &str, seed: Option<Seed>) -> PyResult<()> {
    let written = py.detach(|| demo::write(preset.parse::<Preset>()?, seed.map(|s| s.0), folder));
    written.map(drop).map_err(raise)
}

#[pyfunction]
fn write_demo_traces(py: Python<'_>, folder: PathBuf, seed: Seed) -> PyResult<usize> {
    py.detach(|| demo::write_traces(seed.0, &folder))
        .map_err(raise)
}

#[pyfunction]
fn demo_study_toml(agents: usize, seed: Seed) -> PyResult<String> {
    demo::study_toml(agents, seed.0).map_err(raise)
}

#[pyfunction]
fn harness_study(py: Python<'_>, seed: Seed) -> PyResult<Bound<'_, PyDict>> {
    tables(py, &demo::harness(seed.0).map_err(raise)?)
}

#[pyfunction]
fn companion_study(
    py: Python<'_>,
    fit_blocks: usize,
    test_blocks: usize,
    calibration_blocks: usize,
) -> PyResult<Bound<'_, PyDict>> {
    let made = Companion {
        fit_blocks,
        test_blocks,
        calibration_blocks,
    };
    tables(py, &made.study())
}

#[pyfunction]
fn nine_agents_study(
    py: Python<'_>,
    blocks: usize,
    runners: Vec<String>,
    seed: Seed,
) -> PyResult<Bound<'_, PyDict>> {
    let made = NineAgents { blocks, runners };
    tables(py, &made.study(seed.0).map_err(raise)?)
}

#[pyfunction]
fn archive_study(py: Python<'_>, seed: Seed) -> PyResult<Bound<'_, PyDict>> {
    tables(py, &demo::archive(seed.0).map_err(raise)?)
}

#[pyfunction]
fn east_west_study(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
    tables(py, &demo::east_west())
}

#[pyfunction]
fn continuity_study(
    py: Python<'_>,
    people: usize,
    min_samples: usize,
    shift: i32,
) -> PyResult<Bound<'_, PyDict>> {
    let settings = Rhythms {
        people,
        min_samples,
        shift,
    };
    let made = settings.compare();
    let found = PyDict::new(py);
    found.set_item("dev_familiar", made.dev_familiar)?;
    found.set_item("dev_shifted", made.dev_shifted)?;
    found.set_item("eval_familiar", made.eval_familiar)?;
    found.set_item("eval_shifted", made.eval_shifted)?;
    found.set_item("gap_genuine", made.gap_genuine)?;
    found.set_item("gap_nonmates", made.gap_nonmates)?;
    found.set_item("assigned_pairs", made.assigned_pairs)?;
    found.set_item("assigned_nonmates", made.assigned_nonmates)?;
    Ok(found)
}
