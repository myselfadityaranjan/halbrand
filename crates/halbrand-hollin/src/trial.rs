//! What the models get to know about a trial.

use std::collections::BTreeMap;

use halbrand_anor::{sha256_hex, AssessmentState, FeatureView, ObservationRecord, TerminalStatus};
use halbrand_westfold::SplitRole;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// What was written down about one trial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialRecord {
    /// The run.
    pub trial_id: String,
    /// Its task.
    pub block_id: String,
    /// Trials of one group are related, so together they count as one piece of evidence.
    pub group_id: String,
    /// The part of the study that it is in.
    pub role: SplitRole,
    /// The agent that made the trial, if anyone recorded it.
    pub label: Option<String>,
    /// How it ended.
    pub terminal_status: TerminalStatus,
    /// How many of its events the recorder lost.
    pub dropped_events: u64,
    /// The recording conditions as text. A value that was not recorded is empty.
    pub context: BTreeMap<String, String>,
    /// Changes whenever anything in the recording changes.
    pub recording_sha256: String,
}

impl TrialRecord {
    /// Whether its agent is one that a model must not name.
    pub fn is_outsider(&self) -> bool {
        matches!(
            self.role,
            SplitRole::OutsiderDev | SplitRole::OutsiderCalibration | SplitRole::OutsiderTest
        )
    }

    /// A recorded condition, such as `runner`. `None` if it was not recorded.
    pub fn condition(&self, field: &str) -> Option<&str> {
        let value = self.context.get(field).map(String::as_str);
        value.filter(|value| !value.is_empty())
    }
}

/// A recorded trial with its features at the study's cutoff.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Trial {
    /// What was written down about it.
    pub record: TrialRecord,
    /// What the view shows of it.
    pub view: FeatureView,
}

impl Trial {
    /// Whether a model may learn from this trial or be judged by its scores. Outsiders need no
    /// label, because any name for them is wrong.
    pub(crate) fn is_usable(&self) -> bool {
        self.record.terminal_status == TerminalStatus::Completed
            && self.record.dropped_events == 0
            && self.view.state == AssessmentState::Issued
            && self.view.exact_key.is_some()
            && (self.record.label.is_some() || self.record.is_outsider())
    }

    /// Whether models are made from this trial: they learn from it or are calibrated on it.
    pub fn shapes_models(&self) -> bool {
        use SplitRole::{Calibration, Fit, OutsiderCalibration};
        matches!(self.record.role, Fit | Calibration | OutsiderCalibration) && self.is_usable()
    }
}

/// A fingerprint of one trial's recording. It ignores the order of the rows, and copies of an
/// event that arrived later, because replay ignores them too.
pub fn recording_digest(observations: &[ObservationRecord]) -> String {
    let mut first_seen: BTreeMap<String, i64> = BTreeMap::new();
    for observation in observations {
        let event = ObservationRecord {
            available_ms: 0,
            ..observation.clone()
        };
        let arrived = observation.available_ms;
        first_seen
            .entry(json!(event).to_string())
            .and_modify(|first| *first = arrived.min(*first))
            .or_insert(arrived);
    }
    sha256_hex(json!(first_seen).to_string().as_bytes())
}

/// A fingerprint of everything recorded about some trials, to notice later changes.
pub(crate) fn records_digest<'a>(records: impl IntoIterator<Item = &'a TrialRecord>) -> String {
    let rows = records.into_iter();
    let mut rows: Vec<String> = rows.map(|r| json!(r).to_string()).collect();
    rows.sort_unstable();
    sha256_hex(rows.join("\n").as_bytes())
}

/// Outsider trials of one agent and how many of them got a known agent's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutsiderAgent {
    /// `None` for trials that nobody labelled.
    pub agent: Option<String>,
    /// Its runs.
    pub trials: usize,
    /// How many of them got a name.
    pub named: usize,
}

/// Counts outsiders by the agent behind them, from pairs of agent and whether it was named.
pub(crate) fn count_by_agent<'a>(
    outsiders: impl IntoIterator<Item = (Option<&'a str>, bool)>,
) -> Vec<OutsiderAgent> {
    let mut agents: BTreeMap<Option<&str>, (usize, usize)> = BTreeMap::new();
    for (agent, named) in outsiders {
        let counts = agents.entry(agent).or_default();
        counts.0 += 1;
        counts.1 += usize::from(named);
    }
    let agents = agents.into_iter();
    agents
        .map(|(agent, (trials, named))| OutsiderAgent {
            agent: agent.map(str::to_string),
            trials,
            named,
        })
        .collect()
}
