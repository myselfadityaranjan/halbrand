//! Pairs of versions whose true difference is known.

use halbrand_check::diff::Versions;
use halbrand_check::Run;

use super::{measures, plus, run, Dice, Habits, NONE, USUAL_STEPS};

/// How likely tasks are to be solved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Success {
    pub name: &'static str,
    /// The usual task, on a log scale: 0 is one in two.
    middle: f64,
    /// How much tasks differ, on the same scale.
    spread: f64,
    /// The share of tasks that are solved by chance, one time in two.
    flaky: f64,
}

pub const RARE: Success = success("one in ten", -2.7, 1.2);
pub const HALF: Success = success("half", 0.0, 1.5);
/// The same tasks are solved nearly every time, and the others hardly ever.
pub const SURE: Success = success("half, always the same tasks", 0.0, 6.0);
pub const COMMON: Success = success("85 in 100", 2.3, 1.5);
pub const NEARLY_ALL: Success = success("98 in 100", 4.0, 0.5);
pub const FLAKY: Success = Success {
    flaky: 0.05,
    ..success("always, but for 5 flaky tasks in 100", 100.0, 0.0)
};

const fn success(name: &'static str, middle: f64, spread: f64) -> Success {
    Success {
        name,
        middle,
        spread,
        flaky: 0.0,
    }
}

impl Success {
    fn draw(&self, moved: f64, dice: &mut Dice) -> f64 {
        if self.flaky > 0.0 && dice.roll() < self.flaky {
            return 0.5;
        }
        1.0 / (1.0 + (-self.middle - moved - self.spread * dice.normal()).exp())
    }
}

/// The solve rate over all tasks there could be.
pub fn mean(design: Design, success: Success) -> f64 {
    let mut dice = Dice::new(1);
    let draws = 200_000;
    let rates = (0..draws).map(|_| {
        let shared = design.shared(&mut dice);
        success.draw(shared, &mut dice)
    });
    rates.sum::<f64>() / f64::from(draws)
}

/// What was run.
#[derive(Debug, Clone, Copy)]
pub struct Design {
    pub name: &'static str,
    /// For each task, by the old and the new version.
    pub runs: [usize; 2],
    /// How many tasks belong to each group of related ones.
    pub related: usize,
    /// The share of runs that got lost.
    pub lost: f64,
}

impl Design {
    /// What makes a group of related tasks easier or harder.
    fn shared(&self, dice: &mut Dice) -> f64 {
        if self.related > 1 {
            1.5 * dice.normal()
        } else {
            0.0
        }
    }
}

pub const ONE_RUN: Design = Design {
    name: "one run",
    runs: [1, 1],
    related: 1,
    lost: 0.0,
};

/// Runs with a score and nothing else, where `change` is the true change of the solve rate and
/// `mean` that of the old version.
pub fn scored(
    tasks: usize,
    design: Design,
    success: Success,
    mean: f64,
    change: f64,
    seed: u64,
) -> Versions {
    let mut dice = Dice::new(seed);
    let mut runs = [Vec::new(), Vec::new()];
    let mut shared = 0.0;
    for task in 0..tasks {
        if task % design.related == 0 {
            shared = design.shared(&mut dice);
        }
        let old = success.draw(shared, &mut dice);
        // A loss takes the same share of every success, and a gain of every failure.
        let new = match change < 0.0 {
            true => old * (1.0 + change / mean),
            false => old + (1.0 - old) * change / (1.0 - mean),
        };
        for (v, rate) in [old, new].into_iter().enumerate() {
            for _ in 0..design.runs[v] {
                if dice.roll() < design.lost {
                    continue;
                }
                runs[v].push(Run {
                    agent: ["v1", "v2"][v].into(),
                    harness: "mini".into(),
                    task: format!("t{task}"),
                    group: format!("g{}", task / design.related),
                    score: Some(f64::from(dice.roll() < rate)),
                    ..Run::default()
                });
            }
        }
    }
    let [old, new] = runs;
    Versions {
        old,
        new,
        seed,
        ..Versions::default()
    }
}

/// How scores between 0 and 1 move when nothing or little changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scores {
    /// The score of a run is this far from that of its task, at most.
    Noisy(f64),
    /// The new version gets nothing on this share of the tasks, and does better on the others.
    RareLoss(f64),
    /// The same the other way round: it gets everything on a few tasks.
    RareGain(f64),
}

/// One run of each version on each task, where `change` is the true change of the mean score.
pub fn graded(tasks: usize, scores: Scores, change: f64, seed: u64) -> Versions {
    let mut dice = Dice::new(seed);
    let mut versions = Versions {
        seed,
        ..Versions::default()
    };
    for task in 0..tasks {
        let [old, new] = match scores {
            Scores::Noisy(far) => {
                let middle = 0.5 + 0.2 * dice.roll();
                let mut run = |mean: f64| mean + far * (2.0 * dice.roll() - 1.0);
                [run(middle), run(middle + change)]
            }
            Scores::RareLoss(share) | Scores::RareGain(share) => {
                let (old, extreme) = match scores {
                    Scores::RareLoss(_) => (0.9, 0.0),
                    _ => (0.1, 1.0),
                };
                let others = old + (change - share * (extreme - old)) / (1.0 - share);
                let hit = dice.roll() < share;
                [old, if hit { extreme } else { others }]
            }
        };
        for (runs, agent, score) in [
            (&mut versions.old, "v1", old),
            (&mut versions.new, "v2", new),
        ] {
            runs.push(Run {
                agent: agent.into(),
                harness: "mini".into(),
                task: format!("t{task}"),
                score: Some(score.clamp(0.0, 1.0)),
                ..Run::default()
            });
        }
    }
    versions
}

/// A few large groups of related tasks next to single tasks. In each group, the new version is better
/// or worse as a coin falls, on top of the true change. The old version solves 6 tasks in 10.
#[derive(Debug, Clone, Copy)]
pub struct Uneven {
    /// How many large groups there are, and how many tasks each of them has.
    pub large: [usize; 2],
    pub single: usize,
    /// How far each group is from the true change.
    pub apart: f64,
    /// Of each task, by each version.
    pub runs: usize,
    /// Scores that are this far from their mean, at most, instead of solved or not.
    pub noise: Option<f64>,
}

pub fn uneven(study: Uneven, change: f64, seed: u64) -> Versions {
    let [large, size] = study.large;
    let mut sizes = vec![size; large];
    sizes.resize(large + study.single, 1);
    in_groups(&sizes, study, change, seed)
}

/// The same with groups of these sizes, whatever `study` says about them.
pub fn in_groups(sizes: &[usize], study: Uneven, change: f64, seed: u64) -> Versions {
    let mut dice = Dice::new(seed);
    let mut runs = [Vec::new(), Vec::new()];
    for (group, size) in sizes.iter().enumerate() {
        let own = if dice.roll() < 0.5 {
            study.apart
        } else {
            -study.apart
        };
        for task in 0..*size {
            for (v, mean) in [0.6, 0.6 + change + own].into_iter().enumerate() {
                runs[v].extend((0..study.runs).map(|_| Run {
                    agent: ["v1", "v2"][v].into(),
                    harness: "mini".into(),
                    task: format!("g{group} t{task}"),
                    group: format!("g{group}"),
                    score: Some(match study.noise {
                        Some(far) => mean + far * (2.0 * dice.roll() - 1.0),
                        None => f64::from(dice.roll() < mean),
                    }),
                    ..Run::default()
                }));
            }
        }
    }
    let [old, new] = runs;
    Versions {
        old,
        new,
        seed,
        ..Versions::default()
    }
}

/// How often the versions ran, and how alike these runs are.
#[derive(Debug, Clone, Copy)]
pub struct Repeats {
    pub name: &'static str,
    /// For each task, by the old and the new version.
    pub runs: [usize; 2],
    /// Whether all runs of a version on a task are the same one, as if they came from a cache.
    pub copies: bool,
    /// How many tasks belong to each group of related ones.
    pub related: usize,
    /// How far the versions differ in each group, by chance and in no direction on average.
    pub apart: f64,
}

impl From<[usize; 2]> for Repeats {
    fn from(runs: [usize; 2]) -> Self {
        Self {
            name: "independent runs",
            runs,
            copies: false,
            related: 1,
            apart: 0.0,
        }
    }
}

impl Repeats {
    pub fn copies(runs: [usize; 2]) -> Self {
        Self {
            name: "repeats are copies",
            copies: true,
            ..runs.into()
        }
    }

    /// The versions differ in every task, and as often in one way as in the other.
    pub fn apart_by_task(runs: [usize; 2]) -> Self {
        Self {
            name: "each task differs its own way",
            apart: 0.8,
            ..runs.into()
        }
    }

    pub fn apart_by_group(related: usize) -> Self {
        Self {
            name: "each group differs its own way",
            related,
            apart: 0.8,
            ..[1, 1].into()
        }
    }
}

/// Runs with actions and costs, where the new version has other habits. A task changes the habits
/// of both alike.
pub fn acting(tasks: usize, repeats: impl Into<Repeats>, change: Habits, seed: u64) -> Versions {
    let Repeats {
        runs,
        copies,
        related,
        apart,
        ..
    } = repeats.into();
    let mut dice = Dice::new(seed);
    let mut versions = Versions {
        measures: measures(),
        seed,
        ..Versions::default()
    };
    let (mut habit_apart, mut cost_apart) = (NONE, 0.0);
    for task in 0..tasks {
        if apart > 0.0 && task % related == 0 {
            habit_apart = std::array::from_fn(|_| apart * dice.normal() / 2.0);
            cost_apart = apart * dice.normal() / 2.0;
        }
        let taste: Habits = std::array::from_fn(|_| 0.4 * dice.normal());
        let length = 45.0 * (0.4 * dice.normal()).exp();
        let habits = [
            plus(taste, habit_apart.map(|x| -x)),
            plus(plus(taste, change), habit_apart),
        ];
        for repeat in 0..runs[0].max(runs[1]) {
            for (v, habits) in habits.into_iter().enumerate() {
                let version = match v {
                    0 => &mut versions.old,
                    _ => &mut versions.new,
                };
                if repeat >= runs[v] {
                    continue;
                }
                if let (true, 1.., Some(first)) = (copies, repeat, version.last()) {
                    version.push(first.clone());
                    continue;
                }
                let steps = (length * (0.3 * dice.normal()).exp()).ceil() as usize;
                let steps = steps.clamp(5, 4 * USUAL_STEPS);
                let actions: Vec<usize> = (0..steps).map(|_| dice.usual_action(habits)).collect();
                let mut run = run(["v1", "v2"][v], "mini", &format!("t{task}"), &actions);
                let cost = 0.2 * dice.normal() + [-cost_apart, cost_apart][v];
                run.cost_usd = Some(0.01 * steps as f64 * cost.exp());
                run.group = format!("g{}", task / related);
                version.push(run);
            }
        }
    }
    versions
}

/// Runs of an agent that did not change, where the harness did: its version 2.0 solves 6 tasks in 10
/// and version 1.0 solves 8. `upgraded` are the shares of the old and the new runs in 2.0.
pub fn harness_mix(tasks: usize, repeats: usize, upgraded: [f64; 2], seed: u64) -> Versions {
    let mut dice = Dice::new(seed);
    let mut versions = Versions {
        seed,
        ..Versions::default()
    };
    for task in 0..tasks {
        for _ in 0..repeats {
            for (v, runs) in [&mut versions.old, &mut versions.new]
                .into_iter()
                .enumerate()
            {
                let late = dice.roll() < upgraded[v];
                let solved = dice.roll() < if late { 0.6 } else { 0.8 };
                runs.push(Run {
                    agent: ["v1", "v2"][v].into(),
                    harness: "mini".into(),
                    harness_version: Some(if late { "2.0" } else { "1.0" }.into()),
                    task: format!("t{task}"),
                    score: Some(f64::from(solved)),
                    ..Run::default()
                });
            }
        }
    }
    versions
}
