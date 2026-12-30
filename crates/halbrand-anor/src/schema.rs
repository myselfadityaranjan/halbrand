use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::error::{AnorError, AnorResult};

/// The two distinct research recipes supported by Halbrand.
/// A common record format does not force a common model or scoring rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeKind {
    Agent,
    EnrolledContinuity,
}

/// Five distinct attribution and continuity claim levels (Blueprint p. 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimLevel {
    OperatorMode,
    Runner,
    ModelFamily,
    ModelRelease,
    EnrolledContinuity,
}

/// Clock domain governing an observation timestamp pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockDomain {
    ServiceAvailability,
    DeviceMonotonic,
    MappedCrossClock,
    /// Step numbers, for traces that record the order of actions but no times.
    StepOrder,
}

/// Explicit physical units attached to every observation and feature dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhysicalUnit {
    Count,
    Milliseconds,
    Ratio,
    Dimensionless,
    BooleanFlag,
    Pixels,
    ScrollDelta,
}

/// Terminal execution state for a planned trial in the assignment register.
/// Timed-out, interrupted, failed, and no-action attempts must be preserved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalStatus {
    Completed,
    TimedOut,
    Interrupted,
    Failed,
    NoAction,
}

/// Planned experimental role of an assigned trial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedRole {
    Known,
    Outsider,
    Enrolled,
    Nonmate,
}

/// Explicit assessment outcome states (Blueprint pp. 27, 32).
/// A blank value never implies rejection; silence is always categorized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssessmentState {
    Issued,
    Abstain,
    Insufficient,
    Unsupported,
    Degraded,
}

/// Input channel modality; extractors bind explicitly to supported modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    MouseKeyboard,
    Touch,
    Assisted,
    Programmatic,
    Unknown,
}

/// Whether a telemetry source preserves event-level chronology or only sorted aggregates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceGranularity {
    EventStream,
    SummaryOnly,
}

/// Provenance of a ground-truth label. Self-declared names cannot silently
/// enter primary verified evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelSource {
    VerifiedLab,
    SelfDeclared,
    Inferred,
}

/// One row per planned trial in `assignments.parquet`, including failures and timeouts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignmentRecord {
    pub trial_id: String,
    pub block_id: String,
    pub planned_role: PlannedRole,
    pub source_revision: String,
    pub started_ms: i64,
    pub terminal_status: TerminalStatus,
    #[serde(default)]
    pub reason: Option<String>,
    /// Optional scoped participant key for Protocol B withdrawal/lineage only;
    /// strictly excluded from default observation views.
    #[serde(default)]
    pub participant_id: Option<String>,
    /// Events the recorder lost, for example because its queue was full. A trial that lost any
    /// is degraded: it is kept, but neither trained on nor named.
    #[serde(default)]
    pub dropped_events: u64,
}

/// Content-free behavioral event keyed by `(trial_id, stream_id, seq)`.
/// Free-form payloads, typed text, key identities, screenshots, and full URLs are forbidden.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservationRecord {
    pub trial_id: String,
    pub stream_id: String,
    pub seq: u64,
    pub event_kind: String,
    pub occurred_ms: i64,
    pub available_ms: i64,
    /// When the recording device says it happened. Only for `mapped_cross_clock` events, whose
    /// `occurred_ms` is an estimate that can differ each time the same event is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_ms: Option<i64>,
    pub clock_domain: ClockDomain,
    pub unit: PhysicalUnit,
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub dx: Option<f64>,
    #[serde(default)]
    pub dy: Option<f64>,
    #[serde(default)]
    pub segment_id: u32,
    #[serde(default = "default_input_mode")]
    pub input_mode: InputMode,
    #[serde(default)]
    pub quality_flags: Vec<String>,
    #[serde(default = "default_revision")]
    pub revision: u32,
}

fn default_input_mode() -> InputMode {
    InputMode::Programmatic
}

fn default_revision() -> u32 {
    1
}

/// Experimental factors and environment metadata for grouping and controls.
/// Excluded from default behavior-only feature views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextRecord {
    pub trial_id: String,
    pub task_lineage: String,
    pub application_family: String,
    pub runner: String,
    pub input_mode: InputMode,
    pub condition: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default = "default_granularity")]
    pub source_granularity: SourceGranularity,
}

fn default_granularity() -> SourceGranularity {
    SourceGranularity::EventStream
}

/// Protected ground-truth label table kept separate from observations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LabelRecord {
    pub trial_id: String,
    pub interval_start_ms: i64,
    pub interval_end_ms: i64,
    pub target: String,
    pub source: LabelSource,
    pub confidence: f64,
    #[serde(default)]
    pub segment_id: Option<u32>,
}

/// Frozen metadata contract describing a deterministic feature view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewDescriptor {
    pub name: String,
    pub revision: String,
    pub feature_names: Vec<String>,
    pub units: Vec<PhysicalUnit>,
    /// What each feature measures, in one sentence each. Descriptions stored before 0.3 lack it.
    #[serde(default)]
    pub feature_meanings: Vec<String>,
    pub requires_adjacency: bool,
    pub supported_input_modes: Vec<InputMode>,
}

/// Materialized content-free feature vector at a specific service availability cutoff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureView {
    pub trial_id: String,
    pub cutoff_ms: i64,
    pub view_name: String,
    pub view_revision: String,
    pub feature_names: Vec<String>,
    pub units: Vec<PhysicalUnit>,
    pub values: Vec<f64>,
    pub validity_mask: Vec<bool>,
    pub coverage: f64,
    pub state: AssessmentState,
    #[serde(default)]
    pub reason: Option<String>,
    /// Readable key for the full visible evidence. It may separate trials whose `values` are
    /// equal, so it only bounds models that read the key itself (such as `cell_purity`).
    pub exact_key: Option<String>,
    /// Exact key over `values` and `validity_mask`, which is all that a vector model receives.
    #[serde(default)]
    pub input_key: Option<String>,
    pub available_at_ms: i64,
}

/// Scoped assessment payload emitted by Halbrand scorers (Blueprint p. 32).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopedAssessment {
    pub question: ClaimLevel,
    pub state: AssessmentState,
    pub reason: String,
    pub candidate_set: String,
    pub view: String,
    pub as_of_ms: i64,
    pub score_kind: String,
    pub model: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub raw_score: Option<f64>,
    #[serde(default)]
    pub calibrated_score: Option<f64>,
}

/// Validates non-identifying ASCII identifiers used for trials, blocks, and streams.
pub fn validate_identifier(field: &str, value: &str, max_len: usize) -> AnorResult<()> {
    if value.is_empty() || value.len() > max_len {
        return Err(AnorError::InvalidIdentifier {
            field: field.to_string(),
            value: value.to_string(),
            reason: format!("length must be between 1 and {max_len}"),
        });
    }
    if !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'/' || b == b'.')
    {
        return Err(AnorError::InvalidIdentifier {
            field: field.to_string(),
            value: value.to_string(),
            reason: "only ASCII alphanumeric, '-', '_', '/', '.' characters permitted".to_string(),
        });
    }
    Ok(())
}

/// Validates an assignment register: rejects duplicate `trial_id`s and invalid identifiers,
/// while explicitly preserving timed-out, interrupted, failed, and no-action rows.
pub fn validate_assignments(records: &[AssignmentRecord]) -> AnorResult<()> {
    if records.is_empty() {
        return Err(AnorError::InvalidSchemaCombination {
            detail: "assignment register cannot be empty".to_string(),
        });
    }
    let mut seen = HashSet::with_capacity(records.len());
    for rec in records {
        validate_identifier("trial_id", &rec.trial_id, 64)?;
        validate_identifier("block_id", &rec.block_id, 64)?;
        if rec.started_ms < 0 {
            return Err(AnorError::InvalidSchemaCombination {
                detail: format!(
                    "negative started_ms ({}) for trial '{}'",
                    rec.started_ms, rec.trial_id
                ),
            });
        }
        if !seen.insert(rec.trial_id.as_str()) {
            return Err(AnorError::DuplicateTrialId {
                trial_id: rec.trial_id.clone(),
            });
        }
    }
    Ok(())
}

/// The largest whole number that JavaScript and `f64` hold exactly. No time, sequence number or
/// movement may be larger, so that every host reads the same record and distances can be added up.
pub const MAX_EXACT_INTEGER: i64 = (1 << 53) - 1;

/// Validates a single behavioral observation record against two-clock and content-free contracts.
pub fn validate_observation(obs: &ObservationRecord) -> AnorResult<()> {
    validate_identifier("trial_id", &obs.trial_id, 64)?;
    validate_identifier("stream_id", &obs.stream_id, 64)?;
    validate_identifier("event_kind", &obs.event_kind, 48)?;
    if obs.occurred_ms < 0 || obs.available_ms < 0 {
        return Err(AnorError::NegativeTimestamp {
            trial_id: obs.trial_id.clone(),
            seq: obs.seq,
            occurred_ms: obs.occurred_ms,
            available_ms: obs.available_ms,
        });
    }
    if obs.occurred_ms > obs.available_ms {
        return Err(AnorError::InvalidTimestampOrder {
            trial_id: obs.trial_id.clone(),
            seq: obs.seq,
            occurred_ms: obs.occurred_ms,
            available_ms: obs.available_ms,
        });
    }
    if obs.available_ms > MAX_EXACT_INTEGER || obs.seq > MAX_EXACT_INTEGER as u64 {
        return Err(AnorError::InvalidSchemaCombination {
            detail: format!(
                "available_ms ({}) and seq ({}) must be at most {MAX_EXACT_INTEGER} (trial '{}')",
                obs.available_ms, obs.seq, obs.trial_id
            ),
        });
    }
    if let Some(device_ms) = obs.device_ms {
        if obs.clock_domain != ClockDomain::MappedCrossClock {
            return Err(AnorError::InvalidSchemaCombination {
                detail: format!(
                    "device_ms goes with clock_domain 'mapped_cross_clock' only (trial '{}' seq {})",
                    obs.trial_id, obs.seq
                ),
            });
        }
        if !(0..=MAX_EXACT_INTEGER).contains(&device_ms) {
            return Err(AnorError::InvalidSchemaCombination {
                detail: format!(
                    "device_ms ({device_ms}) must be from 0 to {MAX_EXACT_INTEGER} (trial '{}' seq {})",
                    obs.trial_id, obs.seq
                ),
            });
        }
    }
    for v in [obs.value, obs.dx, obs.dy].into_iter().flatten() {
        if !v.is_finite() {
            return Err(AnorError::InvalidSchemaCombination {
                detail: format!(
                    "non-finite numeric value in trial '{}' seq {}",
                    obs.trial_id, obs.seq
                ),
            });
        }
    }
    for (name, moved) in [("dx", obs.dx), ("dy", obs.dy)] {
        if let Some(moved) = moved.filter(|moved| moved.abs() > MAX_EXACT_INTEGER as f64) {
            return Err(AnorError::InvalidSchemaCombination {
                detail: format!(
                    "{name} ({moved:e}) must be from -{MAX_EXACT_INTEGER} to {MAX_EXACT_INTEGER} (trial '{}' seq {})",
                    obs.trial_id, obs.seq
                ),
            });
        }
    }
    if obs.revision == 0 {
        return Err(AnorError::InvalidSchemaCombination {
            detail: format!(
                "observation revision must be >= 1 for trial '{}'",
                obs.trial_id
            ),
        });
    }
    Ok(())
}

/// Accepts verified lab labels, and other sources only if the caller opted in to them.
pub fn validate_label_trust(
    label: &LabelRecord,
    allow_inferred: bool,
    allow_self_declared: bool,
) -> AnorResult<()> {
    validate_identifier("trial_id", &label.trial_id, 64)?;
    if label.interval_end_ms < label.interval_start_ms {
        return Err(AnorError::InvalidSchemaCombination {
            detail: format!(
                "label interval_end_ms ({}) < interval_start_ms ({}) for trial '{}'",
                label.interval_end_ms, label.interval_start_ms, label.trial_id
            ),
        });
    }
    if !(0.0..=1.0).contains(&label.confidence) {
        return Err(AnorError::InvalidSchemaCombination {
            detail: format!(
                "label confidence {} out of [0, 1] for trial '{}'",
                label.confidence, label.trial_id
            ),
        });
    }
    match label.source {
        LabelSource::VerifiedLab => Ok(()),
        LabelSource::Inferred if allow_inferred => Ok(()),
        LabelSource::SelfDeclared if allow_self_declared => Ok(()),
        other => Err(AnorError::UntrustedLabelSource {
            trial_id: label.trial_id.clone(),
            source_kind: format!("{other:?}"),
        }),
    }
}
