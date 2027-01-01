//! The runs of a study, and which of them can be compared.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::shortened;
use serde::Deserialize;
use thiserror::Error;

use crate::check::NOTABLE;
use crate::paired::{Row, Side};
use crate::table::Table;
use crate::watch::Parts;

/// Why runs cannot be compared.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum CheckError {
    /// The caller asked it to stop.
    #[error("the check was stopped before it was done")]
    Stopped,
    /// No run ended normally and has recorded actions.
    #[error("there are no completed runs with recorded actions to check")]
    NoRuns,
    /// There are such runs, but none can be used, most often for this reason.
    #[error("no completed run can be checked; most often, {0}")]
    NoneUsable(String),
    /// Fewer than two agents were named.
    #[error("a check needs at least two agents")]
    OneAgent,
    /// The settings cannot be used, for this reason.
    #[error("{0}")]
    Settings(String),
    /// One of the two versions in a [`diff`](crate::diff) cannot be used.
    #[error("the {which} version {detail}")]
    Version {
        /// "old" or "new".
        which: &'static str,
        /// What is wrong with it.
        detail: String,
    },
    /// One of the two versions in a [`diff`](crate::diff) holds runs of several agents.
    #[error("the {which} version holds runs of several agents ({listed}); choose one")]
    SeveralAgents {
        /// "old" or "new".
        which: &'static str,
        /// The agents found in that version.
        agents: Vec<String>,
        /// Those agent names formatted for display.
        listed: String,
    },
    /// The events of a trial are not in the right form.
    #[error("trial '{trial_id}' cannot be read: {detail}")]
    Trial {
        /// The name of the trial.
        trial_id: String,
        /// What is wrong with it.
        detail: String,
    },
    /// A run does not fit the others, or has a value that is not a usable number.
    #[error("run {run} cannot be compared: {detail}")]
    Malformed {
        /// Its place among the runs, and its agent and harness or its task.
        run: String,
        /// What is wrong with it.
        detail: String,
    },
}

/// The longest name that is shown in full.
const LONGEST_NAME: usize = 60;

/// A name from a study, short and without anything that could change the text around it.
pub(crate) fn shown(name: &str) -> String {
    let shown = shortened(name, LONGEST_NAME);
    match shown.trim().is_empty() {
        true => "(no name)".into(),
        false => shown,
    }
}

/// One of the tables of features: what was looked at, and how much of each run was seen.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    /// The view: which side of the actions it shows, such as "counts_v1".
    pub view: String,
    /// How much of each run it sees, in the unit of the study.
    pub cutoff: i64,
}

/// One run of an agent on a task.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    /// The agent.
    pub agent: String,
    /// The harness that it ran in.
    pub harness: String,
    /// The version of the harness, or none if the run does not say it.
    #[serde(default)]
    pub harness_version: Option<String>,
    /// Runs are compared with runs of the same task, under the same conditions.
    pub task: String,
    /// The whole task, if `task` stands for one round of it, such as the second run of each agent.
    /// Two versions of a harness are compared on whole tasks, because they can have different rounds.
    #[serde(default)]
    pub repeat_of: Option<String>,
    /// Tasks that are related to each other share a group, which counts once.
    pub group: String,
    /// Whether the run ended normally and all of its events were kept.
    #[serde(default = "yes")]
    pub completed: bool,
    /// One vector for each measure, or none where the measure does not apply to this run. A run
    /// without any vector has no recorded actions.
    pub features: Vec<Option<Vec<f64>>>,
    /// How well the run did, if that is known. More is better. It counts even if the run is not
    /// `completed`, so leave it out if something other than the agent ended the run.
    #[serde(default)]
    pub score: Option<f64>,
    /// What the run cost in US dollars, if that is known.
    #[serde(default)]
    pub cost_usd: Option<f64>,
    /// How often the whole run did each kind of action, or nothing if that is not known.
    #[serde(default)]
    pub actions: BTreeMap<String, u64>,
    /// How many actions of the run each measure saw, or nothing if that is not known.
    #[serde(default)]
    pub lengths: Vec<u64>,
    /// Why there is no vector although actions were recorded, such as "the run has no action in the
    /// first 40 steps".
    #[serde(default)]
    pub unusable: Option<String>,
}

pub(crate) fn yes() -> bool {
    true
}

/// A run that ended normally, and of which nothing else is known.
impl Default for Run {
    fn default() -> Self {
        Self {
            agent: String::new(),
            harness: String::new(),
            harness_version: None,
            task: String::new(),
            repeat_of: None,
            group: String::new(),
            completed: true,
            features: Vec::new(),
            score: None,
            cost_usd: None,
            actions: BTreeMap::new(),
            lengths: Vec::new(),
            unusable: None,
        }
    }
}

impl Run {
    /// Whether any measure has a vector for this run.
    pub fn acted(&self) -> bool {
        self.features.iter().any(Option::is_some)
    }

    /// The version of the harness, or none if the run does not say it.
    pub fn version(&self) -> Option<&str> {
        self.harness_version.as_deref()
    }

    /// The task with all of its rounds.
    pub fn whole_task(&self) -> &str {
        self.repeat_of.as_deref().unwrap_or(&self.task)
    }

    /// Whether the run was more than a failed attempt.
    pub(crate) fn has_ended(&self) -> bool {
        self.completed || self.score.is_some()
    }

    /// How many actions the whole run did, if that is known.
    fn all_actions(&self) -> Option<u64> {
        Some(self.actions.values().sum()).filter(|all| *all > 0)
    }
}

/// How often an agent was to run a task, as far as its runs show. A failed run may be an earlier
/// attempt at another one.
pub fn repeats(runs: &[&Run]) -> usize {
    let ended = runs.iter().filter(|run| run.has_ended());
    ended.count().max(runs.len().min(1))
}

/// No number of a run may be larger. Up to here, whole numbers and the squares of all numbers are
/// still exact enough to compare.
const LARGEST: f64 = 1e15;

pub fn too_large(what: &str, value: f64) -> Option<String> {
    let large = value.abs() > LARGEST;
    large.then(|| format!("{what} is {value:e}, which is too large to compare"))
}

/// What every run of a study must look like.
pub struct Shape {
    /// The length of the vectors of each measure, once one was seen.
    widths: Vec<Option<usize>>,
}

impl Shape {
    pub fn new(measures: &[Measure]) -> Self {
        Self {
            widths: vec![None; measures.len()],
        }
    }

    /// What is wrong with this run, if anything is.
    pub fn problem(&mut self, run: &Run) -> Option<String> {
        if run.features.len() != self.widths.len() {
            let (n, wanted) = (run.features.len(), self.widths.len());
            return Some(format!("{n} vectors instead of {wanted}"));
        }
        if !run.lengths.is_empty() && run.lengths.len() != self.widths.len() {
            let (n, wanted) = (run.lengths.len(), self.widths.len());
            return Some(format!("{n} lengths instead of {wanted}"));
        }
        for (features, width) in run.features.iter().zip(&mut self.widths) {
            let Some(features) = features else { continue };
            if *width.get_or_insert(features.len()) != features.len() {
                return Some("a vector has another length than before".into());
            }
            if !features.iter().all(|v| v.is_finite()) {
                return Some("a value is not a number".into());
            }
        }
        if run.score.is_some_and(|s| !s.is_finite()) {
            return Some("the score is not a number".into());
        }
        if run.cost_usd.is_some_and(|c| !c.is_finite() || c < 0.0) {
            return Some("the cost is not a number of zero or more".into());
        }
        let mut vectors = run.features.iter().flatten().flatten();
        let mut actions = run.actions.values();
        (vectors.find_map(|value| too_large("a value", *value)))
            .or_else(|| actions.find_map(|n| too_large("a number of actions", *n as f64)))
            .or_else(|| too_large("the score", run.score?))
            .or_else(|| too_large("the cost", run.cost_usd?))
    }
}

/// All runs of one agent in one harness, by task.
pub type Tasks<'a> = BTreeMap<&'a str, Vec<&'a Run>>;

/// The runs of one agent in one harness, by round of each task and by whole task.
#[derive(Default)]
struct There<'a> {
    rounds: Tasks<'a>,
    whole_tasks: Tasks<'a>,
}

static NOWHERE: There = There {
    rounds: Tasks::new(),
    whole_tasks: Tasks::new(),
};

/// The runs of a study by agent and harness.
pub struct Runs<'a> {
    found: BTreeMap<&'a str, BTreeMap<&'a str, There<'a>>>,
    /// Every version that an agent names in a harness.
    versions: BTreeMap<[&'a str; 2], BTreeSet<&'a str>>,
}

impl<'a> Runs<'a> {
    /// Refuses runs that cannot be compared.
    pub fn new(
        runs: impl IntoIterator<Item = &'a Run>,
        measures: &[Measure],
    ) -> Result<Self, CheckError> {
        let runs: Vec<&Run> = runs.into_iter().collect();
        let mut shape = Shape::new(measures);
        for (index, run) in runs.iter().enumerate() {
            if let Some(detail) = shape.problem(run) {
                let (agent, harness) = (shown(&run.agent), shown(&run.harness));
                let run = format!("{index} ({agent} in {harness})");
                return Err(CheckError::Malformed { run, detail });
            }
        }
        Ok(Self::unchecked(runs))
    }

    /// Any runs, only to see who ran what.
    pub fn unchecked(runs: impl IntoIterator<Item = &'a Run>) -> Self {
        let mut all = Self {
            found: BTreeMap::new(),
            versions: BTreeMap::new(),
        };
        for run in runs {
            let versions = all.versions.entry([&run.agent, &run.harness]).or_default();
            versions.extend(run.version());
            let there = all.found.entry(&run.agent).or_default();
            let there = there.entry(&run.harness).or_default();
            there.rounds.entry(&run.task).or_default().push(run);
            let whole_task = there.whole_tasks.entry(run.whole_task()).or_default();
            whole_task.push(run);
        }
        all
    }

    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    fn there(&self, agent: &str, harness: &str) -> &There<'a> {
        let harnesses = self.found.get(agent);
        harnesses.and_then(|h| h.get(harness)).unwrap_or(&NOWHERE)
    }

    /// The runs of an agent in one harness, by task. Each round of a task counts as one.
    pub fn of(&self, agent: &str, harness: &str) -> &Tasks<'a> {
        &self.there(agent, harness).rounds
    }

    /// The same with all rounds of a task together.
    pub fn of_whole_tasks(&self, agent: &str, harness: &str) -> &Tasks<'a> {
        &self.there(agent, harness).whole_tasks
    }

    pub fn harnesses(&self, agent: &str) -> BTreeSet<&'a str> {
        let runs = self.found.get(agent).into_iter();
        runs.flat_map(|harnesses| harnesses.keys().copied())
            .collect()
    }

    /// The version that a run counts as. One that does not say it counts like the others of its agent
    /// in this harness, if all of those that say it name the same one.
    pub fn version(&self, run: &'a Run) -> Option<&'a str> {
        let only = || {
            let versions = self.versions.get(&[run.agent.as_str(), &run.harness])?;
            versions.first().filter(|_| versions.len() == 1).copied()
        };
        run.version().or_else(only)
    }
}

/// Runs of two kinds on the same tasks, such as two agents in one harness.
pub type Pair<'a> = [Tasks<'a>; 2];

/// Tasks that every one of these pairs has run, with a number for the group each belongs to.
pub struct Shared<'a> {
    pub tasks: Vec<(&'a str, usize)>,
    /// How many of these tasks each group has.
    tasks_in: Vec<usize>,
}

impl<'a> Shared<'a> {
    pub fn new(pairs: &[Pair<'a>]) -> Self {
        let first = &pairs[0][0];
        let everywhere = |task: &str| pairs.iter().flatten().all(|t| t.contains_key(task));
        let tasks = first.iter().filter(|(task, _)| everywhere(task));
        Self::of(tasks.map(|(task, runs)| (*task, runs[0].group.as_str())))
    }

    /// These tasks, each with its group.
    pub fn of<G: Ord>(tasks: impl IntoIterator<Item = (&'a str, G)>) -> Self {
        let mut numbers = BTreeMap::new();
        let mut tasks_in = Vec::new();
        let tasks = tasks.into_iter().map(|(task, group)| {
            let group = *numbers.entry(group).or_insert(tasks_in.len());
            if group == tasks_in.len() {
                tasks_in.push(0);
            }
            tasks_in[group] += 1;
            (task, group)
        });
        Self {
            tasks: tasks.collect(),
            tasks_in,
        }
    }

    pub fn groups(&self) -> usize {
        self.tasks_in.len()
    }

    /// How many runs of a pair belong to these tasks.
    pub fn runs(&self, pair: &Pair<'a>) -> usize {
        let count = |t: &&str| pair[0][*t].len() + pair[1][*t].len();
        self.tasks.iter().map(|(task, _)| count(task)).sum()
    }

    /// How many of these runs, of each kind, are of no such task, although everyone has a run in
    /// their group. Those are repeats that not everyone has.
    pub fn left_out(&self, pairs: &[Pair<'a>]) -> [usize; 2] {
        let groups = |runs: &Tasks<'a>| -> BTreeSet<&'a str> {
            runs.values().flatten().map(|r| r.group.as_str()).collect()
        };
        let mut everyone = pairs.iter().flatten().map(groups);
        let first = everyone.next().unwrap_or_default();
        let shared = everyone.fold(first, |all, more| &all & &more);
        let used: BTreeSet<&str> = self.tasks.iter().map(|(task, _)| *task).collect();
        [0, 1].map(|kind| {
            let tasks = pairs.iter().flat_map(|pair| &pair[kind]);
            let unused = tasks.filter(|(task, _)| !used.contains(*task));
            let runs = unused.flat_map(|(_, runs)| runs);
            runs.filter(|r| shared.contains(r.group.as_str())).count()
        })
    }

    /// How much of a comparison is between runs in different versions of the harness, from 0 to 1.
    /// None if there is no version to compare. `runs` knows what a run counts as.
    pub fn versions_apart(&self, pair: &Pair<'a>, runs: &Runs<'a>) -> Option<f64> {
        let share = |counts: fn(&str, &str) -> bool| {
            self.mean(|task| {
                let [ours, theirs] = pair
                    .each_ref()
                    .map(|tasks| tasks[task].iter().map(|run| runs.version(run)));
                let all = ours.len() * theirs.len();
                let pairs = ours.flat_map(|a| theirs.clone().map(move |b| a.zip(b)));
                pairs.flatten().filter(|(a, b)| counts(a, b)).count() as f64 / all as f64
            })
        };
        let known = share(|_, _| true);
        (known > 0.0).then(|| share(|a, b| a != b) / known)
    }

    /// Measures that all of these runs have, by number of steps seen.
    pub fn measures(&self, pairs: &[Pair<'a>], measures: &[Measure]) -> Vec<Vec<usize>> {
        let mut by_cutoff: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
        for (m, measure) in measures.iter().enumerate() {
            let has = |run: &&Run| run.features[m].is_some();
            let mut tasks = self.tasks.iter();
            if tasks.all(|(t, _)| pairs.iter().flatten().all(|runs| runs[t].iter().all(has))) {
                by_cutoff.entry(measure.cutoff).or_default().push(m);
            }
        }
        by_cutoff.into_values().collect()
    }

    /// Compares every run of the first kind with every run of the second kind of the same task.
    pub fn side(&self, pair: &Pair<'a>, measures: &[Vec<usize>], work: &Parts) -> Side {
        let (compared, rows) = self.compared(pair);
        Side::new(tables(&compared, measures), rows, work)
    }

    /// What is known about the runs after the last cutoff. Tasks with a run that does not say how long
    /// it was are left out, unless they are more than a tenth.
    pub fn later_actions(&self, pairs: &[Pair<'a>; 2], measures: &[Vec<usize>]) -> LaterActions {
        let Some(last) = measures.last().map(|views| views[0]) else {
            return LaterActions::Few;
        };
        let ended = |run: &Run| {
            let seen = run.lengths.get(last).copied();
            let ended = run.all_actions().is_some_and(|all| Some(all) <= seen);
            f64::from(u8::from(ended))
        };
        let one_goes_on = pairs.iter().map(|pair| {
            let [first, second] = pair;
            self.mean(|task| 1.0 - mean(&first[task], ended) * mean(&second[task], ended))
        });
        if one_goes_on.sum::<f64>() / 2.0 <= NOTABLE {
            return LaterActions::Few;
        }

        let runs_on = |task: &str| -> Vec<&Run> {
            let runs = pairs.iter().flatten().flat_map(|tasks| &tasks[task]);
            runs.copied().collect()
        };
        let is_known = |task: &usize| {
            let mut runs = runs_on(self.tasks[*task].0).into_iter();
            runs.all(|run| run.all_actions().is_some())
        };
        let (known, unknown): (Vec<_>, Vec<_>) = (0..self.tasks.len()).partition(is_known);
        if self.part(&unknown).1 > NOTABLE {
            return LaterActions::Unknown;
        }
        let known = Self::of(known.into_iter().map(|task| self.tasks[task]));
        let lengths = known.tasks.iter().flat_map(|(task, _)| runs_on(task));
        let mut lengths: Vec<u64> = lengths.filter_map(Run::all_actions).collect();
        lengths.sort_unstable();
        let length = |run: &Run| run.all_actions().unwrap_or_default() as f64;
        let mean_actions = |tasks: &Tasks<'a>| known.mean(|task| mean(&tasks[task], length));
        LaterActions::Many(LongRuns {
            mean_actions: pairs
                .each_ref()
                .map(|pair| pair.each_ref().map(mean_actions)),
            nine_in_ten: lengths[(9 * lengths.len()).div_ceil(10) - 1],
        })
    }

    /// The same for both harnesses. If every run says how long it was, there is one more table for
    /// each cutoff at the end, with nothing but the number of actions. If there are `long` runs, the
    /// very last table has the number of actions of the whole runs.
    pub fn sides_with_length(
        &self,
        pairs: &[Pair<'a>; 2],
        measures: &[Vec<usize>],
        long: bool,
        work: &Parts,
    ) -> [Side; 2] {
        let sides = pairs.each_ref().map(|pair| self.compared(pair));
        let known = sides.iter().all(|(compared, _)| {
            let mut runs = compared.iter().flatten();
            runs.all(|run| !run.lengths.is_empty())
        });
        sides.map(|(compared, rows)| {
            let mut cutoffs = tables(&compared, measures);
            if known {
                let seen =
                    |views: &Vec<usize>| vec![lengths(&compared, |r| Some(r.lengths[views[0]]))];
                cutoffs.extend(measures.iter().map(seen));
            }
            if long {
                cutoffs.push(vec![lengths(&compared, Run::all_actions)]);
            }
            Side::new(cutoffs, rows, work)
        })
    }

    fn compared(&self, pair: &Pair<'a>) -> (Compared<'a>, Vec<Row>) {
        let (mut firsts, mut seconds, mut rows) = (Vec::new(), Vec::new(), Vec::new());
        for &(task, group) in &self.tasks {
            let (ours, theirs) = (&pair[0][task], &pair[1][task]);
            let weight = 1.0 / (ours.len() * theirs.len()) as f64;
            for first in ours {
                for second in theirs {
                    firsts.push(*first);
                    seconds.push(*second);
                    rows.push(Row {
                        group,
                        fit_weight: weight,
                        score_weight: weight / self.tasks_in[group] as f64,
                    });
                }
            }
        }
        ([firsts, seconds], rows)
    }

    /// One value for each group: the mean over its tasks.
    pub fn per_group(&self, value: impl Fn(&str) -> f64) -> Vec<f64> {
        let mut sums = vec![0.0; self.groups()];
        for (task, group) in &self.tasks {
            sums[*group] += value(task);
        }
        let sums = sums.into_iter().zip(&self.tasks_in);
        sums.map(|(sum, n)| sum / *n as f64).collect()
    }

    /// The mean over all groups.
    fn mean(&self, value: impl Fn(&str) -> f64) -> f64 {
        self.per_group(value).iter().sum::<f64>() / self.groups() as f64
    }

    /// How many groups some of these tasks belong to, and how much of all tasks they are if each group
    /// counts once. The tasks are given by their places in the list.
    pub fn part(&self, some: &[usize]) -> (usize, f64) {
        let mut found: BTreeMap<usize, usize> = BTreeMap::new();
        for task in some {
            *found.entry(self.tasks[*task].1).or_default() += 1;
        }
        let of_group = |(group, n): (&usize, &usize)| *n as f64 / self.tasks_in[*group] as f64;
        let share = found.iter().map(of_group).sum::<f64>() / self.groups() as f64;
        (found.len(), share)
    }
}

/// What the runs of a comparison do after the last cutoff.
pub enum LaterActions {
    /// In at most a tenth of the comparisons of two runs, one of them goes on. Whatever it does then,
    /// it cannot add more than 10 points to how much is lost in the other harness.
    Few,
    /// Too many of the runs do not say how long they are.
    Unknown,
    Many(LongRuns),
}

/// How long the runs of a comparison are of which many go on after the last cutoff.
#[derive(Debug, Clone, PartialEq)]
pub struct LongRuns {
    /// The mean number of actions of a run, by harness and then by agent.
    pub mean_actions: [[f64; 2]; 2],
    /// Nine of ten runs have at most this many actions.
    pub nine_in_ten: u64,
}

fn mean(runs: &[&Run], value: impl Fn(&Run) -> f64) -> f64 {
    runs.iter().map(|run| value(run)).sum::<f64>() / runs.len() as f64
}

/// Runs that are compared one by one: the first of one kind with the first of the other, and so on.
type Compared<'a> = [Vec<&'a Run>; 2];

/// For each cutoff, one table for each view.
fn tables<'a>(compared: &Compared<'a>, measures: &[Vec<usize>]) -> Vec<Vec<Table>> {
    let table = |&m: &usize| {
        let [first, second] = compared.each_ref().map(|runs| -> Vec<&'a [f64]> {
            let features = runs.iter().map(|run| run.features[m].as_deref());
            features.flatten().collect()
        });
        Table::differences(&first, &second)
    };
    let cutoffs = measures.iter().map(|views| views.iter().map(table));
    cutoffs.map(Iterator::collect).collect()
}

/// A table with nothing but the number of actions. Two runs count as equally long if one of them does
/// not say how long it is.
fn lengths(compared: &Compared, length: impl Fn(&Run) -> Option<u64>) -> Table {
    let [first, second] = compared;
    let both = first
        .iter()
        .zip(second)
        .map(|(a, b)| length(a).zip(length(b)));
    let both = both.map(|both| both.map_or([[0.0]; 2], |(a, b)| [[a as f64], [b as f64]]));
    let both: Vec<[[f64; 1]; 2]> = both.collect();
    let [first, second] =
        [0, 1].map(|kind| -> Vec<&[f64]> { both.iter().map(|both| &both[kind][..]).collect() });
    Table::differences(&first, &second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_counts_as_completed_unless_it_says_otherwise() {
        let read = |more: &str| -> Run {
            let run = r#"{"agent": "a", "harness": "x", "task": "t", "group": "g", "features": []"#;
            serde_json::from_str(&format!("{run}{more}}}")).unwrap()
        };
        let run = read("");
        assert!(run.completed && run.score.is_none() && run.harness_version.is_none());
        assert!(!read(r#", "completed": false"#).completed);
    }

    /// How far the versions of two agents are apart. Each has one run on each task, and an empty
    /// text stands for no version.
    fn apart<const N: usize>(ours: [&str; N], theirs: [&str; N]) -> Option<f64> {
        let runs = [("a", ours), ("b", theirs)].map(|(agent, versions)| {
            let runs = versions.into_iter().enumerate();
            runs.map(move |(task, version)| Run {
                agent: agent.into(),
                harness_version: Some(version.to_string()).filter(|v| !v.is_empty()),
                task: task.to_string(),
                group: task.to_string(),
                ..Run::default()
            })
        });
        let runs: Vec<Run> = runs.into_iter().flatten().collect();
        let runs = Runs::unchecked(&runs);
        let pair = ["a", "b"].map(|agent| runs.of(agent, "").clone());
        Shared::new(std::slice::from_ref(&pair)).versions_apart(&pair, &runs)
    }

    #[test]
    fn a_run_without_a_version_counts_like_the_others_if_those_agree() {
        assert_eq!(
            apart(["1", "1", "1", "1"], ["1", "2", "2", "2"]),
            Some(0.75)
        );
        assert_eq!(apart(["1", "", "", ""], ["1", "2", "2", "2"]), Some(0.75));
        assert_eq!(apart(["1", "1", "", ""], ["", "", "2", "2"]), Some(1.0));
        assert_eq!(apart(["1", "", "", ""], ["1", "", "1", "1"]), Some(0.0));
        // Nobody knows which of the two versions the other runs had.
        assert_eq!(apart(["1", "2", "", ""], ["1", "1", "1", "1"]), Some(0.5));
        assert_eq!(apart(["", "", "", ""], ["1", "1", "1", "1"]), None);
    }

    #[test]
    fn a_missing_version_is_that_of_the_same_agent_in_the_same_harness() {
        let run = |agent: &str, harness: &str, version: Option<&str>| Run {
            agent: agent.into(),
            harness: harness.into(),
            harness_version: version.map(String::from),
            ..Run::default()
        };
        let runs = [
            run("a", "x", Some("1")),
            run("a", "x", None),
            run("a", "y", None),
            run("b", "x", None),
            run("b", "y", Some("2")),
            run("b", "y", Some("3")),
            run("b", "y", None),
        ];
        let found = Runs::unchecked(&runs);
        let versions = runs.each_ref().map(|run| found.version(run));
        let expected = [Some("1"), Some("1"), None, None, Some("2"), Some("3"), None];
        assert_eq!(versions, expected);
    }

    #[test]
    fn a_part_of_the_tasks_is_as_large_as_its_share_of_each_group() {
        let tasks = [("1", "g"), ("2", "g"), ("3", "h"), ("4", "g"), ("5", "g")];
        let shared = Shared::of(tasks);
        assert_eq!(shared.groups(), 2);
        assert_eq!(shared.part(&[0, 4]), (1, 0.25));
        assert_eq!(shared.part(&[2, 3]), (2, 0.625));
        assert_eq!(shared.part(&[0, 1, 2, 3, 4]), (2, 1.0));
    }
}
