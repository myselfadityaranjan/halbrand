use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::{AnorError, AnorResult};
use crate::text::is_invisible;

/// The two distinct research recipes supported by Halbrand.
/// A common record format does not force a common model or scoring rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeKind {
    Agent,
    EnrolledContinuity,
}

/// What a study says about its subjects, from the way a person used an agent to the exact model.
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

/// Explicit assessment outcome states.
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
    Pen,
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

/// What a recorder noted about one event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "&'static str")]
pub enum QualityFlag {
    /// Something before this event was left out on purpose, to protect someone's privacy.
    PrivacyBoundary,
    /// Recording was paused before this event, to protect someone's privacy.
    PrivacyInterruption,
    /// The recorder was not running before this event.
    CollectionGap,
    /// The recorder started a new segment here.
    SegmentReset,
    /// A program typed this, not a person.
    AutomatedInsert,
    /// Typed through an input method, so key times mean something else.
    CompositionSpan,
}

impl QualityFlag {
    pub const ALL: [Self; 6] = [
        Self::PrivacyBoundary,
        Self::PrivacyInterruption,
        Self::CollectionGap,
        Self::SegmentReset,
        Self::AutomatedInsert,
        Self::CompositionSpan,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PrivacyBoundary => "privacy_boundary",
            Self::PrivacyInterruption => "privacy_interruption",
            Self::CollectionGap => "collection_gap",
            Self::SegmentReset => "segment_reset",
            Self::AutomatedInsert => "automated_insert",
            Self::CompositionSpan => "composition_span",
        }
    }

    /// Whether the events before and after this one cannot be read as one sequence.
    #[must_use]
    pub fn is_boundary(self) -> bool {
        match self {
            Self::PrivacyBoundary
            | Self::PrivacyInterruption
            | Self::CollectionGap
            | Self::SegmentReset => true,
            Self::AutomatedInsert | Self::CompositionSpan => false,
        }
    }
}

impl From<QualityFlag> for &'static str {
    fn from(flag: QualityFlag) -> Self {
        flag.as_str()
    }
}

impl TryFrom<String> for QualityFlag {
    type Error = AnorError;

    fn try_from(name: String) -> AnorResult<Self> {
        let found = Self::ALL.into_iter().find(|flag| flag.as_str() == name);
        found.ok_or(AnorError::UnknownQualityFlag)
    }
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
    /// Optional scoped participant key, for the withdrawal and lineage of a person only;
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
#[serde(deny_unknown_fields)]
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
    pub quality_flags: Vec<QualityFlag>,
    #[serde(default = "default_revision")]
    pub revision: u32,
}

fn default_input_mode() -> InputMode {
    InputMode::Programmatic
}

fn default_revision() -> u32 {
    1
}

/// The value of a context field that a study adds itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Factor {
    Flag(bool),
    Whole(i64),
    Number(f64),
    Text(String),
}

/// The conditions a trial ran under, for grouping and controls.
/// Excluded from default behavior-only feature views.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Fields the study adds itself. `None` says that the value is not known.
    #[serde(default)]
    pub factors: BTreeMap<String, Option<Factor>>,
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

/// What a trial achieved, kept apart from what the agent did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeRecord {
    pub trial_id: String,
    /// The benchmark's own score, where more is better. It counts however the trial ended, so leave
    /// it out if something other than the agent ended the trial.
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub solved: Option<bool>,
    /// What the run cost, in US dollars.
    #[serde(default)]
    pub cost_usd: Option<f64>,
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

/// The most characters a name or note in a record may have.
pub const LONGEST_TEXT: usize = 256;
/// The most characters the value of a [`Factor`] may have.
pub const LONGEST_FACTOR: usize = 128;

fn invalid(field: &str, problem: impl Into<String>, trial_id: Option<&str>) -> AnorError {
    AnorError::InvalidField {
        field: field.to_owned(),
        problem: problem.into(),
        trial_id: trial_id.map(str::to_owned),
    }
}

/// Validates non-identifying ASCII identifiers used for trials, blocks, and streams.
/// The error does not repeat the value, which could be anything.
pub fn validate_identifier(field: &str, value: &str, max_len: usize) -> AnorResult<()> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'/' | b'.');
    if value.is_empty() || value.len() > max_len || !value.bytes().all(plain) {
        let problem = format!("must be 1 to {max_len} ASCII letters, digits, '-', '_', '/' or '.'");
        return Err(invalid(field, problem, None));
    }
    Ok(())
}

/// The name of a field as an error may show it. Names of columns are not private, but a row that
/// was put together wrongly can have any text as a name.
#[must_use]
pub fn shown_field(name: &str) -> &str {
    if validate_identifier("name", name, 64).is_ok() {
        name
    } else {
        "a field with an odd name"
    }
}

/// A name or a short note: one line, so that nobody stores a document or a log in it.
pub fn validate_text(field: &str, value: &str, longest: usize, trial_id: &str) -> AnorResult<()> {
    if !is_one_line(value, longest) {
        let problem = format!("must be one line of at most {longest} characters");
        return Err(invalid(field, problem, Some(trial_id)));
    }
    Ok(())
}

fn is_one_line(text: &str, longest: usize) -> bool {
    text.chars().count() <= longest && !text.chars().any(char::is_control)
}

/// Whether an agent, a harness or a field can be listed under this name: one line of at most 256
/// characters, some of them visible.
#[must_use]
pub fn is_name(text: &str) -> bool {
    let is_visible = |c: char| !c.is_whitespace() && !is_invisible(c);
    is_one_line(text, LONGEST_TEXT) && text.chars().any(is_visible)
}

fn validate_name(field: &str, value: &str, trial_id: &str) -> AnorResult<()> {
    if value.is_empty() {
        return Err(invalid(field, "cannot be empty", Some(trial_id)));
    }
    validate_text(field, value, LONGEST_TEXT, trial_id)
}

/// Fails at the first trial that has more than one row.
pub fn validate_one_row_per_trial<'a>(
    trial_ids: impl IntoIterator<Item = &'a str>,
) -> AnorResult<()> {
    let mut seen = HashSet::new();
    match trial_ids.into_iter().find(|id| !seen.insert(*id)) {
        Some(trial_id) => Err(AnorError::DuplicateTrialId {
            trial_id: trial_id.to_owned(),
        }),
        None => Ok(()),
    }
}

/// Validates an assignment register: rejects duplicate `trial_id`s and invalid identifiers,
/// while explicitly preserving timed-out, interrupted, failed, and no-action rows.
pub fn validate_assignments(records: &[AssignmentRecord]) -> AnorResult<()> {
    if records.is_empty() {
        return Err(AnorError::InvalidSchemaCombination {
            detail: "assignment register cannot be empty".to_string(),
        });
    }
    records.iter().try_for_each(validate_assignment)?;
    validate_one_row_per_trial(records.iter().map(|r| r.trial_id.as_str()))
}

pub fn validate_assignment(record: &AssignmentRecord) -> AnorResult<()> {
    validate_identifier("trial_id", &record.trial_id, 64)?;
    let trial = record.trial_id.as_str();
    let in_trial = |error: AnorError| error.in_trial(trial);
    validate_identifier("block_id", &record.block_id, 64).map_err(in_trial)?;
    if let Some(participant) = &record.participant_id {
        validate_identifier("participant_id", participant, 64).map_err(in_trial)?;
    }
    validate_text(
        "source_revision",
        &record.source_revision,
        LONGEST_TEXT,
        trial,
    )?;
    if let Some(reason) = &record.reason {
        validate_text("reason", reason, LONGEST_TEXT, trial)?;
    }
    if record.started_ms < 0 {
        return Err(invalid("started_ms", "cannot be negative", Some(trial)));
    }
    if i64::try_from(record.dropped_events).is_err() {
        return Err(invalid("dropped_events", "is too large", Some(trial)));
    }
    Ok(())
}

/// Checks an event that is about to be stored. Its names have no slash, because paths and addresses
/// are private.
pub fn validate_new_observation(obs: &ObservationRecord) -> AnorResult<()> {
    validate_observation(obs)?;
    let trial = Some(obs.trial_id.as_str());
    for (field, name) in [
        ("stream_id", &obs.stream_id),
        ("event_kind", &obs.event_kind),
    ] {
        if name.contains('/') {
            let problem = "must be a plain name, so it cannot contain '/'";
            return Err(invalid(field, problem, trial));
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
    let trial = obs.trial_id.as_str();
    let in_trial = |error: AnorError| error.in_trial(trial);
    validate_identifier("stream_id", &obs.stream_id, 64).map_err(in_trial)?;
    validate_identifier("event_kind", &obs.event_kind, 48).map_err(in_trial)?;
    for (field, time) in [
        ("occurred_ms", obs.occurred_ms),
        ("available_ms", obs.available_ms),
    ] {
        if time < 0 {
            return Err(invalid(field, "cannot be negative", Some(trial)));
        }
    }
    if obs.available_ms < obs.occurred_ms {
        let problem = "cannot be before occurred_ms";
        return Err(invalid("available_ms", problem, Some(trial)));
    }
    let too_large = |field| {
        let problem = format!("must be at most {MAX_EXACT_INTEGER}");
        invalid(field, problem, Some(trial))
    };
    if obs.available_ms > MAX_EXACT_INTEGER {
        return Err(too_large("available_ms"));
    }
    if obs.seq > MAX_EXACT_INTEGER as u64 {
        return Err(too_large("seq"));
    }
    if let Some(device_ms) = obs.device_ms {
        if obs.clock_domain != ClockDomain::MappedCrossClock {
            let problem = "goes with clock_domain 'mapped_cross_clock' only";
            return Err(invalid("device_ms", problem, Some(trial)));
        }
        if !(0..=MAX_EXACT_INTEGER).contains(&device_ms) {
            let problem = format!("must be from 0 to {MAX_EXACT_INTEGER}");
            return Err(invalid("device_ms", problem, Some(trial)));
        }
    }
    if obs.revision == 0 {
        return Err(invalid("revision", "must be at least 1", Some(trial)));
    }
    for (field, value) in [("value", obs.value), ("dx", obs.dx), ("dy", obs.dy)] {
        validate_number(field, value, trial)?;
    }
    for (field, moved) in [("dx", obs.dx), ("dy", obs.dy)] {
        if moved.is_some_and(|moved| moved.abs() > MAX_EXACT_INTEGER as f64) {
            let problem = format!("must be from -{MAX_EXACT_INTEGER} to {MAX_EXACT_INTEGER}");
            return Err(invalid(field, problem, Some(trial)));
        }
    }
    Ok(())
}

fn validate_number(field: &str, value: Option<f64>, trial_id: &str) -> AnorResult<()> {
    if value.is_some_and(|v| !v.is_finite()) {
        return Err(invalid(field, "must be a finite number", Some(trial_id)));
    }
    Ok(())
}

/// The columns of a context table.
pub const CONTEXT_COLUMNS: [&str; 10] = [
    "trial_id",
    "task_lineage",
    "application_family",
    "runner",
    "input_mode",
    "condition",
    "platform",
    "protocol",
    "source_granularity",
    "factors_json",
];

/// Refuses a field that a study adds to its context records under the name of a column. It could
/// replace what the column says.
pub fn validate_own_field(name: &str) -> AnorResult<()> {
    if CONTEXT_COLUMNS.contains(&name) {
        let problem = "is a column already, so a field of your own needs another name";
        return Err(invalid(name, problem, None));
    }
    Ok(())
}

pub fn validate_context(record: &ContextRecord) -> AnorResult<()> {
    validate_identifier("trial_id", &record.trial_id, 64)?;
    let trial = record.trial_id.as_str();
    validate_name("task_lineage", &record.task_lineage, trial)?;
    validate_name("runner", &record.runner, trial)?;
    for (field, value) in [
        ("application_family", &record.application_family),
        ("condition", &record.condition),
        ("platform", &record.platform),
        ("protocol", &record.protocol),
    ] {
        validate_text(field, value, LONGEST_TEXT, trial)?;
    }
    for (name, value) in &record.factors {
        validate_name("the name of a field", name, trial)?;
        validate_own_field(name).map_err(|error| error.in_trial(trial))?;
        let name = shown_field(name);
        match value {
            Some(Factor::Text(text)) => {
                if validate_text(name, text, LONGEST_FACTOR, trial).is_err() {
                    let problem = format!(
                        "must be a short text, number or true/false: one line of at most \
                         {LONGEST_FACTOR} characters"
                    );
                    return Err(invalid(name, problem, Some(trial)));
                }
            }
            Some(Factor::Number(number)) => validate_number(name, Some(*number), trial)?,
            Some(Factor::Flag(_) | Factor::Whole(_)) | None => {}
        }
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
    let trial = label.trial_id.as_str();
    validate_name("target", &label.target, trial)?;
    if label.interval_start_ms < 0 {
        let problem = "cannot be negative";
        return Err(invalid("interval_start_ms", problem, Some(trial)));
    }
    if label.interval_end_ms < label.interval_start_ms {
        let problem = "cannot be before interval_start_ms";
        return Err(invalid("interval_end_ms", problem, Some(trial)));
    }
    if !(0.0..=1.0).contains(&label.confidence) {
        return Err(invalid("confidence", "must be from 0 to 1", Some(trial)));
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

/// Fails if two labels of one trial name different agents. Takes pairs of trial and target.
pub fn validate_one_target_per_trial<'a>(
    labels: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> AnorResult<()> {
    let mut targets = HashMap::new();
    for (trial_id, target) in labels {
        if *targets.entry(trial_id).or_insert(target) != target {
            let problem = "differs between the labels of one trial";
            return Err(invalid("target", problem, Some(trial_id)));
        }
    }
    Ok(())
}

/// Fails if the labels of one trial disagree, or if one of them is there twice. A trial may have
/// several labels, one for each part of it.
pub fn validate_label_targets(labels: &[LabelRecord]) -> AnorResult<()> {
    let pairs = labels.iter().map(|l| (&*l.trial_id, &*l.target));
    validate_one_target_per_trial(pairs)?;
    let mut parts = HashSet::new();
    for label in labels {
        let trial_id = label.trial_id.as_str();
        let part = (label.interval_start_ms, label.interval_end_ms);
        if !parts.insert((trial_id, part, label.segment_id)) {
            let problem = "has two labels for the same interval and segment";
            return Err(invalid("trial_id", problem, Some(trial_id)));
        }
    }
    Ok(())
}

pub fn validate_outcome(record: &OutcomeRecord) -> AnorResult<()> {
    validate_identifier("trial_id", &record.trial_id, 64)?;
    let trial = record.trial_id.as_str();
    validate_number("score", record.score, trial)?;
    validate_number("cost_usd", record.cost_usd, trial)?;
    if record.cost_usd.is_some_and(|cost| cost < 0.0) {
        return Err(invalid("cost_usd", "cannot be negative", Some(trial)));
    }
    Ok(())
}
