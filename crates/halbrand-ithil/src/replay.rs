use std::collections::{BTreeMap, HashMap};

use halbrand_anor::{
    validate_observation, AnorError, AssessmentState, ObservationRecord, SourceGranularity,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type IthilResult<T> = Result<T, IthilError>;

/// Errors raised during deterministic two-clock event replay.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum IthilError {
    #[error(transparent)]
    Schema(#[from] AnorError),

    #[error("conflicting duplicate observation for trial '{trial_id}' stream '{stream_id}' seq {seq} rev {revision}")]
    ConflictingDuplicate {
        trial_id: String,
        stream_id: String,
        seq: u64,
        revision: u32,
    },

    #[error("negative replay cutoff_ms: {cutoff_ms}")]
    NegativeCutoff { cutoff_ms: i64 },
}

/// How the replay engine handles conflicting duplicates sharing `(stream_id, seq, revision)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuarantinePolicy {
    /// Quarantine conflicting observations and exclude that sequence slot from continuity segments.
    Quarantine,
    /// Abort replay immediately with `IthilError::ConflictingDuplicate` (strict parity with halbrand-lab).
    FailFast,
}

/// Configuration for a deterministic replay pass at a fixed availability cutoff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayConfig {
    pub cutoff_ms: i64,
    pub quarantine_policy: QuarantinePolicy,
    pub source_granularity: SourceGranularity,
    /// Require the first sequence number in each stream to be `0`.
    pub require_zero_origin: bool,
}

impl ReplayConfig {
    pub fn at_cutoff(cutoff_ms: i64) -> Self {
        Self {
            cutoff_ms,
            quarantine_policy: QuarantinePolicy::Quarantine,
            source_granularity: SourceGranularity::EventStream,
            require_zero_origin: true,
        }
    }
}

/// A quarantined conflicting duplicate preserved for auditability without entering feature views.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuarantinedEvent {
    pub trial_id: String,
    pub stream_id: String,
    pub seq: u64,
    pub revision: u32,
    pub reason: String,
}

/// Recorded discontinuity where expected monotonic sequence numbers were absent or interrupted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SequenceGap {
    pub stream_id: String,
    pub expected_seq: u64,
    pub observed_seq: u64,
    pub reason: String,
}

/// A contiguous, uninterrupted run of observations within one stream suitable for
/// adjacency-dependent calculations (transitions, inter-event timings, scroll reversals).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplaySegment {
    pub stream_id: String,
    pub segment_index: usize,
    pub events: Vec<ObservationRecord>,
}

/// Replayed view of a single stream at `cutoff_ms`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayedStream {
    pub stream_id: String,
    pub segments: Vec<ReplaySegment>,
    pub gaps: Vec<SequenceGap>,
    pub total_visible_events: usize,
}

/// Full deterministic replay output for a single trial at `cutoff_ms`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplaySummary {
    pub trial_id: String,
    pub cutoff_ms: i64,
    pub source_granularity: SourceGranularity,
    pub streams: BTreeMap<String, ReplayedStream>,
    pub total_input_events: usize,
    pub total_visible_events: usize,
    pub late_excluded_events: usize,
    pub duplicates_deduplicated: usize,
    pub superseded_revisions: usize,
    pub quarantined: Vec<QuarantinedEvent>,
    pub gaps: Vec<SequenceGap>,
    pub state: AssessmentState,
    pub degraded_reason: Option<String>,
    pub max_available_ms: i64,
}

impl ReplaySummary {
    /// Returns all visible events across streams in canonical `(stream_id, seq)` order.
    pub fn visible_events(&self) -> Vec<&ObservationRecord> {
        let mut out = Vec::with_capacity(self.total_visible_events);
        for stream in self.streams.values() {
            for seg in &stream.segments {
                for ev in &seg.events {
                    out.push(ev);
                }
            }
        }
        out
    }

    /// True if any stream experienced a missing predecessor or privacy interruption gap.
    pub fn has_discontinuity(&self) -> bool {
        !self.gaps.is_empty()
    }
}

fn events_identical(a: &ObservationRecord, b: &ObservationRecord) -> bool {
    a.trial_id == b.trial_id
        && a.stream_id == b.stream_id
        && a.seq == b.seq
        && a.event_kind == b.event_kind
        && a.occurred_ms == b.occurred_ms
        && a.available_ms == b.available_ms
        && a.clock_domain == b.clock_domain
        && a.unit == b.unit
        && a.value == b.value
        && a.dx == b.dx
        && a.dy == b.dy
        && a.segment_id == b.segment_id
        && a.input_mode == b.input_mode
        && a.quality_flags == b.quality_flags
        && a.revision == b.revision
}

fn is_boundary_flag(flag: &str) -> bool {
    matches!(
        flag,
        "privacy_boundary" | "privacy_interruption" | "collection_gap" | "segment_reset"
    )
}

/// Deterministically replays a trial's observations as of `config.cutoff_ms`.
///
/// Enforces the Blueprint two-clock contract (p. 16):
/// 1. Validates every record's timestamp causality (`0 <= occurred_ms <= available_ms`).
/// 2. Excludes observations whose `available_ms > cutoff_ms` (even if `occurred_ms <= cutoff_ms`).
/// 3. Resolves late revisions by selecting the highest revision available at or before `cutoff_ms`.
/// 4. Deduplicates identical repeats and quarantines (or rejects) conflicting duplicates.
/// 5. Splits streams into contiguous segments whenever a sequence gap, missing predecessor,
///    or privacy boundary occurs so continuity features never bridge unobservable intervals.
pub fn replay_trial(
    trial_id: &str,
    observations: &[ObservationRecord],
    config: &ReplayConfig,
) -> IthilResult<ReplaySummary> {
    if config.cutoff_ms < 0 {
        return Err(IthilError::NegativeCutoff {
            cutoff_ms: config.cutoff_ms,
        });
    }

    let mut late_excluded_events = 0usize;
    let mut duplicates_deduplicated = 0usize;
    let mut superseded_revisions = 0usize;
    let mut quarantined = Vec::new();
    let mut max_available_ms = 0i64;

    // Group visible records by (stream_id -> seq -> ObservationRecord), tracking conflicts per (stream_id, seq).
    let mut by_stream: BTreeMap<String, BTreeMap<u64, ObservationRecord>> = BTreeMap::new();
    let mut conflicted_slots: HashMap<(String, u64), u32> = HashMap::new();

    for obs in observations {
        if obs.trial_id != trial_id {
            continue;
        }
        validate_observation(obs)?;

        if obs.available_ms > config.cutoff_ms {
            late_excluded_events += 1;
            continue;
        }

        let slot_key = (obs.stream_id.clone(), obs.seq);
        if let Some(&conflict_rev) = conflicted_slots.get(&slot_key) {
            if obs.revision <= conflict_rev {
                continue;
            }
            // A strictly newer revision available by cutoff resolves an older conflicted revision.
            conflicted_slots.remove(&slot_key);
        }

        let seq_map = by_stream.entry(obs.stream_id.clone()).or_default();
        if let Some(existing) = seq_map.get(&obs.seq) {
            if obs.revision > existing.revision {
                superseded_revisions += 1;
                seq_map.insert(obs.seq, obs.clone());
            } else if obs.revision < existing.revision {
                superseded_revisions += 1;
            } else if events_identical(existing, obs) {
                duplicates_deduplicated += 1;
            } else {
                match config.quarantine_policy {
                    QuarantinePolicy::FailFast => {
                        return Err(IthilError::ConflictingDuplicate {
                            trial_id: obs.trial_id.clone(),
                            stream_id: obs.stream_id.clone(),
                            seq: obs.seq,
                            revision: obs.revision,
                        });
                    }
                    QuarantinePolicy::Quarantine => {
                        seq_map.remove(&obs.seq);
                        conflicted_slots.insert(slot_key, obs.revision);
                        quarantined.push(QuarantinedEvent {
                            trial_id: obs.trial_id.clone(),
                            stream_id: obs.stream_id.clone(),
                            seq: obs.seq,
                            revision: obs.revision,
                            reason: "conflicting_duplicate_same_revision".to_string(),
                        });
                    }
                }
            }
        } else {
            seq_map.insert(obs.seq, obs.clone());
        }
    }

    let mut streams = BTreeMap::new();
    let mut all_gaps = Vec::new();
    let mut total_visible_events = 0usize;

    for (stream_id, seq_map) in by_stream {
        let mut segments: Vec<ReplaySegment> = Vec::new();
        let mut stream_gaps: Vec<SequenceGap> = Vec::new();
        let mut current_events: Vec<ObservationRecord> = Vec::new();
        let mut expected_seq: Option<u64> = if config.require_zero_origin { Some(0) } else { None };
        let mut prev_segment_id: Option<u32> = None;

        for (seq, ev) in seq_map {
            max_available_ms = max_available_ms.max(ev.available_ms);
            total_visible_events += 1;

            let has_gap = match expected_seq {
                Some(exp) if seq > exp => {
                    let gap = SequenceGap {
                        stream_id: stream_id.clone(),
                        expected_seq: exp,
                        observed_seq: seq,
                        reason: if exp == 0 && current_events.is_empty() {
                            "missing_initial_predecessor".to_string()
                        } else {
                            "missing_sequence_gap".to_string()
                        },
                    };
                    stream_gaps.push(gap.clone());
                    all_gaps.push(gap);
                    true
                }
                _ => false,
            };

            let segment_changed = prev_segment_id.is_some_and(|prev| prev != ev.segment_id);
            let privacy_cut = ev.quality_flags.iter().any(|f| is_boundary_flag(f));

            if (has_gap || segment_changed || privacy_cut) && !current_events.is_empty() {
                let seg_idx = segments.len();
                segments.push(ReplaySegment {
                    stream_id: stream_id.clone(),
                    segment_index: seg_idx,
                    events: std::mem::take(&mut current_events),
                });
            }

            if privacy_cut {
                let gap = SequenceGap {
                    stream_id: stream_id.clone(),
                    expected_seq: seq,
                    observed_seq: seq,
                    reason: "privacy_or_collection_boundary".to_string(),
                };
                stream_gaps.push(gap.clone());
                all_gaps.push(gap);
            }

            current_events.push(ev.clone());
            expected_seq = Some(seq + 1);
            prev_segment_id = Some(ev.segment_id);
        }

        if !current_events.is_empty() {
            let seg_idx = segments.len();
            segments.push(ReplaySegment {
                stream_id: stream_id.clone(),
                segment_index: seg_idx,
                events: current_events,
            });
        }

        let stream_visible = segments.iter().map(|s| s.events.len()).sum();
        streams.insert(
            stream_id.clone(),
            ReplayedStream {
                stream_id,
                segments,
                gaps: stream_gaps,
                total_visible_events: stream_visible,
            },
        );
    }

    let state = if total_visible_events == 0 {
        AssessmentState::Insufficient
    } else if !quarantined.is_empty() {
        AssessmentState::Degraded
    } else {
        AssessmentState::Issued
    };

    let degraded_reason = if !quarantined.is_empty() {
        Some(format!("quarantined_{}_conflicting_duplicates", quarantined.len()))
    } else {
        None
    };

    Ok(ReplaySummary {
        trial_id: trial_id.to_string(),
        cutoff_ms: config.cutoff_ms,
        source_granularity: config.source_granularity,
        streams,
        total_input_events: observations.iter().filter(|o| o.trial_id == trial_id).count(),
        total_visible_events,
        late_excluded_events,
        duplicates_deduplicated,
        superseded_revisions,
        quarantined,
        gaps: all_gaps,
        state,
        degraded_reason,
        max_available_ms,
    })
}
