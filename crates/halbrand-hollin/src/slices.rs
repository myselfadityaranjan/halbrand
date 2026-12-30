//! Breaks test results down by recording condition, so that a shift cannot hide in the average.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_westfold::SplitRole;
use serde::{Deserialize, Serialize};

use crate::scorecard::{Outcome, ScoredTrial};
use crate::trial::TrialRecord;

/// Names that belong to one trial or task, or that say how evidence was stored.
const NOT_CONDITIONS: [&str; 3] = ["trial_id", "task_lineage", "source_granularity"];
/// A field with more values than this is summed up instead of listed.
const MOST_VALUES: usize = 20;
const MOST_VALUES_IN_A_WARNING: usize = 3;

/// Results for test trials that share a recording condition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slice {
    /// Whether the model learned from trials with this condition.
    pub seen_in_fit: bool,
    /// Whether its limits were chosen on trials with this condition.
    pub seen_in_calibration: bool,
    pub groups: usize,
    pub known: KnownCounts,
    pub outsiders: OutsiderCounts,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownCounts {
    pub assigned: usize,
    pub correct: usize,
    pub wrong: usize,
    pub silent: usize,
    pub unlabelled: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutsiderCounts {
    pub assigned: usize,
    pub named: usize,
}

/// A field with too many values to list, summed over the values seen in fit and all others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WideField {
    pub test_values: usize,
    pub seen_in_fit: Option<Slice>,
    pub not_seen_in_fit: Option<Slice>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slices {
    /// Every value among the test trials, for each field that ever varied.
    #[serde(default)]
    pub slices: BTreeMap<String, BTreeMap<String, Slice>>,
    #[serde(default)]
    pub wide_fields: BTreeMap<String, WideField>,
}

/// Each recorded value as a pair of field and value.
type Values<'a> = BTreeSet<(&'a str, &'a str)>;

/// The recording conditions of the trials that shaped a model and of those it is tested on.
pub struct Conditions<'a> {
    fit: Values<'a>,
    calibration: Values<'a>,
    test: BTreeMap<&'a str, &'a TrialRecord>,
    /// The fields that have at least two values among the fit and test trials together.
    varying: BTreeSet<&'a str>,
}

impl<'a> Conditions<'a> {
    /// `used` holds the trials that the models learned from or were calibrated on.
    pub fn collect(used: &[&'a TrialRecord], test: &[&'a TrialRecord]) -> Self {
        let role = |wanted: SplitRole| used.iter().copied().filter(move |r| r.role == wanted);
        // A field with another value for every trial, such as a session ID, only names the trial.
        let is_name = |field: &str| {
            let mut seen = BTreeSet::new();
            let mut values = used.iter().chain(test).filter_map(|r| r.condition(field));
            let in_fit = role(SplitRole::Fit).filter(|r| r.condition(field).is_some());
            values.all(|value| seen.insert(value)) && in_fit.count() >= 2
        };
        let fields: BTreeSet<&str> = test
            .iter()
            .flat_map(|r| r.context.keys())
            .map(String::as_str)
            .filter(|field| !NOT_CONDITIONS.contains(field))
            .collect();
        let fields: BTreeSet<&str> = fields.into_iter().filter(|f| !is_name(f)).collect();
        let values = |records: &mut dyn Iterator<Item = &'a TrialRecord>| -> Values<'a> {
            let of_one = |r: &'a TrialRecord| fields.iter().map(move |f| (*f, value(r, f)));
            records.flat_map(of_one).collect()
        };
        let fit = values(&mut role(SplitRole::Fit));
        let known = role(SplitRole::Calibration);
        let calibration = values(&mut known.chain(role(SplitRole::OutsiderCalibration)));
        let met: Values = values(&mut test.iter().copied())
            .union(&fit)
            .copied()
            .collect();
        let varies = |field: &&str| met.iter().filter(|(f, _)| f == field).count() >= 2;
        Self {
            varying: fields.iter().copied().filter(varies).collect(),
            fit,
            calibration,
            test: test.iter().map(|r| (r.trial_id.as_str(), *r)).collect(),
        }
    }

    /// Counts the results of one model under each condition.
    pub fn slice(&self, known: &[ScoredTrial], outsiders: &[ScoredTrial]) -> Slices {
        let mut found = Slices::default();
        for &field in &self.varying {
            let values: BTreeSet<&str> = self.test.values().map(|r| value(r, field)).collect();
            if values.len() > MOST_VALUES {
                let test_values = values.len();
                let (seen, new) = values
                    .into_iter()
                    .partition(|v| self.fit.contains(&(field, v)));
                let wide = WideField {
                    test_values,
                    seen_in_fit: self.count(field, &seen, known, outsiders),
                    not_seen_in_fit: self.count(field, &new, known, outsiders),
                };
                found.wide_fields.insert(field.to_string(), wide);
                continue;
            }
            let slices = values.into_iter().filter_map(|value| {
                let slice = self.count(field, &BTreeSet::from([value]), known, outsiders)?;
                Some((value.to_string(), slice))
            });
            found.slices.insert(field.to_string(), slices.collect());
        }
        found
    }

    /// Results for the trials where `field` has one of `values`. `None` without such trials.
    fn count(
        &self,
        field: &str,
        values: &BTreeSet<&str>,
        known: &[ScoredTrial],
        outsiders: &[ScoredTrial],
    ) -> Option<Slice> {
        let matches = |t: &&ScoredTrial| {
            let record = self.test.get(t.trial_id.as_str());
            record.is_some_and(|r| values.contains(value(r, field)))
        };
        let known: Vec<&ScoredTrial> = known.iter().filter(matches).collect();
        let outsiders: Vec<&ScoredTrial> = outsiders.iter().filter(matches).collect();
        let groups: BTreeSet<&str> = known.iter().chain(&outsiders).map(|t| t.group()).collect();
        let outcome = |wanted| known.iter().filter(|t| t.outcome() == wanted).count();
        let all_in = |seen: &Values| values.iter().all(|v| seen.contains(&(field, v)));
        (!groups.is_empty()).then(|| Slice {
            seen_in_fit: all_in(&self.fit),
            seen_in_calibration: all_in(&self.calibration),
            groups: groups.len(),
            known: KnownCounts {
                assigned: known.len(),
                correct: outcome(Outcome::Correct),
                wrong: outcome(Outcome::Wrong),
                silent: outcome(Outcome::Silent),
                unlabelled: outcome(Outcome::Unlabelled),
            },
            outsiders: OutsiderCounts {
                assigned: outsiders.len(),
                named: outsiders.iter().filter(|t| t.is_named()).count(),
            },
        })
    }

    /// One warning for each field in which some test trials differ from every fit trial.
    /// Fields in `expected` differ by design, because the study splits by them.
    pub fn warnings(&self, expected: &[String]) -> Vec<String> {
        let fields = self
            .varying
            .iter()
            .filter(|f| !expected.iter().any(|e| e == **f));
        let warnings = fields.filter_map(|field| {
            let values = self.test.values().map(|r| value(r, field));
            let new: Vec<&str> = values
                .filter(|v| !self.fit.contains(&(*field, v)))
                .collect();
            let distinct: BTreeSet<&str> = new.iter().copied().collect();
            let what = match distinct.len() {
                0 => return None,
                1..=MOST_VALUES_IN_A_WARNING => {
                    let shown: Vec<&str> = distinct.into_iter().map(shown_value).collect();
                    format!("{field} = {}", shown.join(" or "))
                }
                many => format!("{many} values of {field}"),
            };
            Some(format!(
                "{} of {} test trials ran on {what}, unlike every trial the model learned from",
                new.len(),
                self.test.len()
            ))
        });
        warnings.collect()
    }
}

fn value<'a>(record: &'a TrialRecord, field: &str) -> &'a str {
    record.condition(field).unwrap_or_default()
}

/// A condition as text for a reader.
pub fn shown_value(value: &str) -> &str {
    if value.is_empty() {
        "(not recorded)"
    } else {
        value
    }
}
