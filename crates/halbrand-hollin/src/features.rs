//! Feature vectors as one table, and the scaling learned from the fit trials.

use halbrand_anor::{verify_bundle_compatibility, BundleCompatibilitySpec, FeatureView};
use serde::{Deserialize, Serialize};

use crate::error::{HollinError, HollinResult};
use crate::numeric::{deviation, median, Matrix};

/// A column that varies less than this is left unscaled.
const SMALLEST_SCALE: f64 = 1e-8;

/// What some trials did, as one table: a row per trial and a column per feature.
#[derive(Debug, Clone)]
pub struct Evidence<'a> {
    spec: BundleCompatibilitySpec,
    views: Vec<&'a FeatureView>,
}

impl<'a> Evidence<'a> {
    /// Collects views that must all measure the same columns in the same way. `None` if there are no views.
    pub fn collect(views: Vec<&'a FeatureView>) -> HollinResult<Option<Self>> {
        let Some(first) = views.first() else {
            return Ok(None);
        };
        let spec = describe(first);
        for view in &views {
            let same = view.feature_names == spec.feature_names
                && view.units == spec.units
                && view.view_name == spec.view_name
                && view.view_revision == spec.view_revision
                && view.cutoff_ms == spec.cutoff_ms;
            if !same {
                verify_bundle_compatibility(&spec, &describe(view))?;
            }
            for found in [view.values.len(), view.validity_mask.len()] {
                if found != spec.feature_names.len() {
                    return Err(HollinError::WrongFeatureCount {
                        trial_id: view.trial_id.clone(),
                        expected: spec.feature_names.len(),
                        found,
                    });
                }
            }
        }
        Ok(Some(Self { spec, views }))
    }

    /// The readable key of each trial's full evidence.
    pub fn keys(&self) -> impl Iterator<Item = Option<&'a str>> + '_ {
        self.views.iter().map(|view| view.exact_key.as_deref())
    }
}

fn describe(view: &FeatureView) -> BundleCompatibilitySpec {
    BundleCompatibilitySpec {
        model_id: String::new(),
        view_name: view.view_name.clone(),
        view_revision: view.view_revision.clone(),
        cutoff_ms: view.cutoff_ms,
        candidate_set_version: "v1".to_string(),
        feature_names: view.feature_names.clone(),
        units: view.units.clone(),
        supported_profiles: vec!["default".to_string()],
    }
}

fn measured(view: &FeatureView, column: usize) -> Option<f64> {
    let value = view.values[column];
    (view.validity_mask[column] && value.is_finite()).then_some(value)
}

/// Fills gaps with the median and scales by the spread, both learned from the fit trials alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preprocessor {
    expected_spec: BundleCompatibilitySpec,
    medians: Vec<f64>,
    scales: Vec<f64>,
}

impl Preprocessor {
    pub fn fit(model_id: &str, fit: &Evidence) -> Self {
        let (medians, scales) = (0..fit.spec.feature_names.len())
            .map(|column| {
                let found: Vec<f64> = fit
                    .views
                    .iter()
                    .filter_map(|v| measured(v, column))
                    .collect();
                match median(&found) {
                    None => (0.0, 1.0),
                    Some(middle) => {
                        let spread = deviation(&found);
                        (middle, if spread > SMALLEST_SCALE { spread } else { 1.0 })
                    }
                }
            })
            .unzip();
        Self {
            expected_spec: BundleCompatibilitySpec {
                model_id: model_id.to_string(),
                ..fit.spec.clone()
            },
            medians,
            scales,
        }
    }

    /// Refuses columns that are missing, reordered or measured in another way than in training.
    pub fn transform(&self, evidence: &Evidence) -> HollinResult<Matrix> {
        verify_bundle_compatibility(&self.expected_spec, &evidence.spec)?;
        let rows = evidence.views.iter().map(|view| {
            let scaled = self.medians.iter().zip(&self.scales).enumerate();
            scaled
                .map(|(column, (middle, scale))| {
                    (measured(view, column).unwrap_or(*middle) - middle) / scale
                })
                .collect::<Vec<f64>>()
        });
        Ok(Matrix::from_rows(self.medians.len(), rows))
    }

    pub fn feature_names(&self) -> &[String] {
        &self.expected_spec.feature_names
    }

    /// Checks a preprocessor that was read from a file.
    pub(crate) fn check(&self) -> HollinResult<()> {
        let columns = self.expected_spec.feature_names.len();
        check_finite("medians", &self.medians, columns)?;
        check_scales("scales", &self.scales, columns)
    }
}

/// Refuses scales from a file that nothing can be divided by.
pub(crate) fn check_scales(what: &str, scales: &[f64], expected: usize) -> HollinResult<()> {
    check_finite(what, scales, expected)?;
    if scales.iter().any(|scale| *scale <= 0.0) {
        return Err(HollinError::MalformedModel {
            detail: format!("{what} must be above zero"),
        });
    }
    Ok(())
}

/// Refuses numbers from a file that are not finite or not as many as they should be.
pub(crate) fn check_finite(what: &str, values: &[f64], expected: usize) -> HollinResult<()> {
    if values.len() != expected {
        return Err(HollinError::MalformedModel {
            detail: format!("{what} has {} values, expected {expected}", values.len()),
        });
    }
    if values.iter().any(|v| !v.is_finite()) {
        return Err(HollinError::MalformedModel {
            detail: format!("{what} contains values that are not finite"),
        });
    }
    Ok(())
}
