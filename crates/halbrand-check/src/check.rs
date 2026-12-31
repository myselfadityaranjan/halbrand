//! Compares every two agents in every two harnesses, and says what follows from it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::atomic::Ordering;

use rayon::prelude::*;
use serde::Deserialize;

use crate::estimate::{real, Estimate};
use crate::paired::{divided, resampled, Rates, Side};
use crate::questions::{left_out, not_compared, places_of, questions, Place, Question};
use crate::report::{
    Answer, AtCutoff, Comparison, FailedRuns, HarnessEffect, LengthAlone, Report, ScoreComparison,
    ScoreVerdict, Verdict, WholeRuns,
};
use crate::runs::{CheckError, Measure, Pair, Run, Runs, Shared, Tasks};
use crate::watch::{unwatched, Parts, Watch, Work};

/// A drop of 10 points matters. Fixed before the first study on real traces.
pub const NOTABLE: f64 = 0.10;
/// Fewer independent tasks than this cannot be divided into parts to learn from and to test on.
pub const MIN_TASKS: usize = 10;
/// With fewer independent tasks than this, no answer is a no.
pub(crate) const MIN_TASKS_FOR_NO: usize = 30;

/// The runs of a study, and what to ask about them.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Study {
    /// Every two of these are compared.
    pub agents: Vec<String>,
    /// What was looked at in each run, one entry for each table of features.
    pub measures: Vec<Measure>,
    /// What the cutoffs count, such as "steps" or "ms".
    pub unit: String,
    /// The runs of all agents.
    pub runs: Vec<Run>,
    /// Tasks that are kept for a later test and are not among the runs.
    #[serde(default)]
    pub tasks_held_back: usize,
    /// How many tasks the groups hold, if the study names groups of related tasks.
    #[serde(default)]
    pub tasks_in_groups: Option<usize>,
    /// Makes the division of the tasks repeatable.
    pub seed: u64,
}

/// How much work goes into the uncertainty. More is steadier and slower.
#[derive(Debug, Clone, Copy)]
pub struct Effort {
    /// How many ways to divide the tasks into parts.
    pub divisions: usize,
    /// How many studies with other tasks to imitate.
    pub resamples: usize,
    /// How many of them are enough where they leave no doubt about the answer.
    pub if_clear: usize,
}

impl Effort {
    pub(crate) fn rounds(&self) -> usize {
        self.divisions + self.resamples.max(self.if_clear)
    }

    fn rounds_if_clear(&self) -> usize {
        self.divisions + self.if_clear
    }
}

impl Default for Effort {
    fn default() -> Self {
        Self {
            divisions: 20,
            resamples: 200,
            if_clear: 50,
        }
    }
}

#[derive(Clone, Copy)]
struct Settings<'a> {
    measures: &'a [Measure],
    seed: u64,
    effort: Effort,
    /// No more tests than this are made.
    tests: usize,
    work: &'a Work<'a>,
}

impl Settings<'_> {
    /// Learns as often as a clear answer needs.
    fn learn<'s, const N: usize>(
        &self,
        sides: &'s [Side; N],
        groups: usize,
        work: &'s Parts<'s>,
    ) -> Resampled<'s, N> {
        let mut rates = Resampled::new(sides, groups, self.seed, self.effort, work);
        rates.resample(self.effort.if_clear);
        rates
    }
}

/// Asks for every two agents whether a difference between them could be about their harness.
pub fn check(study: Study, effort: Effort) -> Result<Report, CheckError> {
    unwatched(|watch| check_watched(study, effort, watch))
}

/// Like [`check`], for somebody who may stop it, or wants to know how far it is.
pub fn check_watched(study: Study, effort: Effort, watch: Watch) -> Result<Report, CheckError> {
    let Study {
        agents,
        measures,
        unit,
        runs,
        tasks_held_back,
        tasks_in_groups,
        seed,
    } = study;
    let (agents, measures) = (&agents[..], &measures[..]);
    if agents.len() < 2 {
        return Err(CheckError::OneAgent);
    }
    let without_actions = runs.iter().filter(|r| r.completed && !r.acted());
    let why_without_actions = most_frequent(without_actions.clone().map(|r| &r.unusable));
    let without_actions = without_actions.count();
    let scored = Runs::new(runs.iter().filter(|r| r.score.is_some()), measures)?;
    let acted = Runs::new(runs.iter().filter(|r| r.completed && r.acted()), measures)?;
    if acted.is_empty() && scored.is_empty() {
        return Err(why_without_actions.map_or(CheckError::NoRuns, CheckError::NoneUsable));
    }

    let is_stopped = || watch.stop.load(Ordering::Relaxed);
    let asked = questions(agents, &acted, is_stopped);
    let effects = agents.iter().flat_map(|agent| {
        let places = places_of(agent, &acted).into_iter();
        places.map(move |places| (agent, places))
    });
    let effects: Vec<(&String, [Place; 2])> = effects.collect();
    let in_two_places = asked.iter().filter(|q| q.places.len() == 2).count();
    let parts = effort.rounds() * in_two_places + effort.rounds_if_clear() * effects.len();
    let work = Work::new(watch, parts);
    let cutoffs: BTreeSet<i64> = measures.iter().map(|m| m.cutoff).collect();
    let settings = Settings {
        measures,
        seed,
        effort,
        tests: cutoffs.len() * in_two_places,
        work: &work,
    };

    let groups: BTreeSet<&String> = runs.iter().map(|run| &run.group).collect();
    let tasks = groups.len();
    let mut comparisons: Vec<(Question, Comparison)> = asked
        .into_par_iter()
        .map(|question| {
            let found = compare(&acted, &question, settings);
            (question, found)
        })
        .collect();
    judge(&mut comparisons);
    let scale = Scale::of(&runs);
    let mut scores: Vec<(Question, ScoreComparison)> = questions(agents, &scored, is_stopped)
        .into_iter()
        .filter_map(|question| {
            let found = compare_scores(&question, question.runs(&scored), scale)?;
            Some((question, found))
        })
        .collect();
    judge_scores(&mut scores, scale.range);
    let failed_too = |r: &&Run| r.score.is_some() || !r.completed;
    let with_failed = Runs::unchecked(runs.iter().filter(failed_too));
    for (question, score) in &mut scores {
        let pairs = question.runs_with_others(&with_failed);
        if let Some(change) = compare_scores(question, pairs, scale).map(|s| s.change) {
            score.allow_for_failed_runs(change, scale.range);
        }
    }
    let steps = comparisons.iter().map(|(_, c)| c.steps.len());
    let tests = steps.sum::<usize>() + scores.len();
    comparisons.retain(|(question, c)| question.is_worth(c.verdict.answer()));
    scores.retain(|(question, s)| question.is_worth(s.verdict.answer()));
    let started = Runs::unchecked(&runs);
    for (question, comparison) in &mut comparisons {
        if comparison.verdict.answer() == Answer::CannotTell && question.places.len() == 2 {
            let both = Shared::new(&question.in_all_versions().runs(&started));
            comparison.count_tasks_needed(both.groups(), tasks, tasks_held_back, settings.tests);
        }
    }
    let mut left = left_out(&scored, scores.iter().map(|(question, _)| question));
    for (key, runs) in left_out(&acted, comparisons.iter().map(|(q, _)| q)) {
        left.entry(key).or_default().extend(runs);
    }

    let harness_effects = effects
        .into_par_iter()
        .filter_map(|(agent, places)| harness_effect(&acted, agent, places, settings))
        .collect();
    if work.is_stopped() {
        return Err(CheckError::Stopped);
    }
    work.all_done();
    Ok(Report {
        harness_effects,
        versions: versions(agents, &acted),
        tests,
        comparisons: comparisons.into_iter().map(|(_, c)| c).collect(),
        scores: scores.into_iter().map(|(_, s)| s).collect(),
        not_compared: not_compared(left),
        without_actions,
        why_without_actions,
        failed_runs: failed_runs(&runs),
        unit,
        tasks,
        tasks_held_back,
        tasks_in_groups,
    })
}

/// Reaches the verdicts, allowing for the number of tests that were made.
fn judge(comparisons: &mut [(Question, Comparison)]) {
    let steps = comparisons.iter().flat_map(|(_, c)| &c.steps);
    let p: Vec<f64> = steps.map(|step| step.p).collect();
    let mut found = real(&p).into_iter();
    for (_, comparison) in comparisons {
        for step in &mut comparison.steps {
            step.real = found.next().unwrap_or(false);
        }
        comparison.judge();
    }
}

fn judge_scores(scores: &mut [(Question, ScoreComparison)], range: f64) {
    let p: Vec<f64> = scores.iter().map(|(_, s)| s.p).collect();
    for ((question, score), real) in scores.iter_mut().zip(real(&p)) {
        score.judge(real, range, question.mixes_versions);
    }
}

fn compare<'a>(runs: &Runs<'a>, question: &Question<'a>, settings: Settings) -> Comparison {
    let agents = question.agents;
    let ran_in = |agent: &str| {
        runs.harnesses(agent)
            .into_iter()
            .map(String::from)
            .collect()
    };
    let mut result = Comparison {
        agents: agents.map(String::from),
        harnesses: question.places.iter().map(Place::to_string).collect(),
        ran_in: agents.map(ran_in),
        versions_apart: Vec::new(),
        mixes_versions: question.mixes_versions,
        tasks: 0,
        runs: 0,
        runs_left_out: [0, 0],
        steps: Vec::new(),
        whole_runs: None,
        verdict: Verdict::Unclear,
        tasks_needed: None,
        enough_with_held_back: false,
    };
    let pairs = match <[Pair; 2]>::try_from(question.runs(runs)) {
        Ok(pairs) => pairs,
        Err(fewer) => {
            result.versions_apart = fewer.iter().map(|p| apart_in(p, runs)).collect();
            return result;
        }
    };
    let work = settings.work.parts(settings.effort.rounds());
    let shared = Shared::new(&pairs);
    result.versions_apart = pairs
        .iter()
        .map(|p| shared.versions_apart(p, runs))
        .collect();
    result.tasks = shared.groups();
    result.runs = pairs.iter().map(|p| shared.runs(p)).sum();
    // A run in another version is not without a partner. The report says what happened to it.
    let whole = Shared::new(&question.in_all_versions().runs(runs));
    result.runs_left_out = whole.left_out(&question.runs_with_others(runs));
    if shared.groups() < MIN_TASKS || work.is_stopped() {
        return result;
    }
    let used = shared.measures(&pairs, settings.measures);
    let long = shared.long_runs(&pairs, &used);
    let sides = shared.sides_with_length(&pairs, &used, long.is_some(), &work);
    let mut rates = settings.learn(&sides, shared.groups(), &work);
    let read = |rates: &Resampled<2>, result: &mut Comparison| {
        result.steps = steps(rates, &used, settings.measures);
        result.whole_runs = long.as_ref().map(|long| WholeRuns {
            mean_actions: long.mean_actions,
            nine_in_ten: long.nine_in_ten,
            length_alone: told_apart(rates, rates.cutoffs() - 1),
        });
    };
    read(&rates, &mut result);
    if !result.is_clear(settings.tests) {
        rates.resample(settings.effort.resamples);
        read(&rates, &mut result);
    }
    result
}

/// How often two agents are told apart by what one of the tables shows.
fn told_apart(rates: &Resampled<2>, table: usize) -> LengthAlone {
    LengthAlone {
        within: [0, 1].map(|h| rates.estimate(table, |r| r[h][h])),
        across: [0, 1].map(|h| rates.estimate(table, |r| r[1 - h][h])),
        drop: rates.estimate(table, |r| (r[0][0] + r[1][1] - r[1][0] - r[0][1]) / 2.0),
    }
}

/// What the rates say for each number of steps seen. After those of all measures come the rates for
/// the number of actions alone, if it is known.
fn steps(rates: &Resampled<2>, used: &[Vec<usize>], measures: &[Measure]) -> Vec<AtCutoff> {
    let step = |(i, views): (usize, &Vec<usize>)| {
        let found = told_apart(rates, i);
        let alone = used.len() + i;
        AtCutoff {
            cutoff: measures[views[0]].cutoff,
            views: views.iter().map(|&m| measures[m].view.clone()).collect(),
            within: found.within,
            across: found.across,
            within_mean: Some(rates.estimate(i, |r| (r[0][0] + r[1][1]) / 2.0)),
            p: found.drop.p_above(0.0, rates.groups),
            drop: found.drop,
            real: false,
            carries_over: None,
            length_alone: (alone < rates.cutoffs()).then(|| told_apart(rates, alone)),
        }
    };
    used.iter().enumerate().map(step).collect()
}

/// How much of the runs of two agents in one harness is in different versions of it, if that is
/// known. If they have no task in common, all of their runs are compared.
fn apart_in<'a>(pair: &Pair<'a>, runs: &Runs<'a>) -> Option<f64> {
    let shared = Shared::new(slice::from_ref(pair));
    if !shared.tasks.is_empty() {
        return shared.versions_apart(pair, runs);
    }
    let as_one = pair.each_ref().map(|tasks| {
        let runs = tasks.values().flatten();
        Tasks::from([("", runs.copied().collect())])
    });
    Shared::new(slice::from_ref(&as_one)).versions_apart(&as_one, runs)
}

/// How well one agent's runs of the same task in two harnesses can be told apart.
fn harness_effect(
    runs: &Runs,
    agent: &str,
    places: [Place; 2],
    settings: Settings,
) -> Option<HarnessEffect> {
    let work = settings.work.parts(settings.effort.rounds_if_clear());
    let pair = [places.each_ref().map(|place| place.runs(runs, agent))];
    let shared = Shared::new(&pair);
    if shared.groups() < MIN_TASKS || work.is_stopped() {
        return None;
    }
    let used = shared.measures(&pair, settings.measures);
    let sides = [shared.side(&pair[0], &used, &work)];
    // No answer depends on it, so a rough interval is enough.
    let rates = settings.learn(&sides, shared.groups(), &work);
    Some(HarnessEffect {
        agent: agent.into(),
        harnesses: places.each_ref().map(Place::to_string),
        tasks: shared.groups(),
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
pub(crate) struct Resampled<'a, const N: usize> {
    sides: &'a [Side; N],
    groups: usize,
    seed: u64,
    work: &'a Parts<'a>,
    divided: Vec<Vec<Rates<N>>>,
    resampled: Vec<Vec<Rates<N>>>,
}

impl<'a, const N: usize> Resampled<'a, N> {
    pub(crate) fn new(
        sides: &'a [Side; N],
        groups: usize,
        seed: u64,
        effort: Effort,
        work: &'a Parts<'a>,
    ) -> Self {
        Self {
            sides,
            groups,
            seed,
            work,
            divided: divided(sides, groups, effort.divisions, seed, work),
            resampled: Vec::new(),
        }
    }

    /// Imitates more studies with other tasks, until there are this many.
    pub(crate) fn resample(&mut self, until: usize) {
        let new = self.resampled.len()..until;
        let more = resampled(self.sides, self.groups, new, self.seed, self.work);
        self.resampled.extend(more);
    }

    /// How many results each round has.
    fn cutoffs(&self) -> usize {
        self.divided.first().map_or(0, Vec::len)
    }

    pub(crate) fn estimate(&self, cutoff: usize, number: impl Fn(&Rates<N>) -> f64) -> Estimate {
        let of = |all: &[Vec<Rates<N>>]| all.iter().map(|r| number(&r[cutoff])).collect::<Vec<_>>();
        Estimate::from_resamples(&of(&self.divided), &of(&self.resampled), self.groups)
    }
}

/// Does the gap between two agents' scores change with the harness? Where an agent has no score on a
/// task, it gets the lowest one.
fn compare_scores(question: &Question, pairs: Vec<Pair>, scale: Scale) -> Option<ScoreComparison> {
    let pairs = <[Pair; 2]>::try_from(pairs).ok()?;
    let [x, y] = &question.places[..] else {
        return None;
    };
    let shared = Shared::new(&pairs);
    if shared.groups() < MIN_TASKS {
        return None;
    }
    let scores = pairs.each_ref().map(|pair| {
        pair.each_ref().map(|tasks| {
            shared.per_group(|task| {
                let scores = tasks[task].iter().filter_map(|r| r.score);
                let scores: Vec<f64> = scores.collect();
                match scores.len() {
                    0 => scale.lowest,
                    some => scores.iter().sum::<f64>() / some as f64,
                }
            })
        })
    });
    let minus = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a - b).collect::<Vec<f64>>();
    let gaps = [0, 1].map(|h| minus(&scores[h][0], &scores[h][1]));
    let mean = |values: &[f64]| Estimate::from_groups(values, scale.range);
    let change = mean(&minus(&gaps[0], &gaps[1]));
    Some(ScoreComparison {
        agents: question.agents.map(String::from),
        harnesses: [x, y].map(Place::to_string),
        tasks: shared.groups(),
        means: [0, 1].map(|h| [0, 1].map(|a| mean(&scores[h][a]))),
        gaps: [0, 1].map(|h| mean(&gaps[h])),
        change,
        p: change.p_away_from(0.0, shared.groups()),
        verdict: ScoreVerdict::Unclear,
    })
}

/// The scores of a study.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Scale {
    lowest: f64,
    /// From the lowest to the highest one, so that no answer depends on the unit of the scores.
    range: f64,
}

impl Scale {
    /// If all scores are the same, one of 1 less stands for the lowest, as if all runs were solved.
    fn of(runs: &[Run]) -> Self {
        let scores = || runs.iter().filter_map(|r| r.score);
        let highest = scores().fold(f64::MIN, f64::max);
        let range = highest - scores().fold(f64::MAX, f64::min);
        let range = if range > 0.0 { range } else { 1.0 };
        Self {
            lowest: highest - range,
            range,
        }
    }
}

/// None if there are no reasons, or if most runs have none.
fn most_frequent<'a>(reasons: impl Iterator<Item = &'a Option<String>>) -> Option<String> {
    let mut counts: BTreeMap<&Option<String>, usize> = BTreeMap::new();
    for reason in reasons {
        *counts.entry(reason).or_default() += 1;
    }
    let (most, _) = counts.into_iter().max_by_key(|(_, count)| *count)?;
    most.clone()
}

/// How many runs of each agent in each harness are not completed, where there are any. Those with
/// the most come first.
fn failed_runs(runs: &[Run]) -> Vec<FailedRuns> {
    let mut places: BTreeMap<[&str; 2], [usize; 2]> = BTreeMap::new();
    for run in runs {
        let [failed, all] = places.entry([&run.agent, &run.harness]).or_default();
        *failed += usize::from(!run.completed);
        *all += 1;
    }
    let found = places.into_iter().filter(|(_, [failed, _])| *failed > 0);
    let found = found.map(|([agent, harness], [failed, runs])| FailedRuns {
        agent: agent.to_owned(),
        harness: harness.to_owned(),
        failed,
        runs,
    });
    let mut found: Vec<FailedRuns> = found.collect();
    found.sort_by_key(|f| Reverse(f.failed));
    found
}

type Versions = BTreeMap<String, BTreeMap<String, BTreeSet<Option<String>>>>;

fn versions(agents: &[String], runs: &Runs) -> Versions {
    let mut found = Versions::new();
    for agent in agents {
        for harness in runs.harnesses(agent) {
            let runs = runs.of(agent, harness).values().flatten();
            let versions = runs.map(|run| run.harness_version.clone()).collect();
            let agents = found.entry(harness.into()).or_default();
            agents.insert(agent.clone(), versions);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_of_the_scores_is_what_the_study_shows() {
        let scale = |scores: &[f64]| {
            let run = |score: &f64| Run {
                score: Some(*score),
                ..Run::default()
            };
            let scale = Scale::of(&scores.iter().map(run).collect::<Vec<_>>());
            (scale.lowest, scale.range)
        };
        assert_eq!(scale(&[0.0, 1.0]), (0.0, 1.0));
        assert_eq!(scale(&[20.0, 62.0, 100.0]), (20.0, 80.0));
        assert_eq!(scale(&[-5.0, 3.0]), (-5.0, 8.0));
        assert_eq!(scale(&[1.0, 1.0]), (0.0, 1.0));
    }
}
