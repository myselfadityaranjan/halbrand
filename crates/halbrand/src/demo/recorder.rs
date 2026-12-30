//! Puts the records of a made-up study together, one trial at a time.

use halbrand_anor::{
    AssignmentRecord, ClockDomain, ContextRecord, InputMode, LabelRecord, LabelSource,
    ObservationRecord, PhysicalUnit, PlannedRole, SourceGranularity, TerminalStatus,
};

use super::MadeUpStudy;

/// What all trials of one made-up study share.
#[derive(Clone, Copy)]
pub(super) struct Recorder {
    pub platform: &'static str,
    pub protocol: &'static str,
    pub clock: ClockDomain,
    /// How long after it happened an event arrives.
    pub delay: i64,
    /// The end of the time that a label is about.
    pub labelled_until: i64,
}

/// One run of an agent on a task.
pub(super) struct NewTrial<'a> {
    pub id: String,
    pub task: &'a str,
    pub agent: &'a str,
    pub runner: &'a str,
    pub application: &'a str,
    pub role: PlannedRole,
    /// When each event arrived, and what it was.
    pub events: Vec<(i64, &'a str)>,
}

impl Recorder {
    pub fn add(&self, study: &mut MadeUpStudy, trial: NewTrial) {
        study.assignments.push(AssignmentRecord {
            trial_id: trial.id.clone(),
            block_id: trial.task.to_owned(),
            planned_role: trial.role,
            source_revision: study.revision.to_owned(),
            started_ms: 0,
            terminal_status: TerminalStatus::Completed,
            reason: None,
            participant_id: None,
            dropped_events: 0,
        });
        study.context.push(ContextRecord {
            trial_id: trial.id.clone(),
            task_lineage: trial.task.to_owned(),
            application_family: trial.application.to_owned(),
            runner: trial.runner.to_owned(),
            input_mode: InputMode::Programmatic,
            condition: "default".to_owned(),
            platform: self.platform.to_owned(),
            protocol: self.protocol.to_owned(),
            source_granularity: SourceGranularity::EventStream,
            factors: Default::default(),
        });
        study.labels.push(LabelRecord {
            trial_id: trial.id.clone(),
            interval_start_ms: 0,
            interval_end_ms: self.labelled_until,
            target: trial.agent.to_owned(),
            source: LabelSource::VerifiedLab,
            confidence: 1.0,
            segment_id: None,
        });
        let events = (0..).zip(trial.events);
        study
            .observations
            .extend(events.map(|(seq, (arrived, kind))| ObservationRecord {
                trial_id: trial.id.clone(),
                stream_id: "main".to_owned(),
                seq,
                event_kind: kind.to_owned(),
                occurred_ms: arrived - self.delay,
                available_ms: arrived,
                device_ms: None,
                clock_domain: self.clock,
                unit: PhysicalUnit::Count,
                value: None,
                dx: None,
                dy: None,
                segment_id: 0,
                input_mode: InputMode::Programmatic,
                quality_flags: Vec::new(),
                revision: 1,
            }));
    }
}
