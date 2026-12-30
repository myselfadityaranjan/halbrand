//! How often is the check right, and how many tasks does it need?
//!
//! `cargo run --release -p halbrand-check --example calibrate -- OUT.json [TRIALS.json]`
//!
//! Asks for verdicts on made-up agents whose differences are known and, if a study is given as
//! trials, on random samples of its tasks:
//!
//! - `real`: the runs as they are.
//! - `harness shuffled`: for each task, a coin decides whether the two harnesses swap names for
//!   both agents. The agents still differ, but no longer by harness.
//! - `agents shuffled`: the same with the two agents, so nothing tells them apart any more.

#[path = "../tests/made_up/mod.rs"]
mod made_up;

use std::collections::{BTreeMap, BTreeSet};

use halbrand_check::{check, Comparison, Effort, Estimate, Run, Study, Trials, Verdict};
use made_up::*;
use rayon::prelude::*;
use serde::Serialize;

const SIZES: [usize; 6] = [10, 20, 30, 50, 100, 300];
const STUDIES: u64 = 200;
/// The largest studies take the longest and vary the least.
const LARGE_STUDIES: u64 = 80;
const SAMPLES: u64 = 40;

/// case -> tasks -> what the check said
type Table = BTreeMap<String, BTreeMap<usize, Found>>;

#[derive(Debug, Serialize)]
struct Found {
    verdicts: BTreeMap<String, usize>,
    /// How often the 95% interval of the drop holds the mean drop of all these studies, at the
    /// number of steps where it does so least often.
    #[serde(skip_serializing_if = "Option::is_none")]
    coverage: Option<f64>,
}

fn made_up_cases() -> Vec<(&'static str, Vec<Cell>)> {
    let shifted = [plus(READS, SHIFT), plus(EDITS, SHIFT)];
    let from_step_20 = |mut cells: Vec<Cell>| {
        cells.iter_mut().for_each(|cell| cell.early = NONE);
        cells
    };
    let half = [READS.map(|x| x / 2.0), EDITS.map(|x| x / 2.0)];
    vec![
        ("alike", two_by_two([NONE, NONE], [NONE, NONE])),
        (
            "alike, harness shifts both",
            two_by_two([NONE, NONE], [SHIFT, SHIFT]),
        ),
        (
            "same difference",
            two_by_two([READS, EDITS], [READS, EDITS]),
        ),
        (
            "same difference, harness shifts both",
            two_by_two([READS, EDITS], shifted),
        ),
        (
            "same difference, from step 20",
            from_step_20(two_by_two([READS, EDITS], [READS, EDITS])),
        ),
        ("half the difference", two_by_two([READS, EDITS], half)),
        (
            "difference in one harness",
            two_by_two([READS, EDITS], [NONE, NONE]),
        ),
        (
            "reversed difference",
            two_by_two([READS, EDITS], [EDITS, READS]),
        ),
        (
            "reversed difference, from step 20",
            from_step_20(two_by_two([READS, EDITS], [EDITS, READS])),
        ),
    ]
}

/// Tasks that both agents ran in both harnesses, with their four runs.
fn matched<'a>(study: &'a Study, pair: [&str; 2]) -> Vec<Vec<&'a Run>> {
    let mut tasks: BTreeMap<&str, Vec<&Run>> = BTreeMap::new();
    let ours = |r: &&Run| pair.contains(&r.agent.as_str()) && r.completed && r.acted();
    for run in study.runs.iter().filter(ours) {
        tasks.entry(&run.task).or_default().push(run);
    }
    let cells = |runs: &Vec<&Run>| {
        let cells: BTreeSet<_> = runs.iter().map(|r| (&r.agent, &r.harness)).collect();
        cells.len() == 4
    };
    tasks.into_values().filter(cells).collect()
}

fn sample(study: &Study, pair: [&str; 2], case: &str, size: usize, seed: u64) -> Study {
    let mut tasks = matched(study, pair);
    let harnesses: BTreeSet<&str> = tasks[0].iter().map(|r| r.harness.as_str()).collect();
    let harnesses: Vec<&str> = harnesses.into_iter().collect();
    let other = |of: &[&str], name: &str| of[usize::from(of[0] == name)].to_string();
    let mut dice = Dice::new(seed);
    let mut runs = Vec::new();
    for _ in 0..size {
        let task = tasks.swap_remove((dice.roll() * tasks.len() as f64) as usize);
        let swap = dice.roll() < 0.5;
        for run in task {
            let mut run = run.clone();
            run.harness_version = None;
            match case {
                "harness shuffled" if swap => run.harness = other(&harnesses, &run.harness),
                "agents shuffled" if swap => run.agent = other(&pair, &run.agent),
                _ => {}
            }
            runs.push(run);
        }
    }
    Study {
        agents: pair.map(String::from).to_vec(),
        measures: study.measures.clone(),
        unit: study.unit.clone(),
        runs,
        tasks_held_back: 0,
        seed,
    }
}

fn ask(studies: impl IndexedParallelIterator<Item = Study>, same_truth: bool) -> Found {
    let ask = |study| {
        check(study, Effort::default())
            .unwrap()
            .comparisons
            .remove(0)
    };
    let found: Vec<Comparison> = studies.map(ask).collect();
    let mut verdicts = BTreeMap::new();
    for comparison in &found {
        let name = serde_json::to_value(comparison.verdict).unwrap();
        *verdicts.entry(name.as_str().unwrap().into()).or_default() += 1;
    }
    let n = found.len() as f64;
    let coverage = |step: usize| {
        let drops: Vec<Estimate> = found.iter().map(|c| c.steps[step].drop).collect();
        let truth = drops.iter().map(|d| d.value).sum::<f64>() / n;
        let holds = drops.iter().filter(|d| d.low <= truth && truth <= d.high);
        holds.count() as f64 / n
    };
    let steps = 0..found[0].steps.len();
    let coverage = steps.map(coverage).reduce(f64::min);
    Found {
        verdicts,
        coverage: coverage.filter(|_| same_truth),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut table = Table::new();
    for (name, cells) in made_up_cases() {
        for size in SIZES {
            let last = if size < 300 { STUDIES } else { LARGE_STUDIES };
            let studies = (1..=last).into_par_iter().collect::<Vec<_>>();
            let studies = studies
                .into_par_iter()
                .map(|seed| study(size, &cells, seed));
            let found = ask(studies, true);
            println!("{name:40}{size:4} tasks {found:?}");
            table
                .entry(format!("made up: {name}"))
                .or_default()
                .insert(size, found);
        }
    }

    // Eight agents that act alike in three harnesses make 84 comparisons, and 336 tests.
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let cells: Vec<Cell> = names
        .iter()
        .flat_map(|agent| ["X", "Y", "Z"].map(|harness| cell(agent, harness, NONE)))
        .collect();
    let seeds: Vec<u64> = (1..=LARGE_STUDIES).collect();
    let alarms = seeds.into_par_iter().filter(|seed| {
        let report = check(study(30, &cells, *seed), Effort::default()).unwrap();
        let verdicts = report.comparisons.iter().map(|c| c.verdict);
        verdicts.into_iter().any(|v| v == Verdict::DependsOnHarness)
    });
    let alarms = alarms.count();
    println!("84 comparisons, 30 tasks: {alarms} of {LARGE_STUDIES} studies raise a false alarm");
    let quiet = LARGE_STUDIES as usize - alarms;
    let found = Found {
        verdicts: [("any_alarm".into(), alarms), ("none".into(), quiet)].into(),
        coverage: None,
    };
    let name = "made up: 8 agents alike in 3 harnesses, 84 comparisons";
    table.entry(name.into()).or_default().insert(30, found);

    if let Some(path) = args.get(1) {
        let trials: Trials = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let whole = trials.measure().unwrap();
        let agents: Vec<&str> = whole.agents.iter().map(String::as_str).collect();
        let pairs: Vec<[&str; 2]> = agents
            .iter()
            .enumerate()
            .flat_map(|(i, a)| agents[i + 1..].iter().map(|b| [*a, *b]))
            .filter(|pair| matched(&whole, *pair).len() >= SIZES[SIZES.len() - 1])
            .collect();
        println!("{} pairs of real agents", pairs.len());
        for case in ["real", "harness shuffled", "agents shuffled"] {
            for size in SIZES {
                let jobs: Vec<([&str; 2], u64)> = pairs
                    .iter()
                    .flat_map(|pair| (1..=SAMPLES).map(|seed| (*pair, seed)))
                    .collect();
                let studies = jobs
                    .into_par_iter()
                    .map(|(p, seed)| sample(&whole, p, case, size, seed));
                let found = ask(studies, false);
                println!("{case:40}{size:4} tasks {found:?}");
                table
                    .entry(format!("real traces: {case}"))
                    .or_default()
                    .insert(size, found);
            }
        }
    }
    let text = serde_json::to_string_pretty(&table).unwrap();
    std::fs::write(&args[0], text + "\n").unwrap();
}
