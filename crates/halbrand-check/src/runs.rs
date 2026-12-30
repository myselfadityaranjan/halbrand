//! The runs of a study, and which of them can be compared.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::shortened;
use serde::Deserialize;
use thiserror::Error;

use crate::paired::{Row, Side};
use crate::table::Table;
use crate::watch::Parts;

#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum CheckError {
    #[error("the check was stopped before it was done")]
    Stopped,
    #[error("there are no completed runs with recorded actions to check")]
    NoRuns,
    #[error("a check needs at least two agents")]
    OneAgent,
    #[error("{0}")]
    Settings(String),
    #[error("the {which} version {detail}")]
    Version { which: &'static str, detail: String },
    #[error("trial '{trial_id}' cannot be read: {detail}")]
    Trial { trial_id: String, detail: String },
    #[error("run {run} cannot be compared: {detail}")]
    Malformed { run: String, detail: String },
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
    pub view: String,
    pub cutoff: i64,
}

/// One run of an agent on a task.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub agent: String,
    pub harness: String,
    #[serde(default)]
    pub harness_version: Option<String>,
    /// Runs are compared with runs of the same task, under the same conditions.
    pub task: String,
    /// Tasks that are related to each other share a group, which counts once.
    pub group: String,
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
}

fn yes() -> bool {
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
            group: String::new(),
            completed: true,
            features: Vec::new(),
            score: None,
            cost_usd: None,
            actions: BTreeMap::new(),
            lengths: Vec::new(),
        }
    }
}

impl Run {
    pub fn acted(&self) -> bool {
        self.features.iter().any(Option::is_some)
    }

    pub fn version(&self) -> Option<&str> {
        self.harness_version.as_deref()
    }
}

/// No number of a run may be larger. Up to here, whole numbers and the squares of all numbers are
/// still exact enough to compare.
const LARGEST: f64 = 1e15;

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
        let too_large = |what: &str, value: f64| {
            let large = value.abs() > LARGEST;
            large.then(|| format!("{what} is {value:e}, which is too large to compare"))
        };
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

/// The version that all of these runs name, apart from those that say nothing.
fn only_version<'a>(tasks: &Tasks<'a>) -> Option<&'a str> {
    let runs = tasks.values().flatten();
    let versions: BTreeSet<&str> = runs.filter_map(|run| run.version()).collect();
    versions.first().filter(|_| versions.len() == 1).copied()
}

/// The runs of a study by agent and harness.
pub struct Runs<'a>(BTreeMap<&'a str, BTreeMap<&'a str, Tasks<'a>>>);

impl<'a> Runs<'a> {
    pub fn new(
        runs: impl IntoIterator<Item = &'a Run>,
        measures: &[Measure],
    ) -> Result<Self, CheckError> {
        let mut shape = Shape::new(measures);
        let mut found: BTreeMap<_, BTreeMap<_, Tasks>> = BTreeMap::new();
        for (index, run) in runs.into_iter().enumerate() {
            if let Some(detail) = shape.problem(run) {
                let (agent, harness) = (shown(&run.agent), shown(&run.harness));
                let run = format!("{index} ({agent} in {harness})");
                return Err(CheckError::Malformed { run, detail });
            }
            found
                .entry(run.agent.as_str())
                .or_default()
                .entry(run.harness.as_str())
                .or_default()
                .entry(run.task.as_str())
                .or_default()
                .push(run);
        }
        Ok(Self(found))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The runs of an agent in one harness, by task.
    pub fn of(&self, agent: &str, harness: &str) -> &Tasks<'a> {
        &self.0[agent][harness]
    }

    pub fn harnesses(&self, agent: &str) -> BTreeSet<&'a str> {
        let runs = self.0.get(agent).into_iter();
        runs.flat_map(|harnesses| harnesses.keys().copied())
            .collect()
    }
}

/// Runs of two kinds on the same tasks, such as two agents in one harness.
pub type Pair<'a> = [Tasks<'a>; 2];

/// Tasks that every one of these pairs has run, with a number for the group each belongs to.
pub struct Shared<'a> {
    pub tasks: Vec<(&'a str, usize)>,
    pub groups: usize,
}

impl<'a> Shared<'a> {
    pub fn new(pairs: &[Pair<'a>]) -> Self {
        let first = &pairs[0][0];
        let everywhere = |task: &str| pairs.iter().flatten().all(|t| t.contains_key(task));
        let mut numbers = BTreeMap::new();
        let mut tasks = Vec::new();
        for (task, runs) in first.iter().filter(|(task, _)| everywhere(task)) {
            let next = numbers.len();
            let group = *numbers.entry(runs[0].group.as_str()).or_insert(next);
            tasks.push((*task, group));
        }
        Self {
            tasks,
            groups: numbers.len(),
        }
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
    /// A run that does not say it counts like the other runs of its kind, if they all name the same
    /// version. None if there is no version to compare.
    pub fn versions_apart(&self, pair: &Pair<'a>) -> Option<f64> {
        let usual = pair.each_ref().map(only_version);
        let share = |counts: fn(&str, &str) -> bool| {
            self.mean(|task| {
                let versions = [0, 1].map(|side| {
                    let runs = pair[side][task].iter();
                    runs.map(move |run| run.version().or(usual[side]))
                });
                let [ours, theirs] = versions;
                let all = ours.len() * theirs.len();
                let pairs = ours.flat_map(|a| theirs.clone().map(move |b| a.zip(b)));
                pairs.flatten().filter(|(a, b)| counts(a, b)).count() as f64 / all as f64
            })
        };
        let known = share(|_, _| true);
        (known > 0.0).then(|| share(|a, b| a != b) / known)
    }

    fn tasks_in(&self) -> Vec<usize> {
        let mut tasks_in = vec![0; self.groups];
        for (_, group) in &self.tasks {
            tasks_in[*group] += 1;
        }
        tasks_in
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

    /// The same for both harnesses. If every run says how long it was, there is one more table for
    /// each cutoff at the end, with nothing but the number of actions.
    pub fn sides_with_length(
        &self,
        pairs: &[Pair<'a>; 2],
        measures: &[Vec<usize>],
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
                let length = |views: &Vec<usize>| vec![lengths(&compared, views[0])];
                cutoffs.extend(measures.iter().map(length));
            }
            Side::new(cutoffs, rows, work)
        })
    }

    fn compared(&self, pair: &Pair<'a>) -> (Compared<'a>, Vec<Row>) {
        let tasks_in = self.tasks_in();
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
                        score_weight: weight / tasks_in[group] as f64,
                    });
                }
            }
        }
        ([firsts, seconds], rows)
    }

    /// One value for each group: the mean over its tasks.
    pub fn per_group(&self, value: impl Fn(&str) -> f64) -> Vec<f64> {
        let mut sums = vec![(0.0, 0.0); self.groups];
        for (task, group) in &self.tasks {
            let sum = &mut sums[*group];
            *sum = (sum.0 + value(task), sum.1 + 1.0);
        }
        sums.into_iter().map(|(sum, n)| sum / n).collect()
    }

    /// The mean over all groups.
    fn mean(&self, value: impl Fn(&str) -> f64) -> f64 {
        self.per_group(value).iter().sum::<f64>() / self.groups as f64
    }

    /// How much of the tasks these are, if each group counts once.
    pub fn share(&self, which: impl Fn(&str) -> bool) -> f64 {
        self.mean(|task| f64::from(u8::from(which(task))))
    }

    /// How many groups these tasks belong to.
    pub fn groups_of(&self, which: impl Fn(&str) -> bool) -> usize {
        let tasks = self.tasks.iter().filter(|(task, _)| which(task));
        tasks.map(|(_, group)| group).collect::<BTreeSet<_>>().len()
    }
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

/// A table with nothing but the number of actions.
fn lengths(compared: &Compared, measure: usize) -> Table {
    let lengths = compared.each_ref().map(|runs| -> Vec<[f64; 1]> {
        let lengths = runs.iter().map(|run| [run.lengths[measure] as f64]);
        lengths.collect()
    });
    let [first, second] = lengths
        .each_ref()
        .map(|lengths| -> Vec<&[f64]> { lengths.iter().map(|length| length.as_slice()).collect() });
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
        let runs = [ours, theirs].map(|versions| {
            let runs = versions.iter().enumerate().map(|(task, version)| {
                let run = serde_json::json!({
                    "agent": "a", "harness": "x", "task": task.to_string(),
                    "group": task.to_string(), "features": [],
                    "harness_version": Some(version).filter(|v| !v.is_empty()),
                });
                serde_json::from_value(run).unwrap()
            });
            runs.collect::<Vec<Run>>()
        });
        let pair = runs.each_ref().map(|runs| {
            let tasks = runs.iter().map(|run| (run.task.as_str(), vec![run]));
            tasks.collect()
        });
        Shared::new(std::slice::from_ref(&pair)).versions_apart(&pair)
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
}
