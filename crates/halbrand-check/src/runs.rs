//! The runs of a study, and which of them can be compared.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use halbrand_anor::is_invisible;
use serde::Deserialize;
use thiserror::Error;

use crate::paired::{Row, Side};
use crate::table::Table;

#[derive(Debug, Error, PartialEq, Eq)]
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

/// A name from a study, without anything that could change the text around it.
pub(crate) fn printable(name: &str) -> String {
    let safe = |c: char| if is_invisible(c) { '?' } else { c };
    let mut shown: String = name.chars().take(LONGEST_NAME).map(safe).collect();
    if name.chars().count() > LONGEST_NAME {
        shown += "...";
    }
    if shown.trim().is_empty() {
        shown = "(no name)".into();
    }
    shown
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
    /// How well the run did, if that is known. More is better.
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

    fn version(&self) -> Option<&str> {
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

/// Where runs took place: a harness, or one version of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place<'a> {
    pub harness: &'a str,
    /// The only version that counts here, if the versions are compared with each other.
    pub version: Option<&'a str>,
}

impl fmt::Display for Place<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.harness)?;
        self.version.map_or(Ok(()), |v| write!(f, " {v}"))
    }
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
                let (agent, harness) = (printable(&run.agent), printable(&run.harness));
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

    fn in_harness(&self, agent: &str, harness: &str) -> &Tasks<'a> {
        &self.0[agent][harness]
    }

    /// The runs of an agent in one place, by task.
    pub fn of(&self, agent: &str, place: Place) -> Tasks<'a> {
        let tasks = self.in_harness(agent, place.harness).iter();
        let tasks = tasks.map(|(task, runs)| {
            let counts = |run: &&&Run| place.version.is_none() || place.version == run.version();
            (*task, runs.iter().filter(counts).copied().collect())
        });
        tasks
            .filter(|(_, runs): &(_, Vec<_>)| !runs.is_empty())
            .collect()
    }

    pub fn harnesses(&self, agent: &str) -> BTreeSet<&'a str> {
        let runs = self.0.get(agent).into_iter();
        runs.flat_map(|harnesses| harnesses.keys().copied())
            .collect()
    }

    /// Every harness that all of these agents used. A harness counts as several places if they ran
    /// at least half of their common tasks in more than one version of it.
    pub fn places(&self, agents: &[&str]) -> Vec<Place<'a>> {
        let used = agents.iter().map(|agent| self.harnesses(agent));
        let shared = used.reduce(|a, b| &a & &b).unwrap_or_default();
        let places = shared.into_iter().flat_map(|harness| {
            let mut versions: Vec<_> = self.versions_to_compare(agents, harness);
            if versions.is_empty() {
                versions.push(None);
            }
            versions
                .into_iter()
                .map(move |version| Place { harness, version })
        });
        places.collect()
    }

    fn versions_to_compare(&self, agents: &[&str], harness: &str) -> Vec<Option<&'a str>> {
        let common = |version: Option<&'a str>| {
            let of = |agent: &&str| self.of(agent, Place { harness, version });
            let tasks = agents.iter().map(of);
            let tasks = tasks.map(|runs| runs.into_keys().collect::<BTreeSet<&str>>());
            tasks.reduce(|a, b| &a & &b).unwrap_or_default()
        };
        let versions = agents.iter().flat_map(|a| self.versions(a, harness));
        let versions: BTreeSet<&str> = versions.flatten().collect();
        let tasks: Vec<_> = versions.iter().map(|v| common(Some(v))).collect();
        let most = common(None).len();
        let ran_again = |i: usize| {
            let mut others = tasks.iter().enumerate().filter(|(j, _)| *j != i);
            others.any(|(_, other)| {
                let both = tasks[i].intersection(other).count();
                both > 0 && 2 * both >= most
            })
        };
        let versions = versions.iter().enumerate();
        versions
            .filter(|(i, _)| ran_again(*i))
            .map(|(_, version)| Some(*version))
            .collect()
    }

    /// The versions an agent ran in, and whether some runs do not say.
    pub fn versions(&self, agent: &str, harness: &str) -> BTreeSet<Option<&'a str>> {
        let runs = self.in_harness(agent, harness).values().flatten();
        runs.map(|r| r.version()).collect()
    }
}

/// Runs of two kinds on the same tasks, such as two agents in one harness.
pub type Pair<'a, 'b> = [&'b Tasks<'a>; 2];

/// Tasks that every one of these pairs has run, with a number for the group each belongs to.
pub struct Shared<'a> {
    pub tasks: Vec<(&'a str, usize)>,
    pub groups: usize,
}

impl<'a> Shared<'a> {
    pub fn new(pairs: &[Pair<'a, '_>]) -> Self {
        let first = pairs[0][0];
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
    pub fn runs(&self, pair: Pair<'a, '_>) -> usize {
        let count = |t: &&str| pair[0][*t].len() + pair[1][*t].len();
        self.tasks.iter().map(|(task, _)| count(task)).sum()
    }

    /// How many runs of each kind are of no such task, although everyone has a run in their group.
    /// Those are repeats that not everyone has.
    pub fn left_out(&self, pairs: &[Pair<'a, '_>]) -> [usize; 2] {
        let groups = |runs: &Tasks<'a>| -> BTreeSet<&'a str> {
            runs.values().flatten().map(|r| r.group.as_str()).collect()
        };
        let mut everyone = pairs.iter().flatten().map(|runs| groups(runs));
        let first = everyone.next().unwrap_or_default();
        let shared = everyone.fold(first, |all, more| &all & &more);
        let used: BTreeSet<&str> = self.tasks.iter().map(|(task, _)| *task).collect();
        [0, 1].map(|kind| {
            let tasks = pairs.iter().flat_map(|pair| pair[kind]);
            let unused = tasks.filter(|(task, _)| !used.contains(*task));
            let runs = unused.flat_map(|(_, runs)| runs);
            runs.filter(|r| shared.contains(r.group.as_str())).count()
        })
    }

    /// How much of a comparison is between runs in different versions of the harness, from 0 to 1.
    /// Runs that do not say their version are taken to be like the others.
    pub fn versions_apart(&self, pair: Pair<'a, '_>) -> f64 {
        let tasks_in = self.tasks_in();
        let (mut apart, mut known) = (0.0, 0.0);
        for &(task, group) in &self.tasks {
            let (ours, theirs) = (&pair[0][task], &pair[1][task]);
            let weight = 1.0 / (ours.len() * theirs.len() * tasks_in[group]) as f64;
            let versions = |runs: &[&'a Run]| runs.iter().filter_map(|r| r.version()).collect();
            let [ours, theirs]: [Vec<&str>; 2] = [versions(ours), versions(theirs)];
            let same = |v: &&str| theirs.iter().filter(|other| *other == v).count();
            let same: usize = ours.iter().map(same).sum();
            let pairs = ours.len() * theirs.len();
            known += weight * pairs as f64;
            apart += weight * (pairs - same) as f64;
        }
        match known > 0.0 {
            true => apart / known,
            false => 0.0,
        }
    }

    fn tasks_in(&self) -> Vec<usize> {
        let mut tasks_in = vec![0; self.groups];
        for (_, group) in &self.tasks {
            tasks_in[*group] += 1;
        }
        tasks_in
    }

    /// Measures that all of these runs have, by number of steps seen.
    pub fn measures(&self, pairs: &[Pair<'a, '_>], measures: &[Measure]) -> Vec<Vec<usize>> {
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
    pub fn side(&self, pair: Pair<'a, '_>, measures: &[Vec<usize>]) -> Side {
        let (compared, rows) = self.compared(pair);
        Side::new(tables(&compared, measures), rows)
    }

    /// The same for both harnesses. If every run says how long it was, there is one more table for
    /// each cutoff at the end, with nothing but the number of actions.
    pub fn sides_with_length(
        &self,
        pairs: &[Pair<'a, '_>; 2],
        measures: &[Vec<usize>],
    ) -> [Side; 2] {
        let sides = pairs.map(|pair| self.compared(pair));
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
            Side::new(cutoffs, rows)
        })
    }

    fn compared(&self, pair: Pair<'a, '_>) -> (Compared<'a>, Vec<Row>) {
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
}
