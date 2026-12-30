//! How often is a comparison of two versions wrong, and how often does it find a real change?
//!
//! `cargo run --release -p halbrand-check --example calibrate_versions -- results OUT.json`
//! and the same with `scores`, `needed`, `behaviour` and `strength`, or with
//! `real OUT.json TRIALS.json` for trials that were run by several agents and have scores. Each takes
//! a minute or two.

#[path = "../tests/made_up/mod.rs"]
mod made_up;

use std::collections::BTreeMap;

use halbrand_check::diff::{compare, Answer, BehaviourVerdict, Comparison, Versions};
use halbrand_check::{Effort, Run, Study, Trials};
use made_up::versions::*;
use made_up::*;
use rayon::prelude::*;
use serde::Serialize;

const SIZES: [usize; 7] = [5, 10, 20, 50, 100, 300, 1000];
const STUDIES: u64 = 2000;
/// These take longer: the largest ones, and those with recorded actions.
const LONG_STUDIES: u64 = 1000;
/// These also learn to tell the versions apart, which takes the longest.
const LEARNING_STUDIES: u64 = 100;

/// The answer YES does not depend on what a classifier learns.
const QUICK: Effort = Effort {
    divisions: 2,
    resamples: 2,
    if_clear: 2,
};

#[derive(Serialize)]
struct Results {
    runs: &'static str,
    solved: &'static str,
    /// Percent of all tasks.
    change: f64,
    tasks: usize,
    studies: u64,
    /// Percent of all studies.
    worse: f64,
    better: f64,
    no_worse: f64,
    /// How often the 95% interval holds the true change.
    coverage: f64,
}

/// The same for scores that are not just 0 and 1.
#[derive(Serialize)]
struct Graded {
    scores: &'static str,
    change: f64,
    tasks: usize,
    studies: u64,
    worse: f64,
    better: f64,
    no_worse: f64,
    coverage: f64,
}

/// How good the number of tasks is that a report asks for if it cannot tell.
#[derive(Serialize)]
struct Needed {
    runs: &'static str,
    solved: &'static str,
    change: f64,
    tasks: usize,
    /// Studies that could not tell.
    unclear: usize,
    /// The number of tasks that a tenth, half, and nine tenths of them stay below.
    needed: [usize; 3],
    /// How often a new study with that many tasks can tell, in percent.
    settled: f64,
}

#[derive(Serialize)]
struct Behaviour {
    habits: &'static str,
    /// By the old and the new version.
    repeats: [usize; 2],
    tasks: usize,
    studies: u64,
    different: f64,
    /// Only for studies that learn.
    #[serde(skip_serializing_if = "Option::is_none")]
    alike: Option<f64>,
    cost: f64,
}

fn percent(found: &[Comparison], is: impl Fn(&Comparison) -> bool) -> f64 {
    let n = found.iter().filter(|c| is(c)).count();
    (1000.0 * n as f64 / found.len() as f64).round() / 10.0
}

fn ask(studies: u64, effort: Effort, study: impl Fn(u64) -> Versions + Sync) -> Vec<Comparison> {
    let ask = |seed| compare(study(seed), effort).unwrap().comparison.unwrap();
    (1..=studies).into_par_iter().map(ask).collect()
}

fn results(design: Design, success: Success, change: f64, tasks: usize) -> Results {
    let studies = if tasks < 1000 { STUDIES } else { LONG_STUDIES };
    let mean = mean(design, success);
    let found = ask(studies, Effort::default(), |seed| {
        scored(tasks, design, success, mean, change, seed)
    });
    let answer = |is: Answer| percent(&found, |c| c.results.verdict.answer() == is);
    Results {
        runs: design.name,
        solved: success.name,
        change: 100.0 * change,
        tasks,
        studies,
        worse: answer(Answer::Worse),
        better: answer(Answer::Better),
        no_worse: answer(Answer::NoWorse),
        coverage: coverage(&found, change),
    }
}

fn coverage(found: &[Comparison], truth: f64) -> f64 {
    percent(found, |c| {
        let change = c.results.change;
        change.low <= truth && truth <= change.high
    })
}

fn graded_scores(name: &'static str, scores: Scores, change: f64, tasks: usize) -> Graded {
    let found = ask(STUDIES, Effort::default(), |seed| {
        graded(tasks, scores, change, seed)
    });
    let answer = |is: Answer| percent(&found, |c| c.results.verdict.answer() == is);
    Graded {
        scores: name,
        change,
        tasks,
        studies: STUDIES,
        worse: answer(Answer::Worse),
        better: answer(Answer::Better),
        no_worse: answer(Answer::NoWorse),
        coverage: coverage(&found, change),
    }
}

fn needed(design: Design, success: Success, change: f64, tasks: usize) -> Needed {
    let mean = mean(design, success);
    let study = |tasks, seed| {
        let versions = scored(tasks, design, success, mean, change, seed);
        compare(versions, Effort::default())
            .unwrap()
            .comparison
            .unwrap()
            .results
    };
    let asked = (1..=STUDIES).into_par_iter().filter_map(|seed| {
        let needed = study(tasks, seed).tasks_needed?;
        let settled = study(needed, seed + STUDIES).verdict.answer() != Answer::CannotTell;
        Some((needed, settled))
    });
    let mut asked: Vec<(usize, bool)> = asked.collect();
    asked.sort_unstable();
    let settled = asked.iter().filter(|(_, settled)| *settled).count();
    let at = |tenths: usize| asked[(asked.len() - 1) * tenths / 10].0;
    Needed {
        runs: design.name,
        solved: success.name,
        change: 100.0 * change,
        tasks,
        unclear: asked.len(),
        needed: [at(1), at(5), at(9)],
        settled: (1000.0 * settled as f64 / asked.len() as f64).round() / 10.0,
    }
}

fn behaviour(
    name: &'static str,
    change: Habits,
    repeats: [usize; 2],
    tasks: usize,
    learn: bool,
) -> Behaviour {
    let (studies, effort) = match learn {
        true => (LEARNING_STUDIES, Effort::default()),
        false => (LONG_STUDIES, QUICK),
    };
    let found = ask(studies, effort, |seed| acting(tasks, repeats, change, seed));
    let says = |is| percent(&found, |c| c.behaviour.as_ref().unwrap().verdict == is);
    Behaviour {
        habits: name,
        repeats,
        tasks,
        studies,
        different: says(BehaviourVerdict::Different),
        alike: learn.then(|| says(BehaviourVerdict::Alike)),
        cost: percent(&found, |c| c.cost.unwrap().real),
    }
}

const THREE_RUNS: Design = Design {
    name: "three runs",
    runs: [3, 3],
    ..ONE_RUN
};

fn all_results() -> Vec<Results> {
    let designs = [
        ONE_RUN,
        THREE_RUNS,
        Design {
            name: "five old runs, one new",
            runs: [5, 1],
            ..ONE_RUN
        },
        Design {
            name: "one run, five related tasks",
            related: 5,
            ..ONE_RUN
        },
        Design {
            name: "one run, 2% lost",
            lost: 0.02,
            ..ONE_RUN
        },
    ];
    let mut found = Vec::new();
    for design in designs {
        for success in [RARE, HALF, SURE, COMMON, NEARLY_ALL] {
            for change in [0.0, -0.05, -0.1, -0.2] {
                if success == RARE && change < -0.05 {
                    continue;
                }
                found.extend(SIZES.map(|tasks| results(design, success, change, tasks)));
            }
        }
        println!("{} done", design.name);
    }
    found
}

fn all_scores() -> Vec<Graded> {
    let kinds = [
        ("little noise", Scores::Noisy(0.03)),
        ("much noise", Scores::Noisy(0.3)),
        (
            "nothing on 5 in 100 tasks, better on the others",
            Scores::RareLoss(0.05),
        ),
        (
            "everything on 5 in 100 tasks, worse on the others",
            Scores::RareGain(0.05),
        ),
    ];
    let mut found = Vec::new();
    for (name, scores) in kinds {
        for change in [0.0, -0.01, -0.05, -0.1, -0.2] {
            // The other tasks cannot lose more than they had.
            if matches!(scores, Scores::RareGain(_)) && change < -0.05 {
                continue;
            }
            found.extend(SIZES.map(|tasks| graded_scores(name, scores, change, tasks)));
        }
    }
    found
}

fn all_needed() -> Vec<Needed> {
    let mut found = Vec::new();
    for design in [ONE_RUN, THREE_RUNS] {
        for success in [HALF, COMMON, NEARLY_ALL] {
            for change in [0.0, -0.05] {
                found.extend([20, 50, 100].map(|tasks| needed(design, success, change, tasks)));
            }
        }
    }
    found
}

fn all_behaviour(learn: bool) -> Vec<Behaviour> {
    let half = READS.map(|x| x / 2.0);
    let twice = plus(READS, READS);
    let changes = [
        ("alike", NONE),
        ("small change", half),
        ("change", READS),
        ("large change", twice),
    ];
    let mut found = Vec::new();
    // Larger changes are found nearly always, so there is nothing left to learn about them.
    let changes = changes.into_iter().take(if learn { 2 } else { 4 });
    for (name, change) in changes {
        let ask = |repeats, tasks| behaviour(name, change, repeats, tasks, learn);
        if learn {
            found.extend([20, 100, 300].map(|tasks| ask([1, 1], tasks)));
            continue;
        }
        found.extend([10, 20, 50, 100].map(|tasks| ask([1, 1], tasks)));
        if name != "large change" {
            for repeats in [[3, 3], [5, 1], [10, 1]] {
                found.extend([10, 20, 50].map(|tasks| ask(repeats, tasks)));
            }
        }
        println!("{name} done");
    }
    found
}

#[derive(Serialize)]
struct Shuffled {
    agents: [String; 2],
    tasks: usize,
    studies: u64,
    worse: f64,
    better: f64,
    no_worse: f64,
    different: f64,
    cost: f64,
}

/// Real runs of two agents, where a coin decides for each task which one plays the old version. So
/// nothing tells the versions apart.
fn shuffled(tasks: &[[&Run; 2]], size: usize, study: &Study, seed: u64) -> Versions {
    let mut tasks = tasks.to_vec();
    let mut dice = Dice::new(seed);
    let mut versions = Versions {
        measures: study.measures.clone(),
        seed,
        ..Versions::default()
    };
    for _ in 0..size {
        let mut pair = tasks.swap_remove((dice.roll() * tasks.len() as f64) as usize);
        if dice.roll() < 0.5 {
            pair.reverse();
        }
        let [old, new] = pair.map(|run| Run {
            agent: "agent".into(),
            harness_version: None,
            ..run.clone()
        });
        versions.old.push(old);
        versions.new.push(new);
    }
    versions
}

/// For every pair of agents that ran the same tasks once in the same harness.
fn all_real(path: &str) -> Vec<Shuffled> {
    let trials: Trials = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let study = trials.measure().unwrap();
    let mut found = Vec::new();
    for (i, first) in study.agents.iter().enumerate() {
        for second in &study.agents[i + 1..] {
            let runs = |agent: &str| -> BTreeMap<(&str, &str), &Run> {
                let runs = study
                    .runs
                    .iter()
                    .filter(|r| r.agent == agent && r.score.is_some());
                runs.map(|r| ((r.harness.as_str(), r.task.as_str()), r))
                    .collect()
            };
            let (ours, theirs) = (runs(first), runs(second));
            let both = ours
                .iter()
                .filter_map(|(key, run)| Some([*run, *theirs.get(key)?]));
            let both: Vec<[&Run; 2]> = both.filter(|[a, _]| a.harness == "mini").collect();
            for size in [20, 50, 100, 300] {
                if both.len() <= size {
                    continue;
                }
                let says = ask(LONG_STUDIES, QUICK, |seed| {
                    shuffled(&both, size, &study, seed)
                });
                let answer = |is: Answer| percent(&says, |c| c.results.verdict.answer() == is);
                let different = |c: &Comparison| {
                    let behaviour = c.behaviour.as_ref();
                    behaviour.is_some_and(|b| b.verdict == BehaviourVerdict::Different)
                };
                found.push(Shuffled {
                    agents: [first.clone(), second.clone()],
                    tasks: size,
                    studies: LONG_STUDIES,
                    worse: answer(Answer::Worse),
                    better: answer(Answer::Better),
                    no_worse: answer(Answer::NoWorse),
                    different: percent(&says, different),
                    cost: percent(&says, |c| c.cost.is_some_and(|cost| cost.real)),
                });
            }
            println!("{first} and {second} done");
        }
    }
    found
}

/// One line for each row, so that a change of the file can be read.
fn lines(rows: &[impl Serialize]) -> String {
    let line = |row| format!("  {}", serde_json::to_string(row).unwrap());
    let lines: Vec<String> = rows.iter().map(line).collect();
    format!("[\n{}\n]\n", lines.join(",\n"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let text = match args[0].as_str() {
        "results" => lines(&all_results()),
        "scores" => lines(&all_scores()),
        "needed" => lines(&all_needed()),
        "behaviour" => lines(&all_behaviour(false)),
        "strength" => lines(&all_behaviour(true)),
        "real" => lines(&all_real(&args[2])),
        other => panic!("there is no part named {other}"),
    };
    std::fs::write(&args[1], text).unwrap();
}
