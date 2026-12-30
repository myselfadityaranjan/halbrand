//! Two agents that do the same things in another order.

use halbrand_anor::{ClockDomain, PlannedRole};
use halbrand_westfold::{SplitRole, TrialSplitRow};

use super::recorder::{NewTrial, Recorder};
use super::{MadeUpStudy, DEFAULT_SEED};

const RECORDER: Recorder = Recorder {
    platform: "synthetic",
    protocol: "companion",
    clock: ClockDomain::ServiceAvailability,
    delay: 10,
    labelled_until: 800,
};

const READ_FIRST: [&str; 2] = ["read", "open"];
const OPEN_FIRST: [&str; 2] = ["open", "read"];

/// Agents A and B, who differ only in what they do first, and three outsiders. Nothing in it is
/// random: each agent does the opposite of its habit in every fifth task.
///
/// Both do the same things equally often, so counting tells nothing, and the order gives the right
/// agent in 80% of runs. Runner Y adds an event of its own to every run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Companion {
    /// Tasks to learn from.
    pub fit_blocks: usize,
    /// Tasks for the final test, for A and B and again for the outsider C.
    pub test_blocks: usize,
    /// Tasks to calibrate on, for A and B and again for each of the outsiders D and E.
    pub calibration_blocks: usize,
}

impl Default for Companion {
    fn default() -> Self {
        Self {
            fit_blocks: 40,
            test_blocks: 20,
            calibration_blocks: 20,
        }
    }
}

/// What an agent does in its task number `i`.
fn path(agent: &str, i: usize) -> [&'static str; 2] {
    let every_other = |even, odd| if i.is_multiple_of(2) { even } else { odd };
    match agent {
        "C" => every_other(READ_FIRST, ["open", "open"]),
        "D" => every_other(OPEN_FIRST, ["read", "read"]),
        "E" => every_other(READ_FIRST, ["read", "read"]),
        _ if (agent == "A") != i.is_multiple_of(5) => READ_FIRST,
        _ => OPEN_FIRST,
    }
}

impl Companion {
    /// Makes the study. It comes with its splits.
    pub fn study(&self) -> MadeUpStudy {
        let mut study = MadeUpStudy::new("companion-v1", study_toml());
        let (tests, calibrations) = (self.test_blocks, self.calibration_blocks);
        let mut add = |name, role, tasks, agents| part(&mut study, name, role, tasks, agents);
        add("fit", SplitRole::Fit, self.fit_blocks, &["A", "B"]);
        add("test", SplitRole::Test, tests, &["A", "B"]);
        add("outsider", SplitRole::OutsiderTest, tests, &["C"]);
        add(
            "calibration",
            SplitRole::Calibration,
            calibrations,
            &["A", "B"],
        );
        add("outsider-dev", SplitRole::OutsiderDev, calibrations, &["D"]);
        let role = SplitRole::OutsiderCalibration;
        add("outsider-cal", role, calibrations, &["E"]);
        study
    }
}

/// Adds the tasks of one part of the study, on which these agents run under both runners.
fn part(study: &mut MadeUpStudy, name: &str, role: SplitRole, tasks: usize, agents: &[&str]) {
    for i in 0..tasks {
        let task = format!("{name}-{i:05}");
        for (agent, runner) in agents.iter().flat_map(|a| [(*a, "X"), (*a, "Y")]) {
            let id = format!("{task}/{agent}/{runner}");
            study.splits.push(TrialSplitRow {
                trial_id: id.clone(),
                group_id: task.clone(),
                role,
                excluded_reason: None,
            });
            let [first, second] = path(agent, i);
            let mut events = vec![(70, "point")];
            if runner == "Y" {
                events.push((140, "point"));
            }
            events.extend([(300, first), (600, second)]);
            let trial = NewTrial {
                id,
                task: &task,
                agent,
                runner,
                application: "synthetic_web",
                role: match agent {
                    "A" | "B" => PlannedRole::Known,
                    _ => PlannedRole::Outsider,
                },
                events,
            };
            RECORDER.add(study, trial);
        }
    }
}

fn study_toml() -> String {
    format!(
        r#"version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
vary = ["runner"]
group_by = ["task_lineage"]
views = ["counts_v1", "path_v1", "order_v1"]
cutoffs_ms = [450, 800]
primary = "path_v1@800"
outside_candidate_test = true
seed = {DEFAULT_SEED}
"#
    )
}
