//! Studies in their `.hb` folders.

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;

use halbrand_anor::{
    AssignmentRecord, ContextRecord, LabelRecord, ObservationRecord, OutcomeRecord, RunManifest,
};
use halbrand_bundle::{
    record, AcceptedStudy, Bundle, BundleError, Column, Named, NewStudy, Record, Row, Table, Trust,
    Value,
};
use halbrand_westfold::TrialSplitRow;
use pyo3::exceptions::{PyFileNotFoundError, PyOSError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyList, PyMapping, PyString, PyTuple};
use pyo3::IntoPyObjectExt;

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyBundle>()?;
    m.add_class::<PyAcceptedStudy>()
}

pub(crate) fn raise(error: BundleError) -> PyErr {
    match error {
        BundleError::NotAStudy(_) => PyFileNotFoundError::new_err(error.to_string()),
        // Python has a class of its own for each common problem with a file.
        BundleError::Io { error: ref io, .. } => {
            io::Error::new(io.kind(), error.to_string()).into()
        }
        BundleError::OldFileLeft { .. } => PyOSError::new_err(error.to_string()),
        other => to_py_err(other),
    }
}

/// Works on files while other Python threads go on.
fn detached<T: Send>(
    py: Python<'_>,
    work: impl Fn() -> halbrand_bundle::Result<T> + Sync,
) -> PyResult<T> {
    loop {
        match py.detach(&work) {
            // Python decides whether the signal ends the program, as Ctrl-C does.
            Err(BundleError::Interrupted) => py.check_signals()?,
            done => return done.map_err(raise),
        }
    }
}

/// A study in its folder.
#[pyclass(name = "Bundle", module = "halbrand._core", frozen)]
struct PyBundle(Bundle);

/// A `study.toml` that was accepted and can still be taken back.
#[pyclass(name = "AcceptedStudy", module = "halbrand._core", frozen)]
struct PyAcceptedStudy(AcceptedStudy);

impl PyBundle {
    fn run<T: Send>(
        &self,
        py: Python<'_>,
        work: impl Fn(&Bundle) -> halbrand_bundle::Result<T> + Sync,
    ) -> PyResult<T> {
        detached(py, || work(&self.0))
    }

    /// Stores an iterable of dicts, and returns how many there were.
    fn write<R: Record + Send + Sync>(
        &self,
        records: &Bound<'_, PyAny>,
        clock: Option<&'static str>,
        write: impl Fn(&Bundle, &[R]) -> halbrand_bundle::Result<()> + Sync,
    ) -> PyResult<usize> {
        let py = records.py();
        let mut checked: Vec<R> = Vec::new();
        for item in records.try_iter()? {
            checked.push(read_record(checked.len() + 1, &item?, clock)?);
        }
        self.run(py, |bundle| write(bundle, &checked))?;
        Ok(checked.len())
    }

    fn read<'py, R: Record>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        rows(py, &self.run(py, Bundle::table::<R>)?)
    }
}

#[pymethods]
impl PyBundle {
    #[new]
    fn new(root: PathBuf) -> Self {
        Self(Bundle::at(root))
    }

    #[staticmethod]
    fn check_is_free(path: PathBuf) -> PyResult<()> {
        Bundle::check_is_free(&path).map_err(raise)
    }

    #[staticmethod]
    fn create(
        py: Python<'_>,
        root: PathBuf,
        study_toml: &str,
        study_revision: &str,
        owner: &str,
        scope: &str,
    ) -> PyResult<Self> {
        let new = NewStudy {
            revision: study_revision,
            owner,
            scope,
        };
        detached(py, || Bundle::create(&root, study_toml, new)).map(Self)
    }

    fn manifest_json(&self, py: Python<'_>) -> PyResult<String> {
        to_json(&self.run(py, Bundle::manifest)?)
    }

    fn write_manifest_json(&self, py: Python<'_>, manifest: &str) -> PyResult<()> {
        let manifest = RunManifest::from_json(manifest).map_err(to_py_err)?;
        self.run(py, |bundle| bundle.write_manifest(manifest.clone()))
    }

    fn study_json(&self, py: Python<'_>) -> PyResult<String> {
        to_json(&self.run(py, Bundle::study)?)
    }

    fn accept_study(&self, py: Python<'_>) -> PyResult<PyAcceptedStudy> {
        self.run(py, Bundle::accept_study).map(PyAcceptedStudy)
    }

    fn take_back(&self, py: Python<'_>, accepted: &PyAcceptedStudy) -> PyResult<()> {
        self.run(py, |bundle| bundle.take_back(&accepted.0))
    }

    fn ledger_json(&self, py: Python<'_>) -> PyResult<String> {
        to_json(&self.run(py, Bundle::ledger)?)
    }

    fn write_ledger_json(&self, py: Python<'_>, ledger: &str) -> PyResult<()> {
        let ledger = serde_json::from_str(ledger).map_err(to_py_err)?;
        self.run(py, |bundle| bundle.write_ledger(&ledger))
    }

    fn register(
        &self,
        py: Python<'_>,
        artifact_id: &str,
        kind: &str,
        parents: BTreeSet<String>,
    ) -> PyResult<()> {
        self.run(py, |bundle| bundle.register(artifact_id, kind, &parents))
    }

    fn revoke_json(&self, py: Python<'_>, record_id: &str, reason: &str) -> PyResult<String> {
        to_json(&self.run(py, |bundle| bundle.revoke(record_id, reason))?)
    }

    fn ensure_permitted(&self, py: Python<'_>, record_or_artifact_id: &str) -> PyResult<()> {
        self.run(py, |bundle| bundle.ensure_permitted(record_or_artifact_id))
    }

    fn withdrawn_trials(&self, py: Python<'_>) -> PyResult<BTreeSet<String>> {
        self.run(py, Bundle::withdrawn_trials)
    }

    fn delete_withdrawn(&self, py: Python<'_>) -> PyResult<(usize, Vec<String>)> {
        let deleted = self.run(py, Bundle::delete_withdrawn)?;
        Ok((deleted.trials, deleted.artifacts))
    }

    fn write_model(&self, py: Python<'_>, name: &str, model_json: &str) -> PyResult<String> {
        self.run(py, |bundle| bundle.write_model(name, model_json))
    }

    fn read_model(&self, py: Python<'_>, name: &str) -> PyResult<String> {
        self.run(py, |bundle| bundle.read_model(name))
    }

    fn write_report(
        &self,
        py: Python<'_>,
        name: &str,
        report_json: &str,
        sources: BTreeSet<String>,
    ) -> PyResult<()> {
        self.run(py, |bundle| {
            bundle.write_report(name, report_json, &sources)
        })
    }

    fn read_report(&self, py: Python<'_>, name: &str) -> PyResult<String> {
        self.run(py, |bundle| bundle.read_report(name))
    }

    fn has_report(&self, py: Python<'_>, name: &str) -> PyResult<bool> {
        self.run(py, |bundle| bundle.has_report(name))
    }

    fn record_test_opening(
        &self,
        py: Python<'_>,
        model_names: BTreeSet<String>,
    ) -> PyResult<(usize, usize)> {
        let found = self.run(py, |bundle| bundle.record_test_opening(&model_names))?;
        Ok((found.times_opened, found.other_models_tested_before))
    }

    #[pyo3(signature = (among))]
    fn check_trials(
        &self,
        py: Python<'_>,
        among: Option<BTreeSet<String>>,
    ) -> PyResult<Vec<String>> {
        let found = self.run(py, Bundle::check_trials)?;
        Ok(match among {
            Some(trials) => found.among(&trials).warnings(),
            None => found.warnings(),
        })
    }

    fn write_assignments(&self, records: &Bound<'_, PyAny>) -> PyResult<usize> {
        self.write::<AssignmentRecord>(records, None, Bundle::write_assignments)
    }

    fn write_observations(&self, records: &Bound<'_, PyAny>) -> PyResult<usize> {
        let clock = self.run(records.py(), Bundle::usual_clock)?.name();
        self.write::<ObservationRecord>(records, Some(clock), Bundle::write_observations)
    }

    fn write_context(&self, records: &Bound<'_, PyAny>) -> PyResult<usize> {
        self.write::<ContextRecord>(records, None, Bundle::write_context)
    }

    fn write_labels(
        &self,
        records: &Bound<'_, PyAny>,
        allow_inferred: bool,
        allow_self_declared: bool,
    ) -> PyResult<usize> {
        let trust = Trust {
            inferred: allow_inferred,
            self_declared: allow_self_declared,
        };
        self.write::<LabelRecord>(records, None, |bundle, labels| {
            bundle.write_labels(labels, trust)
        })
    }

    #[pyo3(signature = (records, made_with_json))]
    fn write_splits(
        &self,
        records: &Bound<'_, PyAny>,
        made_with_json: Option<&str>,
    ) -> PyResult<usize> {
        let made_with = made_with_json.map(serde_json::from_str).transpose();
        let made_with = made_with.map_err(to_py_err)?;
        self.write::<TrialSplitRow>(records, None, |bundle, splits| {
            bundle.write_splits(splits, made_with.clone())
        })
    }

    fn write_outcomes(&self, records: &Bound<'_, PyAny>) -> PyResult<usize> {
        self.write::<OutcomeRecord>(records, None, Bundle::write_outcomes)
    }

    fn read_assignments<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        self.read::<AssignmentRecord>(py)
    }

    fn read_observations<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        self.read::<ObservationRecord>(py)
    }

    fn read_context<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        self.read::<ContextRecord>(py)
    }

    fn read_labels<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        self.read::<LabelRecord>(py)
    }

    fn read_splits<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        self.read::<TrialSplitRow>(py)
    }

    fn read_outcomes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        self.read::<OutcomeRecord>(py)
    }
}

fn to_json(value: &impl serde::Serialize) -> PyResult<String> {
    serde_json::to_string(value).map_err(to_py_err)
}

/// Turns a dict into a record. `clock` is the clock of events that do not name one.
fn read_record<R: Record>(
    number: usize,
    item: &Bound<'_, PyAny>,
    clock: Option<&'static str>,
) -> PyResult<R> {
    let fields = if let Ok(dict) = item.cast::<PyDict>() {
        dict.clone()
    } else if let Ok(mapping) = item.cast::<PyMapping>() {
        let dict = PyDict::new(item.py());
        dict.update(mapping)?;
        dict
    } else {
        let what = R::NAME;
        return Err(PyTypeError::new_err(format!(
            "{what} {number} must be a dict with the fields of one {what}"
        )));
    };
    let fields: Vec<(Bound<PyAny>, Bound<PyAny>)> = fields.iter().collect();
    let mut row = Row::default();
    for (name, value) in &fields {
        let name = name.cast::<PyString>().ok().and_then(|n| n.to_str().ok());
        let name = name.ok_or_else(|| {
            PyTypeError::new_err(format!(
                "{} {number} has a field whose name is not text",
                R::NAME
            ))
        })?;
        row.set(name, unchecked(value));
    }
    if let Some(clock) = clock {
        row.set_default("clock_domain", clock);
    }
    record(number, row).map_err(raise)
}

fn unchecked<'a>(value: &'a Bound<'_, PyAny>) -> Value<'a> {
    if let Ok(text) = value.cast::<PyString>() {
        // Python text can hold halves of characters, which cannot be stored.
        return text
            .to_str()
            .map_or(Value::Other, |t| Value::Text(t.into()));
    }
    if value.is_none() {
        return Value::Missing;
    }
    if let Ok(flag) = value.cast::<PyBool>() {
        return Value::Flag(flag.is_true());
    }
    if let Ok(number) = value.cast::<PyFloat>() {
        return Value::Number(number.value());
    }
    if value.is_instance_of::<PyInt>() {
        return whole(value).unwrap_or(Value::Other);
    }
    if value.is_instance_of::<PyList>() || value.is_instance_of::<PyTuple>() {
        return value.extract().map_or(Value::Other, Value::Texts);
    }
    // Numbers of other libraries, such as NumPy, are not Python numbers but can become some.
    let flag = value.extract().map(Value::Flag);
    let number = || value.extract().map(Value::Number);
    flag.ok()
        .or_else(|| whole(value))
        .or_else(|| number().ok())
        .unwrap_or(Value::Other)
}

fn whole<'a>(value: &Bound<'_, PyAny>) -> Option<Value<'a>> {
    let small = value.extract::<i64>().map(i128::from);
    small
        .or_else(|_| value.extract::<i128>())
        .ok()
        .map(Value::Whole)
}

/// How a column gets into the dicts of its table.
enum Cells<'py, 'a> {
    /// The distinct texts, each made only once, and which of them each row has.
    Texts(Vec<Bound<'py, PyString>>, &'a halbrand_bundle::Texts),
    Values(&'a Column),
}

/// Parsed JSON of a column, by the place of its text.
struct Packed<'py, 'a> {
    texts: &'a halbrand_bundle::Texts,
    parsed: Vec<Bound<'py, PyAny>>,
}

impl<'py, 'a> Packed<'py, 'a> {
    fn new(py: Python<'py>, table: &'a Table, name: &str) -> PyResult<Option<Self>> {
        let Some(Column::Text(texts)) = table.column(name) else {
            return Ok(None);
        };
        let loads = py.import("json")?.getattr("loads")?;
        let parsed = texts.distinct().iter().map(|text| loads.call1((text,)));
        let parsed = parsed.collect::<PyResult<_>>()?;
        Ok(Some(Self { texts, parsed }))
    }

    fn get(&self, row: usize) -> Option<&Bound<'py, PyAny>> {
        self.parsed.get(self.texts.place_of(row)?)
    }
}

/// The rows of a table as dicts. The two columns that hold JSON are replaced by what is in them.
pub(crate) fn rows<'py>(py: Python<'py>, table: &Table) -> PyResult<Bound<'py, PyList>> {
    const FLAGS: &str = "quality_flags_json";
    let flags = Packed::new(py, table, FLAGS)?;
    const FACTORS: &str = "factors_json";
    let factors = Packed::new(py, table, FACTORS)?;
    let columns: Vec<_> = table
        .columns()
        .filter(|(name, _)| ![FLAGS, FACTORS].contains(name))
        .map(|(name, column)| {
            let cells = match column {
                Column::Text(texts) => {
                    let distinct = texts.distinct().iter().map(|text| PyString::new(py, text));
                    Cells::Texts(distinct.collect(), texts)
                }
                other => Cells::Values(other),
            };
            (PyString::intern(py, name), cells)
        })
        .collect();
    let flags_name = PyString::intern(py, "quality_flags");

    let rows = PyList::empty(py);
    for row in 0..table.len() {
        let fields = PyDict::new(py);
        for (name, cells) in &columns {
            match cells {
                Cells::Texts(distinct, texts) => {
                    fields.set_item(name, texts.place_of(row).map(|place| &distinct[place]))?;
                }
                Cells::Values(column) => fields.set_item(name, cell(py, column, row)?)?,
            }
        }
        if let Some(factors) = factors.as_ref().and_then(|f| f.get(row)) {
            fields.update(factors.cast::<PyMapping>()?)?;
        }
        if let Some(flags) = &flags {
            // A list of its own for each row, because the caller may change it.
            match flags.get(row) {
                Some(shared) if shared.is_instance_of::<PyList>() => {
                    fields.set_item(&flags_name, shared.call_method0("copy")?)?;
                }
                Some(other) => fields.set_item(&flags_name, other)?,
                None => fields.set_item(&flags_name, PyList::empty(py))?,
            }
        }
        rows.append(fields)?;
    }
    Ok(rows)
}

fn cell<'py>(py: Python<'py>, column: &Column, row: usize) -> PyResult<Bound<'py, PyAny>> {
    match column {
        Column::Text(texts) => texts.get(row).into_bound_py_any(py),
        Column::Int64(values) => values[row].into_bound_py_any(py),
        Column::UInt64(values) => values[row].into_bound_py_any(py),
        Column::UInt32(values) => values[row].into_bound_py_any(py),
        Column::Float(values) => values[row].into_bound_py_any(py),
        Column::Bool(values) => values[row].into_bound_py_any(py),
    }
}
