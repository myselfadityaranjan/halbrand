//! The study file, the records in a bundle and the withdrawal ledger.

use halbrand_anor::{
    validate_assignments, validate_label_trust, verify_bundle_compatibility, AssignmentRecord,
    BundleCompatibilitySpec, LabelRecord, WithdrawalLedger,
};
use halbrand_bundle::{parse_study, BundleError};
use pyo3::prelude::*;

use crate::errors::{detached, raise, to_py_err};

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(parse_study_toml_json, m)?)?;
    m.add_function(wrap_pyfunction!(validate_assignments_json, m)?)?;
    m.add_function(wrap_pyfunction!(validate_labels_json, m)?)?;
    m.add_function(wrap_pyfunction!(verify_bundle_compatibility_json, m)?)?;
    m.add_function(wrap_pyfunction!(register_artifacts_json, m)?)?;
    m.add_function(wrap_pyfunction!(apply_withdrawal_json, m)?)?;
    m.add_function(wrap_pyfunction!(ensure_record_permitted_json, m)?)?;
    Ok(())
}

#[pyfunction]
fn parse_study_toml_json(py: Python<'_>, src: &str) -> PyResult<String> {
    detached(py, || {
        let cfg = parse_study(src).map_err(raise)?;
        serde_json::to_string(&cfg).map_err(to_py_err)
    })
}

#[pyfunction]
fn validate_assignments_json(py: Python<'_>, records_json: &str) -> PyResult<bool> {
    detached(py, || {
        let records: Vec<AssignmentRecord> =
            serde_json::from_str(records_json).map_err(to_py_err)?;
        validate_assignments(&records).map_err(to_py_err)?;
        Ok(true)
    })
}

#[pyfunction]
fn validate_labels_json(
    py: Python<'_>,
    labels_json: &str,
    allow_inferred: bool,
    allow_self_declared: bool,
) -> PyResult<bool> {
    detached(py, || {
        let labels: Vec<LabelRecord> = serde_json::from_str(labels_json).map_err(to_py_err)?;
        for label in &labels {
            validate_label_trust(label, allow_inferred, allow_self_declared).map_err(to_py_err)?;
        }
        Ok(true)
    })
}

#[pyfunction]
fn verify_bundle_compatibility_json(
    py: Python<'_>,
    expected_json: &str,
    actual_json: &str,
) -> PyResult<bool> {
    detached(py, || {
        let read = |json| serde_json::from_str::<BundleCompatibilitySpec>(json).map_err(to_py_err);
        let (expected, actual) = (read(expected_json)?, read(actual_json)?);
        verify_bundle_compatibility(&expected, &actual).map_err(to_py_err)?;
        Ok(true)
    })
}

/// Registers `(artifact_id, kind, parents)` rows in the lineage graph.
#[pyfunction]
fn register_artifacts_json(
    py: Python<'_>,
    ledger_json: &str,
    artifacts: Vec<(String, String, Vec<String>)>,
) -> PyResult<String> {
    detached(py, || {
        let mut ledger = read_ledger(ledger_json)?;
        for (id, kind, parents) in artifacts {
            ledger.register(&id, &kind, parents);
        }
        serde_json::to_string(&ledger).map_err(to_py_err)
    })
}

fn read_ledger(json: &str) -> PyResult<WithdrawalLedger> {
    serde_json::from_str(json).map_err(to_py_err)
}

#[pyfunction]
fn apply_withdrawal_json(
    py: Python<'_>,
    ledger_json: &str,
    record_id: &str,
    reason: &str,
) -> PyResult<String> {
    detached(py, || {
        let mut ledger = read_ledger(ledger_json)?;
        let impact = ledger.revoke(record_id, reason);
        Ok(serde_json::json!({ "impact": impact, "ledger": ledger }).to_string())
    })
}

#[pyfunction]
fn ensure_record_permitted_json(
    py: Python<'_>,
    ledger_json: &str,
    record_id: &str,
) -> PyResult<bool> {
    detached(py, || {
        let permitted = read_ledger(ledger_json)?.ensure_permitted(record_id);
        permitted.map_err(|e| raise(BundleError::from(e)))?;
        Ok(true)
    })
}
