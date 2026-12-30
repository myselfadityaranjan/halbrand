//! Compares every two agents in every two harnesses, and says what follows from it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

use rayon::prelude::*;
use serde::Deserialize;

use crate::estimate::{real, Estimate};
use crate::paired::{divided, resampled, Rates, Side};
use crate::report::{
    AtCutoff, Comparison, HarnessEffect, Report, ScoreComparison, ScoreVerdict, Verdict,
};
use crate::runs::{CheckError, Measure, Pair, Run, Runs, Shared};

/// A drop of 10 points matters. Fixed before the first study on real traces.
pub const NOTABLE: f64 = 0.10;
/// Fewer independent tasks than this cannot be divided into parts to learn from and to test on.
pub const MIN_TASKS: usize = 10;

/// The runs of a study, and what to ask about them.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Study {
    /// Every two of these are compared.
    pub agents: Vec<String>,
    pub measures: Vec<Measure>,
    /// What the cutoffs count, such as "steps" or "ms".
    pub unit: String,
    pub runs: Vec<Run>,
    /// Tasks that are kept for a later test and are not among the runs.
    #[serde(default)]
    pub tasks_held_back: usize,
    pub seed: u64,
}

/// How much work goes into the uncertainty. More is steadier and slower.
#[derive(Debug, Clone, Copy)]
pub struct Effort {
    /// How many ways to divide the tasks into parts.
    pub divisions: usize,
    /// How many studies with other tasks to imitate.
    pub resamples: usize,
}

impl Default for Effort {
    fn default() -> Self {
        Self {
            divisions: 20,
            resamples: 200,
        }
    }
}

#[derive(Clone, Copy)]
struct Settings<'a> {
    measures: &'a [Measure],
    seed: u64,
    effort: Effort,
    /// Set from another thread when nobody waits for the result any more.
    stop: &'a AtomicBool,
}

impl Settings<'_> {
    fn resample<const N: usize>(&self, sides: &[Side; N], groups: usize) -> Resampled<N> {
        Resampled::new(sides, groups, self.seed, self.effort, self.stop)
    }
}

/// Asks for every two agents whether a difference between them could be about their harness.
pub fn check(study: Study, effort: Effort) -> Result<Report, CheckError> {
    check_until(study, effort, &AtomicBool::new(false))
}

/// Like [`check`], but gives up soon after another thread sets `stop`.
pub fn check_until(study: Study, effort: Effort, stop: &AtomicBool) -> Result<Report, CheckError> {
    let Study {
        agents,
        measures,
        unit,
        mut runs,
        tasks_held_back,
        seed,
    } = study;
    let (agents, measures) = (&agents[..], &measures[..]);
    let settings = Settings {
        measures,
        seed,
        effort,
        stop,
    };
    if agents.len() < 2 {
        return Err(CheckError::OneAgent);
    }
    let without_actions = runs.iter().filter(|r| r.completed && !r.acted()).count();
    name_versions(&mut runs);
    let scored = Runs::new(runs.iter().filter(|r| r.score.is_some()), measures)?;
    let acted = Runs::new(runs.iter().filter(|r| r.completed && r.acted()), measures)?;
    if acted.is_empty() && scored.is_empty() {
        return Err(CheckError::NoRuns);
    }

    let mut comparisons: Vec<Comparison> = questions(agents, &acted)
        .into_par_iter()
        .map(|(pair, harnesses)| compare(&acted, pair, &harnesses, settings))
        .collect();
    let tests = comparisons.iter().flat_map(|c| &c.steps);
    let p: Vec<f64> = tests.map(|s| s.p).collect();
    let mut found = real(&p).into_iter();
    for comparison in &mut comparisons {
        for step in &mut comparison.steps {
            step.real = found.next().unwrap_or(false);
        }
        comparison.judge();
    }

    let mut scores: Vec<ScoreComparison> = questions(agents, &scored)
        .into_iter()
        .filter_map(|(pair, harnesses)| compare_scores(&scored, pair, &harnesses))
        .collect();
    let p: Vec<f64> = scores.iter().map(|s| s.p).collect();
    let scale = score_scale(&runs);
    for (score, real) in scores.iter_mut().zip(real(&p)) {
        score.judge(real, scale);
    }

    let effects = agents.par_iter().flat_map_iter(|agent| {
        let harnesses: Vec<&str> = acted.harnesses(agent).into_iter().collect();
        let effect = |h| harness_effect(&acted, agent, h, settings);
        two_of(&harnesses)
            .into_iter()
            .filter_map(effect)
            .collect::<Vec<_>>()
    });
    let harness_effects = effects.collect();
    if stop.load(Ordering::Relaxed) {
        return Err(CheckError::Stopped);
    }
    Ok(Report {
        harness_effects,
        versions: versions(agents, &acted),
        tests: comparisons.iter().map(|c| c.steps.len()).sum::<usize>() + scores.len(),
        comparisons,
        scores,
        without_actions,
        unit,
        tasks_held_back,
    })
}

/// Agents that ran in several versions of a harness can be compared across them, so each version
/// then counts as a harness of its own.
fn name_versions(runs: &mut [Run]) {
    let mut agents: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for run in runs.iter() {
        if let Some(version) = &run.harness_version {
            let key = (run.harness.clone(), version.clone());
            agents.entry(key).or_default().insert(run.agent.clone());
        }
    }
    let mut shared: BTreeMap<String, usize> = BTreeMap::new();
    for ((harness, _), agents) in agents {
        *shared.entry(harness).or_default() += usize::from(agents.len() > 1);
    }
    for run in runs {
        if shared.get(&run.harness).is_some_and(|n| *n > 1) {
            let version = run.harness_version.as_deref();
            run.harness = format!("{} {}", run.harness, version.unwrap_or("(version unknown)"));
        }
    }
}

type Question<'a> = ([&'a str; 2], Vec<&'a str>);

/// Every two agents, once for each two harnesses that both of them used.
fn questions<'a>(agents: &'a [String], runs: &Runs<'a>) -> Vec<Question<'a>> {
    let names: Vec<&str> = agents.iter().map(String::as_str).collect();
    let mut found = Vec::new();
    for pair in two_of(&names) {
        let theirs = runs.harnesses(pair[1]);
        let shared = runs.harnesses(pair[0]).into_iter();
        let shared: Vec<&str> = shared.filter(|h| theirs.contains(h)).collect();
        match shared.len() {
            0 | 1 => found.push((pair, shared)),
            _ => found.extend(two_of(&shared).into_iter().map(|h| (pair, h.to_vec()))),
        }
    }
    found
}

fn two_of<'a>(names: &[&'a str]) -> Vec<[&'a str; 2]> {
    let pairs = names
        .iter()
        .enumerate()
        .flat_map(|(i, a)| names[i + 1..].iter().map(|b| [*a, *b]));
    pairs.collect()
}

fn compare(runs: &Runs, agents: [&str; 2], harnesses: &[&str], settings: Settings) -> Comparison {
    let ran_in = |agent: &str| {
        runs.harnesses(agent)
            .into_iter()
            .map(String::from)
            .collect()
    };
    let mut result = Comparison {
        agents: agents.map(String::from),
        harnesses: harnesses.iter().map(|h| h.to_string()).collect(),
        ran_in: agents.map(ran_in),
        versions_apart: harnesses
            .iter()
            .map(|h| versions_apart(runs, agents, h))
            .collect(),
        tasks: 0,
        runs: 0,
        runs_left_out: [0, 0],
        steps: Vec::new(),
        verdict: Verdict::Unclear,
    };
    let &[x, y] = harnesses else { return result };
    let pairs: [Pair; 2] = [x, y].map(|h| agents.map(|a| runs.of(a, h)));
    let shared = Shared::new(&pairs);
    result.tasks = shared.groups;
    result.runs = pairs.iter().map(|p| shared.runs(*p)).sum();
    result.runs_left_out = shared.left_out(&pairs);
    if shared.groups < MIN_TASKS {
        return result;
    }
    let used = shared.measures(&pairs, settings.measures);
    let sides = pairs.map(|pair| shared.side(pair, &used));
    let rates = settings.resample(&sides, shared.groups);
    for (i, group) in used.iter().enumerate() {
        let drop = rates.estimate(i, |r| (r[0][0] + r[1][1] - r[1][0] - r[0][1]) / 2.0);
        result.steps.push(AtCutoff {
            cutoff: settings.measures[group[0]].cutoff,
            views: group
                .iter()
                .map(|&m| settings.measures[m].view.clone())
                .collect(),
            within: [0, 1].map(|h| rates.estimate(i, |r| r[h][h])),
            across: [0, 1].map(|h| rates.estimate(i, |r| r[1 - h][h])),
            within_mean: Some(rates.estimate(i, |r| (r[0][0] + r[1][1]) / 2.0)),
            p: drop.p_above_zero(),
            drop,
            real: false,
        });
    }
    result
}

/// How well one agent's runs of the same task in two harnesses can be told apart.
fn harness_effect(
    runs: &Runs,
    agent: &str,
    harnesses: [&str; 2],
    settings: Settings,
) -> Option<HarnessEffect> {
    let pair: Pair = harnesses.map(|h| runs.of(agent, h));
    let shared = Shared::new(&[pair]);
    if shared.groups < MIN_TASKS {
        return None;
    }
    let used = shared.measures(&[pair], settings.measures);
    let sides = [shared.side(pair, &used)];
    let rates = settings.resample(&sides, shared.groups);
    Some(HarnessEffect {
        agent: agent.into(),
        harnesses: harnesses.map(String::from),
        tasks: shared.groups,
        cutoffs: used
            .iter()
            .map(|m| settings.measures[m[0]].cutoff)
            .collect(),
        told_apart: (0..used.len())
            .map(|i| rates.estimate(i, |r| r[0][0]))
            .collect(),
    })
}

/// How often runs are told apart, for many ways to divide the tasks and for other tasks.
pub(crate) struct Resampled<const N: usize> {
    divided: Vec<Vec<Rates<N>>>,
    resampled: Vec<Vec<Rates<N>>>,
    groups: usize,
}

impl<const N: usize> Resampled<N> {
    pub(crate) fn new(
        sides: &[Side; N],
        groups: usize,
        seed: u64,
        effort: Effort,
        stop: &AtomicBool,
    ) -> Self {
        Self {
            divided: divided(sides, groups, effort.divisions, seed, stop),
            resampled: resampled(sides, groups, effort.resamples, seed, stop),
            groups,
        }
    }

    pub(crate) fn estimate(&self, cutoff: usize, number: impl Fn(&Rates<N>) -> f64) -> Estimate {
        let of = |all: &[Vec<Rates<N>>]| all.iter().map(|r| number(&r[cutoff])).collect::<Vec<_>>();
        Estimate::from_resamples(&of(&self.divided), &of(&self.resampled), self.groups)
    }
}

/// Does the gap between two agents' scores change with the harness?
fn compare_scores(runs: &Runs, agents: [&str; 2], harnesses: &[&str]) -> Option<ScoreComparison> {
    let &[x, y] = harnesses else { return None };
    let pairs: [Pair; 2] = [x, y].map(|h| agents.map(|a| runs.of(a, h)));
    let shared = Shared::new(&pairs);
    if shared.groups < MIN_TASKS {
        return None;
    }
    let scores = pairs.map(|pair| {
        pair.map(|tasks| {
            shared.per_group(|task| {
                let scores = tasks[task].iter().filter_map(|r| r.score);
                scores.sum::<f64>() / tasks[task].len() as f64
            })
        })
    });
    let minus = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a - b).collect::<Vec<f64>>();
    let gaps = [0, 1].map(|h| minus(&scores[h][0], &scores[h][1]));
    let change = Estimate::from_groups(&minus(&gaps[0], &gaps[1]));
    Some(ScoreComparison {
        agents: agents.map(String::from),
        harnesses: [x, y].map(String::from),
        tasks: shared.groups,
        means: [0, 1].map(|h| [0, 1].map(|a| Estimate::from_groups(&scores[h][a]))),
        gaps: [0, 1].map(|h| Estimate::from_groups(&gaps[h])),
        change,
        p: change.p_not_zero(),
        verdict: ScoreVerdict::Unclear,
    })
}

/// 1 for scores between 0 and 1. Other scores are read on the scale that the study shows.
fn score_scale(runs: &[Run]) -> f64 {
    let scores = runs.iter().filter_map(|r| r.score);
    let (low, high) = scores.fold((0.0_f64, 1.0_f64), |(l, h), s| (l.min(s), h.max(s)));
    high - low
}

/// Whether two agents ran in different versions of a harness, as far as that is recorded.
fn versions_apart(runs: &Runs, agents: [&str; 2], harness: &str) -> bool {
    let [a, b] = agents.map(|agent| runs.versions(agent, harness));
    !a.contains(&None) && !b.contains(&None) && a.is_disjoint(&b)
}

type Versions = BTreeMap<String, BTreeMap<String, Vec<Option<String>>>>;

fn versions(agents: &[String], runs: &Runs) -> Versions {
    let mut found = Versions::new();
    for agent in agents {
        for harness in runs.harnesses(agent) {
            let seen = runs.versions(agent, harness).into_iter();
            found
                .entry(harness.into())
                .or_default()
                .insert(agent.clone(), seen.map(|v| v.map(String::from)).collect());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_have_the_scale_that_the_study_shows() {
        let scale = |scores: &[f64]| {
            let run = |score: &f64| Run {
                agent: "A".into(),
                harness: "X".into(),
                harness_version: None,
                task: "t".into(),
                group: "t".into(),
                completed: true,
                features: Vec::new(),
                score: Some(*score),
                cost_usd: None,
                actions: BTreeMap::new(),
            };
            score_scale(&scores.iter().map(run).collect::<Vec<_>>())
        };
        assert_eq!(scale(&[0.2, 0.9]), 1.0);
        assert_eq!(scale(&[0.0, 62.0, 100.0]), 100.0);
        assert_eq!(scale(&[-5.0, 3.0]), 8.0);
        assert_eq!(scale(&[]), 1.0);
    }
}
