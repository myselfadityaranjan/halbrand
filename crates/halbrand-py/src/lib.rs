//! `halbrand-py` — PyO3 extension module (`halbrand._core`) bridging Python research
//! workflows to the native Rust core with Rayon multi-threaded batch execution.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use halbrand_anor::{
    parse_study_toml, sha256_hex, validate_assignments, validate_label_trust,
    verify_bundle_compatibility, AssignmentRecord, BundleCompatibilitySpec, FeatureView,
    LabelRecord, ObservationRecord, SourceGranularity, WithdrawalLedger,
};
use halbrand_estel::{
    brier_calibration, clopper_pearson_ci, compute_frontier_partial, empirical_ceiling,
    grouped_bootstrap_ci, profile_threshold_gap, zero_budget_intersection_partial,
    zero_error_upper_bound, SolverConfig,
};
use halbrand_gil::{descriptor_for_view, extract_view, ExtractOptions, ViewKind};
use halbrand_ithil::{
    replay_trial, BoundedIngestionQueue, QuarantinePolicy, ReplayConfig, ReplaySummary,
};
use halbrand_traces::{parse_json, plan_study, read_folder, read_trace, shell_action, Layout};
use halbrand_westfold::{
    analyze_coverage, assign_grouped_splits, verify_disjoint_splits, ObservedSlot, SplitFraction,
    TrialSplitRow,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

fn to_py_err<E: std::fmt::Display>(err: E) -> PyErr {
    PyValueError::new_err(err.to_string())
}

#[derive(Debug, Deserialize)]
struct TrialEventsInput {
    trial_id: String,
    observations: Vec<ObservationRecord>,
}

#[derive(Debug, Serialize)]
struct ReplayAndExtractItem {
    trial_id: String,
    replay: ReplaySummary,
    view: FeatureView,
}

#[pyfunction]
fn core_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[pyfunction]
fn sha256_hex_bytes(data: &[u8]) -> String {
    sha256_hex(data)
}

#[pyfunction]
fn parse_study_toml_json(src: &str) -> PyResult<String> {
    let cfg = parse_study_toml(src).map_err(to_py_err)?;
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

#[pyfunction]
#[pyo3(signature = (view, options_json=None))]
fn descriptor_for_view_json(view: &str, options_json: Option<&str>) -> PyResult<String> {
    let kind = ViewKind::parse(view).map_err(to_py_err)?;
    let opts: ExtractOptions = match options_json {
        Some(raw) => serde_json::from_str(raw).map_err(to_py_err)?,
        None => ExtractOptions::default(),
    };
    let desc = descriptor_for_view(kind, &opts);
    serde_json::to_string(&desc).map_err(to_py_err)
}

/// Multi-threaded (Rayon) deterministic two-clock replay and feature extraction across a batch of trials.
#[pyfunction]
#[pyo3(signature = (trials_json, cutoff_ms, view, options_json=None, source_granularity="event_stream", quarantine_policy="quarantine", require_zero_origin=true))]
#[allow(clippy::too_many_arguments)]
fn replay_and_extract_batch_json(
    py: Python<'_>,
    trials_json: &str,
    cutoff_ms: i64,
    view: &str,
    options_json: Option<&str>,
    source_granularity: &str,
    quarantine_policy: &str,
    require_zero_origin: bool,
) -> PyResult<String> {
    let trials: Vec<TrialEventsInput> = serde_json::from_str(trials_json).map_err(to_py_err)?;
    let kind = ViewKind::parse(view).map_err(to_py_err)?;
    let opts: ExtractOptions = match options_json {
        Some(raw) => serde_json::from_str(raw).map_err(to_py_err)?,
        None => ExtractOptions::default(),
    };
    let granularity = match source_granularity {
        "event_stream" => SourceGranularity::EventStream,
        "summary_only" => SourceGranularity::SummaryOnly,
        other => {
            return Err(PyValueError::new_err(format!(
                "invalid source_granularity '{other}'"
            )))
        }
    };
    let policy = match quarantine_policy {
        "quarantine" => QuarantinePolicy::Quarantine,
        "fail_fast" => QuarantinePolicy::FailFast,
        other => {
            return Err(PyValueError::new_err(format!(
                "invalid quarantine_policy '{other}'"
            )))
        }
    };

    let cfg = ReplayConfig {
        cutoff_ms,
        quarantine_policy: policy,
        source_granularity: granularity,
        require_zero_origin,
    };

    // Release the Python GIL while Rayon processes trials in parallel.
    let results: Result<Vec<ReplayAndExtractItem>, String> = py.detach(|| {
        trials
            .par_iter()
            .map(|t| {
                let replay =
                    replay_trial(&t.trial_id, &t.observations, &cfg).map_err(|e| e.to_string())?;
                let extracted = extract_view(&replay, kind, &opts).map_err(|e| e.to_string())?;
                Ok(ReplayAndExtractItem {
                    trial_id: t.trial_id.clone(),
                    replay,
                    view: extracted,
                })
            })
            .collect()
    });

    let items = results.map_err(PyValueError::new_err)?;
    serde_json::to_string(&items).map_err(to_py_err)
}

#[pyfunction]
fn replay_bounded_queue_json(
    trial_id: &str,
    observations_json: &str,
    capacity: usize,
    cutoff_ms: i64,
) -> PyResult<String> {
    let obs: Vec<ObservationRecord> = serde_json::from_str(observations_json).map_err(to_py_err)?;
    let mut queue = BoundedIngestionQueue::new(capacity);
    queue.push_batch(obs);
    let summary = queue
        .replay_trial_checked(trial_id, &ReplayConfig::at_cutoff(cutoff_ms))
        .map_err(to_py_err)?;
    let out = serde_json::json!({
        "ingestion": queue.report(),
        "replay": summary,
    });
    serde_json::to_string(&out).map_err(to_py_err)
}

#[pyfunction]
#[pyo3(signature = (observed_json, candidates, runners, conditions, unit_cost=1.0))]
fn analyze_coverage_json(
    observed_json: &str,
    candidates: Vec<String>,
    runners: Vec<String>,
    conditions: Vec<String>,
    unit_cost: f64,
) -> PyResult<String> {
    let observed: Vec<ObservedSlot> = serde_json::from_str(observed_json).map_err(to_py_err)?;
    let plan = analyze_coverage(&observed, &candidates, &runners, &conditions, unit_cost)
        .map_err(to_py_err)?;
    serde_json::to_string(&plan).map_err(to_py_err)
}

#[pyfunction]
#[pyo3(signature = (trials, fit, selection, calibration, test, seed=111))]
fn assign_grouped_splits_json(
    trials: Vec<(String, String)>,
    fit: f64,
    selection: f64,
    calibration: f64,
    test: f64,
    seed: u64,
) -> PyResult<String> {
    let frac = SplitFraction {
        fit,
        selection,
        calibration,
        test,
    };
    let rows = assign_grouped_splits(&trials, frac, seed).map_err(to_py_err)?;
    serde_json::to_string(&rows).map_err(to_py_err)
}

#[pyfunction]
fn verify_disjoint_splits_json(rows_json: &str) -> PyResult<bool> {
    let rows: Vec<TrialSplitRow> = serde_json::from_str(rows_json).map_err(to_py_err)?;
    verify_disjoint_splits(&rows).map_err(to_py_err)?;
    Ok(true)
}

#[pyfunction]
#[pyo3(signature = (groups_json, outsiders_json, enum_width_limit=16, allow_branch_and_bound=true, bnb_width_limit=64, bnb_node_budget=500000, incomplete_groups=Vec::new()))]
#[allow(clippy::too_many_arguments)]
fn compute_frontier_json(
    py: Python<'_>,
    groups_json: &str,
    outsiders_json: &str,
    enum_width_limit: usize,
    allow_branch_and_bound: bool,
    bnb_width_limit: usize,
    bnb_node_budget: usize,
    incomplete_groups: Vec<String>,
) -> PyResult<String> {
    let groups: BTreeMap<String, Vec<(String, String)>> =
        serde_json::from_str(groups_json).map_err(to_py_err)?;
    let outsiders: BTreeMap<String, Option<String>> =
        serde_json::from_str(outsiders_json).map_err(to_py_err)?;
    let incomplete: BTreeSet<String> = incomplete_groups.into_iter().collect();
    let cfg = SolverConfig {
        enum_width_limit,
        allow_branch_and_bound,
        bnb_width_limit,
        bnb_node_budget,
    };
    let report = py
        .detach(|| compute_frontier_partial(&groups, &incomplete, &outsiders, cfg))
        .map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}

#[pyfunction]
#[pyo3(signature = (groups_json, outsiders_json, incomplete_groups=Vec::new()))]
fn zero_budget_intersection_json(
    groups_json: &str,
    outsiders_json: &str,
    incomplete_groups: Vec<String>,
) -> PyResult<String> {
    let groups: BTreeMap<String, Vec<(String, String)>> =
        serde_json::from_str(groups_json).map_err(to_py_err)?;
    let outsiders: BTreeMap<String, String> =
        serde_json::from_str(outsiders_json).map_err(to_py_err)?;
    let incomplete: BTreeSet<String> = incomplete_groups.into_iter().collect();
    let report =
        zero_budget_intersection_partial(&groups, &incomplete, &outsiders).map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}

#[pyfunction]
fn empirical_ceiling_json(rows: Vec<(String, String)>) -> PyResult<String> {
    let report = empirical_ceiling(&rows).map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}

#[pyfunction]
fn profile_threshold_gap_json(
    py: Python<'_>,
    genuine_json: &str,
    nonmates_json: &str,
    assigned_pairs: usize,
    assigned_nonmates: usize,
    targets: Vec<usize>,
) -> PyResult<String> {
    let genuine: BTreeMap<String, Vec<i64>> =
        serde_json::from_str(genuine_json).map_err(to_py_err)?;
    let nonmates: BTreeMap<String, i64> = serde_json::from_str(nonmates_json).map_err(to_py_err)?;
    let report = py
        .detach(|| {
            profile_threshold_gap(
                &genuine,
                &nonmates,
                assigned_pairs,
                assigned_nonmates,
                &targets,
                SolverConfig::default(),
            )
        })
        .map_err(to_py_err)?;
    serde_json::to_string(&report).map_err(to_py_err)
}

#[pyfunction]
fn zero_error_upper_bound_py(n: usize, alpha: f64) -> PyResult<f64> {
    zero_error_upper_bound(n, alpha).map_err(to_py_err)
}

#[pyfunction]
fn clopper_pearson_ci_json(k: usize, n: usize, alpha: f64) -> PyResult<String> {
    let ci = clopper_pearson_ci(k, n, alpha).map_err(to_py_err)?;
    serde_json::to_string(&ci).map_err(to_py_err)
}

#[pyfunction]
#[pyo3(signature = (clusters, n_resamples=1000, alpha=0.05, seed=111))]
fn grouped_bootstrap_ci_json(
    py: Python<'_>,
    clusters: Vec<(f64, f64)>,
    n_resamples: usize,
    alpha: f64,
    seed: u64,
) -> PyResult<String> {
    let ci = py
        .detach(|| grouped_bootstrap_ci(&clusters, n_resamples, alpha, seed))
        .map_err(to_py_err)?;
    serde_json::to_string(&ci).map_err(to_py_err)
}

#[pyfunction]
#[pyo3(signature = (probs, outcomes, num_bins=10))]
fn brier_calibration_json(
    probs: Vec<f64>,
    outcomes: Vec<bool>,
    num_bins: usize,
) -> PyResult<String> {
    let cal = brier_calibration(&probs, &outcomes, num_bins).map_err(to_py_err)?;
    serde_json::to_string(&cal).map_err(to_py_err)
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

/// The shared action that a shell command counts as.
#[pyfunction(name = "shell_action")]
fn shell_action_py(command: &str) -> &'static str {
    shell_action(command).as_str()
}

/// Reads one trace in any supported format. `None` means that it is something else.
#[pyfunction]
fn read_trace_json(py: Python<'_>, trace_json: &str) -> PyResult<Option<String>> {
    let actions = py.detach(|| {
        let data = parse_json(trace_json).ok_or("not valid JSON")?;
        read_trace(&data).map_err(|e| e.to_string())
    });
    let Some(actions) = actions.map_err(PyValueError::new_err)? else {
        return Ok(None);
    };
    serde_json::to_string(&actions).map(Some).map_err(to_py_err)
}

/// Reads a folder of traces and plans a study of them. Nothing is written.
#[pyfunction]
fn plan_import_json(
    py: Python<'_>,
    folder: PathBuf,
    layout: &str,
    outsiders: BTreeSet<String>,
    cutoffs: Vec<i64>,
) -> PyResult<String> {
    let planned = py.detach(|| {
        let layout: Layout = layout.parse()?;
        plan_study(&read_folder(&folder, &layout)?, &outsiders, &cutoffs)
    });
    let planned = planned.map_err(to_py_err)?;
    let text = planned.report.to_string();
    let out = serde_json::json!({
        "study_toml": planned.study_toml,
        "trials": planned.trials,
        "report": planned.report,
        "text": text,
    });
    Ok(out.to_string())
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(core_version, m)?)?;
    m.add_function(wrap_pyfunction!(sha256_hex_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(parse_study_toml_json, m)?)?;
    m.add_function(wrap_pyfunction!(validate_assignments_json, m)?)?;
    m.add_function(wrap_pyfunction!(validate_labels_json, m)?)?;
    m.add_function(wrap_pyfunction!(verify_bundle_compatibility_json, m)?)?;
    m.add_function(wrap_pyfunction!(descriptor_for_view_json, m)?)?;
    m.add_function(wrap_pyfunction!(replay_and_extract_batch_json, m)?)?;
    m.add_function(wrap_pyfunction!(replay_bounded_queue_json, m)?)?;
    m.add_function(wrap_pyfunction!(analyze_coverage_json, m)?)?;
    m.add_function(wrap_pyfunction!(assign_grouped_splits_json, m)?)?;
    m.add_function(wrap_pyfunction!(verify_disjoint_splits_json, m)?)?;
    m.add_function(wrap_pyfunction!(compute_frontier_json, m)?)?;
    m.add_function(wrap_pyfunction!(zero_budget_intersection_json, m)?)?;
    m.add_function(wrap_pyfunction!(empirical_ceiling_json, m)?)?;
    m.add_function(wrap_pyfunction!(profile_threshold_gap_json, m)?)?;
    m.add_function(wrap_pyfunction!(zero_error_upper_bound_py, m)?)?;
    m.add_function(wrap_pyfunction!(clopper_pearson_ci_json, m)?)?;
    m.add_function(wrap_pyfunction!(grouped_bootstrap_ci_json, m)?)?;
    m.add_function(wrap_pyfunction!(brier_calibration_json, m)?)?;
    m.add_function(wrap_pyfunction!(register_artifacts_json, m)?)?;
    m.add_function(wrap_pyfunction!(apply_withdrawal_json, m)?)?;
    m.add_function(wrap_pyfunction!(ensure_record_permitted_json, m)?)?;
    m.add_function(wrap_pyfunction!(shell_action_py, m)?)?;
    m.add_function(wrap_pyfunction!(read_trace_json, m)?)?;
    m.add_function(wrap_pyfunction!(plan_import_json, m)?)?;
    Ok(())
}
