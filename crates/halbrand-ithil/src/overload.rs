use halbrand_anor::{AssessmentState, ObservationRecord};
use serde::{Deserialize, Serialize};

use crate::replay::{replay_trial, IthilResult, ReplayConfig, ReplaySummary};

/// Audit report from a bounded runtime ingestion queue (Blueprint p. 32 & Fault 11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestionReport {
    pub capacity: usize,
    pub accepted_count: usize,
    pub dropped_count: usize,
    pub state: AssessmentState,
    pub reason: Option<String>,
}

/// Bounded ingestion buffer enforcing explicit overload degradation instead of
/// silently dropping telemetry or reusing stale cached evidence.
#[derive(Debug, Clone)]
pub struct BoundedIngestionQueue {
    capacity: usize,
    buffer: Vec<ObservationRecord>,
    accepted_count: usize,
    dropped_count: usize,
}

impl BoundedIngestionQueue {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            buffer: Vec::with_capacity(capacity.min(1024)),
            accepted_count: 0,
            dropped_count: 0,
        }
    }

    /// Attempts to enqueue an observation. Returns `true` if accepted or `false` if dropped due to saturation.
    pub fn push(&mut self, obs: ObservationRecord) -> bool {
        if self.buffer.len() >= self.capacity {
            self.dropped_count += 1;
            return false;
        }
        self.buffer.push(obs);
        self.accepted_count += 1;
        true
    }

    /// Ingests a batch of observations, counting any overflow without panicking or overwriting.
    pub fn push_batch<I: IntoIterator<Item = ObservationRecord>>(&mut self, batch: I) {
        for obs in batch {
            self.push(obs);
        }
    }

    pub fn is_degraded(&self) -> bool {
        self.dropped_count > 0
    }

    pub fn dropped_count(&self) -> usize {
        self.dropped_count
    }

    pub fn accepted_count(&self) -> usize {
        self.accepted_count
    }

    pub fn report(&self) -> IngestionReport {
        if self.dropped_count > 0 {
            IngestionReport {
                capacity: self.capacity,
                accepted_count: self.accepted_count,
                dropped_count: self.dropped_count,
                state: AssessmentState::Degraded,
                reason: Some(format!(
                    "ingestion_queue_saturated_dropped_{}",
                    self.dropped_count
                )),
            }
        } else {
            IngestionReport {
                capacity: self.capacity,
                accepted_count: self.accepted_count,
                dropped_count: 0,
                state: AssessmentState::Issued,
                reason: None,
            }
        }
    }

    /// Replays buffered observations for `trial_id`, propagating queue saturation into
    /// an explicit `AssessmentState::Degraded` outcome rather than silently serving stale scores.
    pub fn replay_trial_checked(
        &self,
        trial_id: &str,
        config: &ReplayConfig,
    ) -> IthilResult<ReplaySummary> {
        let mut summary = replay_trial(trial_id, &self.buffer, config)?;
        if self.dropped_count > 0 {
            summary.state = AssessmentState::Degraded;
            summary.degraded_reason = Some(format!(
                "ingestion_queue_saturated_dropped_{}",
                self.dropped_count
            ));
        }
        Ok(summary)
    }
}
