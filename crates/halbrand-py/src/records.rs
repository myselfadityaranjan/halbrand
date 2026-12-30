//! The study file, the records in a bundle and the withdrawal ledger.

use halbrand_anor::{
    validate_assignments, validate_label_trust, verify_bundle_compatibility, AssignmentRecord,
    BundleCompatibilitySpec, LabelRecord, WithdrawalLedger,
};
use halbrand_bundle::parse_study;
use pyo3::prelude::*;

use crate::to_py_err;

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
fn parse_study_toml_json(src: &str) -> PyResult<String> {
    let cfg = parse_study(src).map_err(to_py_err)?;
    serde_json::to_string(&cfg).map_err(to_py_err)
}

#[pyfunction]
fn validate_assignments_json(records_json: &str) -> PyResult<bool> {
    let records: Vec<AssignmentRecord> = serde_json::from_str(records_json).map_err(to_py_err)?;
    validate_assignments(&records).map_err(to_py_err)?;
    Ok(true)
}

#[pyfunction]
fn validate_labels_json(
    labels_json: &str,
    allow_inferred: bool,
    allow_self_declared: bool,
) -> PyResult<bool> {
    let labels: Vec<LabelRecord> = serde_json::from_str(labels_json).map_err(to_py_err)?;
    for lbl in &labels {
        validate_label_trust(lbl, allow_inferred, allow_self_declared).map_err(to_py_err)?;
    }
    Ok(true)
}

#[pyfunction]
fn verify_bundle_compatibility_json(expected_json: &str, actual_json: &str) -> PyResult<bool> {
    let expected: BundleCompatibilitySpec =
        serde_json::from_str(expected_json).map_err(to_py_err)?;
    let actual: BundleCompatibilitySpec = serde_json::from_str(actual_json).map_err(to_py_err)?;
    verify_bundle_compatibility(&expected, &actual).map_err(to_py_err)?;
    Ok(true)
}

/// Registers `(artifact_id, kind, parents)` rows in the lineage graph.
#[pyfunction]
fn register_artifacts_json(
    ledger_json: &str,
    artifacts: Vec<(String, String, Vec<String>)>,
) -> PyResult<String> {
    let mut ledger: WithdrawalLedger = serde_json::from_str(ledger_json).map_err(to_py_err)?;
    for (id, kind, parents) in artifacts {
        ledger.register(&id, &kind, parents);
    }
    serde_json::to_string(&ledger).map_err(to_py_err)
}

#[pyfunction]
fn apply_withdrawal_json(ledger_json: &str, record_id: &str, reason: &str) -> PyResult<String> {
    let mut ledger: WithdrawalLedger = serde_json::from_str(ledger_json).map_err(to_py_err)?;
    let impact = ledger.revoke(record_id, reason);
    let out = serde_json::json!({
        "impact": impact,
        "ledger": ledger,
    });
    serde_json::to_string(&out).map_err(to_py_err)
}

#[pyfunction]
fn ensure_record_permitted_json(ledger_json: &str, record_id: &str) -> PyResult<bool> {
    let ledger: WithdrawalLedger = serde_json::from_str(ledger_json).map_err(to_py_err)?;
    ledger.ensure_permitted(record_id).map_err(to_py_err)?;
    Ok(true)
}
