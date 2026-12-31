//! Turns the runs in a folder into the trials of a study.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use halbrand_anor::text::{first_of, listed, wrap, wrap_after, Table};
use halbrand_anor::{is_name, printable, sha256_hex, shortened, StudyConfig};
use serde::{Deserialize, Serialize};

use crate::action::{Action, Known};
use crate::folder::{counted, Found, ImportError, Run};
use crate::layout::Layout;
use crate::spans::{self, SpanCounts};
use crate::tools::ToolUse;
use crate::trace::Outcome;

/// The numbers of steps after which a study looks at a run, unless others are asked for.
pub const CUTOFFS: [i64; 4] = [5, 10, 20, 40];
/// How many files the report names where it can only give examples.
const EXAMPLES: usize = 5;
/// How many planned runs there can be for each run that was found.
const SPARSEST: usize = 20;
/// The share of steps, or of shell commands, above which the report warns that it could not tell
/// what they do.
const UNCLEAR: f64 = 0.1;

/// A study made from a folder of traces.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Import {
    /// The content of `study.toml`.
    pub study_toml: String,
    pub trials: Vec<Trial>,
    pub report: Report,
}

/// One planned run of an agent on a task, whether or not it left a usable trace.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Trial {
    pub trial_id: String,
    /// The task, and which of its repeats this is.
    pub block_id: String,
    pub outsider: bool,
    pub harness: String,
    pub harness_version: Option<String>,
    pub agent: String,
    /// The name of the task, which starts with its group if it has one.
    pub task: String,
    /// The tasks that this one belongs to, such as those of one repository.
    pub group: Option<String>,
    /// Why the run has no usable trace.
    pub failed: Option<Failure>,
    /// What the agent did, as (step number, action) pairs.
    pub actions: Vec<(u32, Action)>,
    /// How the run ended, if the trace says so.
    pub outcome: Option<Outcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    NoTrace,
    UnreadableTrace,
}

/// What an import found. Its text form is what `halbrand import` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub tasks: usize,
    pub runs: Vec<Cell>,
    pub unreadable: Vec<Unreadable>,
    /// Every tool that the agents used, and what it counts as.
    pub tools: Vec<ToolUse>,
    pub ignored_files: usize,
    pub ignored_examples: Vec<String>,
    /// What is good to know, but takes nothing from the study.
    pub notes: Vec<String>,
    /// What could make the study say less, or something else, than it seems to.
    pub warnings: Vec<String>,
}

/// The runs of one agent in one harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub harness: String,
    pub agent: String,
    /// Runs with a usable trace.
    pub traces: usize,
    pub unreadable: usize,
    /// Tasks that others ran but this agent has no trace of here.
    pub missing: usize,
    /// The fewest and the most runs of a task, among the tasks that it ran at all.
    #[serde(default)]
    pub runs_per_task: [usize; 2],
    /// How many runs used each version of the harness, where the version is known.
    pub versions: BTreeMap<String, usize>,
    /// Usable traces that do not say the version.
    #[serde(default)]
    pub unknown_versions: usize,
    /// Usable traces that do not say how their run ended.
    #[serde(default)]
    pub unknown_ends: usize,
    /// Usable traces that hold the same as another file, and an example of two such files.
    #[serde(default)]
    pub copies: usize,
    #[serde(default)]
    pub copy_example: Option<[String; 2]>,
    /// A model that the traces name and that does not look like the agent.
    #[serde(default)]
    pub other_model: Option<String>,
    /// Steps in the study, and how many of them count as `other`.
    pub steps: usize,
    pub other_steps: usize,
    /// Shell commands, and how many of them start a program that Halbrand does not know.
    pub commands: usize,
    pub unclear_commands: usize,
    /// In how many commands each of those programs was started.
    pub unknown_programs: BTreeMap<String, usize>,
    /// What is only known of traces of OpenTelemetry.
    #[serde(default)]
    pub spans: Option<SpanCounts>,
}

/// Traces of one agent in one harness that cannot be used for the same reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unreadable {
    pub harness: String,
    pub agent: String,
    pub reason: String,
    pub traces: usize,
    pub examples: Vec<String>,
}

impl Report {
    /// The warnings, but of those about some of the runs only the ones about chosen runs.
    pub fn warnings_about(&self, is_chosen: impl Fn(&Cell) -> bool) -> Vec<String> {
        let about_runs = warnings_about_runs(&self.runs.iter().collect::<Vec<_>>());
        let Some(general) = self.warnings.strip_suffix(&*about_runs) else {
            // Another version of Halbrand wrote the report, and knew more or less about the runs.
            return self.warnings.clone();
        };
        let chosen: Vec<&Cell> = self.runs.iter().filter(|cell| is_chosen(cell)).collect();
        let chosen = warnings_about_runs(&chosen);
        [general, &chosen].concat()
    }
}

type CellKey<'a> = (&'a str, &'a str);

/// Plans a study in which each agent is expected on every task, under each harness it was used
/// with. A run without a usable trace stays in the study as failed. The first runs of a task by all
/// agents form a block, the second ones another, and so on. Usable runs come first, so that a good
/// run takes the place of an attempt that failed before it. The first runs in two versions of a
/// harness share a block, so that the versions can be compared on the same tasks.
///
/// Agents in `outsiders` are used only to test for unknown agents.
pub fn plan_study(
    found: &Found,
    outsiders: &BTreeSet<String>,
    cutoffs: &[i64],
) -> Result<Import, ImportError> {
    let report = describe(found)?;
    let cells: BTreeSet<CellKey> = found.runs.iter().map(cell_of).collect();
    let agents: BTreeSet<&str> = cells.iter().map(|(_, agent)| *agent).collect();
    let harnesses: BTreeSet<&str> = cells.iter().map(|(harness, _)| *harness).collect();
    refuse_almost_the_same("harnesses", &harnesses)?;
    refuse_almost_the_same("agents", &agents)?;
    let groups = found.runs.iter().filter_map(|run| run.group.as_deref());
    let groups: BTreeSet<&str> = groups.collect();
    refuse_almost_the_same("groups", &groups)?;
    refuse_missing_groups(&found.runs)?;
    if let Some(odd) = agents.iter().find(|name| !is_name(name)) {
        return Err(ImportError::OddAgent {
            name: shortened(odd, 80),
        });
    }
    let missing: Vec<&str> = outsiders
        .iter()
        .map(String::as_str)
        .filter(|agent| !agents.contains(agent))
        .collect();
    if !missing.is_empty() {
        return Err(ImportError::NoOutsider {
            missing: missing.join(", "),
            found: Vec::from_iter(agents).join(", "),
        });
    }
    let candidates: Vec<&str> = agents
        .iter()
        .copied()
        .filter(|agent| !outsiders.contains(*agent))
        .collect();
    if candidates.len() < 2 {
        let found = match candidates.first() {
            Some(only) if outsiders.is_empty() => format!("only {only} was found"),
            Some(only) => format!("only {only} was found besides the outsiders"),
            None => "every agent that was found is an outsider".to_owned(),
        };
        return Err(ImportError::OneAgent { found });
    }

    let by_task = by_task(&found.runs);
    if cells.len() * by_task.len() > SPARSEST * found.runs.len() {
        return Err(ImportError::TooSparse {
            runs: found.runs.len(),
            agents: cells.len(),
            tasks: by_task.len(),
        });
    }
    let mut slots = Vec::new();
    for (task, of_task) in &by_task {
        let numbers = numbers(of_task);
        for cell in &cells {
            let slot = |number, run| Slot {
                task: *task,
                cell: *cell,
                number,
                run,
            };
            match of_task.get(cell) {
                Some(runs) => {
                    let numbers = numbers[cell].iter().zip(runs);
                    slots.extend(numbers.map(|(number, run)| slot(*number, Some(*run))));
                }
                None => slots.push(slot(1, None)),
            }
        }
    }
    let trial_names: Vec<_> = slots.iter().map(Slot::trial_name).collect();
    let block_names: Vec<_> = slots.iter().map(Slot::block_name).collect();
    let ids = identifiers(&trial_names)
        .into_iter()
        .zip(identifiers(&block_names));
    let trials = slots.iter().zip(ids);
    let trials = trials.map(|(slot, (trial, block))| slot.trial(trial, block, outsiders));
    Ok(Import {
        study_toml: study_toml(&candidates, cutoffs, outsiders, &groups)?,
        trials: trials.collect(),
        report,
    })
}

/// Says what was found in a folder, even if it is too little for a study.
pub fn describe(found: &Found) -> Result<Report, ImportError> {
    let tools = found.known_tools()?.tools;
    let cells: BTreeSet<CellKey> = found.runs.iter().map(cell_of).collect();
    let by_task = by_task(&found.runs);
    let originals = originals(&found.runs);
    let runs = cells.iter();
    let runs: Vec<Cell> = runs
        .map(|cell| summary(*cell, &by_task, &originals))
        .collect();
    let mut warnings = general_warnings(found, &cells, &by_task);
    warnings.extend(warnings_about_runs(&runs.iter().collect::<Vec<_>>()));
    Ok(Report {
        tasks: by_task.len(),
        notes: notes(found, &by_task, &runs, &tools),
        runs,
        unreadable: unreadable(&found.runs),
        tools,
        ignored_files: found.ignored.len(),
        ignored_examples: found.ignored.iter().take(EXAMPLES).cloned().collect(),
        warnings,
    })
}

fn cell_of(run: &Run) -> CellKey<'_> {
    (&run.harness, &run.agent)
}

fn refuse_almost_the_same(what: &'static str, names: &BTreeSet<&str>) -> Result<(), ImportError> {
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    for name in names {
        let plain = name.split_whitespace().collect::<String>().to_lowercase();
        if let Some(one) = seen.insert(plain, name) {
            return Err(ImportError::AlmostTheSame {
                what,
                one: one.to_owned(),
                other: (*name).to_owned(),
            });
        }
    }
    Ok(())
}

/// If one harness names groups and another one does not, the same task would be two tasks.
fn refuse_missing_groups(runs: &[Run]) -> Result<(), ImportError> {
    let run = |has_group| runs.iter().find(|run| run.group.is_some() == has_group);
    match (run(true), run(false)) {
        (Some(with), Some(without)) => Err(ImportError::NoGroup {
            with: with.shown(),
            without: without.shown(),
        }),
        _ => Ok(()),
    }
}

fn usable(runs: &[&Run]) -> usize {
    runs.iter().filter(|run| run.trace.is_ok()).count()
}

/// Which repeat of the task each of its runs is, counted from 1.
///
/// A failed run is a repeat of its own only if another agent has a usable run to set against it.
/// Otherwise it was tried again, or has to be, and it stays with the first.
fn numbers<'a>(of_task: &OfTask<'a>) -> BTreeMap<CellKey<'a>, Vec<usize>> {
    let mut in_version: BTreeMap<_, BTreeSet<&str>> = BTreeMap::new();
    let mut in_any_version: BTreeMap<_, BTreeSet<&str>> = BTreeMap::new();
    for run in of_task.values().flatten() {
        let version = (&run.harness, &run.harness_version);
        in_version.entry(version).or_default().insert(&run.agent);
        if run.trace.is_err() && run.harness_version.is_none() {
            let agents = in_any_version.entry(&run.harness).or_default();
            agents.insert(&run.agent);
        }
    }
    let is_shared = |run: &Run| {
        let agents = in_version.get(&(&run.harness, &run.harness_version));
        let agents = agents.into_iter().chain(in_any_version.get(&run.harness));
        agents.flatten().any(|agent| *agent != run.agent)
    };
    let of_cells = of_task.iter();
    let mut numbers: BTreeMap<CellKey, Vec<usize>> = of_cells
        .map(|(cell, runs)| (*cell, numbers_in_cell(runs, is_shared)))
        .collect();
    let runs = || of_task.values().flatten();
    let of_runs = numbers.values().flatten().zip(runs());
    let of_usable = of_runs.filter_map(|(number, run)| run.trace.is_ok().then_some(*number));
    let repeats = of_usable.max().unwrap_or(0);
    let too_high = numbers.values_mut().flatten().filter(|n| **n > repeats);
    too_high.for_each(|number| *number = 1);
    numbers
}

/// The numbers of the runs of one agent in one harness. They start from 1 in each version that
/// another agent has a run in too, or could have one in. The other runs come after those. In both,
/// usable runs come first.
fn numbers_in_cell(runs: &[&Run], is_shared: impl Fn(&Run) -> bool) -> Vec<usize> {
    let is_shared = |at: &usize| is_shared(runs[*at]);
    let mut order: Vec<usize> = (0..runs.len()).collect();
    order.sort_by_key(|at| (runs[*at].trace.is_err(), !is_shared(at)));
    let mut numbers = vec![0; runs.len()];
    let mut in_version: BTreeMap<_, usize> = BTreeMap::new();
    let mut highest = 0;
    for at in order {
        numbers[at] = if is_shared(&at) {
            let count = in_version.entry(&runs[at].harness_version).or_default();
            *count += 1;
            *count
        } else {
            highest + 1
        };
        highest = highest.max(numbers[at]);
    }
    numbers
}

/// One planned run of an agent on a task.
struct Slot<'a> {
    task: TaskKey<'a>,
    cell: CellKey<'a>,
    /// Which repeat of the task it belongs to, counted from 1.
    number: usize,
    run: Option<&'a Run>,
}

impl Slot<'_> {
    fn trial_name(&self) -> Vec<String> {
        let mut parts = self.task.parts();
        parts.extend([self.cell.0, self.cell.1]);
        parts.extend(self.run.and_then(|run| run.repeat.as_deref()));
        parts.into_iter().map(str::to_owned).collect()
    }

    fn block_name(&self) -> Vec<String> {
        let number = (self.number > 1).then(|| self.number.to_string());
        let task = self.task.parts().into_iter().map(str::to_owned);
        task.chain(number).collect()
    }

    fn trial(&self, trial_id: String, block_id: String, outsiders: &BTreeSet<String>) -> Trial {
        let actions = self.run.map(|run| run.trace.as_ref());
        let outcome = self.run.map(|run| run.outcome).unwrap_or_default();
        Trial {
            trial_id,
            block_id,
            outsider: outsiders.contains(self.cell.1),
            harness: self.cell.0.to_owned(),
            harness_version: self.run.and_then(|run| run.harness_version.clone()),
            agent: self.cell.1.to_owned(),
            task: self.task.to_string(),
            group: self.task.group.map(str::to_owned),
            failed: match actions {
                None => Some(Failure::NoTrace),
                Some(Err(_)) => Some(Failure::UnreadableTrace),
                Some(Ok(_)) => None,
            },
            actions: match actions {
                Some(Ok(actions)) => actions.shared.clone(),
                _ => Vec::new(),
            },
            outcome: Some(outcome).filter(Outcome::is_known),
        }
    }
}

/// The ids for names that have several parts. Parts can hold a slash themselves, so two names that
/// would get the same id get a digest of their parts as well.
fn identifiers(names: &[Vec<String>]) -> Vec<String> {
    let mut alike: BTreeMap<String, BTreeSet<&[String]>> = BTreeMap::new();
    for name in names {
        alike.entry(name.join("/")).or_default().insert(name);
    }
    let ids = names.iter().map(|name| {
        let joined = name.join("/");
        if alike[&joined].len() == 1 {
            identifier(&joined)
        } else {
            with_digest(&joined, &format!("{name:?}"))
        }
    });
    ids.collect()
}

/// A name as an id, which holds at most 64 plain characters.
fn identifier(name: &str) -> String {
    if !name.is_empty() && name.len() <= 64 && name.chars().all(is_plain) {
        return name.to_owned();
    }
    with_digest(name, name)
}

/// The start of a name, and a digest of what makes it unique.
fn with_digest(name: &str, unique: &str) -> String {
    let digest = sha256_hex(unique.as_bytes());
    let start = name.chars().take(51);
    let start: String = start.map(|c| if is_plain(c) { c } else { '-' }).collect();
    format!("{start}-{}", &digest[..12])
}

fn is_plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-')
}

/// The `study.toml` of an imported study with these agents.
pub fn study_toml(
    candidates: &[&str],
    cutoffs: &[i64],
    outsiders: &BTreeSet<String>,
    groups: &BTreeSet<&str>,
) -> Result<String, ImportError> {
    #[derive(Serialize)]
    struct Study<'a> {
        version: u32,
        recipe: &'a str,
        claim: &'a str,
        candidates: &'a [&'a str],
        vary: [&'a str; 1],
        #[serde(skip_serializing_if = "Option::is_none")]
        group_by: Option<[&'a str; 1]>,
        views: [&'a str; 3],
        cutoffs_steps: Vec<i64>,
        primary: String,
        outside_candidate_test: bool,
        extract: Extract<'a>,
    }
    #[derive(Serialize)]
    struct Extract<'a> {
        vocabulary: [Action; Action::ALL.len()],
        bit_target_kind: &'a str,
    }

    let sorted: Vec<i64> = BTreeSet::from_iter(cutoffs).into_iter().copied().collect();
    if sorted.len() != cutoffs.len() || sorted.first().is_none_or(|first| *first < 1) {
        return Err(ImportError::Cutoffs);
    }
    let study = Study {
        version: 1,
        recipe: "agent",
        claim: "model_family",
        candidates,
        vary: ["runner"],
        group_by: (!groups.is_empty()).then_some(["group"]),
        views: ["counts_v1", "counts_bit_v1", "order_v1"],
        primary: format!("order_v1@{}", sorted[sorted.len() / 2]),
        cutoffs_steps: sorted,
        outside_candidate_test: !outsiders.is_empty(),
        extract: Extract {
            vocabulary: Action::ALL,
            bit_target_kind: Action::Read.as_str(),
        },
    };
    let text = toml::to_string(&study).expect("plain values can always be written as TOML");
    debug_assert!(toml::from_str::<StudyConfig>(&text).is_ok(), "{text}");
    Ok(text)
}

/// A task, whose name only has to be unique in its group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TaskKey<'a> {
    group: Option<&'a str>,
    name: &'a str,
}

impl<'a> TaskKey<'a> {
    pub fn of(run: &'a Run) -> Self {
        Self {
            group: run.group.as_deref(),
            name: &run.task,
        }
    }

    fn parts(self) -> Vec<&'a str> {
        self.group.into_iter().chain([self.name]).collect()
    }
}

impl fmt::Display for TaskKey<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.parts().join("/"))
    }
}

type OfTask<'a> = BTreeMap<CellKey<'a>, Vec<&'a Run>>;
type ByTask<'a> = BTreeMap<TaskKey<'a>, OfTask<'a>>;

/// The runs of each agent in each harness, by task. Repeats are in the order of their names, whatever
/// order the files have.
fn by_task(runs: &[Run]) -> ByTask<'_> {
    let mut by_task = ByTask::new();
    for run in runs {
        let of_task = by_task.entry(TaskKey::of(run)).or_default();
        of_task.entry(cell_of(run)).or_default().push(run);
    }
    for repeats in by_task.values_mut().flat_map(BTreeMap::values_mut) {
        // The shorter name first, so that 10 comes after 9.
        repeats.sort_by_key(|run| run.repeat.as_deref().map(|name| (name.len(), name)));
    }
    by_task
}

/// The first of all files that hold the same, by the digest of what they hold.
fn originals(runs: &[Run]) -> BTreeMap<&str, &str> {
    let mut originals = BTreeMap::new();
    for run in runs.iter().filter(|run| run.trace.is_ok()) {
        if let Some(sha256) = &run.content_sha256 {
            let first = originals.entry(&**sha256).or_insert(&*run.file);
            *first = (*first).min(&*run.file);
        }
    }
    originals
}

fn summary(cell: CellKey, by_task: &ByTask, originals: &BTreeMap<&str, &str>) -> Cell {
    let tasks = || by_task.values().filter_map(|of_task| of_task.get(&cell));
    let runs = || tasks().flatten();
    let counts = || tasks().map(|runs| usable(runs).max(1));
    let readable = || runs().filter(|run| run.trace.is_ok());
    let traces = readable().count();
    let mut versions = BTreeMap::new();
    for version in runs().filter_map(|run| run.harness_version.clone()) {
        *versions.entry(version).or_default() += 1;
    }
    let mut unknown_programs = BTreeMap::new();
    let done = || runs().filter_map(|run| run.trace.as_ref().ok());
    for (program, count) in done().flat_map(|actions| &actions.shell.programs) {
        *unknown_programs.entry(program.clone()).or_default() += count;
    }
    let is_other = |(_, action): &&(u32, Action)| *action == Action::Other;
    let copies = || {
        readable().filter_map(|run| {
            let original = *originals.get(run.content_sha256.as_deref()?)?;
            (original != run.file).then(|| [original.to_owned(), run.file.clone()])
        })
    };
    Cell {
        harness: cell.0.to_owned(),
        agent: cell.1.to_owned(),
        traces,
        unreadable: runs().count() - traces,
        missing: by_task.values().filter(|t| !t.contains_key(&cell)).count(),
        runs_per_task: [counts().min(), counts().max()].map(Option::unwrap_or_default),
        versions,
        unknown_versions: readable()
            .filter(|run| run.harness_version.is_none())
            .count(),
        unknown_ends: readable().filter(|run| !run.says_end).count(),
        copies: copies().count(),
        copy_example: copies().next(),
        other_model: other_model(cell.1, runs()),
        steps: done().map(|actions| actions.shared.len()).sum(),
        other_steps: done()
            .map(|actions| actions.shared.iter().filter(is_other).count())
            .sum(),
        commands: done().map(|actions| actions.shell.commands).sum(),
        unclear_commands: done().map(|actions| actions.shell.unclear).sum(),
        unknown_programs,
        spans: SpanCounts::of(runs().copied()),
    }
}

fn unreadable(runs: &[Run]) -> Vec<Unreadable> {
    let mut found: BTreeMap<(CellKey, &str), Vec<&str>> = BTreeMap::new();
    for run in runs {
        if let Err(reason) = &run.trace {
            let files = found.entry((cell_of(run), reason)).or_default();
            files.push(&run.file);
        }
    }
    found
        .into_iter()
        .map(|(((harness, agent), reason), files)| Unreadable {
            harness: harness.to_owned(),
            agent: agent.to_owned(),
            reason: reason.to_owned(),
            traces: files.len(),
            examples: files
                .into_iter()
                .take(EXAMPLES)
                .map(str::to_owned)
                .collect(),
        })
        .collect()
}

fn general_warnings(found: &Found, cells: &BTreeSet<CellKey>, by_task: &ByTask) -> Vec<String> {
    let mut warnings = Vec::new();
    if let Some(example) = found.nameless.first() {
        let trials = counted(
            found.nameless.len(),
            "Harbor trial has no usable result.json, so it is",
            "Harbor trials have no usable result.json, so they are",
        );
        warnings.push(format!(
            "{trials} not in the study, because nothing says what ran, for example {example}."
        ));
    }
    warnings.extend(outside(found));
    warnings.extend(ambiguous(found));
    if !found.unused_sections.is_empty() {
        warnings.push(format!(
            "The tools file has rules for {}, but no harness in these traces has such a name, so \
             they were not used.",
            found.unused_sections.join(", ")
        ));
    }
    let harnesses: BTreeSet<&str> = cells.iter().map(|(harness, _)| *harness).collect();
    warnings.extend(nothing_in_common(&harnesses, by_task));
    warnings
}

/// Warnings that are only about these runs, and would be others without some of them.
fn warnings_about_runs(cells: &[&Cell]) -> Vec<String> {
    let harnesses: BTreeSet<&str> = cells.iter().map(|cell| &*cell.harness).collect();
    let harnesses = harnesses.into_iter();
    let mut warnings: Vec<String> = harnesses
        .filter_map(|harness| mixed_versions(harness, cells))
        .collect();
    warnings.extend(copies(cells));
    warnings.extend(same_model(cells));
    for Cell {
        harness,
        agent,
        other_model,
        ..
    } in cells
    {
        warnings.extend(other_model.iter().map(|other| {
            format!(
                "The traces of {agent} in {harness} name the model {other}. Make sure that they \
                 belong to this agent."
            )
        }));
    }
    for cell in cells {
        let [fewest, most] = cell.runs_per_task;
        if fewest != most {
            warnings.push(format!(
                "{}/{} has {} of some tasks and {most} of others.",
                cell.harness,
                cell.agent,
                counted(fewest, "run", "runs")
            ));
        }
    }
    warnings.extend(unknown_ends(cells));
    warnings.extend(spans::warnings(cells));
    warnings.extend(cells.iter().flat_map(|cell| unclear(cell)));
    warnings
}

fn notes(found: &Found, by_task: &ByTask, runs: &[Cell], tools: &[ToolUse]) -> Vec<String> {
    let mut notes = Vec::new();
    if found.agents_from_files {
        notes.push(
            "The agents are named after the models in the files, because the layout does not say \
             where {agent} is in the path."
                .to_owned(),
        );
    }
    if let Some(example) = found.linked.first() {
        notes.push(format!(
            "{}, for example {example}.",
            counted(
                found.linked.len(),
                "file is a link to one that was read already, so it is no run of its own",
                "files are links to others that were read already, so they are no runs of their own"
            )
        ));
    }
    notes.extend(replaced(by_task));
    notes.extend(groups(by_task));
    notes.extend(spans::notes(&found.runs));
    let from_user = tools.iter().filter_map(|tool| match &tool.known {
        Known::FromUser(rule) => Some(format!("{}: {} = {rule}", tool.harness, tool.tool)),
        _ => None,
    });
    let from_user: Vec<String> = from_user.collect();
    if !from_user.is_empty() {
        notes.push(format!(
            "Your own rules say what these tools do: {}.",
            from_user.join("; ")
        ));
    }
    let incomplete = tools.iter().filter(|tool| tool.incomplete > 0);
    let incomplete = incomplete.map(|tool| {
        let (harness, name, hints) = (&tool.harness, &tool.tool, tool.hints());
        let (part, calls) = (tool.incomplete, counted(tool.calls, "call", "calls"));
        format!("{part} of {calls} of {name} in {harness}{hints}")
    });
    let incomplete: Vec<String> = incomplete.collect();
    if !incomplete.is_empty() {
        notes.push(format!(
            "Some calls lack the argument that says what they do, so they count as 'other': {}.",
            incomplete.join("; ")
        ));
    }
    let commands: usize = runs.iter().map(|cell| cell.commands).sum();
    let unclear: usize = runs.iter().map(|cell| cell.unclear_commands).sum();
    if unclear > 0 {
        let mut programs: BTreeMap<&str, usize> = BTreeMap::new();
        for (program, count) in runs.iter().flat_map(|cell| &cell.unknown_programs) {
            *programs.entry(program).or_default() += count;
        }
        notes.push(format!(
            "{unclear} of {} ({}) {} a program that Halbrand does not know{}. That program does \
             not count.",
            counted(commands, "shell command", "shell commands"),
            percent(unclear, commands),
            if unclear == 1 { "starts" } else { "start" },
            most_common(&programs)
        ));
    }
    notes
}

/// Counts the failed runs beside which the same agent has a usable run of the task.
fn replaced(by_task: &ByTask) -> Option<String> {
    let of_cells = by_task.values().flat_map(BTreeMap::values);
    let replaced = of_cells.filter(|runs| usable(runs) > 0).flatten();
    let replaced: Vec<&&Run> = replaced.filter(|run| run.trace.is_err()).collect();
    let example = &replaced.first()?.file;
    Some(format!(
        "{} a usable run of the same agent and task to count instead, for example {example}.",
        counted(replaced.len(), "failed run has", "failed runs have")
    ))
}

/// Says how many groups of tasks there are, and whether a name stands for several tasks.
fn groups(by_task: &ByTask) -> Option<String> {
    let mut of_name: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for task in by_task.keys() {
        of_name.entry(task.name).or_default().push(task.group?);
    }
    let count = of_name.values().flatten().collect::<BTreeSet<_>>().len();
    let several = of_name.iter().find_map(|(name, groups)| match groups[..] {
        [one, other, ..] => Some(format!(
            " Tasks of two groups are different ones even if they have the same name, such as \
             {name} in {one} and in {other}."
        )),
        _ => None,
    });
    Some(format!(
        "Groups of related tasks: {count}. The tasks of one group count as related.{}",
        several.unwrap_or_default()
    ))
}

/// Warns if much of what an agent did could not be told.
fn unclear(cell: &Cell) -> Vec<String> {
    #[allow(clippy::cast_precision_loss)]
    let is_much = |part: usize, of: usize| part as f64 > UNCLEAR * of as f64;
    let Cell { harness, agent, .. } = cell;
    let mut warnings = Vec::new();
    if is_much(cell.other_steps, cell.steps) {
        warnings.push(format!(
            "{} of the steps of {agent} in {harness} count as 'other', so little is known about \
             them. If another harness names the same things more clearly, that alone looks like a \
             difference.",
            percent(cell.other_steps, cell.steps)
        ));
    }
    if is_much(cell.unclear_commands, cell.commands) {
        let programs = cell.unknown_programs.iter().map(|(name, n)| (&**name, *n));
        warnings.push(format!(
            "{} of the shell commands of {agent} in {harness} start a program that Halbrand does \
             not know{}.",
            percent(cell.unclear_commands, cell.commands),
            most_common(&programs.collect())
        ));
    }
    warnings
}

#[allow(clippy::cast_precision_loss)]
fn percent(part: usize, of: usize) -> String {
    format!("{:.1}%", 100.0 * part as f64 / of as f64)
}

/// The most common programs, as the end of a sentence.
fn most_common(programs: &BTreeMap<&str, usize>) -> String {
    let mut programs: Vec<_> = programs.iter().collect();
    programs.sort_by_key(|(name, count)| (std::cmp::Reverse(**count), **name));
    let names: Vec<&str> = programs
        .iter()
        .take(EXAMPLES)
        .map(|(name, _)| **name)
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!(", such as {}", listed(&names))
    }
}

/// Points out traces that the layout says nothing about.
fn outside(found: &Found) -> Vec<String> {
    let outside = &found.outside;
    let mut warnings = Vec::new();
    if let Some(example) = outside.traces.first() {
        let layout = &outside.layout;
        let count = outside.traces.len();
        let files = counted(count, "file with traces does", "files with traces do");
        let (are_they, them) = match count {
            1 => ("it is", "it"),
            _ => ("they are", "them"),
        };
        let advice = match &outside.wider {
            Some(wider) => format!("The layout {wider} fits {them} too."),
            None if *layout == Layout::Harbor.to_string() => {
                "Harbor writes a result.json for each trial, which says what ran. Import a trace \
                 without one by itself, with a layout that names the harness, the agent and the \
                 task."
                    .to_owned()
            }
            None => format!(
                "Say with --layout where the path names the harness, the agent and the task, or \
                 move {them} out of the folder."
            ),
        };
        warnings.push(format!(
            "{files} not fit the layout {layout}, so {are_they} not in the study, for example \
             {example}. {advice}"
        ));
    }
    if let Some(example) = outside.packed.first() {
        warnings.push(format!(
            "{} not in the study, for example {example}. Unpack what holds traces first.",
            counted(outside.packed.len(), "packed file is", "packed files are")
        ));
    }
    if let Some((example, reason)) = outside.damaged.first() {
        let files = counted(
            outside.damaged.len(),
            "file cannot be read, so it is not in the study. It",
            "files cannot be read, so they are not in the study. They",
        );
        warnings.push(format!(
            "{files} may hold damaged traces, for example {example}: {reason}."
        ));
    }
    warnings
}

/// Points out paths that the layout can split in several ways, and how one of them was read.
fn ambiguous(found: &Found) -> Option<String> {
    let count = found.ambiguous.len();
    let run = found
        .runs
        .iter()
        .find(|run| found.ambiguous.contains(&run.file))?;
    let paths = if count == 1 { "path" } else { "paths" };
    Some(format!(
        "The layout can split {count} {paths} into names in more than one way. For example, {} was \
         read as the harness '{}', the agent '{}' and the task '{}'. If that is wrong, write the \
         text that is the same in all paths into the layout, or rename the folders.",
        run.file,
        run.harness,
        run.agent,
        TaskKey::of(run)
    ))
}

/// Points out agents that differ only in who serves the model, which the part before the last
/// slash says.
fn same_model(cells: &[&Cell]) -> Vec<String> {
    let mut models: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for Cell { agent, .. } in cells {
        let model = agent.rsplit('/').next().unwrap_or(agent);
        models
            .entry(model.to_lowercase())
            .or_default()
            .insert(agent);
    }
    let same = models.into_values().filter(|agents| agents.len() > 1);
    let warnings = same.map(|agents| {
        format!(
            "The agents {} seem to be the same model from different services, but they count as \
             different agents. If they are the same, give them one name with {{agent}} in the \
             layout.",
            listed(&Vec::from_iter(agents))
        )
    });
    warnings.collect()
}

/// Points out files that hold the same as another one. The second one is no evidence.
fn copies(cells: &[&Cell]) -> Option<String> {
    let example = cells.iter().find_map(|cell| cell.copy_example.as_ref())?;
    let count = cells.iter().map(|cell| cell.copies).sum();
    Some(format!(
        "{} exactly the same as another one, for example {}. A copy is not a run \
         of its own, so make sure that every file is in the right place.",
        counted(count, "trace holds", "traces hold"),
        example.join(" and ")
    ))
}

/// Counts the runs that an outage may have ended without a word about it.
fn unknown_ends(cells: &[&Cell]) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for cell in cells.iter().filter(|cell| cell.unknown_ends > 0) {
        *counts.entry(&cell.harness).or_default() += cell.unknown_ends;
    }
    let counts = counts
        .iter()
        .map(|(harness, n)| format!("{n} in {harness}"));
    let counts: Vec<String> = counts.collect();
    (!counts.is_empty()).then(|| {
        format!(
            "Some traces do not say how their run ended, so all of these runs count as complete: \
             {}. Take out those that the machine or the model's service cut short.",
            counts.join(", ")
        )
    })
}

/// A model that the traces of an agent name and that seems to be another one.
fn other_model<'a>(agent: &str, runs: impl Iterator<Item = &'a &'a Run>) -> Option<String> {
    let plain = |name: &str| {
        let kept = name.chars().filter(|c| c.is_alphanumeric());
        kept.collect::<String>().to_lowercase()
    };
    let agent = plain(agent);
    let models: BTreeSet<&str> = runs.filter_map(|run| run.model.as_deref()).collect();
    let mut others = models.into_iter().filter(|model| {
        // What stands before a slash is who serves the model.
        let model = plain(model.rsplit('/').next().unwrap_or(model));
        !model.contains(&agent) && !agent.contains(&model)
    });
    others.next().map(str::to_owned)
}

/// Says which agent used which version, if a harness did not run in one version for all of them.
fn mixed_versions(harness: &str, cells: &[&Cell]) -> Option<String> {
    let mut agents: BTreeMap<Option<&str>, BTreeSet<&str>> = BTreeMap::new();
    for cell in cells.iter().filter(|cell| cell.harness == harness) {
        let known = cell.versions.keys().map(|version| Some(&**version));
        // A run that left no trace may have been unable to say its version.
        let unknown = (cell.unknown_versions > 0).then_some(None);
        for version in known.chain(unknown) {
            agents.entry(version).or_default().insert(&cell.agent);
        }
    }
    if agents.len() < 2 {
        return None;
    }
    let unknown = agents.remove(&None);
    let mut seen: Vec<String> = agents
        .into_iter()
        .map(|(version, agents)| {
            let agents = Vec::from_iter(agents).join(", ");
            format!("{} ({agents})", version.unwrap_or_default())
        })
        .collect();
    if let Some(agents) = unknown {
        seen.push(format!(
            "not recorded ({})",
            Vec::from_iter(agents).join(", ")
        ));
    }
    Some(format!(
        "{harness} did not run in the same version for every run: {}. A difference between agents \
         may come from the version.",
        seen.join("; ")
    ))
}

/// Finds a harness that shares no task with any other, which is mostly a mistake in the names.
fn nothing_in_common(harnesses: &BTreeSet<&str>, by_task: &ByTask) -> Option<String> {
    let first_task = |harness: &str| {
        let ran = |of_task: &BTreeMap<CellKey, _>| of_task.keys().any(|(h, _)| *h == harness);
        by_task.iter().find(|(_, of_task)| ran(of_task))
    };
    let shared = by_task.values().any(|of_task| {
        let used: BTreeSet<&str> = of_task.keys().map(|(harness, _)| *harness).collect();
        used.len() > 1
    });
    if shared || harnesses.len() < 2 {
        return None;
    }
    let examples: Vec<String> = harnesses
        .iter()
        .take(2)
        .filter_map(|harness| Some(format!("{} in {harness}", first_task(harness)?.0)))
        .collect();
    Some(format!(
        "No task was run in more than one harness, so the harnesses cannot be compared: for \
         example {}. If these are the same task, change --layout so that they get the same name.",
        examples.join(" and ")
    ))
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut table = Table::new().names("Harness").names("Agent");
        for heading in ["Traces", "Unreadable", "Missing"] {
            table = table.numbers(heading);
        }
        for cell in &self.runs {
            let [traces, unreadable, missing] =
                [cell.traces, cell.unreadable, cell.missing].map(|n| n.to_string());
            table.row([&cell.harness, &cell.agent, &traces, &unreadable, &missing]);
        }
        write!(f, "\n{table}")?;
        if !self.unreadable.is_empty() {
            f.write_str("\n\nThese runs count as failed, and stay in the study:")?;
        }
        for found in &self.unreadable {
            let cell = printable(&format!("{}/{}", found.harness, found.agent));
            let head = format!("  {} x {cell}: ", found.traces);
            write!(f, "\n{}", wrap_after(&head, "      ", &found.reason))?;
            let names = first_of(found.traces, &found.examples);
            write!(f, "\n{}", wrap_after("      ", "      ", &names))?;
        }
        if self.ignored_files > 0 {
            let files = first_of(self.ignored_files, &self.ignored_examples);
            let count = counted(self.ignored_files, "file", "files");
            let ignored = format!("Ignored {count} that Halbrand cannot read as traces: {files}");
            write!(f, "\n\n{}", wrap(&ignored))?;
        }
        for note in &self.notes {
            write!(f, "\n\n{}", wrap(note))?;
        }
        for warning in &self.warnings {
            write!(f, "\n\n{}", wrap(&format!("Warning: {warning}")))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #[test]
        fn only_the_same_name_gets_the_same_id(names in vec(vec("[a/2]{1,3}", 1..4), 1..20)) {
            let ids = identifiers(&names);
            for (name, id) in names.iter().zip(&ids) {
                for (other, other_id) in names.iter().zip(&ids) {
                    prop_assert_eq!(name == other, id == other_id, "{:?} {:?}", name, other);
                }
            }
        }
    }
}
