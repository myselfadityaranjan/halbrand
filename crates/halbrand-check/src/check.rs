//! Compares every two agents in every two harnesses, and says what follows from it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::atomic::Ordering;

use rayon::prelude::*;
use serde::Deserialize;

use crate::estimate::{real, Estimate};
use crate::paired::{divided, resampled, Rates, Side};
use crate::questions::{
    between_versions, left_out, missing_in_versions, not_compared, places_of, questions,
    without_scores, Place, Question, Scores,
};
use crate::report::{
    Answer, AtCutoff, Comparison, HarnessEffect, LengthAlone, LostRuns, OutlyingScore, Report,
    ScoreComparison, ScoreVerdict, TooFewScores, Verdict, WholeRuns,
};
use crate::runs::{repeats, CheckError, LaterActions, Measure, Pair, Run, Runs, Shared, Tasks};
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
    let updates = between_versions(agents, &[&acted], is_stopped);
    let asked = questions(agents, &acted, &updates, is_stopped);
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
    let started = Runs::unchecked(&runs);
    let mut scores: Vec<(Question, ScoreComparison)> = Vec::new();
    let updates = between_versions(agents, &[&started, &acted, &scored], is_stopped);
    let mut too_few_scores = without_scores(agents, &started, &updates, &scored);
    for question in questions(agents, &scored, &updates, is_stopped) {
        match compare_scores(&question, &started, &scored) {
            Some(found) => scores.push((question, found)),
            None if question.is_worth(Answer::CannotTell) => too_few_scores.push(question),
            None => {}
        }
    }
    judge_scores(&mut scores);
    let steps = comparisons.iter().map(|(_, c)| c.steps.len());
    let tests = steps.sum::<usize>() + scores.len();
    comparisons.retain(|(question, c)| question.is_worth(c.verdict.answer()));
    scores.retain(|(question, s)| {
        // Lost runs can be in versions that no other row is about.
        let is_taken_back = s.verdict == ScoreVerdict::MissingScores;
        is_taken_back && question.is_about_all_tasks() || question.is_worth(s.verdict.answer())
    });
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

    let compared = scores.iter().map(|(question, _)| question);
    let outlying_scores = outlying_scores(compared, &scored);
    let too_few_scores = too_few_scores.iter();
    let too_few_scores = too_few_scores
        .filter_map(|question| {
            let [x, y] = &question.places[..] else {
                return None;
            };
            Some(TooFewScores {
                agents: question.agents.map(String::from),
                harnesses: [x, y].map(Place::to_string),
                tasks: tasks_of(&question.scores(&started, &scored, None)).groups(),
            })
        })
        .collect();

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
        lost_runs: lost_runs(&runs, &missing_in_versions(&updates, &started)),
        outlying_scores,
        too_few_scores,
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

fn judge_scores(scores: &mut [(Question, ScoreComparison)]) {
    let p: Vec<f64> = scores.iter().map(|(_, s)| s.p).collect();
    for ((question, score), real) in scores.iter_mut().zip(real(&p)) {
        score.judge(real, question.mixes_versions);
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
        lengths_known: true,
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
    let long = match shared.later_actions(&pairs, &used) {
        LaterActions::Many(long) => Some(long),
        LaterActions::Few => None,
        LaterActions::Unknown => {
            result.lengths_known = false;
            None
        }
    };
    let sides = shared.sides_with_length(&pairs, &used, long.is_some(), &work);
    let mut rates = settings.learn(&sides, shared.groups(), &work);
    let read = |rates: &Resampled<2>, result: &mut Comparison| {
        result.steps = steps(rates, &used, settings.measures, long.is_some());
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
/// the number of actions alone, if it is known, and in the end those for the `whole` runs.
fn steps(
    rates: &Resampled<2>,
    used: &[Vec<usize>],
    measures: &[Measure],
    whole: bool,
) -> Vec<AtCutoff> {
    let end = rates.cutoffs() - usize::from(whole);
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
            length_alone: (alone < end).then(|| told_apart(rates, alone)),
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

/// Does the gap between two agents' scores change with the harness? None if there are too few tasks
/// or only one harness.
fn compare_scores<'a>(
    question: &Question<'a>,
    all: &Runs<'a>,
    scored: &Runs<'a>,
) -> Option<ScoreComparison> {
    let [x, y] = &question.places[..] else {
        return None;
    };
    let scale = Scale::of(question.in_all_versions().runs(scored).iter())?;
    let found = Gaps::of(&question.scores(all, scored, None), scale.range)?;
    // What raises a score of the first agent in the first harness raises the change, and so does what
    // raises one of the second agent in the second harness. The other two lower it.
    let (low, high) = (scale.lowest, scale.highest);
    let furthest = [[[low, high], [high, low]], [[high, low], [low, high]]];
    let [lowest, highest] = furthest.map(|lost| {
        let with_lost_runs = question.scores(all, scored, Some(lost));
        Some(Gaps::of(&with_lost_runs, scale.range)?.change)
    });
    let pairs = <[Pair; 2]>::try_from(question.runs(scored)).ok()?;
    Some(ScoreComparison {
        agents: question.agents.map(String::from),
        harnesses: [x, y].map(Place::to_string),
        tasks: found.tasks,
        means: found.means,
        gaps: found.gaps,
        change: found.change,
        change_with_lost_runs: [lowest?, highest?],
        range: scale.range,
        sizes: pairs.each_ref().map(|pair| pair.each_ref().map(size)),
        p: found.change.p_away_from(0.0, found.tasks),
        verdict: ScoreVerdict::Unclear,
    })
}

/// How far apart the scores of two agents are in two harnesses.
struct Gaps {
    tasks: usize,
    means: [[Estimate; 2]; 2],
    gaps: [Estimate; 2],
    change: Estimate,
}

impl Gaps {
    /// None if there are too few tasks.
    fn of(scores: &Scores, range: f64) -> Option<Self> {
        let shared = tasks_of(scores);
        if shared.groups() < MIN_TASKS {
            return None;
        }
        let cells = [0, 1].map(|h| [0, 1].map(|a| shared.per_group(|task| scores[task].1[h][a])));
        let minus = |a: &[f64], b: &[f64]| -> Vec<f64> {
            let both = a.iter().zip(b);
            both.map(|(a, b)| a - b).collect()
        };
        let gaps = cells.each_ref().map(|[a, b]| minus(a, b));
        let mean = |values: &Vec<f64>| Estimate::from_groups(values, range);
        Some(Self {
            tasks: shared.groups(),
            means: cells.each_ref().map(|agents| agents.each_ref().map(mean)),
            change: mean(&minus(&gaps[0], &gaps[1])),
            gaps: gaps.each_ref().map(mean),
        })
    }
}

fn tasks_of<'a>(scores: &Scores<'a>) -> Shared<'a> {
    Shared::of(scores.iter().map(|(task, (group, _))| (*task, *group)))
}

/// How far nine of ten scores are from 0 at most. Those of 0 do not count, because they are the same
/// in every unit.
fn size(runs: &Tasks) -> f64 {
    let scores = runs.values().flatten().filter_map(|run| run.score);
    let mut sizes: Vec<f64> = scores.map(f64::abs).filter(|size| *size > 0.0).collect();
    sizes.sort_unstable_by(f64::total_cmp);
    let place = (9 * sizes.len()).div_ceil(10).saturating_sub(1);
    sizes.get(place).copied().unwrap_or_default()
}

/// What the scores of two agents in two harnesses look like.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Scale {
    lowest: f64,
    highest: f64,
    /// The one in the middle.
    median: f64,
    /// From the lowest to the highest one, so that no answer depends on the unit of the scores. The
    /// 1 in 20 that lie farthest from the median do not count, so that a few odd ones cannot set it.
    /// But at least half of those that differ from it do.
    range: f64,
}

/// Scores that are closer than this share of the largest one only differ by rounding.
const ROUNDING: f64 = 1e-9;

impl Scale {
    /// If all scores are the same, it goes from 0 to that score, as if all runs were solved. If all
    /// are 0, it goes to 1.
    fn of<'p, 'r: 'p>(pairs: impl Iterator<Item = &'p Pair<'r>>) -> Option<Self> {
        let runs = pairs.flatten().flat_map(BTreeMap::values).flatten();
        let mut scores: Vec<f64> = runs.filter_map(|run| run.score).collect();
        scores.sort_unstable_by(f64::total_cmp);
        let (lowest, highest) = (*scores.first()?, *scores.last()?);
        let median = scores[scores.len() / 2];
        let rounding = ROUNDING * lowest.abs().max(highest.abs());
        let distance = |score: &f64| (score - median).abs();
        let mut distances: Vec<f64> = scores.iter().map(distance).collect();
        distances.sort_unstable_by(f64::total_cmp);
        let others = distances.iter().filter(|d| **d > rounding).count();
        let odd = (scores.len() / 20).min(others / 2);
        let farthest = distances[distances.len() - 1 - odd] + rounding;
        let mut usual = scores.iter().filter(|score| distance(score) <= farthest);
        let (first, last) = (usual.next()?, usual.next_back().unwrap_or(&median));
        let (lowest, highest, range) = match last - first {
            range if range > rounding => (lowest, highest, range),
            _ if median == 0.0 => (0.0, 1.0, 1.0),
            _ => (median.min(0.0), median.max(0.0), median.abs()),
        };
        Some(Self {
            lowest,
            highest,
            median,
            range,
        })
    }
}

/// A score lies far outside the others if it is this many times their range away from the median.
const FAR: f64 = 5.0;

/// The scores that lie far outside those that they are compared with, from the farthest on.
fn outlying_scores<'q, 'a: 'q>(
    compared: impl Iterator<Item = &'q Question<'a>>,
    scored: &Runs<'a>,
) -> Vec<OutlyingScore> {
    let mut found: BTreeMap<*const Run, (f64, &Run)> = BTreeMap::new();
    for question in compared {
        let pairs = question.in_all_versions().runs(scored);
        let Some(scale) = Scale::of(pairs.iter()) else {
            continue;
        };
        for run in pairs.iter().flatten().flat_map(BTreeMap::values).flatten() {
            let ranges = run.score.map(|s| (s - scale.median).abs() / scale.range);
            if let Some(ranges) = ranges.filter(|ranges| *ranges > FAR) {
                let farthest = found.entry(*run).or_insert((ranges, run));
                farthest.0 = farthest.0.max(ranges);
            }
        }
    }
    let mut found: Vec<(f64, &Run)> = found.into_values().collect();
    found.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    let of = |(_, run): (f64, &Run)| {
        Some(OutlyingScore {
            agent: run.agent.clone(),
            harness: run.harness.clone(),
            score: run.score?,
        })
    };
    found.into_iter().filter_map(of).collect()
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

/// The runs of each agent in each harness that failed, have no score or are missing, where there are
/// any. Those with the most come first. `in_versions` says how many are missing on a task because an
/// agent was not used with one version of the harness.
fn lost_runs(runs: &[Run], in_versions: &BTreeMap<([&str; 2], &str), usize>) -> Vec<LostRuns> {
    let mut places: BTreeMap<[&str; 2], LostRuns> = BTreeMap::new();
    let mut on_tasks: BTreeMap<&str, BTreeMap<&str, ByPlace>> = BTreeMap::new();
    let scored = runs.iter().filter(|run| run.score.is_some());
    let scored: BTreeSet<&str> = scored.map(Run::whole_task).collect();
    for run in runs {
        let place = [run.agent.as_str(), &run.harness];
        let found = places.entry(place).or_insert_with(|| LostRuns {
            agent: run.agent.clone(),
            harness: run.harness.clone(),
            runs: 0,
            failed: 0,
            unscored: 0,
            missing: 0,
        });
        let is_unscored = run.score.is_none() && scored.contains(run.whole_task());
        found.runs += 1;
        found.failed += usize::from(!run.completed);
        found.unscored += usize::from(run.completed && is_unscored);
        let rounds = on_tasks.entry(run.whole_task()).or_default();
        let on_round = rounds.entry(&run.task).or_default();
        on_round.entry(place).or_default().push(run);
    }
    // An agent that was never used with a harness is not missing there.
    for (place, found) in &mut places {
        let on_task = |(task, rounds): (&&str, &BTreeMap<&str, ByPlace>)| {
            let in_harness: usize = rounds.values().map(|runs| missing(runs, *place)).sum();
            let in_versions = in_versions.get(&(*place, *task));
            in_harness.max(in_versions.copied().unwrap_or(0))
        };
        found.missing = on_tasks.iter().map(on_task).sum();
    }
    let mut found: Vec<LostRuns> = places.into_values().filter(|f| f.lost() > 0).collect();
    found.sort_by_key(|f| Reverse(f.lost()));
    found
}

/// The runs in one round of a task by agent and harness.
type ByPlace<'a> = BTreeMap<[&'a str; 2], Vec<&'a Run>>;

/// How many runs an agent lacks in a harness. It ran the task more often in another harness, and
/// another agent did in this one.
fn missing(on_task: &ByPlace, [agent, harness]: [&str; 2]) -> usize {
    let most = |is_other: &dyn Fn(&[&str; 2]) -> bool| {
        let others = on_task.iter().filter(|(place, _)| is_other(place));
        others.map(|(_, runs)| repeats(runs)).max().unwrap_or(0)
    };
    let elsewhere = most(&|[a, h]| *a == agent && *h != harness);
    let of_others = most(&|[a, h]| *a != agent && *h == harness);
    let here = on_task.get(&[agent, harness]).map_or(0, Vec::len);
    elsewhere.min(of_others).saturating_sub(here)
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
    fn the_scale_of_the_scores_is_what_the_runs_show() {
        let scale = |scores: &[f64]| {
            let run = |score: &f64| Run {
                score: Some(*score),
                ..Run::default()
            };
            let runs: Vec<Run> = scores.iter().map(run).collect();
            let pair = [Tasks::from([("", runs.iter().collect())]), Tasks::new()];
            let scale = Scale::of([pair].iter()).unwrap();
            ([scale.lowest, scale.highest], scale.range)
        };
        assert_eq!(scale(&[0.0, 1.0]), ([0.0, 1.0], 1.0));
        assert_eq!(scale(&[20.0, 62.0, 100.0]), ([20.0, 100.0], 80.0));
        assert_eq!(scale(&[-5.0, 3.0]), ([-5.0, 3.0], 8.0));
        // All runs are solved, or none.
        assert_eq!(scale(&[1.0, 1.0]), ([0.0, 1.0], 1.0));
        assert_eq!(scale(&[0.0, 0.0]), ([0.0, 1.0], 1.0));
        assert_eq!(scale(&[-20.0, -20.0]), ([-20.0, 0.0], 20.0));
        // Rounding is no difference.
        assert_eq!(scale(&[1.0, 1.0 - 1e-16, 1.0]), ([0.0, 1.0], 1.0));

        // Of 100 scores, 5 may be odd.
        let with = |usual: [f64; 2], odd: &[f64]| {
            let mut scores = usual.repeat(50);
            scores[..odd.len()].copy_from_slice(odd);
            scale(&scores)
        };
        assert_eq!(with([0.0, 1.0], &[100.0; 5]), ([0.0, 100.0], 1.0));
        assert_eq!(with([0.0, 1.0], &[-7.0, 50.0]), ([-7.0, 50.0], 1.0));
        assert_eq!(with([0.0, 1.0], &[100.0; 6]), ([0.0, 100.0], 100.0));
        // One run of 100 that is not solved is rare and not odd, even beside an odd one.
        assert_eq!(with([9.0, 9.0], &[0.0]), ([0.0, 9.0], 9.0));
        assert_eq!(with([9.0, 9.0], &[0.0, 100.0]), ([0.0, 100.0], 9.0));
    }

    #[test]
    fn nine_of_ten_scores_that_are_not_0_say_how_large_they_are() {
        let of = |scores: &[f64]| {
            let run = |score: &f64| Run {
                score: Some(*score),
                ..Run::default()
            };
            let runs: Vec<Run> = scores.iter().map(run).collect();
            size(&Tasks::from([("", runs.iter().collect())]))
        };
        assert_eq!(of(&[]), 0.0);
        assert_eq!(of(&[0.0, 0.0]), 0.0);
        assert_eq!(of(&[[0.0; 20], [1.0; 20]].concat()[..21]), 1.0);
        assert_eq!(of(&[0.5, -3.0, 0.0]), 3.0);
        let with = |large: usize| [vec![1.0; 20 - large], vec![100.0; large]].concat();
        assert_eq!((of(&with(2)), of(&with(3))), (1.0, 100.0));
    }
}
