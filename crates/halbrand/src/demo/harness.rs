//! Four coding agents in two harnesses, one of whose differences comes from the harness alone.

use std::fs;
use std::path::Path;

use halbrand_anor::{ClockDomain, OutcomeRecord, PlannedRole};
use halbrand_check::Rng;
use halbrand_traces::Action;
use serde_json::json;

use super::recorder::{NewTrial, Recorder};
use super::{checked, DemoError, MadeUpStudy};

const TASKS: usize = 60;
const HARNESSES: [&str; 2] = ["editor", "terminal"];
const AGENTS: [Agent; 4] = [
    Agent {
        name: "careful",
        looks: [7, 13],
        tests: 0.9,
        solves: 0.85,
        reproduces: [0.1, 0.1],
    },
    Agent {
        name: "quick",
        looks: [1, 2],
        tests: 0.2,
        solves: 0.6,
        reproduces: [0.1, 0.1],
    },
    Agent {
        name: "twin-a",
        looks: [4, 7],
        tests: 0.6,
        solves: 0.75,
        reproduces: [0.1, 0.85],
    },
    Agent {
        name: "twin-b",
        looks: [4, 7],
        tests: 0.6,
        solves: 0.75,
        reproduces: [0.85, 0.1],
    },
];

const RECORDER: Recorder = Recorder {
    platform: "",
    protocol: "",
    clock: ClockDomain::StepOrder,
    delay: 0,
    labelled_until: 0,
};

/// The habits of an agent.
struct Agent {
    name: &'static str,
    /// How many files it looks at before its first edit, at least and at most.
    looks: [usize; 2],
    /// How often it runs the tests after an edit.
    tests: f64,
    /// How often it solves the easiest tasks.
    solves: f64,
    /// How often it starts by reproducing the problem, in each harness.
    reproduces: [f64; 2],
}

/// What makes one task differ from another, for every agent alike.
struct Task {
    name: String,
    /// Files that everybody has to look at besides the usual ones.
    more_looks: usize,
    edits: usize,
    /// How much less often it is solved than the easiest tasks.
    harder: f64,
}

/// One run of an agent on a task.
struct Run {
    harness: &'static str,
    agent: &'static str,
    task: String,
    actions: Vec<Action>,
    solved: bool,
    cost_usd: f64,
}

/// Four agents on 60 coding tasks in two harnesses, for `halbrand check`.
///
/// `careful` looks at many files before its first edit and tests after almost every one. `quick`
/// edits at once and rarely tests. Both do so in both harnesses. `twin-a` and `twin-b` have the
/// same habits, but each harness makes one of them reproduce the problem first: the terminal does
/// that to `twin-a`, and the editor to `twin-b`. Everything else is chance.
pub fn harness(seed: u64) -> Result<MadeUpStudy, DemoError> {
    let mut study = MadeUpStudy::new("harness-v1", study_toml(checked(seed)?));
    for run in runs(seed) {
        let id = format!("{}/{}/{}", run.task, run.harness, run.agent);
        let steps = (1..).zip(run.actions.iter().map(|action| action.as_str()));
        study.outcomes.push(OutcomeRecord {
            trial_id: id.clone(),
            score: None,
            solved: Some(run.solved),
            cost_usd: Some(run.cost_usd),
        });
        RECORDER.add(
            &mut study,
            NewTrial {
                id,
                task: &run.task,
                agent: run.agent,
                runner: run.harness,
                application: "default",
                role: PlannedRole::Known,
                events: steps.collect(),
            },
        );
    }
    Ok(study)
}

/// Writes the runs of [`harness`] as traces that `halbrand import` reads, one file per run at
/// `harness/agent/task.jsonl` in a new or empty folder. Returns how many there are.
pub fn write_traces(seed: u64, folder: &Path) -> Result<usize, DemoError> {
    let seed = checked(seed)?;
    let failed = |path: &Path| {
        let path = path.to_owned();
        move |error| DemoError::Io { path, error }
    };
    fs::create_dir_all(folder).map_err(failed(folder))?;
    if fs::read_dir(folder)
        .map_err(failed(folder))?
        .next()
        .is_some()
    {
        return Err(DemoError::NotEmpty(folder.to_owned()));
    }
    let runs = runs(seed);
    for run in &runs {
        let place = folder.join(run.harness).join(run.agent);
        fs::create_dir_all(&place).map_err(failed(&place))?;
        let file = place.join(format!("{}.jsonl", run.task));
        fs::write(&file, run.trace()).map_err(failed(&file))?;
    }
    Ok(runs.len())
}

impl Run {
    /// The run in Halbrand's own trace format: a line for each step, and one for the end.
    fn trace(&self) -> String {
        let line = |fields: serde_json::Value| {
            let mut line = json!({"harness": self.harness, "agent": self.agent, "task": self.task});
            if let (Some(line), serde_json::Value::Object(fields)) = (line.as_object_mut(), fields)
            {
                line.extend(fields);
            }
            format!("{line}\n")
        };
        let steps = self
            .actions
            .iter()
            .map(|action| line(json!({"action": action})));
        let end = json!({"status": "completed", "solved": self.solved, "cost_usd": self.cost_usd});
        steps.chain([line(end)]).collect()
    }
}

/// Every run has random numbers of its own, so changing one agent leaves the others as they are.
fn runs(seed: u64) -> Vec<Run> {
    let mut runs = Vec::new();
    for t in 0..TASKS {
        let mut rng = Rng::new(seed, (t * 100) as u64);
        let task = Task {
            name: format!("task-{:02}", t + 1),
            more_looks: rng.below(2),
            edits: 2 + rng.below(4),
            harder: rng.below(5) as f64 / 10.0,
        };
        for (h, harness) in HARNESSES.into_iter().enumerate() {
            for (a, agent) in AGENTS.iter().enumerate() {
                let mut rng = Rng::new(seed, (t * 100 + h * 10 + a + 1) as u64);
                let actions = agent.act(&task, h, &mut rng);
                runs.push(Run {
                    harness,
                    agent: agent.name,
                    task: task.name.clone(),
                    solved: rng.chance(agent.solves - task.harder),
                    // Two to four cents for each step.
                    cost_usd: (actions.len() * (2 + rng.below(3))) as f64 / 100.0,
                    actions,
                });
            }
        }
    }
    runs
}

impl Agent {
    /// Looks around, then edits and checks until the task is done.
    fn act(&self, task: &Task, harness: usize, rng: &mut Rng) -> Vec<Action> {
        let mut actions = Vec::new();
        if rng.chance(self.reproduces[harness]) {
            actions.push(Action::Run);
        }
        let [least, most] = self.looks;
        for _ in 0..least + rng.below(most - least + 1) + task.more_looks {
            let searches = rng.chance(0.4);
            actions.push(if searches {
                Action::Search
            } else {
                Action::Read
            });
        }
        for _ in 0..task.edits + rng.below(3) {
            actions.push(Action::Edit);
            if rng.chance(self.tests) {
                actions.push(Action::Test);
            }
            if rng.chance(0.4) {
                actions.push(Action::Read);
            }
            if rng.chance(0.1) {
                actions.push(Action::Other);
            }
        }
        actions
    }
}

fn study_toml(seed: u64) -> String {
    let agents = AGENTS.map(|agent| agent.name);
    let actions = Action::ALL.map(Action::as_str);
    format!(
        r#"version = 1
recipe = "agent"
claim = "model_family"
candidates = {agents:?}
vary = ["runner"]
views = ["counts_v1", "counts_bit_v1", "order_v1"]
cutoffs_steps = [5, 10, 20, 40]
primary = "order_v1@20"
outside_candidate_test = false
seed = {seed}

[extract]
vocabulary = {actions:?}
bit_target_kind = "read"
"#
    )
}
