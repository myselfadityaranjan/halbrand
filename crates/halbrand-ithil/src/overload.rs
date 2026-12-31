use std::collections::BTreeMap;

use halbrand_anor::{AssessmentState, ObservationRecord};
use serde::{Deserialize, Serialize};

use crate::replay::{replay_trial, IthilResult, ReplayConfig, ReplaySummary};

/// What a bounded queue took in and what it lost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestionReport {
    /// How many events the queue has room for.
    pub capacity: usize,
    /// How many events it took in.
    pub accepted_count: u64,
    /// How many events were lost because the queue was full.
    pub dropped_count: u64,
    /// Lost events of each trial that lost any. Put the number in that trial's `dropped_events`.
    pub dropped_by_trial: BTreeMap<String, u64>,
    /// `Degraded` if any event was lost, and `Issued` if not.
    pub state: AssessmentState,
    /// Why the state is `Degraded`, as a code with the number of lost events.
    pub reason: Option<String>,
}

/// A queue with room for a fixed number of events, which counts what it had to refuse.
///
/// `drain` makes room again. A trial that lost events stays degraded, because nothing says which
/// events are missing.
#[derive(Debug, Clone)]
pub struct BoundedIngestionQueue {
    capacity: usize,
    buffer: Vec<ObservationRecord>,
    accepted_count: u64,
    dropped_by_trial: BTreeMap<String, u64>,
}

impl BoundedIngestionQueue {
    /// An empty queue with room for `capacity` events.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            buffer: Vec::with_capacity(capacity.min(1024)),
            accepted_count: 0,
            dropped_by_trial: BTreeMap::new(),
        }
    }

    /// Takes in an event, or counts it as lost if the queue is full. Returns whether it was taken.
    pub fn push(&mut self, obs: ObservationRecord) -> bool {
        if self.buffer.len() >= self.capacity {
            *self.dropped_by_trial.entry(obs.trial_id).or_default() += 1;
            return false;
        }
        self.buffer.push(obs);
        self.accepted_count += 1;
        true
    }

    /// Takes in events until the queue is full, and counts the others as lost.
    pub fn push_batch<I: IntoIterator<Item = ObservationRecord>>(&mut self, batch: I) {
        for obs in batch {
            self.push(obs);
        }
    }

    /// Hands over the queued events and makes room for new ones. The counts stay.
    pub fn drain(&mut self) -> Vec<ObservationRecord> {
        std::mem::take(&mut self.buffer)
    }

    /// How many events of one trial were lost.
    pub fn dropped_events(&self, trial_id: &str) -> u64 {
        self.dropped_by_trial.get(trial_id).copied().unwrap_or(0)
    }

    /// What the queue took in and lost so far.
    pub fn report(&self) -> IngestionReport {
        let dropped_count = self.dropped_by_trial.values().sum();
        let reason = saturation_reason(dropped_count);
        IngestionReport {
            capacity: self.capacity,
            accepted_count: self.accepted_count,
            dropped_count,
            dropped_by_trial: self.dropped_by_trial.clone(),
            state: match reason {
                Some(_) => AssessmentState::Degraded,
                None => AssessmentState::Issued,
            },
            reason,
        }
    }

    /// Replays the queued events of one trial, which is degraded if any of its events were lost.
    pub fn replay_trial_checked(
        &self,
        trial_id: &str,
        config: &ReplayConfig,
    ) -> IthilResult<ReplaySummary> {
        let mut summary = replay_trial(trial_id, &self.buffer, config)?;
        if let Some(reason) = saturation_reason(self.dropped_events(trial_id)) {
            summary.state = AssessmentState::Degraded;
            summary.degraded_reason = Some(reason);
        }
        Ok(summary)
    }
}

fn saturation_reason(dropped: u64) -> Option<String> {
    (dropped > 0).then(|| format!("ingestion_queue_saturated_dropped_{dropped}"))
}
