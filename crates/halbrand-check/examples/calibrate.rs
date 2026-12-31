//! How often is the check right, and how many tasks does it need?
//!
//! `cargo run --release -p halbrand-check --example calibrate -- OUT.json [TRIALS.json]`
//!
//! Every answer is stored at once in OUT.json, and answers that are already there are not asked
//! for again. So this can be stopped at any time and goes on where it was.
//!
//! Asks for verdicts on made-up agents whose differences are known. Some of their tasks are
//! related: in each group, the agents have habits that no other group shows. `named` says that the
//! study names these groups. In others, one harness is updated during the study, once or 14 times,
//! and the difference between the agents stays, is lost or turns around in the end. In one kind,
//! only the version of the harnesses decides how an agent acts. In others, some or most runs go on
//! after the last cutoff. In the last ones, only the scores of the runs are known.
//!
//! If a study is given as trials, it also asks about random samples of its tasks:
//!
//! - `real`: the runs as they are.
//! - `harness shuffled`: for each task, a coin decides whether the two harnesses swap names for
//!   both agents. The agents still differ, but no longer by harness.
//! - `agents shuffled`: the same with the two agents, so nothing tells them apart any more.
//!
//! `cargo run --release -p halbrand-check --example calibrate -- needed OUT.json` asks how good the
//! number of tasks is that a report asks for if it cannot tell.

#[path = "../tests/made_up/mod.rs"]
mod made_up;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use halbrand_check::{check, Comparison, Effort, Estimate, Report, Run, Study, Trials, Verdict};
use made_up::*;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

const SIZES: [usize; 6] = [10, 20, 30, 50, 100, 300];
const STUDIES: u64 = 200;
/// The largest studies take the longest and vary the least.
const LARGE_STUDIES: u64 = 80;
const SAMPLES: u64 = 40;
/// Scores alone take little time.
const SCORE_STUDIES: u64 = 20_000;
/// How much the habits of an agent differ between groups of related tasks.
const OWN_HABITS: f64 = 0.3;

/// case -> tasks -> what the check said
type Table = BTreeMap<String, BTreeMap<usize, Found>>;

#[derive(Debug, Serialize, Deserialize)]
struct Found {
    verdicts: BTreeMap<String, usize>,
    /// How often the 95% interval of the drop holds the mean drop of all these studies, at the
    /// number of steps where it does so least often.
    #[serde(skip_serializing_if = "Option::is_none")]
    coverage: Option<f64>,
}

/// What became of studies that could not tell, once they had as many tasks as the report asked for.
#[derive(Debug, Serialize)]
struct Needed {
    case: &'static str,
    tasks: usize,
    /// How much of what sets the agents apart is lost in the other harness, at the number of steps
    /// where it is most, over all of the new studies.
    drop: f64,
    /// Studies that could not tell, of all of them.
    unclear: usize,
    studies: u64,
    /// The number of tasks that a tenth, half, and nine tenths of them stay below.
    asked: [usize; 3],
    /// What new studies with that many tasks said.
    verdicts: BTreeMap<String, usize>,
}

/// The answers so far, in a file.
struct Answers {
    path: PathBuf,
    table: Table,
}

impl Answers {
    fn open(path: PathBuf) -> Self {
        let table = match std::fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).unwrap(),
            Err(_) => Table::new(),
        };
        Self { path, table }
    }

    fn add(&mut self, case: &str, tasks: usize, ask: impl FnOnce() -> Found) {
        let sizes = self.table.entry(case.to_owned()).or_default();
        if sizes.contains_key(&tasks) {
            return;
        }
        let found = ask();
        println!("{case:60}{tasks:4} tasks {found:?}");
        sizes.insert(tasks, found);
        let text = serde_json::to_string_pretty(&self.table).unwrap();
        std::fs::write(&self.path, text + "\n").unwrap();
    }
}

/// How many tasks each group has. The last one is as uneven as the projects in SWE-bench Verified.
fn groups() -> [(&'static str, Vec<usize>); 4] {
    let uneven = vec![46, 15, 9, 7, 6, 4, 4, 4, 2, 2, 1, 1];
    [
        ("12 groups", vec![5; 12]),
        ("30 groups", vec![5; 30]),
        ("60 groups", vec![5; 60]),
        ("12 uneven groups", uneven),
    ]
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
        tasks_in_groups: None,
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
        verdicts: count(found.iter().map(|comparison| comparison.verdict)),
        coverage: coverage.filter(|_| same_truth),
    }
}

fn count<T: Serialize>(answers: impl Iterator<Item = T>) -> BTreeMap<String, usize> {
    let mut verdicts = BTreeMap::new();
    for answer in answers {
        let name = serde_json::to_value(answer).unwrap();
        *verdicts.entry(name.as_str().unwrap().into()).or_default() += 1;
    }
    verdicts
}

fn needed(case: &'static str, cells: &[Cell]) -> Needed {
    let (tasks, studies) = (50, LARGE_STUDIES);
    let ask = |tasks, seed| {
        let report = check(study(tasks, cells, seed), Effort::default());
        report.unwrap().comparisons.remove(0)
    };
    let asked = seeds(studies).filter_map(|seed| Some((seed, ask(tasks, seed).tasks_needed?)));
    let asked: Vec<(u64, usize)> = asked.collect();
    let again = asked.par_iter();
    let found: Vec<Comparison> = again.map(|(seed, n)| ask(*n, seed + studies)).collect();
    let steps = 0..CUTOFFS.len();
    let drop = |step: usize| found.iter().map(|c| c.steps[step].drop.value).sum::<f64>();
    let drop = steps.map(drop).fold(f64::MIN, f64::max) / found.len() as f64;
    let mut sizes: Vec<usize> = asked.into_iter().map(|(_, n)| n).collect();
    sizes.sort_unstable();
    let found = Needed {
        case,
        tasks,
        drop: (1000.0 * drop).round() / 1000.0,
        unclear: sizes.len(),
        studies,
        asked: [1, 5, 9].map(|tenths| sizes[(sizes.len() - 1) * tenths / 10]),
        verdicts: count(found.iter().map(|comparison| comparison.verdict)),
    };
    println!("{found:?}");
    found
}

/// The agents differ in the same way in both harnesses, and in the second one also by this much in how
/// often they test and search.
fn more_in_one_harness(apart: f64) -> Vec<Cell> {
    let mut second = [READS, EDITS];
    for (habits, more) in second.iter_mut().zip([apart, -apart]) {
        habits[4] += more;
        habits[1] -= more;
    }
    two_by_two([READS, EDITS], second)
}

fn all_needed() -> Vec<Needed> {
    let shown = ["alike", "same difference", "difference in one harness"];
    let mut cases = made_up_cases();
    cases.retain(|(name, _)| shown.contains(name));
    cases.push(("a little more in one harness", more_in_one_harness(0.3)));
    cases.push(("more in one harness", more_in_one_harness(0.5)));
    let found = cases.into_iter();
    found.map(|(name, cells)| needed(name, &cells)).collect()
}

fn made_up(answers: &mut Answers) {
    let cases = made_up_cases();
    for (name, cells) in &cases {
        for size in SIZES {
            let last = if size < 300 { STUDIES } else { LARGE_STUDIES };
            answers.add(&format!("made up: {name}"), size, || {
                ask(seeds(last).map(|seed| study(size, cells, seed)), true)
            });
        }
    }
    let shown = [
        "alike",
        "same difference",
        "difference in one harness",
        "reversed difference",
    ];
    for (name, cells) in cases.iter().filter(|(name, _)| shown.contains(name)) {
        for (which, sizes) in groups() {
            for named in [true, false] {
                let what = if named { "named" } else { "not named" };
                let tasks = sizes.iter().sum();
                answers.add(&format!("related, {which} {what}: {name}"), tasks, || {
                    let studies = seeds(STUDIES).map(|seed| {
                        let mut study = study_in_groups(&sizes, cells, OWN_HABITS, seed);
                        if !named {
                            study
                                .runs
                                .iter_mut()
                                .for_each(|r| r.group.clone_from(&r.task));
                        }
                        study
                    });
                    ask(studies, true)
                });
            }
        }
    }
}

/// Studies in which the version of a harness is not always the same. The answer of the whole report
/// counts, because each version can have a row of its own.
fn versions(answers: &mut Answers) {
    let (usual, none) = ([READS, EDITS], [NONE, NONE]);
    // What the agents do in the first and in the last tasks of this harness, and in the other one.
    let changes = [
        ("the difference stays", [usual, usual], usual),
        ("the difference is lost", [usual, none], usual),
        (
            "the difference turns around",
            [usual, [EDITS, READS]],
            usual,
        ),
        ("difference in one harness", [usual, usual], none),
    ];
    let updates = [("updated", 1, 10), ("updated", 1, 25), ("updated", 1, 50)];
    let often = [
        ("updated 14 times, changed", 14, 20),
        ("updated 14 times, changed", 14, 40),
    ];
    for (change, [first, last], other) in changes {
        for (what, updates, share) in updates.into_iter().chain(often) {
            let (before, after) = (two_by_two(first, other), two_by_two(last, other));
            let name = format!("{what} for {share}% of the tasks: {change}");
            add_reports(answers, &name, |tasks, seed| {
                let late = tasks * share / 100;
                let mut study = study_with_update(tasks, late, &before, &after, seed);
                if updates > 1 {
                    name_versions(&mut study, |run, task| match run.harness.as_str() {
                        "X" => task * (updates + 1) / tasks,
                        _ => 1,
                    });
                }
                study
            });
        }
    }
    // A runs in version 1 and B in version 2, except for the last tasks. Both do what is usual there.
    let name = "only the version matters, and differs for 91% of the tasks";
    add_reports(answers, name, |tasks, seed| {
        let late = tasks * 9 / 100;
        let (first, second) = (ONLY_READS, ONLY_EDITS);
        let before = two_by_two([first, second], [first, second]);
        let after = two_by_two([first; 2], [first; 2]);
        let mut study = study_with_update(tasks, late, &before, &after, seed);
        name_versions(&mut study, |run, task| {
            1 + usize::from(run.agent == "B" && task < tasks - late)
        });
        study
    });
}

/// Says for each run in which version it ran, from the number of its task.
fn name_versions(study: &mut Study, version: impl Fn(&Run, usize) -> usize) {
    for run in &mut study.runs {
        let task = run.task[1..].parse().unwrap();
        run.harness_version = Some(version(run, task).to_string());
    }
}

fn add_reports(answers: &mut Answers, name: &str, study: impl Fn(usize, u64) -> Study + Sync) {
    for tasks in [100, 300] {
        answers.add(name, tasks, || {
            let last = if tasks < 300 { STUDIES } else { LARGE_STUDIES };
            found_in_reports(last, |seed| study(tasks, seed), |report| report.answer())
        });
    }
}

fn found_in_reports<T: Serialize + Send>(
    last: u64,
    study: impl Fn(u64) -> Study + Sync,
    answer: impl Fn(Report) -> T + Sync,
) -> Found {
    let ask = |seed| answer(check(study(seed), Effort::default()).unwrap());
    let found: Vec<T> = seeds(last).map(ask).collect();
    Found {
        verdicts: count(found.into_iter()),
        coverage: None,
    }
}

/// Most runs go on after the last cutoff, at 40 steps. Half of the runs have more steps than these
/// numbers, for A and B in X and then in Y.
fn long_runs(answers: &mut Answers) {
    let lengths = [
        ("equally long", [[60.0, 60.0], [60.0, 60.0]]),
        ("one agent longer", [[60.0, 120.0], [60.0, 120.0]]),
        (
            "one agent longer in one harness",
            [[60.0, 120.0], [60.0, 60.0]],
        ),
        (
            "in each harness another agent longer",
            [[60.0, 120.0], [120.0, 60.0]],
        ),
    ];
    for (name, habits) in [("alike", [NONE; 2]), ("same difference", [READS, EDITS])] {
        let cells = two_by_two(habits, habits);
        for (which, steps) in lengths {
            for (tasks, last) in [(100, STUDIES), (300, LARGE_STUDIES)] {
                answers.add(&format!("long runs, {which}: {name}"), tasks, || {
                    let median = |cell: &Cell| {
                        steps[usize::from(cell.harness == "Y")][usize::from(cell.agent == "B")]
                    };
                    let study = |seed| study_with_lengths(tasks, &cells, seed, median);
                    ask(seeds(last).map(study), true)
                });
            }
        }
    }
}

/// Agents that act alike. All runs end at the last cutoff, except for a part of those of B in X and
/// of A in Y.
fn some_long_runs(answers: &mut Answers) {
    let cells = two_by_two([NONE; 2], [NONE; 2]);
    for percent in [10, 20, 30] {
        let name = format!("long runs, {percent}% of another agent's in each harness: alike");
        for (tasks, last) in [(100, STUDIES), (300, LARGE_STUDIES)] {
            answers.add(&name, tasks, || {
                let study = |seed| {
                    let dice = RefCell::new(Dice::new(seed + 1000));
                    study_where(tasks, &cells, seed, |cell, actions| {
                        let mut dice = dice.borrow_mut();
                        let may_go_on = (cell.agent == "B") == (cell.harness == "X");
                        let goes_on = may_go_on && 100.0 * dice.roll() < f64::from(percent);
                        let steps = if goes_on { 200 } else { 40 };
                        actions.resize_with(steps, || dice.usual_action(cell.late));
                    })
                };
                ask(seeds(last).map(study), true)
            });
        }
    }
}

/// A study without actions. `score` says how well an agent did in a harness, or none if the run
/// failed.
fn study_of_scores(
    [agents, harnesses, tasks]: [usize; 3],
    seed: u64,
    score: impl Fn(&mut Dice, usize, usize) -> Option<f64>,
) -> Study {
    let mut dice = Dice::new(seed);
    let mut runs = Vec::new();
    for task in 0..tasks {
        for (agent, harness) in (0..agents).flat_map(|a| (0..harnesses).map(move |h| (a, h))) {
            let score = score(&mut dice, agent, harness);
            runs.push(Run {
                agent: agent.to_string(),
                harness: harness.to_string(),
                task: task.to_string(),
                group: task.to_string(),
                completed: score.is_some(),
                score,
                ..Run::default()
            });
        }
    }
    Study {
        agents: (0..agents).map(|agent| agent.to_string()).collect(),
        measures: Vec::new(),
        unit: "steps".into(),
        runs,
        tasks_held_back: 0,
        tasks_in_groups: None,
        seed,
    }
}

/// Whether a run solved its task, if this is the chance of it.
fn solved(dice: &mut Dice, chance: f64) -> Option<f64> {
    Some(f64::from(u8::from(dice.roll() < chance)))
}

/// Every agent solves every task with a coin toss, so each YES is wrong.
fn scores_by_chance(answers: &mut Answers) {
    let kinds = [
        (2, 2),
        (5, 2),
        (8, 2),
        (10, 2),
        (3, 3),
        (4, 3),
        (3, 4),
        (4, 4),
        (6, 4),
    ];
    for (agents, harnesses) in kinds {
        let name = format!("scores by chance: {agents} agents in {harnesses} harnesses");
        for tasks in [10, 12, 13, 14, 15, 16, 17, 18, 20, 25, 30, 50] {
            answers.add(&name, tasks, || {
                let size = [agents, harnesses, tasks];
                let study = |seed| study_of_scores(size, seed, |dice, _, _| solved(dice, 0.5));
                found_in_reports(SCORE_STUDIES, study, |report| report.answer())
            });
        }
    }
}

/// Two agents solve 65% of the tasks. In one harness, the first of them may solve only 35%, and a
/// part of its runs that do not solve their task fail and have no score.
fn scores_with_failed_runs(answers: &mut Answers) {
    for (gap, chance) in [("the gap stays", 0.65), ("the gap changes", 0.35)] {
        for percent in [0, 5, 20, 70] {
            let name = format!("scores, {percent}% of the unsolved runs in one cell fail: {gap}");
            for tasks in [100, 300, 1000] {
                answers.add(&name, tasks, || {
                    let score = |dice: &mut Dice, agent, harness| match (agent, harness) {
                        (0, 0) => solved(dice, chance).filter(|score| {
                            *score > 0.0 || 100.0 * dice.roll() >= f64::from(percent)
                        }),
                        _ => solved(dice, 0.65),
                    };
                    let study = |seed| study_of_scores([2, 2, tasks], seed, score);
                    found_in_reports(SCORE_STUDIES, study, |mut report| {
                        report.scores.remove(0).verdict
                    })
                });
            }
        }
    }
}

/// Eight agents that act alike in three harnesses make 84 comparisons, and 336 tests.
fn many_comparisons(answers: &mut Answers) {
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let cells: Vec<Cell> = names
        .iter()
        .flat_map(|agent| ["X", "Y", "Z"].map(|harness| cell(agent, harness, NONE)))
        .collect();
    let name = "made up: 8 agents alike in 3 harnesses, 84 comparisons";
    answers.add(name, 30, || {
        let alarms = seeds(LARGE_STUDIES).filter(|seed| {
            let report = check(study(30, &cells, *seed), Effort::default()).unwrap();
            let mut verdicts = report.comparisons.iter().map(|c| c.verdict);
            verdicts.any(|v| v == Verdict::DependsOnHarness)
        });
        let alarms = alarms.count();
        let quiet = LARGE_STUDIES as usize - alarms;
        Found {
            verdicts: [("any_alarm".into(), alarms), ("none".into(), quiet)].into(),
            coverage: None,
        }
    });
}

fn real_traces(answers: &mut Answers, trials: Trials) {
    let whole = trials.measure().unwrap();
    let agents: Vec<&str> = whole.agents.iter().map(String::as_str).collect();
    let pairs: Vec<[&str; 2]> = agents
        .iter()
        .enumerate()
        .flat_map(|(i, a)| agents[i + 1..].iter().map(|b| [*a, *b]))
        .filter(|pair| matched(&whole, *pair).len() >= SIZES[SIZES.len() - 1])
        .collect();
    println!("{} pairs of real agents", pairs.len());
    let jobs = pairs.iter();
    let jobs = jobs.flat_map(|pair| (1..=SAMPLES).map(|seed| (*pair, seed)));
    let jobs: Vec<([&str; 2], u64)> = jobs.collect();
    for case in ["real", "harness shuffled", "agents shuffled"] {
        for size in SIZES {
            answers.add(&format!("real traces: {case}"), size, || {
                let jobs = jobs.par_iter();
                let studies = jobs.map(|(pair, seed)| sample(&whole, *pair, case, size, *seed));
                ask(studies, false)
            });
        }
    }
}

fn seeds(last: u64) -> impl IndexedParallelIterator<Item = u64> {
    (1..=last).collect::<Vec<_>>().into_par_iter()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args[0] == "needed" {
        let text = serde_json::to_string_pretty(&all_needed()).unwrap();
        return std::fs::write(&args[1], text + "\n").unwrap();
    }
    let mut answers = Answers::open(PathBuf::from(&args[0]));
    scores_by_chance(&mut answers);
    scores_with_failed_runs(&mut answers);
    made_up(&mut answers);
    many_comparisons(&mut answers);
    versions(&mut answers);
    long_runs(&mut answers);
    some_long_runs(&mut answers);
    if let Some(path) = args.get(1) {
        let trials = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        real_traces(&mut answers, trials);
    }
}
