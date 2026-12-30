//! Pairs of versions whose true difference is known.

use halbrand_check::diff::Versions;
use halbrand_check::Run;

use super::{measures, plus, run, Dice, Habits, USUAL_STEPS};

/// How likely tasks are to be solved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Success {
    pub name: &'static str,
    /// The usual task, on a log scale: 0 is one in two.
    middle: f64,
    /// How much tasks differ, on the same scale.
    spread: f64,
}

pub const RARE: Success = success("one in ten", -2.7, 1.2);
pub const HALF: Success = success("half", 0.0, 1.5);
/// The same tasks are solved nearly every time, and the others hardly ever.
pub const SURE: Success = success("half, always the same tasks", 0.0, 6.0);
pub const COMMON: Success = success("85 in 100", 2.3, 1.5);
pub const NEARLY_ALL: Success = success("98 in 100", 4.0, 0.5);

const fn success(name: &'static str, middle: f64, spread: f64) -> Success {
    Success {
        name,
        middle,
        spread,
    }
}

impl Success {
    fn draw(&self, moved: f64, dice: &mut Dice) -> f64 {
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

/// Runs with actions and costs, where the new version has other habits. A task changes the habits
/// of both alike. `repeats` are the runs of each task by the old and the new version.
pub fn acting(tasks: usize, repeats: [usize; 2], change: Habits, seed: u64) -> Versions {
    let mut dice = Dice::new(seed);
    let mut versions = Versions {
        measures: measures(),
        seed,
        ..Versions::default()
    };
    for task in 0..tasks {
        let taste: Habits = std::array::from_fn(|_| 0.4 * dice.normal());
        let length = 45.0 * (0.4 * dice.normal()).exp();
        let habits = [taste, plus(taste, change)];
        for repeat in 0..repeats[0].max(repeats[1]) {
            for (v, habits) in habits.into_iter().enumerate() {
                if repeat >= repeats[v] {
                    continue;
                }
                let steps = (length * (0.3 * dice.normal()).exp()).ceil() as usize;
                let steps = steps.clamp(5, 4 * USUAL_STEPS);
                let actions: Vec<usize> = (0..steps).map(|_| dice.usual_action(habits)).collect();
                let mut run = run(["v1", "v2"][v], "mini", &format!("t{task}"), &actions);
                run.cost_usd = Some(0.01 * steps as f64 * (0.2 * dice.normal()).exp());
                [&mut versions.old, &mut versions.new][v].push(run);
            }
        }
    }
    versions
}
