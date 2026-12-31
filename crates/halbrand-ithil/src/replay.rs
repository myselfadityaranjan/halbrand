use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::hash::Hash;

use halbrand_anor::{
    printable, validate_observation, AnorError, AssessmentState, ObservationRecord,
    SourceGranularity,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::clock::START_TOLERANCE_MS;

/// A result of this crate.
pub type IthilResult<T> = Result<T, IthilError>;

/// Why a trial could not be replayed, or a batch of device events not converted. Names in the
/// messages can come from someone else, so their invisible characters are shown as codes.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum IthilError {
    /// An event is not valid.
    #[error(transparent)]
    Schema(#[from] AnorError),

    /// Two versions of one event contradict each other. Only with [`QuarantinePolicy::FailFast`].
    #[error(
        "conflicting duplicate observation for trial '{}' stream '{}' seq {seq} rev {revision}",
        printable(.trial_id), printable(.stream_id)
    )]
    ConflictingDuplicate {
        /// The run.
        trial_id: String,
        /// The stream of the event.
        stream_id: String,
        /// The sequence number of the event.
        seq: u64,
        /// The revision that both versions have.
        revision: u32,
    },

    /// A cutoff is before the start of the run.
    #[error("negative replay cutoff_ms: {cutoff_ms}")]
    NegativeCutoff {
        /// The cutoff.
        cutoff_ms: i64,
    },

    /// The time of an event is not on the clock of the device, so it cannot be converted.
    #[error(
        "trial '{}' stream '{}' seq {seq} does not have clock_domain 'device_monotonic'; convert \
         each event once, from the device's own times",
        printable(.trial_id), printable(.stream_id)
    )]
    NotDeviceTime {
        /// The run.
        trial_id: String,
        /// The stream of the event.
        stream_id: String,
        /// The sequence number of the event.
        seq: u64,
    },

    /// An event happened before the run started, so the offset is probably wrong.
    #[error(
        "trial '{}' stream '{}' seq {seq} was recorded before the start of the trial: device time \
         {device_ms} plus offset {device_offset_ms} is more than {START_TOLERANCE_MS} ms below 0; \
         check the offset, or leave out what happened before the trial",
        printable(.trial_id), printable(.stream_id)
    )]
    BeforeTrialStart {
        /// The run.
        trial_id: String,
        /// The stream of the event.
        stream_id: String,
        /// The sequence number of the event.
        seq: u64,
        /// The time of the event on the clock of the device, in milliseconds.
        device_ms: i64,
        /// What was added to it to count from the start of the run, in milliseconds.
        device_offset_ms: i64,
    },
}

/// How the replay engine handles conflicting duplicates sharing `(stream_id, seq, revision)`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuarantinePolicy {
    /// Leave out the conflicting event, report it, and treat its place in the sequence as a gap.
    #[default]
    Quarantine,
    /// Stop at the first conflict with `IthilError::ConflictingDuplicate`.
    FailFast,
}

/// Configuration for a deterministic replay pass at a fixed availability cutoff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayConfig {
    /// Only events that arrived by then count, in milliseconds from the start of the run.
    pub cutoff_ms: i64,
    /// What happens to an event whose versions contradict each other.
    pub quarantine_policy: QuarantinePolicy,
    /// How exactly the source recorded.
    pub source_granularity: SourceGranularity,
    /// Require the first sequence number in each stream to be `0`.
    pub require_zero_origin: bool,
}

impl ReplayConfig {
    /// The usual settings with this cutoff, for a source that recorded every event from the start.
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
    /// The run.
    pub trial_id: String,
    /// The stream of the event.
    pub stream_id: String,
    /// The sequence number of the event.
    pub seq: u64,
    /// The revision that the versions have in common.
    pub revision: u32,
    /// Why it was left out, as a code.
    pub reason: String,
}

/// A place in a stream where events are missing or recording was interrupted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SequenceGap {
    /// The stream.
    pub stream_id: String,
    /// The sequence number that should have come next.
    pub expected_seq: u64,
    /// The sequence number that came instead. It is the same number if nothing is missing and
    /// recording was interrupted here.
    pub observed_seq: u64,
    /// What kind of gap it is, as a code, such as `missing_sequence_gap`.
    pub reason: String,
}

/// A contiguous, uninterrupted run of observations within one stream suitable for
/// adjacency-dependent calculations (transitions, inter-event timings, scroll reversals).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplaySegment {
    /// The stream.
    pub stream_id: String,
    /// The place of this part in the stream, counted from 0.
    pub segment_index: usize,
    /// The events, in the order of their sequence numbers.
    pub events: Vec<ObservationRecord>,
}

/// Replayed view of a single stream at `cutoff_ms`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayedStream {
    /// The stream.
    pub stream_id: String,
    /// The parts between the gaps, in order.
    pub segments: Vec<ReplaySegment>,
    /// The places where the stream was split.
    pub gaps: Vec<SequenceGap>,
    /// How many events all parts have together.
    pub total_visible_events: usize,
}

/// Full deterministic replay output for a single trial at `cutoff_ms`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplaySummary {
    /// The run.
    pub trial_id: String,
    /// The cutoff, in milliseconds from the start of the run.
    pub cutoff_ms: i64,
    /// How exactly the source recorded.
    pub source_granularity: SourceGranularity,
    /// Every stream, by its name.
    pub streams: BTreeMap<String, ReplayedStream>,
    /// How many records the run has, including copies and those after the cutoff.
    pub total_input_events: usize,
    /// How many events can be used.
    pub total_visible_events: usize,
    /// How many records arrived after the cutoff.
    pub late_excluded_events: usize,
    /// How many records only repeat another one.
    pub duplicates_deduplicated: usize,
    /// How many versions a newer revision replaced.
    pub superseded_revisions: usize,
    /// The events that were left out because their versions contradict each other.
    pub quarantined: Vec<QuarantinedEvent>,
    /// The gaps of all streams.
    pub gaps: Vec<SequenceGap>,
    /// `Issued` if the events can be used, `Insufficient` if there are none, and `Degraded` if some
    /// were left out or lost.
    pub state: AssessmentState,
    /// Why the state is `Degraded`, as a code.
    pub degraded_reason: Option<String>,
    /// When the last event that can be used arrived, in milliseconds from the start of the run. It
    /// is 0 if there is none.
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

    /// True if any stream has missing events or an interruption in recording.
    pub fn has_discontinuity(&self) -> bool {
        !self.gaps.is_empty()
    }
}

/// How many different versions of one event there are, whenever each copy arrived.
fn count_versions(copies: &[&ObservationRecord]) -> usize {
    // Nearly every event arrives once.
    if copies.len() < 2 {
        return copies.len();
    }
    let versions: HashSet<_> = copies.iter().map(|o| version(o)).collect();
    versions.len()
}

/// Everything that copies of one event have in common.
fn version(o: &ObservationRecord) -> impl Eq + Hash + '_ {
    // A converted time is an estimate that may change when an event is sent again. The device's
    // own time does not.
    let time = (o.device_ms, o.device_ms.is_none().then_some(o.occurred_ms));
    // Adding zero turns -0 into 0, which is the same number.
    let numbers = [o.value, o.dx, o.dy].map(|v| v.map(|v| (v + 0.0).to_bits()));
    let origin = (o.clock_domain, o.unit, o.input_mode);
    (
        o.revision,
        time,
        &o.event_kind,
        numbers,
        origin,
        o.segment_id,
        &o.quality_flags,
    )
}

/// Sequence order, with the newest revision and its first arrival in front.
///
/// The last two steps only settle ties between copies, so that input order never matters.
fn replay_order(a: &ObservationRecord, b: &ObservationRecord) -> Ordering {
    let bits = |o: &ObservationRecord| [o.value, o.dx, o.dy].map(|v| v.map(f64::to_bits));
    (&a.stream_id, a.seq)
        .cmp(&(&b.stream_id, b.seq))
        .then(b.revision.cmp(&a.revision))
        .then(a.available_ms.cmp(&b.available_ms))
        .then(a.occurred_ms.cmp(&b.occurred_ms))
        .then_with(|| bits(a).cmp(&bits(b)))
}

/// Replays a trial as of `config.cutoff_ms`.
///
/// 1. Leaves out every record with `available_ms > cutoff_ms`, even if the event happened earlier.
/// 2. Checks the remaining records (`0 <= occurred_ms <= available_ms`, and so on).
/// 3. Uses the highest revision of each event that had arrived.
/// 4. Keeps the first arrival of an event sent more than once, and quarantines (or rejects) an
///    event whose newest revision has conflicting versions.
/// 5. Splits a stream wherever events are missing or recording was interrupted, so that nothing is
///    measured across the gap.
///
/// The result depends only on which records arrived by the cutoff, never on their input order.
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
    // A record that has not arrived yet must not affect this cutoff, even if it is malformed.
    let (mut arrived, late): (Vec<_>, Vec<_>) = observations
        .iter()
        .filter(|o| o.trial_id == trial_id)
        .partition(|o| o.available_ms <= config.cutoff_ms);
    arrived.sort_by(|a, b| replay_order(a, b));
    for obs in &arrived {
        validate_observation(obs)?;
    }

    let mut duplicates_deduplicated = 0;
    let mut superseded_revisions = 0;
    let mut quarantined = Vec::new();
    let mut kept: BTreeMap<&str, Vec<&ObservationRecord>> = BTreeMap::new();
    for slot in arrived.chunk_by(|a, b| a.stream_id == b.stream_id && a.seq == b.seq) {
        let newest = slot[0];
        let (current, older) =
            slot.split_at(slot.partition_point(|o| o.revision == newest.revision));
        let versions = count_versions(current);
        let superseded = count_versions(older);
        duplicates_deduplicated += slot.len() - versions - superseded;
        superseded_revisions += superseded;

        let events = kept.entry(&newest.stream_id).or_default();
        if versions == 1 {
            events.push(newest);
            continue;
        }
        if config.quarantine_policy == QuarantinePolicy::FailFast {
            return Err(IthilError::ConflictingDuplicate {
                trial_id: newest.trial_id.clone(),
                stream_id: newest.stream_id.clone(),
                seq: newest.seq,
                revision: newest.revision,
            });
        }
        quarantined.push(QuarantinedEvent {
            trial_id: newest.trial_id.clone(),
            stream_id: newest.stream_id.clone(),
            seq: newest.seq,
            revision: newest.revision,
            reason: "conflicting_duplicate_same_revision".to_string(),
        });
    }

    let max_available_ms = kept.values().flatten().map(|e| e.available_ms).max();
    let total_visible_events = kept.values().map(Vec::len).sum();
    let streams: BTreeMap<String, ReplayedStream> = kept
        .into_iter()
        .map(|(id, events)| {
            let stream = split_stream(id, &events, config.require_zero_origin);
            (id.to_string(), stream)
        })
        .collect();

    // Conflicts come first: a trial whose every event conflicts did not merely stay silent.
    let state = if !quarantined.is_empty() {
        AssessmentState::Degraded
    } else if total_visible_events == 0 {
        AssessmentState::Insufficient
    } else {
        AssessmentState::Issued
    };

    Ok(ReplaySummary {
        trial_id: trial_id.to_string(),
        cutoff_ms: config.cutoff_ms,
        source_granularity: config.source_granularity,
        gaps: streams.values().flat_map(|s| s.gaps.clone()).collect(),
        streams,
        total_input_events: arrived.len() + late.len(),
        total_visible_events,
        late_excluded_events: late.len(),
        duplicates_deduplicated,
        superseded_revisions,
        degraded_reason: (!quarantined.is_empty())
            .then(|| format!("quarantined_{}_conflicting_duplicates", quarantined.len())),
        quarantined,
        state,
        max_available_ms: max_available_ms.unwrap_or(0),
    })
}

/// Splits one stream, already in sequence order, at every gap and interruption.
fn split_stream(
    stream_id: &str,
    events: &[&ObservationRecord],
    require_zero_origin: bool,
) -> ReplayedStream {
    let mut gaps: Vec<SequenceGap> = Vec::new();
    let mut runs: Vec<Vec<ObservationRecord>> = Vec::new();
    let mut previous: Option<&ObservationRecord> = None;

    for &event in events {
        let gaps_before = gaps.len();
        let mut add_gap = |expected_seq: u64, reason: &str| {
            gaps.push(SequenceGap {
                stream_id: stream_id.to_string(),
                expected_seq,
                observed_seq: event.seq,
                reason: reason.to_string(),
            });
        };

        match previous {
            Some(earlier) if event.seq > earlier.seq + 1 => {
                add_gap(earlier.seq + 1, "missing_sequence_gap");
            }
            None if require_zero_origin && event.seq > 0 => {
                add_gap(0, "missing_initial_predecessor");
            }
            _ => {}
        }
        // A recorder marks an interruption with a flag or by starting a new segment.
        if event.quality_flags.iter().any(|f| f.is_boundary()) {
            add_gap(event.seq, "privacy_or_collection_boundary");
        } else if previous.is_some_and(|earlier| earlier.segment_id != event.segment_id) {
            add_gap(event.seq, "segment_changed");
        }

        match runs.last_mut() {
            Some(run) if gaps.len() == gaps_before => run.push(event.clone()),
            _ => runs.push(vec![event.clone()]),
        }
        previous = Some(event);
    }

    ReplayedStream {
        stream_id: stream_id.to_string(),
        segments: runs
            .into_iter()
            .enumerate()
            .map(|(segment_index, events)| ReplaySegment {
                stream_id: stream_id.to_string(),
                segment_index,
                events,
            })
            .collect(),
        gaps,
        total_visible_events: events.len(),
    }
}
