//! Models that name agents.

use halbrand_anor::FeatureView;
use halbrand_hollin::{EstimatorName, Model, Scorecard};
use pyo3::prelude::*;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::errors::{detached, raise, to_py_err};

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(estimator_inputs, m)?)?;
    m.add_function(wrap_pyfunction!(score_model_json, m)?)?;
    m.add_function(wrap_pyfunction!(scorecard_json, m)?)?;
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

/// The score of every agent for each feature view, from a model file.
#[pyfunction]
fn score_model_json(py: Python<'_>, model_json: &str, views_json: &str) -> PyResult<String> {
    detached(py, || {
        let (model, views): (Value, Vec<FeatureView>) = (read(model_json)?, read(views_json)?);
        let model = Model::from_json(model).map_err(raise)?;
        let scored = model.score(views.iter().collect()).map_err(raise)?;
        let scores: Vec<Vec<f64>> = scored.into_iter().map(|s| s.scores).collect();
        Ok(json!({ "agents": model.agents(), "scores": scores }).to_string())
    })
}

/// Counts what a model did to known trials and to outsiders.
#[pyfunction]
fn scorecard_json(py: Python<'_>, known_json: &str, outsiders_json: &str) -> PyResult<String> {
    detached(py, || {
        let (known, outsiders): (Vec<_>, Vec<_>) = (read(known_json)?, read(outsiders_json)?);
        let card = Scorecard::count(&known, &outsiders, &[]);
        serde_json::to_string(&card).map_err(to_py_err)
    })
}
