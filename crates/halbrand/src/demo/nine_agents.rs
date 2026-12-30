//! Nine agents that each have an order of three actions of their own.

use halbrand_anor::{AssignmentRecord, ClockDomain, PlannedRole, TerminalStatus};
use halbrand_check::Rng;

use super::recorder::{NewTrial, Recorder};
use super::{study_toml, DemoError, MadeUpStudy};

const RECORDER: Recorder = Recorder {
    platform: "synthetic_browser",
    protocol: "nine_agent",
    clock: ClockDomain::ServiceAvailability,
    delay: 15,
    labelled_until: 800,
};

const AGENTS: [(&str, [&str; 3]); 9] = [
    ("agent-01", ["read", "open", "read"]),
    ("agent-02", ["read", "read", "open"]),
    ("agent-03", ["open", "read", "open"]),
    ("agent-04", ["open", "open", "read"]),
    ("agent-05", ["read", "scroll", "open"]),
    ("agent-06", ["scroll", "read", "open"]),
    ("agent-07", ["open", "scroll", "read"]),
    ("agent-08", ["scroll", "open", "read"]),
    ("agent-09", ["read", "wait", "open"]),
];

const OUTSIDERS: [(&str, [&str; 3]); 3] = [
    ("agent-outsider-1", ["wait", "scroll", "wait"]),
    ("agent-outsider-2", ["scroll", "wait", "scroll"]),
    ("agent-outsider-3", ["wait", "wait", "open"]),
];

/// When the three actions of a run arrive.
const TIMES: [i64; 3] = [240, 520, 740];
/// How often a listed agent swaps its first two actions.
const SWAPS: f64 = 0.08;

/// Nine agents and three outsiders on every task under every runner.
///
/// Each agent has an order of actions of its own. In 8% of the runs of listed agents, chosen by the
/// seed, the first two actions are swapped. The first runner adds one event of its own to every
/// run, the second one two, and so on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NineAgents {
    /// How many tasks there are.
    pub blocks: usize,
    /// The names of the runners.
    pub runners: Vec<String>,
}

impl Default for NineAgents {
    fn default() -> Self {
        Self {
            blocks: 30,
            runners: ["runner-1", "runner-2", "runner-3"]
                .map(str::to_owned)
                .into(),
        }
    }
}

impl NineAgents {
    /// Makes the study for a seed. The splits are left to the plan.
    pub fn study(&self, seed: u64) -> Result<MadeUpStudy, DemoError> {
        let mut study = MadeUpStudy::new("niniel-9agent-v1", study_toml(AGENTS.len(), seed)?);
        let mut rng = Rng::new(seed, 0);
        let known = AGENTS.map(|agent| (agent, PlannedRole::Known));
        let outsiders = OUTSIDERS.map(|agent| (agent, PlannedRole::Outsider));
        for i in 0..self.blocks {
            let (task, application) = (format!("block-{i:03}"), format!("app-{}", i % 3));
            for ((agent, actions), role) in known.into_iter().chain(outsiders) {
                for (r, runner) in self.runners.iter().enumerate() {
                    let mut actions = actions;
                    if role == PlannedRole::Known && rng.chance(SWAPS) {
                        actions.swap(0, 1);
                    }
                    let own = (0..=r as i64).map(|n| (40 + 30 * n, "point"));
                    RECORDER.add(
                        &mut study,
                        NewTrial {
                            id: format!("{task}/{agent}/{runner}"),
                            task: &task,
                            agent,
                            runner,
                            application: &application,
                            role,
                            events: own.chain(TIMES.into_iter().zip(actions)).collect(),
                        },
                    );
                }
            }
        }
        Ok(study)
    }
}

/// The nine agents again, on 7 tasks under 2 runners, to try out withdrawals.
///
/// Every trial belongs to one of seven made-up participants, and one planned run timed out before
/// anything was recorded.
pub fn archive(seed: u64) -> Result<MadeUpStudy, DemoError> {
    const REVISION: &str = "grey_havens-archive-v1";
    let agents = NineAgents {
        blocks: 7,
        runners: ["runner-1", "runner-2"].map(str::to_owned).into(),
    };
    let mut study = agents.study(seed)?;
    study.revision = REVISION;
    for (i, trial) in study.assignments.iter_mut().enumerate() {
        trial.source_revision = REVISION.to_owned();
        trial.participant_id = Some(format!("gh-subject-{:02}", i % 7));
    }
    study.assignments.push(AssignmentRecord {
        trial_id: "block-000/timed-out-probe/runner-1".to_owned(),
        block_id: "block-000".to_owned(),
        planned_role: PlannedRole::Known,
        source_revision: REVISION.to_owned(),
        started_ms: 0,
        terminal_status: TerminalStatus::TimedOut,
        reason: Some("browser_navigation_timeout".to_owned()),
        participant_id: Some("gh-subject-00".to_owned()),
        dropped_events: 0,
    });
    Ok(study)
}
