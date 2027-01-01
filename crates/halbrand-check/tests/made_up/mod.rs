//! Made-up agents whose true differences are known.
#![allow(dead_code)]

pub mod versions;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use halbrand_check::{Measure, Run, Study};

pub const CUTOFFS: [i64; 4] = [5, 10, 20, 40];
const ACTIONS: usize = 6;
const NAMES: [&str; ACTIONS] = ["read", "search", "edit", "run", "test", "other"];
/// How often each action occurs, on a log scale: read, search, edit, run, test, other.
const USUAL: Habits = [1.2, 0.9, 0.4, 0.4, 0.2, -1.5];
pub const USUAL_STEPS: usize = 45;

/// What an agent does more or less often than usual.
pub type Habits = [f64; ACTIONS];
pub const NONE: Habits = [0.0; ACTIONS];
/// One agent reads more, the other edits more.
pub const READS: Habits = [0.35, 0.0, -0.35, 0.0, 0.0, 0.0];
pub const EDITS: Habits = [-0.35, 0.0, 0.35, 0.0, 0.0, 0.0];
/// The same, but so much that a few runs are enough to see it.
pub const ONLY_READS: Habits = [1.0, 0.0, -1.0, 0.0, 0.0, 0.0];
pub const ONLY_EDITS: Habits = [-1.0, 0.0, 1.0, 0.0, 0.0, 0.0];
/// A harness that makes everyone read more.
pub const SHIFT: Habits = [1.0, -0.5, -0.5, 0.0, 0.0, 0.0];

pub fn plus(a: Habits, b: Habits) -> Habits {
    std::array::from_fn(|i| a[i] + b[i])
}

/// An agent in a harness, with its habits in the first 20 steps and after them.
#[derive(Clone)]
pub struct Cell {
    pub agent: &'static str,
    pub harness: &'static str,
    pub early: Habits,
    pub late: Habits,
}

pub fn cell(agent: &'static str, harness: &'static str, habits: Habits) -> Cell {
    Cell {
        agent,
        harness,
        early: habits,
        late: habits,
    }
}

/// Two agents in two harnesses: A and B in X, then A and B in Y.
pub fn two_by_two(x: [Habits; 2], y: [Habits; 2]) -> Vec<Cell> {
    vec![
        cell("A", "X", x[0]),
        cell("B", "X", x[1]),
        cell("A", "Y", y[0]),
        cell("B", "Y", y[1]),
    ]
}

pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ 0x9e37_79b9_7f4a_7c15)
    }

    /// From 0 up to, but not including, 1.
    pub fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn normal(&mut self) -> f64 {
        let size = (-2.0 * (1.0 - self.roll()).ln()).sqrt();
        size * (std::f64::consts::TAU * self.roll()).cos()
    }

    pub fn usual_action(&mut self, habits: Habits) -> usize {
        self.action(plus(USUAL, habits))
    }

    fn action(&mut self, habits: Habits) -> usize {
        let odds = habits.map(f64::exp);
        let mut left = self.roll() * odds.iter().sum::<f64>();
        for (action, odds) in odds.iter().enumerate() {
            left -= odds;
            if left < 0.0 {
                return action;
            }
        }
        ACTIONS - 1
    }
}

/// Every agent of `cells` on the same `tasks`. A task changes the habits of all agents alike.
pub fn study(tasks: usize, cells: &[Cell], seed: u64) -> Study {
    study_where(tasks, cells, seed, |_, _| ())
}

/// The same, but something changes the actions of the agent in this cell.
pub fn study_where(
    tasks: usize,
    cells: &[Cell],
    seed: u64,
    change: impl Fn(&Cell, &mut Vec<usize>),
) -> Study {
    let mut dice = Dice::new(seed);
    let tasks = (0..tasks).map(|task| task.to_string());
    let runs = tasks.flat_map(|task| runs_on(&task, cells, &mut dice, &change));
    study_of(runs.collect(), cells, seed)
}

/// The same with runs of different lengths. Half of the runs in a cell have fewer steps than
/// `median` says, and half have more.
pub fn study_with_lengths(
    tasks: usize,
    cells: &[Cell],
    seed: u64,
    median: impl Fn(&Cell) -> f64,
) -> Study {
    let dice = RefCell::new(Dice::new(seed + 1000));
    study_where(tasks, cells, seed, |cell, actions| {
        let mut dice = dice.borrow_mut();
        let length = (median(cell) * (0.5 * dice.normal()).exp()) as usize;
        actions.truncate(length);
        actions.resize_with(length, || dice.usual_action(cell.late));
    })
}

/// Harness X is updated during the study, and the last `late` tasks run in version 2 of it. From
/// then on, the agents have the habits of `after` instead of `before`.
pub fn study_with_update(
    tasks: usize,
    late: usize,
    before: &[Cell],
    after: &[Cell],
    seed: u64,
) -> Study {
    let mut dice = Dice::new(seed);
    let runs = (0..tasks).flat_map(|task| {
        let is_late = task >= tasks - late;
        let cells = if is_late { after } else { before };
        let mut runs = runs_on(&task.to_string(), cells, &mut dice, |_, _| ());
        for run in runs.iter_mut().filter(|run| run.harness == "X") {
            run.harness_version = Some(if is_late { "2" } else { "1" }.into());
        }
        runs
    });
    study_of(runs.collect(), before, seed)
}

/// The same as `study` with groups of related tasks of these sizes. In each group, every agent has habits of
/// its own in every harness. They say nothing about other groups, so they are no real difference.
pub fn study_in_groups(sizes: &[usize], cells: &[Cell], own_habits: f64, seed: u64) -> Study {
    let mut dice = Dice::new(seed);
    let mut runs = Vec::new();
    for (group, size) in sizes.iter().enumerate() {
        let mut cells = cells.to_vec();
        for cell in &mut cells {
            let own: Habits = std::array::from_fn(|_| own_habits * dice.normal());
            cell.early = plus(cell.early, own);
            cell.late = plus(cell.late, own);
        }
        for task in 0..*size {
            let mut related = runs_on(&format!("{group}-{task}"), &cells, &mut dice, |_, _| ());
            for run in &mut related {
                run.group = format!("g{group}");
            }
            runs.extend(related);
        }
    }
    Study {
        tasks_in_groups: Some(sizes.iter().sum()),
        ..study_of(runs, cells, seed)
    }
}

/// One run of every agent on this task.
fn runs_on(
    task: &str,
    cells: &[Cell],
    dice: &mut Dice,
    change: impl Fn(&Cell, &mut Vec<usize>),
) -> Vec<Run> {
    let taste: Habits = std::array::from_fn(|_| 0.4 * dice.normal());
    let mut run_of = |cell: &Cell| {
        let mut actions: Vec<usize> = (0..USUAL_STEPS)
            .map(|step| {
                let habits = if step < 20 { cell.early } else { cell.late };
                dice.action(plus(plus(USUAL, taste), habits))
            })
            .collect();
        change(cell, &mut actions);
        run(cell.agent, cell.harness, &format!("t{task}"), &actions)
    };
    cells.iter().map(&mut run_of).collect()
}

fn study_of(runs: Vec<Run>, cells: &[Cell], seed: u64) -> Study {
    let agents: BTreeSet<String> = cells.iter().map(|c| c.agent.to_string()).collect();
    Study {
        agents: agents.into_iter().collect(),
        measures: measures(),
        unit: "steps".into(),
        runs,
        tasks_held_back: 0,
        tasks_in_groups: None,
        seed,
    }
}

pub fn measures() -> Vec<Measure> {
    let views = ["counts", "order"].into_iter();
    let measure = |view: &str, cutoff| Measure {
        view: view.into(),
        cutoff,
    };
    views.flat_map(|v| CUTOFFS.map(|c| measure(v, c))).collect()
}

pub fn run(agent: &str, harness: &str, task: &str, actions: &[usize]) -> Run {
    let seen = |cutoff: i64| &actions[..actions.len().min(cutoff as usize)];
    let counts = CUTOFFS.map(|c| {
        let mut counts = vec![0.0; ACTIONS + 1];
        for action in seen(c) {
            counts[*action] += 1.0;
            counts[ACTIONS] += 1.0;
        }
        Some(counts)
    });
    let order = CUTOFFS.map(|c| {
        let mut order = vec![0.0; ACTIONS * ACTIONS];
        for pair in seen(c).windows(2) {
            order[pair[0] * ACTIONS + pair[1]] += 1.0;
        }
        Some(order)
    });
    let mut kinds = BTreeMap::new();
    for action in actions {
        *kinds.entry(NAMES[*action].to_string()).or_default() += 1;
    }
    Run {
        agent: agent.into(),
        harness: harness.into(),
        task: task.into(),
        group: task.into(),
        features: counts.into_iter().chain(order).collect(),
        actions: kinds,
        lengths: CUTOFFS.map(|c| seen(c).len() as u64).repeat(2),
        ..Run::default()
    }
}
