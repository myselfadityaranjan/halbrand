//! Whether two versions can be compared at all.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::page::{count, listed, name};
use super::tasks::Tasks;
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
    /// Both the agent and the version of its harness changed.
    TwoChanges {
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
            Self::TwoChanges { harness, old, new } => format!(
                "Both the agent and its harness changed: {} went from {} to {}. Nothing shows which \
                 of the two a difference comes from.",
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
            Self::TwoChanges { .. } => {
                "Change one at a time, or say that the harness is part of the change. The answer is \
                 then about both together."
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
    if old.agent != new.agent && !with_harness {
        if let Some((harness, [old, new])) = harness_changes(versions).into_iter().next() {
            return Some(Unfair::TwoChanges { harness, old, new });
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
    same_runs(tasks).then_some(Unfair::SameRuns)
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

/// Agents do not repeat themselves to the last action on many tasks.
fn same_runs(tasks: &Tasks) -> bool {
    let same = |a: &Run, b: &Run| {
        (a.completed, a.score, a.cost_usd) == (b.completed, b.score, b.cost_usd)
            && a.actions == b.actions
            && a.features == b.features
    };
    let recorded = |runs: &[&Run]| runs.iter().any(|run| !run.actions.is_empty());
    tasks
        .values()
        .filter(|both| recorded(&both.runs[0]))
        .count()
        >= MIN_TASKS
        && tasks.values().all(|both| {
            let [old, new] = &both.runs;
            old.len() == new.len() && old.iter().all(|a| new.iter().any(|b| same(a, b)))
        })
}
