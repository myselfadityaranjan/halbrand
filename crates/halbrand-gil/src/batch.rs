use halbrand_anor::{
    AssessmentState, FeatureView, ObservationRecord, PhysicalUnit, SourceGranularity,
};
use halbrand_ithil::{replay_trial, QuarantinePolicy, ReplayConfig, ReplaySummary};
use serde::{Deserialize, Serialize};

use crate::error::{GilError, GilResult};
use crate::extractors::Extractor;
use crate::options::ExtractOptions;
use crate::view::ViewKind;

/// The recorded events of one trial, in any order.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TrialEvents {
    pub trial_id: String,
    pub observations: Vec<ObservationRecord>,
}

/// What to extract. Every view is extracted at every cutoff.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractRequest {
    pub views: Vec<ViewKind>,
    pub cutoffs_ms: Vec<i64>,
    #[serde(default)]
    pub options: ExtractOptions,
    #[serde(default = "event_stream")]
    pub source_granularity: SourceGranularity,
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
    pub trial_id: String,
    pub values: Vec<f64>,
    pub validity_mask: Vec<bool>,
    pub coverage: f64,
    pub state: AssessmentState,
    pub reason: Option<String>,
    pub exact_key: Option<String>,
    pub input_key: Option<String>,
    pub available_at_ms: i64,
}

/// One view at one cutoff, with a row per trial.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeatureTable {
    pub view_name: String,
    pub view_revision: String,
    pub cutoff_ms: i64,
    pub feature_names: Vec<String>,
    pub units: Vec<PhysicalUnit>,
    pub rows: Vec<FeatureRow>,
}

/// A view together with the replay it was measured on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReplayedView {
    pub trial_id: String,
    pub replay: ReplaySummary,
    pub view: FeatureView,
}

/// A checked request that can be applied to any number of trials, one at a time.
///
/// It holds no trial, so a caller may spread the trials over threads.
#[derive(Debug, Clone)]
pub struct Extraction {
    extractors: Vec<Extractor>,
    replays: Vec<ReplayConfig>,
}

impl Extraction {
    pub fn new(request: &ExtractRequest) -> GilResult<Self> {
        let extractors = request
            .views
            .iter()
            .map(|&view| Extractor::new(view, &request.options))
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
        Ok(Self {
            extractors,
            replays,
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
