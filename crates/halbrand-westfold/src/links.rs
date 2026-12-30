//! Which agents can be compared with each other, judged by the runners they share.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::text::{count, listed};
use serde::{Deserialize, Serialize};

/// How the runners link the agents of a study.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentLinks {
    /// Agents without a single run.
    pub absent: Vec<String>,
    /// The agents that did run, in sets that share no runner. One set means that all of them can
    /// be compared, directly or through a chain of others.
    pub islands: Vec<Vec<String>>,
    /// All agents stay linked even if only the runners are counted under which both agents have
    /// at least this many runs. Zero if they are not linked at all.
    pub weakest: usize,
}

impl AgentLinks {
    /// Whether no difference between runners can be mistaken for one between agents.
    pub fn linked(&self) -> bool {
        self.islands.len() < 2
    }

    /// Which agents share no runner: `A and B share no runner with C`.
    pub fn gap(&self) -> Option<String> {
        match &self.islands[..] {
            [] | [_] => None,
            [a, b] if a.len() == 1 && b.len() == 1 => {
                Some(format!("{} and {} share no runner", a[0], b[0]))
            }
            [first, others @ ..] => {
                let verb = if first.len() == 1 { "shares" } else { "share" };
                let others = listed(&others.concat());
                Some(format!("{} {verb} no runner with {others}", listed(first)))
            }
        }
    }

    /// Why no model can learn from these runs, if some agent has none.
    pub(crate) fn never_seen(&self) -> Option<String> {
        let without = match self.absent.len() {
            0 => return None,
            1 => "it",
            _ => "them",
        };
        Some(format!(
            "there is no usable fit trial of {}, and a model cannot name what it never saw; \
             collect complete trials with a label and a context record, or make a study without \
             {without}",
            listed(&self.absent)
        ))
    }
}

/// Links `candidates` through their runs, given as (candidate, runner).
pub fn link_agents<'a>(
    candidates: &'a [String],
    runs: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> AgentLinks {
    let mut cells: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for run in runs {
        *cells.entry(run).or_default() += 1;
    }
    let ran: BTreeSet<&str> = cells.keys().map(|(agent, _)| *agent).collect();
    let (present, absent): (Vec<&str>, Vec<&str>) = candidates
        .iter()
        .map(String::as_str)
        .partition(|agent| ran.contains(agent));
    let at_least = |n: usize| {
        let mut runners: BTreeMap<&str, BTreeSet<&str>> = present
            .iter()
            .map(|agent| (*agent, BTreeSet::new()))
            .collect();
        for ((agent, runner), count) in &cells {
            if let Some(used) = runners.get_mut(agent).filter(|_| *count >= n) {
                used.insert(runner);
            }
        }
        islands(runners)
    };
    let counts: BTreeSet<usize> = cells.values().copied().collect();
    let linked_by = counts.into_iter().rev().find(|n| at_least(*n).len() < 2);
    AgentLinks {
        absent: absent.into_iter().map(str::to_owned).collect(),
        islands: at_least(1)
            .into_iter()
            .map(|agents| agents.into_iter().map(str::to_owned).collect())
            .collect(),
        weakest: linked_by.unwrap_or(0),
    }
}

/// With fewer runs than this under a shared runner, a model may still learn the runner.
const ENOUGH_RUNS: usize = 5;

/// What a model could learn wrongly from the runs it is about to be fitted on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FitProblems {
    /// Agents that the model could never name.
    pub absent: Option<String>,
    /// Agents that share no runner, so that the model could name the runner instead.
    pub confounded: Option<String>,
    /// Agents that hardly share a runner.
    pub weak: Option<String>,
}

/// Judges the runs that a model learns from, given as (candidate, runner).
pub fn check_fit<'a>(
    candidates: &'a [String],
    runs: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> FitProblems {
    let links = link_agents(candidates, runs);
    let weak = links.linked() && links.weakest < ENOUGH_RUNS && links.islands.concat().len() > 1;
    FitProblems {
        absent: links.never_seen(),
        confounded: links
            .gap()
            .map(|gap| format!("in the usable fit trials, {gap}")),
        weak: weak.then(|| {
            format!(
                "some agents are linked to the others by only {} under a shared runner, so a model \
                 may still learn the runner; collect at least {ENOUGH_RUNS}",
                count(links.weakest, "usable fit trial")
            )
        }),
    }
}

/// Sorts agents into sets that share no runner with each other.
fn islands<'a>(runners: BTreeMap<&'a str, BTreeSet<&'a str>>) -> Vec<BTreeSet<&'a str>> {
    let mut found: Vec<(BTreeSet<&str>, BTreeSet<&str>)> = Vec::new();
    for (agent, used) in runners {
        let mut merged = (BTreeSet::from([agent]), used);
        // One agent can join several sets that were apart until now.
        found.retain(|(agents, runners)| {
            let apart = runners.is_disjoint(&merged.1);
            if !apart {
                merged.0.extend(agents);
                merged.1.extend(runners);
            }
            apart
        });
        found.push(merged);
    }
    let mut sets: Vec<BTreeSet<&str>> = found.into_iter().map(|(agents, _)| agents).collect();
    sets.sort();
    sets
}
