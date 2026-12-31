//! How often is a comparison of two versions wrong, and how often does it find a real change?
//!
//! `cargo run --release -p halbrand-check --example calibrate_versions -- results OUT.json`
//! and the same with `scores`, `related`, `harness`, `needed`, `behaviour` and `strength`, or with
//! `real OUT.json TRIALS.json` for trials that were run by several agents and have scores. Each takes
//! a few minutes.

#[path = "../tests/made_up/mod.rs"]
mod made_up;

use std::collections::BTreeMap;

use halbrand_check::diff::{compare, Answer, BehaviourVerdict, Comparison, Verdict, Versions};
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
    runs: String,
    solved: String,
    /// Percent of all tasks.
    change: f64,
    margin: f64,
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
    scores: String,
    change: f64,
    tasks: usize,
    studies: u64,
    worse: f64,
    better: f64,
    no_worse: f64,
    coverage: f64,
}

/// What is said about groups of related tasks if nothing changed on average.
#[derive(Serialize)]
struct Related {
    /// How many tasks each group has.
    groups: Vec<usize>,
    /// Percent of all tasks, by which each group moves one way or the other.
    apart: f64,
    /// Whether the study names the groups.
    named: bool,
    studies: u64,
    worse: f64,
    better: f64,
    no_worse: f64,
}

/// What is said if only the harness changed, while both versions of the agent were running.
#[derive(Serialize)]
struct Upgraded {
    /// The share of runs in the new harness, by the old and the new version.
    upgraded: [f64; 2],
    repeats: usize,
    tasks: usize,
    studies: u64,
    /// Percent of all studies. In the others, some runs could be compared.
    refused: f64,
    worse: f64,
    better: f64,
    no_worse: f64,
}

/// How good the numbers of tasks are that a report asks for if it cannot tell.
#[derive(Serialize)]
struct Needed {
    /// How often the versions ran, and what their results are.
    study: String,
    change: f64,
    tasks: usize,
    /// Studies that could not tell.
    unclear: usize,
    /// To tell a loss of the margin from no loss.
    margin: Asked,
    /// To show a change as large as the one that was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    this_change: Option<Asked>,
}

#[derive(Serialize)]
struct Asked {
    /// How many of these studies ask for it, in percent.
    asked: f64,
    /// The number of tasks that a tenth, half, and nine tenths of them stay below.
    tasks: [usize; 3],
    /// How often a new study with that many tasks has the answer, in percent.
    settled: f64,
}

#[derive(Serialize)]
struct Behaviour {
    habits: &'static str,
    runs: &'static str,
    /// By the old and the new version.
    repeats: [usize; 2],
    tasks: usize,
    groups: usize,
    studies: u64,
    different: f64,
    /// Only for studies that learn.
    #[serde(skip_serializing_if = "Option::is_none")]
    alike: Option<f64>,
    cost: f64,
}

fn percent(found: &[Comparison], is: impl Fn(&Comparison) -> bool) -> f64 {
    rounded_share(found.iter().filter(|c| is(c)).count(), found.len())
}

fn rounded_share(some: usize, all: usize) -> f64 {
    (1000.0 * some as f64 / all as f64).round() / 10.0
}

fn ask(studies: u64, effort: Effort, study: impl Fn(u64) -> Versions + Sync) -> Vec<Comparison> {
    let ask = |seed| compare(study(seed), effort).unwrap().comparison.unwrap();
    (1..=studies).into_par_iter().map(ask).collect()
}

fn results(design: Design, success: Success, truth: [f64; 2], tasks: usize) -> Results {
    let mean = mean(design, success);
    let study = |seed| scored(tasks, design, success, mean, truth[0], seed);
    results_of([design.name, success.name], truth, tasks, study)
}

fn results_of(
    [runs, solved]: [&str; 2],
    [change, margin]: [f64; 2],
    tasks: usize,
    study: impl Fn(u64) -> Versions + Sync,
) -> Results {
    let studies = if tasks < 1000 { STUDIES } else { LONG_STUDIES };
    let found = ask(studies, Effort::default(), |seed| Versions {
        margin,
        ..study(seed)
    });
    let answer = |is: Answer| percent(&found, |c| c.results.verdict.answer() == is);
    Results {
        runs: runs.into(),
        solved: solved.into(),
        change: 100.0 * change,
        margin: 100.0 * margin,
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

fn graded_scores(
    name: &str,
    change: f64,
    tasks: usize,
    study: impl Fn(u64) -> Versions + Sync,
) -> Graded {
    let found = ask(STUDIES, Effort::default(), study);
    let answer = |is: Answer| percent(&found, |c| c.results.verdict.answer() == is);
    Graded {
        scores: name.into(),
        change,
        tasks,
        studies: STUDIES,
        worse: answer(Answer::Worse),
        better: answer(Answer::Better),
        no_worse: answer(Answer::NoWorse),
        coverage: coverage(&found, change),
    }
}

fn upgraded(upgraded: [f64; 2], repeats: usize, tasks: usize) -> Upgraded {
    let ask = |seed| {
        let versions = harness_mix(tasks, repeats, upgraded, seed);
        let report = compare(versions, Effort::default()).unwrap();
        (report.comparison.is_err(), report.answer())
    };
    let found: Vec<(bool, Answer)> = (1..=LONG_STUDIES).into_par_iter().map(ask).collect();
    let share = |is: &dyn Fn(&(bool, Answer)) -> bool| {
        rounded_share(found.iter().filter(|f| is(f)).count(), found.len())
    };
    let answer = |is: Answer| share(&|(_, answer)| *answer == is);
    Upgraded {
        upgraded,
        repeats,
        tasks,
        studies: LONG_STUDIES,
        refused: share(&|(refused, _)| *refused),
        worse: answer(Answer::Worse),
        better: answer(Answer::Better),
        no_worse: answer(Answer::NoWorse),
    }
}

/// `study` makes one with that many tasks from a seed.
fn needed(
    name: String,
    change: f64,
    tasks: usize,
    study: impl Fn(usize, u64) -> Versions + Sync,
) -> Option<Needed> {
    let study = |tasks, seed| {
        let report = compare(study(tasks, seed), Effort::default()).unwrap();
        report.comparison.unwrap().results
    };
    let first = (1..=LONG_STUDIES).into_par_iter().filter_map(|seed| {
        let found = study(tasks, seed);
        let for_margin = found.tasks_needed?;
        let verdict = study(for_margin, seed + LONG_STUDIES).verdict;
        let for_margin = (for_margin, verdict.answer() != Answer::CannotTell);
        let for_this = found.tasks_for_this_change.map(|tasks| {
            let shown = match found.change.value < 0.0 {
                true => Verdict::Worse,
                false => Verdict::Better,
            };
            (
                tasks,
                study(tasks, seed + 2 * LONG_STUDIES).verdict == shown,
            )
        });
        Some((for_margin, for_this))
    });
    let (for_margin, for_this): (Vec<_>, Vec<_>) = first.collect();
    let unclear = for_margin.len();
    let asked = |mut asked: Vec<(usize, bool)>| {
        asked.sort_unstable();
        let settled = asked.iter().filter(|(_, settled)| *settled).count();
        let at = |tenths: usize| asked[(asked.len() - 1) * tenths / 10].0;
        // A tenth of a few studies says nothing.
        (asked.len() >= 50).then(|| Asked {
            asked: rounded_share(asked.len(), unclear),
            tasks: [at(1), at(5), at(9)],
            settled: rounded_share(settled, asked.len()),
        })
    };
    Some(Needed {
        study: name,
        change,
        tasks,
        unclear,
        margin: asked(for_margin)?,
        this_change: asked(for_this.into_iter().flatten().collect()),
    })
}

fn behaviour(
    name: &'static str,
    change: Habits,
    repeats: Repeats,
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
        runs: repeats.name,
        repeats: repeats.runs,
        tasks,
        groups: tasks.div_ceil(repeats.related),
        studies,
        different: says(BehaviourVerdict::Different),
        alike: learn.then(|| says(BehaviourVerdict::Alike)),
        cost: percent(&found, |c| c.cost.unwrap().real),
    }
}

const fn repeated(name: &'static str, runs: [usize; 2]) -> Design {
    Design {
        name,
        runs,
        ..ONE_RUN
    }
}

const TWO_AND_ONE: Design = repeated("two old runs, one new", [2, 1]);
const TWO_RUNS: Design = repeated("two runs", [2, 2]);
const THREE_RUNS: Design = repeated("three runs", [3, 3]);
const FIVE_AND_ONE: Design = repeated("five old runs, one new", [5, 1]);

/// A few large groups of tasks next to single ones, and how many tasks that makes.
fn uneven_studies(runs: usize, noise: Option<f64>) -> Vec<(String, usize, Uneven)> {
    let mut found = Vec::new();
    for (large, single) in [([1, 40], 80), ([2, 30], 80), ([3, 25], 60), ([4, 50], 200)] {
        for apart in [0.1, 0.2] {
            let study = Uneven {
                large,
                single,
                apart,
                runs,
                noise,
            };
            let [groups, size] = large;
            let name = format!("{groups} x {size} related tasks and {single} single ones");
            found.push((name, groups * size + single, study));
        }
    }
    found
}

fn all_results() -> Vec<Results> {
    let designs = [
        ONE_RUN,
        TWO_AND_ONE,
        TWO_RUNS,
        THREE_RUNS,
        FIVE_AND_ONE,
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
        for success in [RARE, HALF, SURE, COMMON, NEARLY_ALL, FLAKY] {
            let few: &[f64] = match success == COMMON {
                true => &[0.0, -0.05, -0.1, -0.2],
                false => &[0.0, -0.05],
            };
            for change in few {
                let study = |tasks| results(design, success, [*change, 0.05], tasks);
                found.extend(SIZES.map(study));
            }
        }
        println!("{} done", design.name);
    }
    for design in [ONE_RUN, TWO_AND_ONE, TWO_RUNS, THREE_RUNS, FIVE_AND_ONE] {
        for success in [COMMON, NEARLY_ALL, FLAKY] {
            for change in [0.0, -0.01] {
                let study = |tasks| results(design, success, [change, 0.01], tasks);
                found.extend(SIZES.map(study));
            }
        }
    }
    for (name, runs) in [("one run", 1), ("three runs", 3)] {
        for (groups, tasks, study) in uneven_studies(runs, None) {
            let runs = format!("{name}, {groups}");
            let apart = 100.0 * study.apart;
            let solved = format!("6 in 10, and each group {apart} points more or less");
            for change in [0.0, -0.05, -0.2] {
                let study = |seed| uneven(study, change, seed);
                found.push(results_of([&runs, &solved], [change, 0.05], tasks, study));
            }
        }
    }
    found
}

fn related(groups: &[usize], apart: f64, named: bool) -> Related {
    let kind = Uneven {
        large: [0, 0],
        single: 0,
        apart,
        runs: 1,
        noise: None,
    };
    let found = ask(STUDIES, Effort::default(), |seed| {
        let mut study = in_groups(groups, kind, 0.0, seed);
        if !named {
            let runs = study.old.iter_mut().chain(&mut study.new);
            runs.for_each(|run| run.group.clone_from(&run.task));
        }
        study
    });
    let answer = |is: Answer| percent(&found, |c| c.results.verdict.answer() == is);
    Related {
        groups: groups.to_vec(),
        apart: 100.0 * apart,
        named,
        studies: STUDIES,
        worse: answer(Answer::Worse),
        better: answer(Answer::Better),
        no_worse: answer(Answer::NoWorse),
    }
}

fn all_related() -> Vec<Related> {
    let mut found = Vec::new();
    for groups in [
        vec![5; 12],
        vec![5; 30],
        vec![5; 60],
        // As uneven as the projects in SWE-bench Verified, and then those projects themselves.
        vec![46, 15, 9, 7, 6, 4, 4, 4, 2, 2, 1, 1],
        vec![231, 75, 44, 34, 32, 22, 22, 19, 10, 8, 2, 1],
    ] {
        for apart in [0.05, 0.1, 0.2] {
            found.extend([true, false].map(|named| related(&groups, apart, named)));
        }
    }
    found
}

fn all_harness() -> Vec<Upgraded> {
    let shares = [
        [0.0, 0.05],
        [0.0, 1.0],
        [0.02, 0.98],
        [0.1, 0.9],
        [0.3, 0.7],
        [0.3, 0.9],
    ];
    let mut found = Vec::new();
    for share in shares {
        for repeats in [1, 3] {
            found.extend([50, 200, 1000].map(|tasks| upgraded(share, repeats, tasks)));
        }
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
            found.extend(SIZES.map(|tasks| {
                graded_scores(name, change, tasks, |seed| {
                    graded(tasks, scores, change, seed)
                })
            }));
        }
    }
    for (groups, tasks, study) in uneven_studies(1, Some(0.1)) {
        let name = format!("{groups}, and each group {} more or less", study.apart);
        for change in [0.0, -0.05, -0.2] {
            let study = |seed| uneven(study, change, seed);
            found.push(graded_scores(&name, change, tasks, study));
        }
    }
    found
}

fn all_needed() -> Vec<Needed> {
    let mut found = Vec::new();
    let changes = [0.0, -0.05, -0.1, -0.2, -0.4];
    for design in [ONE_RUN, THREE_RUNS] {
        for success in [HALF, COMMON, NEARLY_ALL] {
            let mean = mean(design, success);
            let name = format!("{}, solved {}", design.name, success.name);
            for change in changes {
                let study = |tasks, seed| scored(tasks, design, success, mean, change, seed);
                let ask = |tasks| needed(name.clone(), change, tasks, study);
                found.extend([10, 20, 50, 100].into_iter().filter_map(ask));
            }
        }
    }
    for (name, scores) in [
        ("little noise", Scores::Noisy(0.03)),
        ("much noise", Scores::Noisy(0.3)),
        ("nothing on 5 in 100 tasks", Scores::RareLoss(0.05)),
    ] {
        for change in changes {
            let study = |tasks, seed| graded(tasks, scores, change, seed);
            let ask = |tasks| needed(format!("other scores, {name}"), change, tasks, study);
            found.extend([10, 20, 50, 100].into_iter().filter_map(ask));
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
            found.extend([20, 100, 300].map(|tasks| ask([1, 1].into(), tasks)));
            continue;
        }
        found.extend([10, 20, 50, 100].map(|tasks| ask([1, 1].into(), tasks)));
        if name != "large change" {
            for repeats in [[3, 3], [5, 1], [10, 1]] {
                found.extend([10, 20, 50].map(|tasks| ask(repeats.into(), tasks)));
            }
        }
        if name == "alike" {
            for repeats in [
                Repeats::copies([5, 5]),
                Repeats::copies([5, 1]),
                Repeats::apart_by_task([1, 1]),
                Repeats::apart_by_task([5, 5]),
            ] {
                found.extend([10, 20, 50].map(|tasks| ask(repeats, tasks)));
            }
            let by_group = Repeats::apart_by_group(10);
            found.extend([20, 40, 80, 120, 200].map(|tasks| ask(by_group, tasks)));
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
        "related" => lines(&all_related()),
        "harness" => lines(&all_harness()),
        "needed" => lines(&all_needed()),
        "behaviour" => lines(&all_behaviour(false)),
        "strength" => lines(&all_behaviour(true)),
        "real" => lines(&all_real(&args[2])),
        other => panic!("there is no part named {other}"),
    };
    std::fs::write(&args[1], text).unwrap();
}
