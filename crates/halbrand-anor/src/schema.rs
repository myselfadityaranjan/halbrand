use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::{AnorError, AnorResult};
use crate::text::is_invisible;

/// What a study is for. Each kind has its own models and scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeKind {
    /// Tells agents apart. Every command works on such a study.
    Agent,
    /// Asks whether a session is still by the same person. No command does, but there are functions
    /// for it.
    EnrolledContinuity,
}

/// What the names in a study stand for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimLevel {
    /// A person or a program. No study can use it.
    OperatorMode,
    /// A harness. No study can use it.
    Runner,
    /// A family of models.
    ModelFamily,
    /// One exact release of a model.
    ModelRelease,
    /// A person. No study can use it.
    EnrolledContinuity,
}

/// Where the times of an event come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockDomain {
    /// The clock of your server. For a study with `cutoffs_ms`.
    ServiceAvailability,
    /// The clock of the device. A study refuses it, because such times cannot be compared with a
    /// cutoff.
    DeviceMonotonic,
    /// The clock of the device, with times that were converted to those of the server.
    MappedCrossClock,
    /// No clock. The numbers of the steps stand in for times. For a study with `cutoffs_steps`.
    StepOrder,
}

/// What a number counts or measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhysicalUnit {
    /// How many there are of something.
    Count,
    /// Thousandths of a second.
    Milliseconds,
    /// A share of a whole, or one amount divided by another of its kind.
    Ratio,
    /// A number without a unit.
    Dimensionless,
    /// 1 for yes and 0 for no.
    BooleanFlag,
    /// Points on a screen.
    Pixels,
    /// How far something was scrolled, as the recorder measures it.
    ScrollDelta,
}

/// How a run ended. Runs that did not complete stay in the study, but no model learns from them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalStatus {
    /// It ended normally, whether or not it solved its task.
    Completed,
    /// It took too long.
    TimedOut,
    /// Something else ended it.
    Interrupted,
    /// It broke, or it left nothing that can be read.
    Failed,
    /// The agent did nothing.
    NoAction,
}

/// What a run is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedRole {
    /// It is by an agent under `candidates` in `study.toml`, which a model may name.
    Known,
    /// It is by an agent that a model must not name.
    Outsider,
    /// It is by the person whose sessions are compared. No command uses it.
    Enrolled,
    /// It is by another person than that one. No command uses it.
    Nonmate,
}

/// Whether a model gave a name to a run, or why it did not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssessmentState {
    /// The model gave a name.
    Issued,
    /// The model was not sure, or may not give names.
    Abstain,
    /// The run shows too little, or did not finish.
    Insufficient,
    /// The view does not cover this kind of recording.
    Unsupported,
    /// Events contradict each other or were lost.
    Degraded,
}

/// How an input was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    /// With a mouse and a keyboard.
    MouseKeyboard,
    /// With fingers on a screen.
    Touch,
    /// With a pen on a screen.
    Pen,
    /// With a device or a program that helps people who cannot use the others.
    Assisted,
    /// By a program, as agents do it.
    Programmatic,
    /// Nobody noted it.
    Unknown,
}

/// Whether a recording says in which order things happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceGranularity {
    /// It does.
    EventStream,
    /// It does not. Views that need the order cannot use such a run.
    SummaryOnly,
}

/// How someone knows which agent a run is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelSource {
    /// Whoever ran the agent made sure of it.
    VerifiedLab,
    /// The trace or the agent says so.
    SelfDeclared,
    /// Someone concluded it from other facts.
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
    /// Every flag.
    pub const ALL: [Self; 6] = [
        Self::PrivacyBoundary,
        Self::PrivacyInterruption,
        Self::CollectionGap,
        Self::SegmentReset,
        Self::AutomatedInsert,
        Self::CompositionSpan,
    ];

    /// The flag as a table writes it, such as `collection_gap`.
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

/// A row of `assignments.parquet`: a run that was planned, whatever became of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignmentRecord {
    /// Names the run in all tables: 1 to 64 ASCII letters, digits, `-`, `_`, `/` or `.`.
    pub trial_id: String,
    /// Runs that should be compared with each other share a block. This is usually the task, so it
    /// must not be another one for every run. Its form is that of `trial_id`.
    pub block_id: String,
    /// Whether a model may name the agent.
    pub planned_role: PlannedRole,
    /// Which version of your recordings the run came from. For your own use.
    pub source_revision: String,
    /// When the run started, in milliseconds on any clock you like. For your own use.
    pub started_ms: i64,
    /// How the run ended. Only completed runs are used for training.
    pub terminal_status: TerminalStatus,
    /// Why it ended that way.
    #[serde(default)]
    pub reason: Option<String>,
    /// Whose run it was, so that a person can withdraw all of their runs at once. No feature uses
    /// it. Its form is that of `trial_id`.
    #[serde(default)]
    pub participant_id: Option<String>,
    /// How many events the recorder lost, for example because its queue was full. A run that lost
    /// any stays in the study, but no model learns from it or names it.
    #[serde(default)]
    pub dropped_events: u64,
}

impl AssignmentRecord {
    /// A run that completed and lost no events. Its `source_revision` is `v1`.
    pub fn new(
        trial_id: impl Into<String>,
        block_id: impl Into<String>,
        planned_role: PlannedRole,
    ) -> Self {
        Self {
            trial_id: trial_id.into(),
            block_id: block_id.into(),
            planned_role,
            source_revision: "v1".to_owned(),
            started_ms: 0,
            terminal_status: TerminalStatus::Completed,
            reason: None,
            participant_id: None,
            dropped_events: 0,
        }
    }
}

/// A row of `observations.parquet`: one thing that an agent did. It must never hold text, code,
/// paths, commands or addresses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservationRecord {
    /// The run.
    pub trial_id: String,
    /// Tells apart recorders that count their events separately. Usually `main`.
    pub stream_id: String,
    /// The place of the event in its stream, counted from 0. A missing number means that an event
    /// was lost.
    pub seq: u64,
    /// The type of the action, such as `read`: 1 to 48 ASCII letters, digits, `-`, `_` or `.`.
    pub event_kind: String,
    /// When it happened, in milliseconds counted from the start of the run. With
    /// [`ClockDomain::StepOrder`], the number of the step.
    pub occurred_ms: i64,
    /// When your service knew about it, on the same scale and not before `occurred_ms`. The cutoffs
    /// are compared with this time. If you do not know it, repeat `occurred_ms`.
    pub available_ms: i64,
    /// When it happened on the clock of the device, in milliseconds. It goes with
    /// [`ClockDomain::MappedCrossClock`] only, where `occurred_ms` is an estimate that can differ
    /// each time the same event is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_ms: Option<i64>,
    /// Where the times come from.
    pub clock_domain: ClockDomain,
    /// The unit of `value`.
    pub unit: PhysicalUnit,
    /// A measurement that belongs to the event. For `scroll` events, how far.
    #[serde(default)]
    pub value: Option<f64>,
    /// For `pointer_move` events, how many pixels to the right.
    #[serde(default)]
    pub dx: Option<f64>,
    /// For `pointer_move` events, how many pixels down.
    #[serde(default)]
    pub dy: Option<f64>,
    /// Goes up when recording starts again. Events of two segments never count as neighbours.
    #[serde(default)]
    pub segment_id: u32,
    /// How the input was made.
    #[serde(default = "default_input_mode")]
    pub input_mode: InputMode,
    /// What the recorder noted.
    #[serde(default)]
    pub quality_flags: Vec<QualityFlag>,
    /// If an event is sent again with a correction, the highest number counts. The first is 1.
    #[serde(default = "default_revision")]
    pub revision: u32,
}

impl ObservationRecord {
    /// An action in the stream `main`, with times from the clock of your server
    /// ([`ClockDomain::ServiceAvailability`]). If they are numbers of steps, set `clock_domain` to
    /// [`ClockDomain::StepOrder`]. A study refuses the wrong one.
    pub fn new(
        trial_id: impl Into<String>,
        seq: u64,
        event_kind: impl Into<String>,
        occurred_ms: i64,
        available_ms: i64,
    ) -> Self {
        Self {
            trial_id: trial_id.into(),
            stream_id: "main".to_owned(),
            seq,
            event_kind: event_kind.into(),
            occurred_ms,
            available_ms,
            device_ms: None,
            clock_domain: ClockDomain::ServiceAvailability,
            unit: PhysicalUnit::Count,
            value: None,
            dx: None,
            dy: None,
            segment_id: 0,
            input_mode: default_input_mode(),
            quality_flags: Vec::new(),
            revision: default_revision(),
        }
    }
}

fn default_input_mode() -> InputMode {
    InputMode::Programmatic
}

fn default_revision() -> u32 {
    1
}

/// The value of a field of your own in a [`ContextRecord`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Factor {
    /// Yes or no.
    Flag(bool),
    /// A whole number.
    Whole(i64),
    /// Any other finite number.
    Number(f64),
    /// One line of at most 128 characters.
    Text(String),
}

/// A row of `context.parquet`: the conditions under which a run was made. No feature uses them.
/// They serve to group runs and to compare them. Each text is one line of at most 256 characters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextRecord {
    /// The run.
    pub trial_id: String,
    /// The task, or the family of tasks that come from one source. Runs with the same lineage stay
    /// in one part of the study.
    pub task_lineage: String,
    /// The kind of application or project.
    pub application_family: String,
    /// The harness.
    pub runner: String,
    /// How the agent gave its input.
    pub input_mode: InputMode,
    /// Which variant of the experiment this was.
    pub condition: String,
    /// The operating system or device.
    #[serde(default)]
    pub platform: String,
    /// The procedure that was followed.
    #[serde(default)]
    pub protocol: String,
    /// Whether the order of the events is known.
    #[serde(default = "default_granularity")]
    pub source_granularity: SourceGranularity,
    /// Fields of your own, such as `action_limit`. `None` says that the value is not known. One
    /// name has a meaning: `harness_version` is the version of the harness.
    #[serde(default)]
    pub factors: BTreeMap<String, Option<Factor>>,
}

impl ContextRecord {
    /// A run of a program under the usual condition, whose events are in order. `application_family`
    /// and `condition` are `default`.
    pub fn new(
        trial_id: impl Into<String>,
        task_lineage: impl Into<String>,
        runner: impl Into<String>,
    ) -> Self {
        Self {
            trial_id: trial_id.into(),
            task_lineage: task_lineage.into(),
            application_family: "default".to_owned(),
            runner: runner.into(),
            input_mode: default_input_mode(),
            condition: "default".to_owned(),
            platform: String::new(),
            protocol: String::new(),
            source_granularity: default_granularity(),
            factors: BTreeMap::new(),
        }
    }
}

fn default_granularity() -> SourceGranularity {
    SourceGranularity::EventStream
}

/// A row of `labels.parquet`: which agent a run is from. It is kept apart from what the agent did,
/// so that no model can see its own answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LabelRecord {
    /// The run.
    pub trial_id: String,
    /// The start of the part of the run that the label is about, in milliseconds. For your own use.
    pub interval_start_ms: i64,
    /// The end of that part, not before its start. For your own use.
    pub interval_end_ms: i64,
    /// The agent. For known runs, one of `candidates` in `study.toml`.
    pub target: String,
    /// How you know.
    pub source: LabelSource,
    /// How sure you are, from 0 to 1. A label below 1 counts as much as the others.
    pub confidence: f64,
    /// The segment that the label is about. For your own use.
    #[serde(default)]
    pub segment_id: Option<u32>,
}

impl LabelRecord {
    /// A label for a whole run that you are sure of. If you only know the agent from the trace, set
    /// `source` to [`LabelSource::SelfDeclared`].
    pub fn new(trial_id: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            trial_id: trial_id.into(),
            interval_start_ms: 0,
            interval_end_ms: 0,
            target: target.into(),
            source: LabelSource::VerifiedLab,
            confidence: 1.0,
            segment_id: None,
        }
    }
}

/// A row of `outcomes.parquet`: what a run achieved and cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeRecord {
    /// The run.
    pub trial_id: String,
    /// The score of the benchmark, where more is better. It counts however the run ended, so leave
    /// it out if something other than the agent ended the run.
    #[serde(default)]
    pub score: Option<f64>,
    /// Whether the task was solved.
    #[serde(default)]
    pub solved: Option<bool>,
    /// What the run cost, in US dollars. Not negative.
    #[serde(default)]
    pub cost_usd: Option<f64>,
}

impl OutcomeRecord {
    /// A run of which nothing is known yet.
    pub fn new(trial_id: impl Into<String>) -> Self {
        Self {
            trial_id: trial_id.into(),
            score: None,
            solved: None,
            cost_usd: None,
        }
    }
}

/// What one version of a view returns: its features, with their units and meanings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewDescriptor {
    /// The view, such as `counts_v1`.
    pub name: String,
    /// It changes if the numbers of the view could change.
    pub revision: String,
    /// Its features, in the order of their values.
    pub feature_names: Vec<String>,
    /// The unit of each feature.
    pub units: Vec<PhysicalUnit>,
    /// What each feature measures, in one sentence each. Descriptions stored before 0.3 lack it.
    #[serde(default)]
    pub feature_meanings: Vec<String>,
    /// Whether the view needs to know which events follow each other.
    pub requires_adjacency: bool,
    /// The input modes that it covers.
    pub supported_input_modes: Vec<InputMode>,
}

/// The features of one run at one cutoff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureView {
    /// The run.
    pub trial_id: String,
    /// What was known at this time is measured, in milliseconds or steps from the start of the run.
    pub cutoff_ms: i64,
    /// The view, such as `counts_v1`.
    pub view_name: String,
    /// The version of the code that computed it.
    pub view_revision: String,
    /// The features, in the order of `values`.
    pub feature_names: Vec<String>,
    /// The unit of each feature.
    pub units: Vec<PhysicalUnit>,
    /// The value of each feature, or 0 where there is none.
    pub values: Vec<f64>,
    /// Whether each feature has a value.
    pub validity_mask: Vec<bool>,
    /// The share of the features that have a value, from 0 to 1.
    pub coverage: f64,
    /// Whether the run can be judged by this view.
    pub state: AssessmentState,
    /// Why it cannot.
    #[serde(default)]
    pub reason: Option<String>,
    /// Readable key for the full visible evidence. It may separate trials whose `values` are
    /// equal, so it only bounds models that read the key itself (such as `cell_purity`).
    pub exact_key: Option<String>,
    /// Exact key over `values` and `validity_mask`, which is all that a vector model receives.
    #[serde(default)]
    pub input_key: Option<String>,
    /// When the last of the events arrived that were known at the cutoff.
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

/// Checks the names in an assignment, and that its numbers fit into a table.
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

/// Checks the names and texts in a context record, and the fields that the study added.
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
    let (source, is_trusted) = match label.source {
        LabelSource::VerifiedLab => ("verified_lab", true),
        LabelSource::Inferred => ("inferred", allow_inferred),
        LabelSource::SelfDeclared => ("self_declared", allow_self_declared),
    };
    if is_trusted {
        return Ok(());
    }
    Err(AnorError::UntrustedLabelSource {
        trial_id: label.trial_id.clone(),
        source_kind: source.to_owned(),
    })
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

/// Checks that a score is a finite number, and that a cost is not negative either.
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
