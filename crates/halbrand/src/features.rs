//! Reads the events of trials and measures them.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::{FeatureView, ObservationRecord, SourceGranularity};
use halbrand_bundle::Contents;
use halbrand_estel::audit::VocabularyCoverage;
use halbrand_gil::{
    ExtractOptions, ExtractRequest, Extraction, FeatureRow, FeatureTable, TrialEvents, ViewKind,
};
use halbrand_ithil::QuarantinePolicy;
use rayon::prelude::*;

use crate::error::{Error, Result};
use crate::stop::StopSignal;
use crate::tables::Trial;

/// How many kinds of events an error or a report names.
const KINDS_IN_ERROR: usize = 12;
const KINDS_IN_REPORT: usize = 20;

/// Does the same for every trial on all cores. The first trial that fails is the one reported.
pub(crate) fn for_each<I: Sync, T: Send>(
    items: &[I],
    stop: &StopSignal,
    work: impl Fn(&I) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    let work = |item: &I| stop.check().and_then(|()| work(item));
    let done: Vec<Result<T>> = items.par_iter().map(work).collect();
    done.into_iter().collect()
}

/// The events of each trial. The study no longer uses those of withdrawn trials.
pub(crate) fn events(
    contents: &Contents,
    trials: &[&Trial],
    stop: &StopSignal,
) -> Result<Vec<TrialEvents>> {
    for_each(trials, stop, |trial| {
        let observations = if trial.withdrawn {
            Vec::new()
        } else {
            contents.tables.observations.of_trial(trial.id())?
        };
        Ok(TrialEvents {
            trial_id: trial.id().to_owned(),
            observations,
        })
    })
}

/// Counts the events inside and outside of the vocabulary. It is an error if all are outside.
pub(crate) fn vocabulary_coverage(
    events: &[TrialEvents],
    vocabulary: &[String],
) -> Result<VocabularyCoverage> {
    let of_trial = |trial: &TrialEvents| kinds(&trial.observations);
    let kinds = events.par_iter().map(of_trial).reduce(BTreeMap::new, add);
    let all: usize = kinds.values().sum();
    let mut unlisted = kinds.clone();
    unlisted.retain(|kind, _| !vocabulary.contains(kind));
    if !kinds.is_empty() && unlisted.len() == kinds.len() {
        return Err(Error::Vocabulary {
            vocabulary: vocabulary.join(", "),
            seen: most_common(kinds, KINDS_IN_ERROR).join(", "),
        });
    }
    let outside: usize = unlisted.values().sum();
    Ok(VocabularyCoverage {
        listed_events: all - outside,
        unlisted_events: outside,
        unlisted_kinds: most_common(unlisted, KINDS_IN_REPORT),
    })
}

/// How many events of each kind there are. One that was sent or corrected again counts once.
fn kinds(events: &[ObservationRecord]) -> BTreeMap<String, usize> {
    let events = events.iter();
    let distinct: BTreeSet<_> = events
        .map(|e| (&*e.stream_id, e.seq, &*e.event_kind))
        .collect();
    let mut counts = BTreeMap::new();
    for (_, _, kind) in distinct {
        *counts.entry(kind.to_owned()).or_default() += 1;
    }
    counts
}

fn add(
    mut one: BTreeMap<String, usize>,
    other: BTreeMap<String, usize>,
) -> BTreeMap<String, usize> {
    for (kind, count) in other {
        *one.entry(kind).or_default() += count;
    }
    one
}

fn most_common(kinds: BTreeMap<String, usize>, most: usize) -> Vec<String> {
    let mut kinds: Vec<(String, usize)> = kinds.into_iter().collect();
    // Kinds that are equally common stay in the order of their names.
    kinds.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    kinds.into_iter().take(most).map(|(kind, _)| kind).collect()
}

/// Which numbers to take of each trial.
pub(crate) struct Measures<'a> {
    pub views: Vec<ViewKind>,
    pub cutoffs: &'a [i64],
    pub options: ExtractOptions,
}

impl Measures<'_> {
    fn extraction(&self, source_granularity: SourceGranularity) -> Result<Extraction> {
        Ok(Extraction::new(&ExtractRequest {
            views: self.views.clone(),
            cutoffs_ms: self.cutoffs.to_vec(),
            options: self.options.clone().into(),
            source_granularity,
            quarantine_policy: QuarantinePolicy::default(),
            require_zero_origin: true,
        })?)
    }

    /// Measures every trial with every view at every cutoff. There is one table for each pair,
    /// view by view, with the trials in the given order.
    pub fn of(
        &self,
        trials: &[&Trial],
        events: &[TrialEvents],
        stop: &StopSignal,
    ) -> Result<Vec<FeatureTable>> {
        let ordered = self.extraction(SourceGranularity::EventStream)?;
        let summaries = self.extraction(SourceGranularity::SummaryOnly)?;
        let pairs: Vec<(&&Trial, &TrialEvents)> = trials.iter().zip(events).collect();
        let rows = for_each(&pairs, stop, |(trial, events)| {
            let extraction = match trial.source_granularity() {
                SourceGranularity::EventStream => &ordered,
                SourceGranularity::SummaryOnly => &summaries,
            };
            Ok(extraction.rows(events)?)
        })?;
        Ok(ordered.tables(rows))
    }
}

/// The rows of a table, each with what the table says about all of them.
pub(crate) fn as_views(table: FeatureTable) -> Vec<FeatureView> {
    let with_names = |row: FeatureRow| FeatureView {
        trial_id: row.trial_id,
        cutoff_ms: table.cutoff_ms,
        view_name: table.view_name.clone(),
        view_revision: table.view_revision.clone(),
        feature_names: table.feature_names.clone(),
        units: table.units.clone(),
        values: row.values,
        validity_mask: row.validity_mask,
        coverage: row.coverage,
        state: row.state,
        reason: row.reason,
        exact_key: row.exact_key,
        input_key: row.input_key,
        available_at_ms: row.available_at_ms,
    };
    table.rows.into_iter().map(with_names).collect()
}

#[cfg(test)]
mod tests {
    use halbrand_anor::{ClockDomain, InputMode, PhysicalUnit};
    use proptest::prelude::*;

    use super::*;

    const KINDS: [&str; 4] = ["edit", "open", "read", "test"];

    /// Trials whose events are given as places in their stream and kinds.
    fn recorded(trials: &[Vec<(u64, usize)>]) -> Vec<TrialEvents> {
        let trials = trials.iter().enumerate();
        let event = |trial: &str, seq, kind: usize| ObservationRecord {
            trial_id: trial.to_owned(),
            stream_id: "main".to_owned(),
            seq,
            event_kind: KINDS[kind].to_owned(),
            occurred_ms: 0,
            available_ms: 0,
            device_ms: None,
            clock_domain: ClockDomain::ServiceAvailability,
            unit: PhysicalUnit::Count,
            value: None,
            dx: None,
            dy: None,
            segment_id: 0,
            input_mode: InputMode::Programmatic,
            quality_flags: Vec::new(),
            revision: 1,
        };
        trials
            .map(|(i, events)| {
                let trial_id = format!("t{i}");
                let events = events.iter();
                let observations = events.map(|(seq, kind)| event(&trial_id, *seq, *kind));
                TrialEvents {
                    observations: observations.collect(),
                    trial_id,
                }
            })
            .collect()
    }

    fn words(kinds: &[&str]) -> Vec<String> {
        kinds.iter().map(|kind| (*kind).to_owned()).collect()
    }

    #[test]
    fn an_event_that_was_sent_twice_counts_once() {
        let events = recorded(&[vec![(0, 2), (0, 2), (1, 2), (2, 0)], vec![(0, 3), (1, 0)]]);
        let found = vocabulary_coverage(&events, &words(&["read"])).unwrap();
        assert_eq!((found.listed_events, found.unlisted_events), (2, 3));
        assert_eq!(found.unlisted_kinds, ["edit", "test"]);
        let error = vocabulary_coverage(&events, &words(&["jump", "fly"])).unwrap_err();
        let expected = "the action vocabulary (jump, fly) matches none of the recorded events \
                        (edit, read, test); list the actions to count under [extract] vocabulary \
                        in study.toml";
        assert_eq!(error.to_string(), expected);
        assert!(vocabulary_coverage(&[], &words(&["read"])).is_ok());
    }

    proptest! {
        #[test]
        fn coverage_counts_every_event(
            lengths in proptest::collection::vec(proptest::collection::vec(0..4_usize, 0..9), 0..9),
            listed in proptest::sample::subsequence(KINDS.to_vec(), 1..=4),
        ) {
            let trials: Vec<Vec<(u64, usize)>> =
                lengths.iter().map(|kinds| (0..).zip(kinds.iter().copied()).collect()).collect();
            let all: Vec<&str> = lengths.iter().flatten().map(|kind| KINDS[*kind]).collect();
            let inside = all.iter().filter(|kind| listed.contains(kind)).count();
            match vocabulary_coverage(&recorded(&trials), &words(&listed)) {
                Ok(found) => {
                    prop_assert_eq!(found.listed_events, inside);
                    prop_assert_eq!(found.unlisted_events, all.len() - inside);
                    let times = |kind: &String| all.iter().filter(|k| *k == kind).count();
                    prop_assert!(found.unlisted_kinds.is_sorted_by_key(|k| std::cmp::Reverse(times(k))));
                    let outside: BTreeSet<&str> =
                        all.iter().copied().filter(|kind| !listed.contains(kind)).collect();
                    let named: BTreeSet<&str> =
                        found.unlisted_kinds.iter().map(String::as_str).collect();
                    prop_assert_eq!(named, outside);
                }
                Err(_) => prop_assert!(inside == 0 && !all.is_empty()),
            }
        }
    }
}
