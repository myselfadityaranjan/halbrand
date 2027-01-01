//! The experimental comparison of one person with their own earlier sessions.

use std::num::NonZeroUsize;

use halbrand_anor::{InputMode, PhysicalUnit};
use halbrand_bundle::Named;
use halbrand_hollin::continuity::{
    choose_threshold, evaluate, Comparison, Feature, Missing, NoDistance, Population, Profile,
    Rules, Samples, Scale,
};
use pyo3::prelude::*;

use crate::convert::{argument, whole};
use crate::errors::to_py_err;

pub fn add_to(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(continuity_scales, m)?)?;
    m.add_function(wrap_pyfunction!(continuity_profile, m)?)?;
    m.add_function(wrap_pyfunction!(continuity_comparison, m)?)?;
    m.add_function(wrap_pyfunction!(choose_continuity_threshold, m)?)?;
    m.add_function(wrap_pyfunction!(evaluate_continuity_json, m)?)
}

/// The fields of `RobustContinuityComparator`. Python keeps plain data, which can be stored and
/// changed, so it is checked whenever it is used.
#[derive(FromPyObject)]
struct Comparator<'py> {
    min_samples: Bound<'py, PyAny>,
    min_feature_overlap: Bound<'py, PyAny>,
    allowed_input_modes: Vec<String>,
    feature_names_: Vec<String>,
    units_: Vec<String>,
    scales_: Vec<Option<f64>>,
    people_: Vec<usize>,
}

/// The fields of `EnrolledReference` that a comparison needs.
#[derive(FromPyObject)]
struct Reference {
    feature_names: Vec<String>,
    units: Vec<String>,
    feature_medians: Vec<Option<f64>>,
    input_mode: String,
}

/// The fields of `ContinuityComparison` that a threshold depends on.
#[derive(FromPyObject)]
struct Compared {
    reference_id: String,
    is_genuine: bool,
    state: String,
    distance: Option<f64>,
}

/// One entry of a mask. Arrays often have 1 and 0 instead of true and false.
struct Valid(bool);

impl<'py> FromPyObject<'_, 'py> for Valid {
    type Error = PyErr;

    fn extract(given: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        match given.extract::<f64>() {
            Ok(1.0) => Ok(Self(true)),
            Ok(0.0) => Ok(Self(false)),
            _ => Err(to_py_err(format!(
                "a mask holds true and false, or 1 and 0 (got {})",
                *given
            ))),
        }
    }
}

type Rows<T> = Vec<Vec<T>>;
/// The scale of each feature, how many people each comes from, and what to know before trusting
/// them.
type Learnt = (Vec<Option<f64>>, Vec<usize>, Vec<String>);

impl Comparator<'_> {
    fn rules(&self) -> PyResult<Rules> {
        let from_one = NonZeroUsize::MIN..=NonZeroUsize::MAX;
        let modes = self.allowed_input_modes.iter();
        Ok(Rules {
            min_samples: whole("min_samples", &self.min_samples, from_one.clone())?,
            min_features: whole("min_feature_overlap", &self.min_feature_overlap, from_one)?,
            input_modes: modes
                .map(|mode| input_mode(mode))
                .collect::<PyResult<_>>()?,
        })
    }

    fn population(self) -> PyResult<Population> {
        if self.feature_names_.is_empty() {
            let problem = "call fit_population first, to learn how much each feature varies";
            return Err(to_py_err(problem));
        }
        if self.people_.len() != self.scales_.len() {
            return Err(to_py_err("scales_ and people_ must have the same length"));
        }
        let rules = self.rules()?;
        let scales = self.scales_.into_iter().zip(self.people_);
        let scales = scales.map(|(value, people)| value.map(|value| Scale { value, people }));
        let features = features(self.feature_names_, self.units_)?;
        Population::new(features, scales.collect(), rules).map_err(to_py_err)
    }
}

fn known<T: Named>(what: &str, name: &str) -> PyResult<T> {
    T::from_name(name).ok_or_else(|| {
        let names: Vec<&str> = T::ALL.iter().map(|one| one.name()).collect();
        let names = names.join(", ");
        to_py_err(format!(
            "there is no {what} '{name}'; choose one of {names}"
        ))
    })
}

fn input_mode(name: &str) -> PyResult<InputMode> {
    known("input mode", name)
}

fn features(names: Vec<String>, units: Vec<String>) -> PyResult<Vec<Feature>> {
    if names.len() != units.len() {
        return Err(to_py_err(format!(
            "there are {} feature names, but {} units",
            names.len(),
            units.len()
        )));
    }
    let features = names.into_iter().zip(units).map(|(name, unit)| {
        let unit = known::<PhysicalUnit>("unit", &unit)?;
        Ok(Feature { name, unit })
    });
    features.collect()
}

/// Puts the values and their mask together.
fn samples(
    values: Rows<Option<f64>>,
    mask: Rows<Valid>,
    names: Vec<String>,
    units: Vec<String>,
) -> PyResult<Samples> {
    let widths = values.iter().map(Vec::len);
    if !widths.eq(mask.iter().map(Vec::len)) {
        let problem = "the mask must have one entry for every value of the samples";
        return Err(to_py_err(problem));
    }
    let rows = values.into_iter().zip(mask).map(|(values, mask)| {
        let row = values.into_iter().zip(mask);
        row.map(|(value, valid)| value.filter(|_| valid.0))
            .collect()
    });
    Samples::new(features(names, units)?, rows.collect()).map_err(to_py_err)
}

#[pyfunction]
fn continuity_scales(
    comparator: Comparator<'_>,
    values: Rows<Option<f64>>,
    mask: Rows<Valid>,
    names: Vec<String>,
    units: Vec<String>,
    people: Vec<String>,
) -> PyResult<Learnt> {
    let samples = samples(values, mask, names, units)?;
    let learnt = Population::learn(&samples, &people, comparator.rules()?).map_err(to_py_err)?;
    let scales = learnt.scales().iter();
    let (values, people) = scales
        .map(|scale| (scale.map(|s| s.value), scale.map_or(0, |s| s.people)))
        .unzip();
    Ok((values, people, learnt.warnings()))
}

/// Returns the median of each feature.
#[pyfunction]
fn continuity_profile(
    comparator: Comparator<'_>,
    values: Rows<Option<f64>>,
    mask: Rows<Valid>,
    names: Vec<String>,
    units: Vec<String>,
    mode: &str,
) -> PyResult<Vec<Option<f64>>> {
    let population = comparator.population()?;
    let earlier = samples(values, mask, names, units)?;
    let profile = population.enroll(&earlier, input_mode(mode)?);
    Ok(profile.map_err(to_py_err)?.medians().to_vec())
}

/// Returns the state, the distance, how many features could be compared, and the reason.
#[pyfunction]
#[pyo3(signature = (comparator, reference, values, mask, names, units, mode, shift_normalize = false))]
#[allow(clippy::too_many_arguments)]
fn continuity_comparison(
    comparator: Comparator<'_>,
    reference: Reference,
    values: Rows<Option<f64>>,
    mask: Rows<Valid>,
    names: Vec<String>,
    units: Vec<String>,
    mode: &str,
    shift_normalize: bool,
) -> PyResult<(&'static str, Option<f64>, usize, String)> {
    let population = comparator.population()?;
    let enrolled = features(reference.feature_names, reference.units)?;
    let enrolled_mode = input_mode(&reference.input_mode)?;
    let profile = Profile::new(enrolled, reference.feature_medians, enrolled_mode);
    let profile = profile.map_err(to_py_err)?;
    let probe = samples(values, mask, names, units)?;
    let mode = input_mode(mode)?;
    let outcome = if shift_normalize {
        population.compare_shift_normalized(&profile, &probe, mode)
    } else {
        population.compare(&profile, &probe, mode)
    };
    Ok(match outcome {
        Ok(found) => {
            let reason = if shift_normalize {
                "scored_1to1_shift_normalized".to_owned()
            } else {
                "scored_1to1_comparison".to_owned()
            };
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

fn state(missing: Missing) -> &'static str {
    match missing {
        Missing::Insufficient => "insufficient",
        Missing::Unsupported => "unsupported",
    }
}

fn comparisons(compared: Vec<Compared>) -> PyResult<Vec<Comparison>> {
    let compared = compared.into_iter().map(|one| {
        let distance = match (one.state.as_str(), one.distance) {
            ("issued", Some(distance)) => Ok(distance),
            ("issued", None) => {
                return Err(to_py_err("a comparison that was issued needs a distance"));
            }
            ("insufficient", _) => Err(Missing::Insufficient),
            ("unsupported", _) => Err(Missing::Unsupported),
            (other, _) => {
                return Err(to_py_err(format!(
                    "a comparison is issued, insufficient or unsupported, not '{other}'"
                )));
            }
        };
        Comparison::new(one.reference_id, one.is_genuine, distance).map_err(to_py_err)
    });
    compared.collect()
}

/// Returns the threshold, and why it may not hold for other people.
#[pyfunction]
fn choose_continuity_threshold(
    compared: Vec<Compared>,
    max_false_match_rate: &Bound<'_, PyAny>,
) -> PyResult<Option<(f64, Option<String>)>> {
    let most = argument("max_false_match_rate", max_false_match_rate)?;
    let chosen = choose_threshold(&comparisons(compared)?, most);
    let chosen = chosen.map_err(to_py_err)?;
    Ok(chosen.map(|threshold| (threshold.distance, threshold.warning)))
}

#[pyfunction]
fn evaluate_continuity_json(
    compared: Vec<Compared>,
    threshold: &Bound<'_, PyAny>,
) -> PyResult<String> {
    let threshold = argument("threshold", threshold)?;
    let found = evaluate(&comparisons(compared)?, threshold).map_err(to_py_err)?;
    serde_json::to_string(&found).map_err(to_py_err)
}
