//! Experimental: does a later session fit the person who enrolled?
//!
//! A [`Population`] of other people says how much each feature varies. A [`Profile`] holds the
//! medians of one person's earlier sessions. A later session, the probe, is compared with the one
//! profile that it claims to belong to, and never searched for among many. This has only been
//! tried on made-up people.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroUsize;

use halbrand_anor::text::{count, percent_in_tenths};
use halbrand_anor::{InputMode, PhysicalUnit};
use halbrand_estel::{grouped_interval, zero_error_upper_bound};
use halbrand_math::{mean, median};
use serde::Serialize;
use thiserror::Error;

/// Turns the median absolute deviation into the standard deviation of a bell curve.
const TO_DEVIATION: f64 = 1.4826;
/// With fewer people, a scale can easily be off by more than a quarter.
const PEOPLE_FOR_SCALES: usize = 20;
/// The false match rate that an evaluation should be able to rule out.
const USUAL_LIMIT: f64 = 0.05;
/// How often an interval may miss the truth, half of the time on each side.
const ALPHA: f64 = 0.05;
/// No feature comes near this, and larger numbers could not be added up.
const LARGEST_VALUE: f64 = 1e100;

type Result<T> = std::result::Result<T, ContinuityError>;

/// Why samples or settings cannot be used, and what to do about it.
#[derive(Debug, Error, Clone, PartialEq)]
#[non_exhaustive]
pub enum ContinuityError {
    /// The list of features is empty.
    #[error("the samples need at least one feature")]
    NoFeatures,
    /// A feature has no name.
    #[error("a feature has an empty name")]
    UnnamedFeature,
    /// An enrolled person has no name.
    #[error("an enrolled person has an empty name (reference_id)")]
    UnnamedPerson,
    /// Two features have this name.
    #[error("the feature '{0}' is listed twice")]
    FeatureTwice(String),
    /// A sample has more or fewer values than there are features.
    #[error("sample {number} has {found} values, but there are {expected} features")]
    SampleWidth {
        /// Which sample it is, counted from 1.
        number: usize,
        /// How many values it has.
        found: usize,
        /// How many features there are.
        expected: usize,
    },
    /// A value is so large that something must be wrong with it.
    #[error(
        "sample {number} has {value:?} for '{feature}', which is too large to be a measurement"
    )]
    TooLarge {
        /// Which sample it is in, counted from 1.
        number: usize,
        /// The feature that it belongs to.
        feature: String,
        /// The value.
        value: f64,
    },
    /// There is not one name for each sample.
    #[error("there are {samples} samples but {people} names; name the person of every sample")]
    PeopleCount {
        /// How many samples there are.
        samples: usize,
        /// How many names there are.
        people: usize,
    },
    /// The population has only this many people.
    #[error("the scales have to come from at least 2 people (got {0})")]
    OnePerson(usize),
    /// All people have the same values.
    #[error("no feature varies between the people, so nothing can be compared")]
    NothingVaries,
    /// The samples have other features than the population, or another order of them.
    #[error("the samples have the features {found}, but the population has {expected}")]
    OtherFeatures {
        /// The features of the samples.
        found: String,
        /// The features of the population.
        expected: String,
    },
    /// A feature has another unit than in the population.
    #[error("the samples have '{feature}' in {}, but the population has it in {}", Name(.found), Name(.expected))]
    OtherUnit {
        /// The feature.
        feature: String,
        /// Its unit in the samples.
        found: PhysicalUnit,
        /// Its unit in the population.
        expected: PhysicalUnit,
    },
    /// A list needs one entry for each feature, and has more or fewer.
    #[error("there has to be one {what} for each of the {expected} features (got {found})")]
    OnePerFeature {
        /// What the list holds.
        what: &'static str,
        /// How many entries it has.
        found: usize,
        /// How many features there are.
        expected: usize,
    },
    /// A scale is not one that a population can have.
    #[error(
        "the scale of '{feature}' has to be a number above 0 that comes from at least 2 people \
         (got {:?} from {})", .scale.value, .scale.people
    )]
    NotAScale {
        /// The feature that it is for.
        feature: String,
        /// The scale.
        scale: Scale,
    },
    /// This number cannot be a distance or a threshold.
    #[error("a distance or a threshold is a number from 0 up (got {0:?})")]
    NotADistance(f64),
    /// This number cannot be a share.
    #[error("the limit for false matches is a share from 0 to 1 (got {0:?})")]
    NotAShare(f64),
}

/// Shows a unit or an input mode by the name that it has in files.
struct Name<T>(T);

impl<T: Serialize> fmt::Display for Name<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.serialize(f)
    }
}

/// Something that is measured in every sample, such as the median time between two keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feature {
    /// The name of the feature.
    pub name: String,
    /// What it is measured in.
    pub unit: PhysicalUnit,
}

fn named(features: &[Feature]) -> String {
    let names = features.iter().map(|feature| format!("'{}'", feature.name));
    names.collect::<Vec<_>>().join(", ")
}

/// Whether two lists have the same features in the same order, whatever their units.
fn same_names(a: &[Feature], b: &[Feature]) -> bool {
    a.iter().map(|f| &f.name).eq(b.iter().map(|f| &f.name))
}

fn check_features(features: &[Feature]) -> Result<()> {
    if features.is_empty() {
        return Err(ContinuityError::NoFeatures);
    }
    if features.iter().any(|f| f.name.is_empty()) {
        return Err(ContinuityError::UnnamedFeature);
    }
    let mut seen = BTreeSet::new();
    match features.iter().find(|f| !seen.insert(&f.name)) {
        Some(twice) => Err(ContinuityError::FeatureTwice(twice.name.clone())),
        None => Ok(()),
    }
}

/// Measurements, with one value per feature in each sample.
#[derive(Debug, Clone, PartialEq)]
pub struct Samples {
    features: Vec<Feature>,
    rows: Vec<Vec<Option<f64>>>,
}

impl Samples {
    /// Each row holds one sample, in the order of the features. What is not a finite number counts
    /// as missing.
    pub fn new(features: Vec<Feature>, mut rows: Vec<Vec<Option<f64>>>) -> Result<Self> {
        check_features(&features)?;
        for (i, row) in rows.iter_mut().enumerate() {
            if row.len() != features.len() {
                return Err(ContinuityError::SampleWidth {
                    number: i + 1,
                    found: row.len(),
                    expected: features.len(),
                });
            }
            for (value, feature) in row.iter_mut().zip(&features) {
                *value = value.filter(|v| v.is_finite());
                if let Some(value) = value.filter(|v| v.abs() > LARGEST_VALUE) {
                    return Err(ContinuityError::TooLarge {
                        number: i + 1,
                        feature: feature.name.clone(),
                        value,
                    });
                }
            }
        }
        Ok(Self { features, rows })
    }

    /// The features in the order of each sample row.
    pub fn features(&self) -> &[Feature] {
        &self.features
    }

    /// The sample rows (each cell is `Some(value)` when present or `None` when missing).
    pub fn rows(&self) -> &[Vec<Option<f64>>] {
        &self.rows
    }

    /// The median of every feature that has at least so many values.
    fn medians(&self, least: usize) -> Vec<Option<f64>> {
        let columns = 0..self.features.len();
        columns
            .map(|column| {
                let values: Vec<f64> = self.rows.iter().filter_map(|row| row[column]).collect();
                median(&values).filter(|_| values.len() >= least)
            })
            .collect()
    }
}

/// What it takes to compare two sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    /// Values that a feature needs in a session before its median counts.
    pub min_samples: NonZeroUsize,
    /// Features that a profile and a probe must have in common.
    pub min_features: NonZeroUsize,
    /// The ways of input that can be compared, each with itself.
    pub input_modes: Vec<InputMode>,
}

impl Default for Rules {
    fn default() -> Self {
        const THREE: NonZeroUsize = NonZeroUsize::new(3).unwrap();
        Self {
            min_samples: THREE,
            min_features: NonZeroUsize::MIN,
            input_modes: vec![
                InputMode::MouseKeyboard,
                InputMode::Touch,
                InputMode::Programmatic,
            ],
        }
    }
}

/// One step of distance for a feature.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    /// In the unit of the feature.
    pub value: f64,
    /// How many people it was learned from.
    pub people: usize,
}

/// How much each feature varies among other people. Only a population can enroll and compare.
#[derive(Debug, Clone, PartialEq)]
pub struct Population {
    features: Vec<Feature>,
    scales: Vec<Option<Scale>>,
    rules: Rules,
}

/// The medians of one person's earlier sessions.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    features: Vec<Feature>,
    medians: Vec<Option<f64>>,
    input_mode: InputMode,
}

/// How far a probe is from a profile, in scales of the population.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Distance {
    /// The average over the features.
    pub value: f64,
    /// How many features could be compared.
    pub features: usize,
}

/// Why there is no distance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoDistance {
    /// The study does not compare sessions with this input mode.
    InputModeNotAllowed(InputMode),
    /// The session and the profile have different input modes.
    OtherInputMode,
    /// They have different features.
    OtherFeatures,
    /// They measure a feature in different units.
    OtherUnits,
    /// The session has too few samples.
    FewSamples {
        /// How many it has.
        found: usize,
        /// How many it needs.
        needed: usize,
    },
    /// Too few features can be compared.
    FewFeatures {
        /// How many can be.
        shared: usize,
        /// How many it takes.
        needed: usize,
    },
}

/// The two ways in which a comparison can stay without a distance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// There was too little to go by.
    Insufficient,
    /// The two sessions cannot be compared at all.
    Unsupported,
}

impl NoDistance {
    /// Whether there was too little to go by, or nothing to compare.
    pub fn kind(self) -> Missing {
        match self {
            Self::FewSamples { .. } | Self::FewFeatures { .. } => Missing::Insufficient,
            Self::InputModeNotAllowed(_)
            | Self::OtherInputMode
            | Self::OtherFeatures
            | Self::OtherUnits => Missing::Unsupported,
        }
    }
}

impl fmt::Display for NoDistance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputModeNotAllowed(mode) => write!(f, "unsupported_input_mode:{}", Name(mode)),
            Self::OtherInputMode => f.write_str("input_mode_differs_from_reference"),
            Self::OtherFeatures => f.write_str("features_differ_from_reference"),
            Self::OtherUnits => f.write_str("incompatible_feature_units"),
            Self::FewSamples { found, needed } => {
                write!(f, "probe_samples_{found}_below_min_{needed}")
            }
            Self::FewFeatures { shared, needed } => {
                write!(f, "overlap_{shared}_below_min_{needed}")
            }
        }
    }
}

/// Differences below this do not matter in practice, however little the people vary.
fn smallest_scale(unit: PhysicalUnit) -> f64 {
    match unit {
        PhysicalUnit::Milliseconds
        | PhysicalUnit::Count
        | PhysicalUnit::Pixels
        | PhysicalUnit::ScrollDelta => 1.0,
        PhysicalUnit::Ratio | PhysicalUnit::BooleanFlag => 0.01,
        // Nobody knows what a small difference is here.
        PhysicalUnit::Dimensionless => 0.0,
    }
}

/// A value and its weight.
type Weighted = (f64, f64);

/// The value with half of the weight on each side, or the mean of the two values next to the middle.
fn weighted_median(mut values: Vec<Weighted>) -> Option<f64> {
    values.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    let half = values.iter().map(|(_, weight)| weight).sum::<f64>() / 2.0;
    let first_above = |limit: f64| {
        let mut sum = 0.0;
        let mut values = values.iter();
        let found = values.find(|(_, weight)| {
            sum += weight;
            sum > limit
        });
        found.map(|(value, _)| *value)
    };
    // Weights such as 1/3 do not add up exactly.
    let slack = 1e-9 * half;
    Some((first_above(half - slack)? + first_above(half + slack)?) / 2.0)
}

fn weighted_deviation(values: &[Weighted]) -> f64 {
    let total: f64 = values.iter().map(|(_, weight)| weight).sum();
    let mean = |of: &dyn Fn(f64) -> f64| {
        let parts = values.iter().map(|(value, weight)| weight * of(*value));
        parts.sum::<f64>() / total
    };
    let centre = mean(&|value| value);
    mean(&|value| (value - centre).powi(2)).sqrt()
}

/// The spread of the values, or `None` if they are all the same.
fn spread(values: Vec<Weighted>, unit: PhysicalUnit) -> Option<f64> {
    if values.iter().all(|(value, _)| *value == values[0].0) {
        return None;
    }
    let centre = weighted_median(values.clone())?;
    let gaps = values
        .iter()
        .map(|(v, weight)| ((v - centre).abs(), *weight));
    let usual = TO_DEVIATION * weighted_median(gaps.collect())?;
    // If more than half of the values are the same, their usual gap says nothing about the others.
    let spread = if usual > 0.0 {
        usual
    } else {
        weighted_deviation(&values)
    };
    Some(spread.max(smallest_scale(unit))).filter(|spread| *spread > 0.0)
}

impl Population {
    /// Learns the scales. `people` names the person of each sample, and none of them may be
    /// enrolled or tested later.
    pub fn learn(samples: &Samples, people: &[String], rules: Rules) -> Result<Self> {
        if people.len() != samples.rows.len() {
            return Err(ContinuityError::PeopleCount {
                samples: samples.rows.len(),
                people: people.len(),
            });
        }
        let everyone: BTreeSet<&String> = people.iter().collect();
        if everyone.len() < 2 {
            return Err(ContinuityError::OnePerson(everyone.len()));
        }
        let scale = |(column, feature): (usize, &Feature)| {
            let measured = samples.rows.iter().zip(people);
            let measured = measured.filter_map(|(row, person)| Some((person, row[column]?)));
            let mut counts: BTreeMap<&String, usize> = BTreeMap::new();
            for (person, _) in measured.clone() {
                *counts.entry(person).or_default() += 1;
            }
            // One person cannot show how much people vary.
            if counts.len() < 2 {
                return None;
            }
            // Everybody has the same weight, however often they were recorded.
            let weighted = measured.map(|(person, value)| (value, 1.0 / counts[person] as f64));
            Some(Scale {
                value: spread(weighted.collect(), feature.unit)?,
                people: counts.len(),
            })
        };
        let scales = samples.features.iter().enumerate().map(scale).collect();
        Self::new(samples.features.clone(), scales, rules)
    }

    /// Puts a stored population together again. A feature without a scale is not used.
    pub fn new(features: Vec<Feature>, scales: Vec<Option<Scale>>, rules: Rules) -> Result<Self> {
        check_features(&features)?;
        one_per_feature("scale", scales.len(), &features)?;
        for (feature, scale) in features.iter().zip(&scales) {
            let usable = |s: &Scale| s.value.is_finite() && s.value > 0.0 && s.people > 1;
            if let Some(scale) = scale.filter(|scale| !usable(scale)) {
                let feature = feature.name.clone();
                return Err(ContinuityError::NotAScale { feature, scale });
            }
        }
        if scales.iter().all(Option::is_none) {
            return Err(ContinuityError::NothingVaries);
        }
        Ok(Self {
            features,
            scales,
            rules,
        })
    }

    /// The features, in the order of the values.
    pub fn features(&self) -> &[Feature] {
        &self.features
    }

    /// The scale of each feature, or `None` for one that is not used.
    pub fn scales(&self) -> &[Option<Scale>] {
        &self.scales
    }

    /// What to know before trusting these scales.
    pub fn warnings(&self) -> Vec<String> {
        let features = || self.features.iter().zip(&self.scales);
        let rough = features().filter_map(|(feature, scale)| {
            let people = scale.map(|scale| scale.people)?;
            (people < PEOPLE_FOR_SCALES).then(|| format!("'{}' from {people}", feature.name))
        });
        let unused = features().filter(|(_, scale)| scale.is_none());
        let unused = unused.map(|(feature, _)| format!("'{}'", feature.name));
        let warnings = [
            (
                format!(
                    "these scales come from fewer than {PEOPLE_FOR_SCALES} people, so they are \
                     rough"
                ),
                rough.collect::<Vec<_>>(),
            ),
            (
                "these features do not vary between the people, so they are not used".to_owned(),
                unused.collect(),
            ),
        ];
        let warnings = warnings.into_iter().filter(|(_, names)| !names.is_empty());
        warnings
            .map(|(problem, names)| format!("{problem}: {}", names.join(", ")))
            .collect()
    }

    /// Makes a profile from the earlier sessions of one person. A feature with too few values stays
    /// empty.
    pub fn enroll(&self, earlier: &Samples, input_mode: InputMode) -> Result<Profile> {
        if !same_names(&earlier.features, &self.features) {
            return Err(ContinuityError::OtherFeatures {
                found: named(&earlier.features),
                expected: named(&self.features),
            });
        }
        let mut pairs = earlier.features.iter().zip(&self.features);
        if let Some((found, expected)) = pairs.find(|(found, expected)| found != expected) {
            return Err(ContinuityError::OtherUnit {
                feature: found.name.clone(),
                found: found.unit,
                expected: expected.unit,
            });
        }
        Ok(Profile {
            features: self.features.clone(),
            medians: earlier.medians(self.rules.min_samples.get()),
            input_mode,
        })
    }

    /// The distance between a probe and the profile that it claims, or the reason why there is none.
    pub fn compare(
        &self,
        profile: &Profile,
        probe: &Samples,
        input_mode: InputMode,
    ) -> std::result::Result<Distance, NoDistance> {
        if !self.rules.input_modes.contains(&input_mode) {
            return Err(NoDistance::InputModeNotAllowed(input_mode));
        }
        if input_mode != profile.input_mode {
            return Err(NoDistance::OtherInputMode);
        }
        for features in [&probe.features, &self.features] {
            if !same_names(features, &profile.features) {
                return Err(NoDistance::OtherFeatures);
            }
            if *features != profile.features {
                return Err(NoDistance::OtherUnits);
            }
        }
        let needed = self.rules.min_samples.get();
        if probe.rows.len() < needed {
            let found = probe.rows.len();
            return Err(NoDistance::FewSamples { found, needed });
        }
        let probed = probe.medians(needed);
        let pairs = profile.medians.iter().zip(&probed).zip(&self.scales);
        let gaps: Vec<f64> = pairs
            .filter_map(|((enrolled, probed), scale)| {
                Some(((*probed)? - (*enrolled)?).abs() / (*scale)?.value)
            })
            .collect();
        let (shared, needed) = (gaps.len(), self.rules.min_features.get());
        if shared < needed {
            return Err(NoDistance::FewFeatures { shared, needed });
        }
        Ok(Distance {
            value: mean(&gaps),
            features: shared,
        })
    }

    /// Shift-normalized distance between a probe and the claimed profile.
    ///
    /// Subtracts the within-session median signed difference across shared features (when at least
    /// three features overlap) before averaging scaled residuals, cancelling constant additive
    /// cross-device latency offsets without requiring device labels.
    pub fn compare_shift_normalized(
        &self,
        profile: &Profile,
        probe: &Samples,
        input_mode: InputMode,
    ) -> std::result::Result<Distance, NoDistance> {
        if !self.rules.input_modes.contains(&input_mode) {
            return Err(NoDistance::InputModeNotAllowed(input_mode));
        }
        if input_mode != profile.input_mode {
            return Err(NoDistance::OtherInputMode);
        }
        for features in [&probe.features, &self.features] {
            if !same_names(features, &profile.features) {
                return Err(NoDistance::OtherFeatures);
            }
            if *features != profile.features {
                return Err(NoDistance::OtherUnits);
            }
        }
        let needed = self.rules.min_samples.get();
        if probe.rows.len() < needed {
            let found = probe.rows.len();
            return Err(NoDistance::FewSamples { found, needed });
        }
        let probed = probe.medians(needed);
        let pairs = profile.medians.iter().zip(&probed).zip(&self.scales);
        let diffs: Vec<(f64, f64)> = pairs
            .filter_map(|((enrolled, probed), scale)| {
                Some(((*probed)? - (*enrolled)?, (*scale)?.value))
            })
            .collect();
        let (shared, needed) = (diffs.len(), self.rules.min_features.get());
        if shared < needed {
            return Err(NoDistance::FewFeatures { shared, needed });
        }
        let shift = if shared >= 3 {
            let raw_diffs: Vec<f64> = diffs.iter().map(|(d, _)| *d).collect();
            median(&raw_diffs).unwrap_or(0.0)
        } else {
            0.0
        };
        let gaps: Vec<f64> = diffs.iter().map(|(d, s)| (d - shift).abs() / s).collect();
        Ok(Distance {
            value: mean(&gaps),
            features: shared,
        })
    }
}

impl Samples {
    /// Divides each sample row by its positive row median (converting units to `Ratio`) so
    /// multiplicative typing-speed shifts cancel across sessions or fatigue levels.
    pub fn ratio_normalize(&self) -> Self {
        let features = self
            .features
            .iter()
            .map(|f| Feature {
                name: f.name.clone(),
                unit: PhysicalUnit::Ratio,
            })
            .collect();
        let rows = self
            .rows
            .iter()
            .map(|row| {
                let positives: Vec<f64> = row
                    .iter()
                    .filter_map(|v| v.filter(|x| *x > 0.0 && x.is_finite()))
                    .collect();
                let denom = median(&positives).filter(|d| *d > 1e-9);
                match denom {
                    Some(d) => row.iter().map(|v| v.map(|x| x / d)).collect(),
                    None => vec![None; row.len()],
                }
            })
            .collect();
        Self { features, rows }
    }
}

fn one_per_feature(what: &'static str, found: usize, features: &[Feature]) -> Result<()> {
    let expected = features.len();
    if found == expected {
        return Ok(());
    }
    Err(ContinuityError::OnePerFeature {
        what,
        found,
        expected,
    })
}

impl Profile {
    /// Puts a stored profile together again.
    pub fn new(
        features: Vec<Feature>,
        medians: Vec<Option<f64>>,
        input_mode: InputMode,
    ) -> Result<Self> {
        one_per_feature("median", medians.len(), &features)?;
        // A stored median has to meet the same rules as a measurement.
        let Samples { features, rows } = Samples::new(features, vec![medians])?;
        Ok(Self {
            features,
            medians: rows.into_iter().flatten().collect(),
            input_mode,
        })
    }

    /// The median of each feature, or `None` for one with too few values.
    pub fn medians(&self) -> &[Option<f64>] {
        &self.medians
    }
}

/// One probe against the one profile that it claims.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    claimed: String,
    genuine: bool,
    distance: std::result::Result<f64, Missing>,
}

impl Comparison {
    /// `claimed` names the enrolled person, and `genuine` says whether the probe is theirs.
    pub fn new(
        claimed: String,
        genuine: bool,
        distance: std::result::Result<f64, Missing>,
    ) -> Result<Self> {
        if claimed.is_empty() {
            return Err(ContinuityError::UnnamedPerson);
        }
        if let Ok(distance) = distance {
            check_distance(distance)?;
        }
        Ok(Self {
            claimed,
            genuine,
            distance,
        })
    }
}

fn check_distance(distance: f64) -> Result<()> {
    if distance.is_finite() && distance >= 0.0 {
        return Ok(());
    }
    Err(ContinuityError::NotADistance(distance))
}

/// The largest distance that still counts as the same person.
#[derive(Debug, Clone, PartialEq)]
pub struct Threshold {
    /// The distance, in scales of the population.
    pub distance: f64,
    /// Why the limit for false matches may not hold for other people.
    pub warning: Option<String>,
}

/// The threshold that matches most genuine probes while at most this share of the others match.
///
/// The smallest one wins a tie. `None` if no threshold matches any genuine probe.
pub fn choose_threshold(
    comparisons: &[Comparison],
    max_false_match_rate: f64,
) -> Result<Option<Threshold>> {
    if !(0.0..=1.0).contains(&max_false_match_rate) {
        return Err(ContinuityError::NotAShare(max_false_match_rate));
    }
    let distances = |genuine| {
        let group = comparisons.iter().filter(move |c| c.genuine == genuine);
        let mut found: Vec<f64> = group.filter_map(|c| c.distance.ok()).collect();
        found.sort_by(f64::total_cmp);
        found
    };
    let (mates, others) = (distances(true), distances(false));
    if others.is_empty() {
        return Ok(None);
    }
    // Only a genuine distance can be the smallest threshold that matches one more genuine probe.
    // They are sorted, so the last one within the limit matches the most.
    let within_limit = |cut: &&f64| {
        let matched = others.partition_point(|distance| distance <= cut);
        matched as f64 / others.len() as f64 <= max_false_match_rate
    };
    let best = mates.iter().rev().find(within_limit);
    Ok(best.map(|distance| Threshold {
        distance: *distance,
        warning: too_few_people(people_in(comparisons, false), max_false_match_rate),
    }))
}

/// How many profiles have a comparison with a distance.
fn people_in(comparisons: &[Comparison], genuine: bool) -> usize {
    let scored = comparisons
        .iter()
        .filter(|c| c.genuine == genuine && c.distance.is_ok());
    let people: BTreeSet<&String> = scored.map(|c| &c.claimed).collect();
    people.len()
}

/// Says so if this many people cannot show that false matches stay within a limit.
fn too_few_people(people: usize, limit: f64) -> Option<String> {
    // The upper end of the interval that an evaluation without any false match reports.
    let possible = zero_error_upper_bound(people, ALPHA / 2.0).ok()?;
    if possible <= limit {
        return None;
    }
    let needed = ((ALPHA / 2.0).ln() / (-limit).ln_1p()).ceil();
    let advice = match needed.is_finite() {
        true => format!("; that takes at least {needed} people"),
        false => String::new(),
    };
    Some(format!(
        "with {}, nobody can show that at most {} of strangers match: even without any false match, \
         the 95% interval reaches {}{advice}",
        count(people, "enrolled profile"),
        percent_in_tenths(limit),
        percent_in_tenths(possible),
    ))
}

/// What became of the genuine probes, or of the others.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProbeCounts {
    /// All of them.
    pub assigned: usize,
    /// Those that have a distance.
    pub scored: usize,
    /// Those without a distance because there was too little to go by.
    pub insufficient: usize,
    /// Those without a distance because the two sessions cannot be compared.
    pub unsupported: usize,
    /// Those with a distance up to the threshold.
    pub matches: usize,
    /// Those with a larger distance.
    pub nonmatches: usize,
    /// The share of scored probes that match.
    pub rate: Option<f64>,
    /// How many enrolled people the scored probes were compared with.
    pub people: usize,
}

/// What a threshold does on people who took no part in choosing it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Evaluation {
    /// The largest distance that counted as a match.
    pub threshold: f64,
    /// Sessions that were compared with the profile of the same person.
    pub mate: ProbeCounts,
    /// Sessions that were compared with the profile of someone else.
    pub nonmate: ProbeCounts,
    /// The share of sessions of someone else that match, of those with a distance.
    pub false_match_rate: Option<f64>,
    /// The 95% interval, with all comparisons of one enrolled person as one piece of evidence.
    pub false_match_interval: Option<[f64; 2]>,
    /// The share of sessions of the same person that do not match, of those with a distance.
    pub false_nonmatch_rate: Option<f64>,
    /// The 95% interval of that share, computed in the same way.
    pub false_nonmatch_interval: Option<[f64; 2]>,
    /// What these people cannot show.
    pub warnings: Vec<String>,
}

/// Counts matches at a threshold, along with every comparison that has no distance.
pub fn evaluate(comparisons: &[Comparison], threshold: f64) -> Result<Evaluation> {
    check_distance(threshold)?;
    let count = |genuine| {
        let group: Vec<_> = comparisons
            .iter()
            .filter(|c| c.genuine == genuine)
            .collect();
        let without = |why| group.iter().filter(|c| c.distance == Err(why)).count();
        let scored = group.iter().filter(|c| c.distance.is_ok()).count();
        let matched = group.iter().filter_map(|c| c.distance.ok());
        let matches = matched.filter(|distance| *distance <= threshold).count();
        ProbeCounts {
            assigned: group.len(),
            scored,
            insufficient: without(Missing::Insufficient),
            unsupported: without(Missing::Unsupported),
            matches,
            nonmatches: scored - matches,
            rate: share(matches, scored),
            people: people_in(comparisons, genuine),
        }
    };
    let (mate, nonmate) = (count(true), count(false));
    let interval = |genuine| {
        let mut groups: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        for comparison in comparisons.iter().filter(|c| c.genuine == genuine) {
            if let Ok(distance) = comparison.distance {
                let (wrong, all) = groups.entry(&comparison.claimed).or_default();
                *wrong += usize::from((distance <= threshold) != genuine);
                *all += 1;
            }
        }
        // Two people are the least that can show how much people differ.
        let groups: Vec<_> = groups.into_values().collect();
        let found = grouped_interval(&groups, ALPHA).ok()?;
        (groups.len() > 1).then_some([found.lower, found.upper])
    };
    let warnings = [
        (mate.scored == 0).then(|| "no genuine probe could be compared".to_owned()),
        (nonmate.scored == 0).then(|| "no probe of anyone else could be compared".to_owned()),
        too_few_people(nonmate.people, USUAL_LIMIT),
    ];
    Ok(Evaluation {
        threshold,
        false_match_rate: share(nonmate.matches, nonmate.scored),
        false_match_interval: interval(false),
        false_nonmatch_rate: share(mate.nonmatches, mate.scored),
        false_nonmatch_interval: interval(true),
        mate,
        nonmate,
        warnings: warnings.into_iter().flatten().collect(),
    })
}

fn share(part: usize, whole: usize) -> Option<f64> {
    (whole > 0).then_some(part as f64 / whole as f64)
}
