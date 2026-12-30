//! Models that name agents, their test, and the comparison of tested runs.

use std::collections::BTreeMap;

use halbrand_anor::{FeatureView, ObservationRecord};
use halbrand_hollin::{
    compare_runs, fit_models, markdown_lines, printable, recording_digest, EstimatorName,
    EvaluationReport, FitReport, FitRequest, Model, Run, Scorecard, SealedTest, StoredEvaluation,
    TestRequest, TestSet,
};
use pyo3::prelude::*;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PySealedTest>()?;
    m.add_function(wrap_pyfunction!(estimator_inputs, m)?)?;
    m.add_function(wrap_pyfunction!(fit_models_json, m)?)?;
    m.add_function(wrap_pyfunction!(fit_report_text, m)?)?;
    m.add_function(wrap_pyfunction!(evaluation_text, m)?)?;
    m.add_function(wrap_pyfunction!(evaluation_markdown, m)?)?;
    m.add_function(wrap_pyfunction!(printable_line, m)?)?;
    m.add_function(wrap_pyfunction!(why_evaluation_is_stale, m)?)?;
    m.add_function(wrap_pyfunction!(compare_runs_json, m)?)?;
    m.add_function(wrap_pyfunction!(score_model_json, m)?)?;
    m.add_function(wrap_pyfunction!(scorecard_json, m)?)?;
    m.add_function(wrap_pyfunction!(recording_digests_json, m)?)?;
    Ok(())
}

fn read<T: DeserializeOwned>(json: &str) -> PyResult<T> {
    serde_json::from_str(json).map_err(to_py_err)
}

/// Every estimator, with what its scores depend on: `feature_vector` or `exact_key`.
#[pyfunction]
fn estimator_inputs() -> Vec<(&'static str, &'static str)> {
    EstimatorName::ALL
        .map(|name| (name.as_str(), name.input().as_str()))
        .to_vec()
}

/// Trains models and selects one. Returns the report, the model files and the IDs of the trials
/// that the models were made from.
#[pyfunction]
fn fit_models_json(py: Python<'_>, request_json: &str) -> PyResult<String> {
    let request: FitRequest = read(request_json)?;
    let shaping = request.trials.iter().filter(|t| t.shapes_models());
    let made_from: Vec<String> = shaping.map(|t| t.record.trial_id.clone()).collect();
    let (report, models) = py.detach(|| fit_models(request)).map_err(to_py_err)?;
    let models: BTreeMap<_, _> = models.iter().map(|(name, m)| (name, m.to_json())).collect();
    Ok(json!({ "report": report, "models": models, "made_from": made_from }).to_string())
}

/// A test of trained models. Creating one checks that nothing changed since training.
#[pyclass(name = "SealedTest", module = "halbrand._core", frozen)]
struct PySealedTest(SealedTest);

#[pymethods]
impl PySealedTest {
    #[new]
    fn new(py: Python<'_>, request_json: &str) -> PyResult<Self> {
        let request: TestRequest = read(request_json)?;
        py.detach(|| SealedTest::new(request))
            .map(Self)
            .map_err(to_py_err)
    }

    /// Scores the models. `test_set_json` says how often the test set was opened.
    fn run_json(&self, py: Python<'_>, test_set_json: &str) -> PyResult<String> {
        let test_set: TestSet = read(test_set_json)?;
        let report = py.detach(|| self.0.run(test_set)).map_err(to_py_err)?;
        serde_json::to_string(&report).map_err(to_py_err)
    }
}

/// `fit.json` as text for a reader.
#[pyfunction]
fn fit_report_text(report_json: &str) -> PyResult<String> {
    Ok(read::<FitReport>(report_json)?.to_string())
}

/// `evaluation.json` as text for a reader.
#[pyfunction]
fn evaluation_text(report_json: &str) -> PyResult<String> {
    Ok(read::<EvaluationReport>(report_json)?.to_string())
}

/// The lines about models in the Markdown report of a study.
#[pyfunction]
fn evaluation_markdown(report_json: &str) -> PyResult<Vec<String>> {
    Ok(markdown_lines(&read(report_json)?))
}

/// A line with names from someone else's file, without line breaks and other control characters.
#[pyfunction]
fn printable_line(text: &str) -> String {
    printable(text)
}

/// Why a stored evaluation no longer describes its study, if it does not.
#[pyfunction]
fn why_evaluation_is_stale(stored_json: &str) -> PyResult<Option<String>> {
    let stored: StoredEvaluation = read(stored_json)?;
    Ok(stored.why_stale().map(|why| why.to_string()))
}

/// Compares two evaluations. Returns the report and its text.
#[pyfunction]
fn compare_runs_json(
    name_a: &str,
    evaluation_a_json: &str,
    name_b: &str,
    evaluation_b_json: &str,
) -> PyResult<String> {
    let report_a = Run::read(name_a, read(evaluation_a_json)?).map_err(to_py_err)?;
    let report_b = Run::read(name_b, read(evaluation_b_json)?).map_err(to_py_err)?;
    let run = |name, report| Run { name, report };
    let found = compare_runs(&run(name_a, &report_a), &run(name_b, &report_b));
    let found = found.map_err(to_py_err)?;
    Ok(json!({ "report": found, "text": found.to_string() }).to_string())
}

/// The score of every agent for each feature view, from a model file.
#[pyfunction]
fn score_model_json(py: Python<'_>, model_json: &str, views_json: &str) -> PyResult<String> {
    let (model, views): (Value, Vec<FeatureView>) = (read(model_json)?, read(views_json)?);
    let scored = py.detach(|| {
        let model = Model::from_json(model)?;
        let scored = model.score(views.iter().collect())?;
        let scores: Vec<Vec<f64>> = scored.into_iter().map(|s| s.scores).collect();
        Ok::<_, halbrand_hollin::HollinError>(json!({ "agents": model.agents(), "scores": scores }))
    });
    Ok(scored.map_err(to_py_err)?.to_string())
}

/// Counts what a model did to known trials and to outsiders.
#[pyfunction]
fn scorecard_json(known_json: &str, outsiders_json: &str) -> PyResult<String> {
    let card = Scorecard::count(
        &read::<Vec<_>>(known_json)?,
        &read::<Vec<_>>(outsiders_json)?,
        &[],
    );
    serde_json::to_string(&card).map_err(to_py_err)
}

/// A fingerprint of each trial's recording, from the trial ID and its observations.
#[pyfunction]
fn recording_digests_json(py: Python<'_>, trials_json: &str) -> PyResult<String> {
    let trials: BTreeMap<String, Vec<ObservationRecord>> = read(trials_json)?;
    let digests: BTreeMap<String, String> = py.detach(|| {
        let digests = trials
            .into_iter()
            .map(|(id, rows)| (id, recording_digest(&rows)));
        digests.collect()
    });
    serde_json::to_string(&digests).map_err(to_py_err)
}
