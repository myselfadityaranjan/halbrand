//! Puts the records of a made-up study together, one trial at a time.

use halbrand_anor::{
    AssignmentRecord, ClockDomain, ContextRecord, LabelRecord, ObservationRecord, PlannedRole,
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
            source_revision: study.revision.to_owned(),
            ..AssignmentRecord::new(&trial.id, trial.task, trial.role)
        });
        study.context.push(ContextRecord {
            application_family: trial.application.to_owned(),
            platform: self.platform.to_owned(),
            protocol: self.protocol.to_owned(),
            ..ContextRecord::new(&trial.id, trial.task, trial.runner)
        });
        study.labels.push(LabelRecord {
            interval_end_ms: self.labelled_until,
            ..LabelRecord::new(&trial.id, trial.agent)
        });
        let events = (0..).zip(trial.events);
        let events = events.map(|(seq, (arrived, kind))| ObservationRecord {
            clock_domain: self.clock,
            ..ObservationRecord::new(&trial.id, seq, kind, arrived - self.delay, arrived)
        });
        study.observations.extend(events);
    }
}
