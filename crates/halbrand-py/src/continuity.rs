//! The experimental comparison of one person with their own earlier sessions.

use halbrand_anor::{InputMode, PhysicalUnit};
use halbrand_bundle::Named;
use halbrand_hollin::continuity::{
    choose_threshold, evaluate, Comparison, Feature, Missing, NoDistance, Population, Profile,
    Rules, Samples,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyPopulation>()?;
    m.add_function(wrap_pyfunction!(choose_continuity_threshold, m)?)?;
    m.add_function(wrap_pyfunction!(evaluate_continuity_json, m)?)
}

type Rows<T> = Vec<Vec<T>>;
/// The name and the unit of each feature.
type Features = Vec<(String, String)>;
/// The enrolled profile, whether the probe is of the same person, the state and the distance.
type Compared = (String, bool, String, Option<f64>);

fn known<T: Named>(what: &str, name: &str) -> PyResult<T> {
    T::from_name(name).ok_or_else(|| {
        let names: Vec<&str> = T::ALL.iter().map(|one| one.name()).collect();
        let names = names.join(", ");
        PyValueError::new_err(format!(
            "there is no {what} '{name}'; choose one of {names}"
        ))
    })
}

fn features(names: Features) -> PyResult<Vec<Feature>> {
    let features = names.into_iter().map(|(name, unit)| {
        let unit = known::<PhysicalUnit>("unit", &unit)?;
        Ok(Feature { name, unit })
    });
    features.collect()
}

/// Puts the values and their mask together.
fn samples(names: Features, values: Rows<Option<f64>>, mask: Rows<bool>) -> PyResult<Samples> {
    let widths = values.iter().map(Vec::len);
    if !widths.eq(mask.iter().map(Vec::len)) {
        let problem = "the mask must have one entry for every value of the samples";
        return Err(PyValueError::new_err(problem));
    }
    let rows = values.into_iter().zip(mask).map(|(values, mask)| {
        let row = values.into_iter().zip(mask);
        row.map(|(value, valid)| value.filter(|_| valid)).collect()
    });
    Samples::new(features(names)?, rows.collect()).map_err(to_py_err)
}

/// Other people, who say how much each feature varies.
#[pyclass(name = "Population", module = "halbrand._core", frozen)]
struct PyPopulation(Population);

#[pymethods]
impl PyPopulation {
    #[staticmethod]
    fn learn(
        names: Features,
        values: Rows<Option<f64>>,
        mask: Rows<bool>,
        people: Vec<String>,
        min_samples: usize,
        min_feature_overlap: usize,
        input_modes: Vec<String>,
    ) -> PyResult<Self> {
        let input_modes = input_modes.iter().map(|mode| known("input mode", mode));
        let rules = Rules {
            min_samples,
            min_features: min_feature_overlap,
            input_modes: input_modes.collect::<PyResult<_>>()?,
        };
        let population = Population::learn(&samples(names, values, mask)?, &people, rules);
        population.map(Self).map_err(to_py_err)
    }

    fn scales(&self) -> Vec<Option<f64>> {
        self.0.scales().to_vec()
    }

    fn warnings(&self) -> Vec<String> {
        self.0.warnings()
    }

    /// Returns the median of each feature.
    fn enroll(
        &self,
        names: Features,
        values: Rows<Option<f64>>,
        mask: Rows<bool>,
        input_mode: &str,
    ) -> PyResult<Vec<Option<f64>>> {
        let mode = known::<InputMode>("input mode", input_mode)?;
        let profile = self.0.enroll(&samples(names, values, mask)?, mode);
        Ok(profile.map_err(to_py_err)?.medians().to_vec())
    }

    /// `profile` holds its features, their medians and the input mode. Returns the state, the
    /// distance, how many features could be compared, and the reason.
    fn compare(
        &self,
        profile: (Features, Vec<Option<f64>>, String),
        names: Features,
        values: Rows<Option<f64>>,
        mask: Rows<bool>,
        input_mode: &str,
    ) -> PyResult<(&'static str, Option<f64>, usize, String)> {
        let (enrolled, medians, enrolled_mode) = profile;
        let enrolled_mode = known::<InputMode>("input mode", &enrolled_mode)?;
        let profile = Profile::new(features(enrolled)?, medians, enrolled_mode);
        let profile = profile.map_err(to_py_err)?;
        let probe = samples(names, values, mask)?;
        let mode = known::<InputMode>("input mode", input_mode)?;
        Ok(match self.0.compare(&profile, &probe, mode) {
            Ok(found) => {
                let reason = "scored_1to1_comparison".to_owned();
                ("issued", Some(found.value), found.features, reason)
            }
            Err(why) => {
                let shared = match why {
                    NoDistance::FewFeatures { shared, .. } => shared,
                    _ => 0,
                };
                (state(why.kind()), None, shared, why.to_string())
            }
        })
    }
}

fn state(missing: Missing) -> &'static str {
    match missing {
        Missing::Insufficient => "insufficient",
        Missing::Unsupported => "unsupported",
    }
}

fn comparisons(compared: Vec<Compared>) -> PyResult<Vec<Comparison>> {
    let compared = compared
        .into_iter()
        .map(|(claimed, genuine, name, distance)| {
            let distance = match (name.as_str(), distance) {
                ("issued", Some(distance)) => Ok(distance),
                ("issued", None) => {
                    let problem = "a comparison that was issued needs a distance";
                    return Err(PyValueError::new_err(problem));
                }
                ("insufficient", _) => Err(Missing::Insufficient),
                ("unsupported", _) => Err(Missing::Unsupported),
                (other, _) => {
                    return Err(PyValueError::new_err(format!(
                        "a comparison is issued, insufficient or unsupported, not '{other}'"
                    )))
                }
            };
            Comparison::new(claimed, genuine, distance).map_err(to_py_err)
        });
    compared.collect()
}

/// Returns the threshold, and why it may not hold for other people.
#[pyfunction]
fn choose_continuity_threshold(
    compared: Vec<Compared>,
    max_false_match_rate: f64,
) -> PyResult<Option<(f64, Option<String>)>> {
    let chosen = choose_threshold(&comparisons(compared)?, max_false_match_rate);
    let chosen = chosen.map_err(to_py_err)?;
    Ok(chosen.map(|threshold| (threshold.distance, threshold.warning)))
}

#[pyfunction]
fn evaluate_continuity_json(compared: Vec<Compared>, threshold: f64) -> PyResult<String> {
    let found = evaluate(&comparisons(compared)?, threshold).map_err(to_py_err)?;
    serde_json::to_string(&found).map_err(to_py_err)
}
