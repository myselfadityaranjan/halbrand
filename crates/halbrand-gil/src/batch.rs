use std::collections::BTreeSet;

use halbrand_anor::{
    validate_identifier, AssessmentState, ExtractConfig, FeatureView, ObservationRecord,
    PhysicalUnit, SourceGranularity,
};
use halbrand_ithil::{replay_trial, IthilError, QuarantinePolicy, ReplayConfig, ReplaySummary};
use serde::{Deserialize, Serialize};

use crate::error::{GilError, GilResult};
use crate::extractors::Extractor;
use crate::options::ExtractOptions;
use crate::view::ViewKind;

const NAMES_IN_ERROR: usize = 8;

/// The recorded events of one trial, in any order.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TrialEvents {
    /// The run.
    pub trial_id: String,
    /// Its events.
    pub observations: Vec<ObservationRecord>,
}

/// What to extract. Every view is extracted at every cutoff.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractRequest {
    /// What to measure.
    pub views: Vec<ViewKind>,
    /// When to stop reading each run, in milliseconds from its start.
    pub cutoffs_ms: Vec<i64>,
    /// What is left out has the default of [`ExtractOptions`].
    #[serde(default)]
    pub options: ExtractConfig,
    /// How exactly the source recorded.
    #[serde(default = "event_stream")]
    pub source_granularity: SourceGranularity,
    /// What happens to an event whose versions contradict each other.
    #[serde(default)]
    pub quarantine_policy: QuarantinePolicy,
    /// Whether every stream must start at sequence number 0, so that a lost start shows as a gap.
    #[serde(default = "yes")]
    pub require_zero_origin: bool,
}

fn event_stream() -> SourceGranularity {
    SourceGranularity::EventStream
}

fn yes() -> bool {
    true
}

/// The numbers of one trial, in the order of the table's `feature_names`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeatureRow {
    /// The run.
    pub trial_id: String,
    /// The numbers. A missing one is 0, so read `validity_mask` too.
    pub values: Vec<f64>,
    /// Which of the numbers may be used.
    pub validity_mask: Vec<bool>,
    /// The share of the numbers that may be used, from 0 to 1.
    pub coverage: f64,
    /// Whether there is a result.
    pub state: AssessmentState,
    /// Why there is no result, or what is wrong with it, as a code.
    pub reason: Option<String>,
    /// The evidence as readable text. Runs with the same key look the same to a rule that sees only
    /// this view.
    pub exact_key: Option<String>,
    /// The valid numbers, written as text. Runs with the same key look the same to a model.
    pub input_key: Option<String>,
    /// When the last event that was used arrived, in milliseconds from the start of the run.
    pub available_at_ms: i64,
}

/// One view at one cutoff, with a row per trial.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeatureTable {
    /// The view, such as `counts_v1`.
    pub view_name: String,
    /// The version of the code that computed it.
    pub view_revision: String,
    /// The cutoff, in milliseconds from the start of a run.
    pub cutoff_ms: i64,
    /// The name of each number.
    pub feature_names: Vec<String>,
    /// The unit of each number.
    pub units: Vec<PhysicalUnit>,
    /// The numbers of each run.
    pub rows: Vec<FeatureRow>,
}

/// A view together with the replay it was measured on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReplayedView {
    /// The run.
    pub trial_id: String,
    /// The events that could be used, and what was left out.
    pub replay: ReplaySummary,
    /// The numbers.
    pub view: FeatureView,
}

/// A checked request that can be applied to any number of trials, one at a time.
///
/// It holds no trial, so a caller may spread the trials over threads.
#[derive(Debug, Clone)]
pub struct Extraction {
    extractors: Vec<Extractor>,
    replays: Vec<ReplayConfig>,
    /// The vocabulary, if a view counts actions and the request did not say which.
    default_vocabulary: Option<Vec<String>>,
}

impl Extraction {
    /// Checks the settings of a request.
    pub fn new(request: &ExtractRequest) -> GilResult<Self> {
        let options = ExtractOptions::from(&request.options);
        let extractors = request
            .views
            .iter()
            .map(|&view| Extractor::new(view, &options))
            .collect::<GilResult<_>>()?;
        let replays = request
            .cutoffs_ms
            .iter()
            .map(|&cutoff_ms| ReplayConfig {
                cutoff_ms,
                quarantine_policy: request.quarantine_policy,
                source_granularity: request.source_granularity,
                require_zero_origin: request.require_zero_origin,
            })
            .collect();
        let left_out = request.options.vocabulary.is_none()
            && request.views.iter().any(|view| view.uses_vocabulary());
        Ok(Self {
            extractors,
            replays,
            default_vocabulary: left_out.then_some(options.vocabulary),
        })
    }

    /// Fails if a view counts actions, the request did not say which, and these trials have events
    /// but none of the default actions. The result would be all zeros and only say that a setting
    /// is missing. For actions that the request names, zero is an answer.
    pub fn check_vocabulary(&self, trials: &[TrialEvents]) -> GilResult<()> {
        let Some(vocabulary) = &self.default_vocabulary else {
            return Ok(());
        };
        let events = trials.iter().flat_map(|trial| &trial.observations);
        let seen: BTreeSet<&str> = events.map(|event| event.event_kind.as_str()).collect();
        if seen.is_empty() || vocabulary.iter().any(|name| seen.contains(name.as_str())) {
            return Ok(());
        }
        // Nothing has checked these names, so one could be any text.
        let shown = |name| match validate_identifier("event_kind", name, 48) {
            Ok(()) => name,
            Err(_) => "an odd name",
        };
        let first: Vec<&str> = seen.into_iter().take(NAMES_IN_ERROR).map(shown).collect();
        Err(GilError::NothingToCount {
            vocabulary: vocabulary.join(", "),
            seen: first.join(", "),
        })
    }

    /// One row for each view and cutoff, in the order of [`Extraction::tables`].
    pub fn rows(&self, trial: &TrialEvents) -> GilResult<Vec<FeatureRow>> {
        self.measure(trial, |extractor, replay| extractor.row(replay))
    }

    /// Like [`Extraction::rows`], but each result comes with its replay and every event in it.
    pub fn with_replays(&self, trial: &TrialEvents) -> GilResult<Vec<ReplayedView>> {
        self.measure(trial, |extractor, replay| {
            Ok(ReplayedView {
                trial_id: replay.trial_id.clone(),
                view: extractor.view(replay)?,
                replay: replay.clone(),
            })
        })
    }

    /// Replays the trial once per cutoff and measures every view on it, view by view.
    fn measure<T>(
        &self,
        trial: &TrialEvents,
        extract: impl Fn(&Extractor, &ReplaySummary) -> GilResult<T>,
    ) -> GilResult<Vec<T>> {
        validate_identifier("trial_id", &trial.trial_id, 64).map_err(IthilError::from)?;
        let own = |event: &ObservationRecord| event.trial_id == trial.trial_id;
        if !trial.observations.iter().all(own) {
            return Err(GilError::EventsOfAnotherTrial {
                trial_id: trial.trial_id.clone(),
            });
        }
        let replays = self
            .replays
            .iter()
            .map(|config| Ok(replay_trial(&trial.trial_id, &trial.observations, config)?))
            .collect::<GilResult<Vec<_>>>()?;
        self.extractors
            .iter()
            .flat_map(|extractor| replays.iter().map(move |replay| (extractor, replay)))
            .map(|(extractor, replay)| extract(extractor, replay))
            .collect()
    }

    /// Turns the rows of each trial into one table for each view and cutoff, view by view.
    pub fn tables(&self, trials: Vec<Vec<FeatureRow>>) -> Vec<FeatureTable> {
        let mut tables: Vec<FeatureTable> = self
            .extractors
            .iter()
            .flat_map(|extractor| self.replays.iter().map(move |r| (extractor, r.cutoff_ms)))
            .map(|(extractor, cutoff_ms)| {
                let descriptor = extractor.descriptor();
                FeatureTable {
                    view_name: descriptor.name.clone(),
                    view_revision: descriptor.revision.clone(),
                    cutoff_ms,
                    feature_names: descriptor.feature_names.clone(),
                    units: descriptor.units.clone(),
                    rows: Vec::with_capacity(trials.len()),
                }
            })
            .collect();
        for rows in trials {
            for (table, row) in tables.iter_mut().zip(rows) {
                table.rows.push(row);
            }
        }
        tables
    }
}
