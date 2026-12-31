//! Whether two versions can be compared at all.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::text::count;
use serde::Serialize;

use super::page::{listed, name};
use super::tasks::{by_content, Both, Tasks};
use super::{HarnessRuns, Version};
use crate::check::MIN_TASKS;
use crate::runs::Run;

/// Why a comparison would say nothing about the change that was made to the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Unfair {
    /// Most tasks that both versions ran have no two runs, one of each, in the same harness.
    DifferentHarness {
        /// The harnesses of the old version.
        old: Vec<String>,
        /// The harnesses of the new version.
        new: Vec<String>,
    },
    /// Most tasks have no two runs in the same version of the harness, and nobody said that this is
    /// part of the change.
    HarnessChanged {
        /// The harness that changed.
        harness: String,
        /// The runs of the old version in each version of it.
        old: Vec<HarnessRuns>,
        /// The runs of the new version in each version of it.
        new: Vec<HarnessRuns>,
    },
    /// The two versions have no task in common.
    NoSharedTasks,
    /// Fewer than half of all tasks were run by both versions.
    DifferentTasks {
        /// Tasks that both versions ran. A task counts once for each harness.
        shared: usize,
        /// Tasks that only the old version ran.
        only_old: usize,
        /// Tasks that only the new version ran.
        only_new: usize,
    },
    /// Every run of one version is also there as a run of the other.
    SameRuns,
}

impl Unfair {
    /// The reason as a sentence.
    pub fn finding(&self) -> String {
        match self {
            Self::DifferentHarness { old, new } => format!(
                "Most tasks did not run in the same harness, so any difference could come from the \
                 harness: the old version ran in {} and the new one in {}.",
                names(old),
                names(new)
            ),
            Self::HarnessChanged { harness, old, new } => format!(
                "The harness changed as well: {} went from {} to {}. Nothing shows whether a \
                 difference comes from the agent or from its harness.",
                name(harness),
                in_versions(old),
                in_versions(new)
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

    /// What to do about it.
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

/// `1.0`, or `1.0 (99 runs) and 2.0 (1 run)`.
pub fn in_versions(runs: &[HarnessRuns]) -> String {
    let version = |of: &HarnessRuns| {
        of.version
            .as_deref()
            .map_or("no known version".into(), name)
    };
    let shown = |of: &HarnessRuns| match runs.len() {
        1 => version(of),
        _ => format!("{} ({})", version(of), count(of.runs, "run")),
    };
    listed(&runs.iter().map(shown).collect::<Vec<_>>())
}

/// Takes out the runs in harnesses where the versions have no task in common, and says how many there
/// were of each version. They stay if there is no task in common at all.
pub fn leave_out_other_harnesses(
    runs: [&mut Vec<Run>; 2],
) -> Result<BTreeMap<String, [usize; 2]>, Unfair> {
    let [old, new] = runs.each_ref().map(|runs| {
        let ran = runs.iter().map(|run| [&*run.task, &*run.harness]);
        ran.collect::<BTreeSet<[&str; 2]>>()
    });
    let names = |ran: &BTreeSet<[&str; 2]>, which: usize| -> BTreeSet<String> {
        ran.iter().map(|names| names[which].to_string()).collect()
    };
    let together = &old & &new;
    let shared = names(&old, 0).intersection(&names(&new, 0)).count();
    if shared > 2 * names(&together, 0).len() {
        return Err(Unfair::DifferentHarness {
            old: names(&old, 1).into_iter().collect(),
            new: names(&new, 1).into_iter().collect(),
        });
    }
    let kept = names(&together, 1);
    let mut left_out: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    if kept.is_empty() {
        return Ok(left_out);
    }
    for (v, runs) in runs.into_iter().enumerate() {
        for run in runs.iter().filter(|run| !kept.contains(&run.harness)) {
            left_out.entry(run.harness.clone()).or_default()[v] += 1;
        }
        runs.retain(|run| kept.contains(&run.harness));
    }
    Ok(left_out)
}

/// `partial` says that tasks were left out on purpose.
pub fn unfair(versions: [&Version; 2], tasks: &Tasks, partial: bool) -> Option<Unfair> {
    let [old, new] = versions;
    for harness in old.harnesses.keys() {
        let ran = tasks.values().filter(|both| both.harness == harness);
        let shared = ran.filter(|both| both.ran(0) > 0 && both.ran(1) > 0);
        let (apart, together): (Vec<_>, Vec<_>) = shared.partition(|both| both.runs[0].is_empty());
        if apart.len() > together.len() {
            return Some(Unfair::HarnessChanged {
                harness: harness.clone(),
                old: old.harnesses[harness].clone(),
                new: new.harnesses[harness].clone(),
            });
        }
    }
    let run_by = |v: usize| tasks.values().filter(move |both| both.ran(v) > 0);
    let shared = run_by(0).filter(|both| both.ran(1) > 0).count();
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

/// The harnesses that are known to have run in several versions, with the runs in each.
pub fn harness_changes([old, new]: [&Version; 2]) -> BTreeMap<String, [Vec<HarnessRuns>; 2]> {
    let both = old.harnesses.iter().filter_map(|(harness, old)| {
        let new = new.harnesses.get(harness)?;
        let mut known = old.iter().chain(new).filter_map(|of| of.version.as_ref());
        let first = known.next()?;
        let several = known.any(|version| version != first);
        several.then(|| (harness.clone(), [old.clone(), new.clone()]))
    });
    both.collect()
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
