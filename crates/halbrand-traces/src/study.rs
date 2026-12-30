//! Turns the runs in a folder into the trials of a study.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};

use halbrand_anor::{parse_study_toml, sha256_hex};
use serde::{Deserialize, Serialize};

use crate::action::Action;
use crate::folder::{Found, ImportError, Run};

/// The numbers of steps after which a study looks at a run, unless others are asked for.
pub const CUTOFFS: [i64; 4] = [5, 10, 20, 40];
/// How many files the report names where it can only give examples.
const EXAMPLES: usize = 5;

/// A study made from a folder of traces.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Import {
    /// The content of `study.toml`.
    pub study_toml: String,
    pub trials: Vec<Trial>,
    pub report: Report,
}

/// One planned run of an agent on a task, whether or not it left a usable trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Trial {
    pub trial_id: String,
    pub block_id: String,
    pub outsider: bool,
    pub harness: String,
    pub harness_version: Option<String>,
    pub agent: String,
    pub task: String,
    /// Why the run has no usable trace.
    pub failed: Option<Failure>,
    /// What the agent did, as (step number, action) pairs.
    pub actions: Vec<(u32, Action)>,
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
    pub ignored_files: usize,
    pub ignored_examples: Vec<String>,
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
    /// How many runs used each version of the harness, where the version is known.
    pub versions: BTreeMap<String, usize>,
}

/// Traces of one agent in one harness that cannot be read for the same reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unreadable {
    pub harness: String,
    pub agent: String,
    pub reason: String,
    pub traces: usize,
    pub examples: Vec<String>,
}

type CellKey<'a> = (&'a str, &'a str);

/// Plans a study in which each agent is expected on every task, under each harness it was used
/// with. A run without a usable trace stays in the study as failed.
///
/// Agents in `outsiders` are used only to test for unknown agents.
pub fn plan_study(
    found: &Found,
    outsiders: &BTreeSet<String>,
    cutoffs: &[i64],
) -> Result<Import, ImportError> {
    let cells: BTreeSet<CellKey> = found.runs.iter().map(cell_of).collect();
    let agents: BTreeSet<&str> = cells.iter().map(|(_, agent)| *agent).collect();
    let harnesses: BTreeSet<&str> = cells.iter().map(|(harness, _)| *harness).collect();
    refuse_almost_the_same("harnesses", &harnesses)?;
    refuse_almost_the_same("agents", &agents)?;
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
        return Err(ImportError::OneAgent {
            found: candidates.first().copied().unwrap_or("none").to_owned(),
        });
    }

    let mut by_task: BTreeMap<&str, BTreeMap<CellKey, Vec<&Run>>> = BTreeMap::new();
    for run in &found.runs {
        let of_task = by_task.entry(&run.task).or_default();
        of_task.entry(cell_of(run)).or_default().push(run);
    }
    let mut trials = Vec::new();
    for (task, of_task) in &by_task {
        for cell in &cells {
            let outsider = outsiders.contains(cell.1);
            match of_task.get(cell) {
                Some(runs) => trials.extend(runs.iter().map(|run| trial(run, outsider))),
                None => trials.push(missing_trial(task, *cell, outsider)),
            }
        }
    }
    Ok(Import {
        study_toml: study_toml(&candidates, cutoffs, !outsiders.is_empty())?,
        trials,
        report: Report {
            tasks: by_task.len(),
            runs: cells.iter().map(|cell| summary(*cell, &by_task)).collect(),
            unreadable: unreadable(&found.runs),
            ignored_files: found.ignored.len(),
            ignored_examples: found.ignored.iter().take(EXAMPLES).cloned().collect(),
            warnings: warnings(found, &cells, &by_task),
        },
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

fn trial(run: &Run, outsider: bool) -> Trial {
    let mut id = format!("{}/{}/{}", run.task, run.harness, run.agent);
    if let Some(repeat) = &run.repeat {
        id = format!("{id}/{repeat}");
    }
    Trial {
        trial_id: identifier(&id),
        block_id: identifier(&run.task),
        outsider,
        harness: run.harness.clone(),
        harness_version: run.harness_version.clone(),
        agent: run.agent.clone(),
        task: run.task.clone(),
        failed: run.trace.is_err().then_some(Failure::UnreadableTrace),
        actions: match &run.trace {
            Ok(actions) => actions.shared.clone(),
            Err(_) => Vec::new(),
        },
    }
}

fn missing_trial(task: &str, (harness, agent): CellKey, outsider: bool) -> Trial {
    Trial {
        trial_id: identifier(&format!("{task}/{harness}/{agent}")),
        block_id: identifier(task),
        outsider,
        harness: harness.to_owned(),
        harness_version: None,
        agent: agent.to_owned(),
        task: task.to_owned(),
        failed: Some(Failure::NoTrace),
        actions: Vec::new(),
    }
}

/// A name as an id, which holds at most 64 plain characters.
fn identifier(name: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-');
    if !name.is_empty() && name.len() <= 64 && name.chars().all(plain) {
        return name.to_owned();
    }
    let digest = sha256_hex(name.as_bytes());
    let start: String = name
        .chars()
        .take(51)
        .map(|c| if plain(c) { c } else { '-' })
        .collect();
    format!("{start}-{}", &digest[..12])
}

fn study_toml(
    candidates: &[&str],
    cutoffs: &[i64],
    has_outsiders: bool,
) -> Result<String, ImportError> {
    #[derive(Serialize)]
    struct Study<'a> {
        version: u32,
        recipe: &'a str,
        claim: &'a str,
        candidates: &'a [&'a str],
        vary: [&'a str; 1],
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
        views: ["counts_v1", "counts_bit_v1", "order_v1"],
        primary: format!("order_v1@{}", sorted[sorted.len() / 2]),
        cutoffs_steps: sorted,
        outside_candidate_test: has_outsiders,
        extract: Extract {
            vocabulary: Action::ALL,
            bit_target_kind: Action::Read.as_str(),
        },
    };
    let text = toml::to_string(&study).expect("plain values can always be written as TOML");
    debug_assert!(parse_study_toml(&text).is_ok(), "{text}");
    Ok(text)
}

type ByTask<'a> = BTreeMap<&'a str, BTreeMap<CellKey<'a>, Vec<&'a Run>>>;

fn summary(cell: CellKey, by_task: &ByTask) -> Cell {
    let runs = || {
        by_task
            .values()
            .filter_map(|of_task| of_task.get(&cell))
            .flatten()
    };
    let traces = runs().filter(|run| run.trace.is_ok()).count();
    let mut versions = BTreeMap::new();
    for version in runs().filter_map(|run| run.harness_version.clone()) {
        *versions.entry(version).or_default() += 1;
    }
    Cell {
        harness: cell.0.to_owned(),
        agent: cell.1.to_owned(),
        traces,
        unreadable: runs().count() - traces,
        missing: by_task.values().filter(|t| !t.contains_key(&cell)).count(),
        versions,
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

fn warnings(found: &Found, cells: &BTreeSet<CellKey>, by_task: &ByTask) -> Vec<String> {
    let mut warnings = Vec::new();
    if let Some(example) = found.nameless.first() {
        warnings.push(format!(
            "{} Harbor trials have no usable result.json, so nothing says which runs they were and \
             they are not in the study, for example {example}.",
            found.nameless.len()
        ));
    }
    let harnesses: BTreeSet<&str> = cells.iter().map(|(harness, _)| *harness).collect();
    warnings.extend(
        harnesses
            .iter()
            .filter_map(|harness| mixed_versions(harness, &found.runs)),
    );
    warnings.extend(nothing_in_common(&harnesses, by_task));
    for cell in cells {
        let counts = || {
            by_task
                .values()
                .filter_map(|of_task| of_task.get(cell))
                .map(Vec::len)
        };
        let (fewest, most) = (counts().min().unwrap_or(0), counts().max().unwrap_or(0));
        if fewest != most {
            warnings.push(format!(
                "{}/{} has {fewest} runs of some tasks and {most} of others.",
                cell.0, cell.1
            ));
        }
    }
    warnings
}

/// Says which agent used which version, if a harness did not run in one version for all of them.
fn mixed_versions(harness: &str, runs: &[Run]) -> Option<String> {
    let mut agents: BTreeMap<Option<&str>, BTreeSet<&str>> = BTreeMap::new();
    for run in runs.iter().filter(|run| run.harness == harness) {
        let version = run.harness_version.as_deref();
        // A run that left no trace may have been unable to say its version.
        if version.is_some() || run.trace.is_ok() {
            agents.entry(version).or_default().insert(&run.agent);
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
        let mut rows =
            vec![["Harness", "Agent", "Traces", "Unreadable", "Missing"].map(str::to_owned)];
        rows.extend(self.runs.iter().map(|cell| {
            let [traces, unreadable, missing] =
                [cell.traces, cell.unreadable, cell.missing].map(|n| n.to_string());
            [
                shown(&cell.harness),
                shown(&cell.agent),
                traces,
                unreadable,
                missing,
            ]
        }));
        let width = |i: usize| rows.iter().map(|row| row[i].chars().count()).max();
        let widths: Vec<usize> = (0..5).filter_map(width).collect();
        for [harness, agent, counts @ ..] in &rows {
            write!(f, "\n  {harness:<0$}  {agent:<1$}", widths[0], widths[1])?;
            for (count, width) in counts.iter().zip(&widths[2..]) {
                write!(f, "  {count:>width$}")?;
            }
        }
        if !self.unreadable.is_empty() {
            f.write_str("\n\nThese traces cannot be read. They stay in the study as failed runs:")?;
        }
        for found in &self.unreadable {
            let cell = shown(&format!("{}/{}", found.harness, found.agent));
            write!(f, "\n  {} x {cell}: {}", found.traces, shown(&found.reason))?;
            write!(f, "\n      {}", examples(&found.examples, found.traces))?;
        }
        if self.ignored_files > 0 {
            let files = examples(&self.ignored_examples, self.ignored_files);
            write!(
                f,
                "\n\nIgnored {} files that are not traces: {files}",
                self.ignored_files
            )?;
        }
        for warning in &self.warnings {
            write!(f, "\n\nWarning: {}", shown(warning))?;
        }
        Ok(())
    }
}

fn examples(names: &[String], of: usize) -> String {
    let more = if of > names.len() { ", ..." } else { "" };
    let names: Vec<String> = names.iter().map(|name| shown(name)).collect();
    names.join(", ") + more
}

/// A name from someone else's file, without characters that could change what a terminal shows.
fn shown(name: &str) -> String {
    let mut safe = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_control() {
            let _ = write!(safe, "{}", c.escape_default());
        } else {
            safe.push(c);
        }
    }
    safe
}
