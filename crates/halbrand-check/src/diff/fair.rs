//! Whether two versions can be compared at all.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::text::{count, listed};
use serde::Serialize;

use super::page::name;
use super::tasks::{by_content, Both, Tasks};
use super::Version;
use crate::check::MIN_TASKS;
use crate::runs::Run;

/// Why a comparison would say nothing about the change that was made to the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Unfair {
    /// The versions did not run in the same harnesses.
    DifferentHarness {
        old: Vec<String>,
        new: Vec<String>,
    },
    /// The harness ran in another version, and nobody said that this is part of the change.
    HarnessChanged {
        harness: String,
        old: Vec<String>,
        new: Vec<String>,
    },
    NoSharedTasks,
    /// Fewer than half of all tasks were run by both versions.
    DifferentTasks {
        shared: usize,
        only_old: usize,
        only_new: usize,
    },
    /// Every run of one version is also there as a run of the other.
    SameRuns,
}

impl Unfair {
    pub fn finding(&self) -> String {
        match self {
            Self::DifferentHarness { old, new } => format!(
                "The old version ran in {} and the new one in {}, so any difference could come from \
                 the harness.",
                names(old),
                names(new)
            ),
            Self::HarnessChanged { harness, old, new } => format!(
                "The harness changed as well: {} went from {} to {}. Nothing shows whether a \
                 difference comes from the agent or from its harness.",
                name(harness),
                names(old),
                names(new)
            ),
            Self::NoSharedTasks => "The two versions have no task in common.".into(),
            Self::DifferentTasks {
                shared,
                only_old,
                only_new,
            } => format!(
                "The two versions ran different tasks. They share {}, but {} only in the old version \
                 and {} only in the new one.",
                count(*shared, "task"),
                ran(*only_old),
                ran(*only_new)
            ),
            Self::SameRuns => "Every run of the new version is also a run of the old one, with the \
                               same actions, score and cost."
                .into(),
        }
    }

    pub fn advice(&self) -> &'static str {
        match self {
            Self::DifferentHarness { .. } => "Run both versions in the same harness.",
            Self::HarnessChanged { .. } => {
                "Run both versions in the same version of the harness, or say that the harness is \
                 part of the change. The answer is then about both together."
            }
            Self::NoSharedTasks => {
                "Run both versions on the same tasks, and give a task the same name in both."
            }
            Self::DifferentTasks { .. } => {
                "Run both versions on the same tasks. If tasks were left out on purpose, say so. Only \
                 the shared ones are then compared."
            }
            Self::SameRuns => "Check that the new version was run, and that its runs were read.",
        }
    }
}

fn ran(tasks: usize) -> String {
    format!(
        "{tasks} {}",
        if tasks == 1 { "was run" } else { "were run" }
    )
}

fn names(names: &[String]) -> String {
    listed(&names.iter().map(|n| name(n)).collect::<Vec<_>>())
}

/// `partial` says that tasks were left out on purpose, and `with_harness` that a new version of the
/// harness is part of the change.
pub fn unfair(
    versions: [&Version; 2],
    tasks: &Tasks,
    partial: bool,
    with_harness: bool,
) -> Option<Unfair> {
    let [old, new] = versions;
    if !old.harnesses.keys().eq(new.harnesses.keys()) {
        let names = |v: &Version| v.harnesses.keys().cloned().collect();
        return Some(Unfair::DifferentHarness {
            old: names(old),
            new: names(new),
        });
    }
    if !with_harness {
        if let Some((harness, [old, new])) = harness_changes(versions).into_iter().next() {
            return Some(Unfair::HarnessChanged { harness, old, new });
        }
    }
    let run_by = |v: usize| tasks.values().filter(move |both| !both.runs[v].is_empty());
    let shared = run_by(0).filter(|both| !both.runs[1].is_empty()).count();
    if shared == 0 {
        return Some(Unfair::NoSharedTasks);
    }
    if shared * 2 < tasks.len() && !partial {
        return Some(Unfair::DifferentTasks {
            shared,
            only_old: run_by(0).count() - shared,
            only_new: run_by(1).count() - shared,
        });
    }
    (same_runs(tasks) && recognisable(tasks)).then_some(Unfair::SameRuns)
}

/// The harnesses that are known to have run in other versions, with these.
pub fn harness_changes([old, new]: [&Version; 2]) -> BTreeMap<String, [Vec<String>; 2]> {
    let mut found = BTreeMap::new();
    for (harness, versions) in &old.harnesses {
        let known = [Some(versions), new.harnesses.get(harness)].map(|versions| {
            let known: BTreeSet<&String> = versions.into_iter().flatten().flatten().collect();
            known.into_iter().cloned().collect::<Vec<String>>()
        });
        if known.iter().all(|k| !k.is_empty()) && known[0] != known[1] {
            found.insert(harness.clone(), known);
        }
    }
    found
}

/// Whether every run of one version looks like a run of the other, on tasks where more than a score
/// was recorded.
pub fn same_runs(tasks: &Tasks) -> bool {
    let recorded = |both: &&Both| {
        let mut old = both.runs[0].iter();
        old.any(|run| !run.actions.is_empty() || run.cost_usd.is_some())
    };
    // The runs of a task are sorted, so equal ones are in the same place.
    let same = |both: &Both| {
        let [old, new] = &both.runs;
        old.len() == new.len() && old.iter().zip(new).all(|(a, b)| by_content(a, b).is_eq())
    };
    tasks.values().filter(recorded).count() >= MIN_TASKS && tasks.values().all(same)
}

/// Whether so much was recorded that ten runs all differ. An agent that always does the same few
/// things looks the same in every run, and that does not make it the same run.
fn recognisable(tasks: &Tasks) -> bool {
    let mut different: Vec<&Run> = Vec::new();
    for run in tasks.values().flat_map(|both| &both.runs[0]) {
        if different.iter().all(|other| by_content(run, other).is_ne()) {
            different.push(run);
        }
        if different.len() == MIN_TASKS {
            return true;
        }
    }
    false
}
