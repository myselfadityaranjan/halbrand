//! What a check asks: which two agents it compares, and in which harnesses or versions of one.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ptr;

use halbrand_anor::text::listed;

use crate::check::{MIN_TASKS, NOTABLE};
use crate::report::{Answer, NotCompared};
use crate::runs::{repeats, Pair, Run, Runs, Shared, Tasks};

/// Where runs took place: a harness, or some versions of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place<'a> {
    harness: &'a str,
    versions: Versions<'a>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Versions<'a> {
    All,
    One(&'a str),
    /// What each of two agents ran in where they have no version in common. `None` stands for runs
    /// that do not say it.
    Apart([BTreeSet<Option<&'a str>>; 2]),
    /// Those that no other question is about.
    Others,
}

impl<'a> Place<'a> {
    fn new(harness: &'a str, versions: Versions<'a>) -> Self {
        Self { harness, versions }
    }

    fn all(harness: &'a str) -> Self {
        Self::new(harness, Versions::All)
    }

    /// The runs of an agent in this place, by task.
    pub fn runs(&self, all: &Runs<'a>, agent: &str) -> Tasks<'a> {
        let mut tasks = all.of(agent, self.harness).clone();
        if let Versions::One(version) = self.versions {
            for runs in tasks.values_mut() {
                runs.retain(|run| all.version(run) == Some(version));
            }
            tasks.retain(|_, runs| !runs.is_empty());
        }
        tasks
    }

    /// Whether a run of an agent in this harness belongs here. One without a score could belong
    /// anywhere if it does not say its version. `agent` is 0 or 1, as in the question.
    fn could_hold(&self, run: &'a Run, agent: usize, scored: &Runs<'a>) -> bool {
        let version = scored.version(run);
        let is_here = match &self.versions {
            Versions::All | Versions::Others => true,
            Versions::One(only) => version == Some(only),
            Versions::Apart(each) => {
                each[agent].contains(&version) || each[agent].contains(&run.version())
            }
        };
        is_here || run.score.is_none() && version.is_none()
    }
}

impl fmt::Display for Place<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.harness)?;
        let unknown = BTreeSet::from([None]);
        match &self.versions {
            Versions::All => Ok(()),
            Versions::One(version) => write!(f, " {version}"),
            Versions::Apart(versions) if versions.iter().all(|v| *v == unknown) => {
                write!(f, " {NOT_RECORDED}")
            }
            Versions::Apart(versions) => {
                let [ours, theirs] = versions.each_ref().map(|versions| {
                    let names = versions
                        .iter()
                        .map(|v| v.unwrap_or("not recorded").to_owned());
                    listed(&names.collect::<Vec<_>>())
                });
                write!(f, " {ours} vs {theirs}")
            }
            Versions::Others => f.write_str(" (other versions)"),
        }
    }
}

const NOT_RECORDED: &str = "(version not recorded)";

/// Could the harness explain a difference between these agents?
#[derive(Debug)]
pub struct Question<'a> {
    pub agents: [&'a str; 2],
    /// Two places to compare, or fewer if the agents do not share two.
    pub places: Vec<Place<'a>>,
    /// The only tasks that count, unless all do.
    tasks: Option<BTreeSet<&'a str>>,
    /// Whether more than a tenth of all tasks are here in versions that are too small to look at one
    /// by one. What only some of them change could be lost among the others, so the answer is never
    /// a no.
    pub mixes_versions: bool,
    /// Another question is about the same runs, so only a yes adds something to it.
    only_yes: bool,
}

/// The group of each task, and the mean scores on it by place and then by agent.
pub type Scores<'a> = BTreeMap<&'a str, (&'a str, [[f64; 2]; 2])>;

/// The runs of an agent on a task in one place.
struct Cell<'a> {
    runs: Vec<&'a Run>,
    missing: usize,
}

impl Cell<'_> {
    /// The mean score, or none if nothing is known about any run.
    fn mean(&self, if_unknown: Option<f64>) -> Option<f64> {
        let recorded = self.runs.iter().map(|run| run.score);
        let all = recorded.chain((0..self.missing).map(|_| None));
        let scores: Vec<f64> = all.filter_map(|score| score.or(if_unknown)).collect();
        (!scores.is_empty()).then(|| scores.iter().sum::<f64>() / scores.len() as f64)
    }
}

impl<'a> Question<'a> {
    fn new(agents: [&'a str; 2], places: impl IntoIterator<Item = Place<'a>>) -> Self {
        Self {
            agents,
            places: places.into_iter().collect(),
            tasks: None,
            mixes_versions: false,
            only_yes: false,
        }
    }

    /// The same question for all versions.
    pub fn in_all_versions(&self) -> Self {
        let places = self.places.iter().map(|place| Place::all(place.harness));
        Self::new(self.agents, places)
    }

    /// The runs of both agents in each place.
    pub fn runs(&self, runs: &Runs<'a>) -> Vec<Pair<'a>> {
        let of = |place: &Place<'a>| {
            self.agents.map(|agent| {
                let mut tasks = place.runs(runs, agent);
                if let Some(only) = &self.tasks {
                    tasks.retain(|task, _| only.contains(task));
                }
                tasks
            })
        };
        self.places.iter().map(of).collect()
    }

    /// The same, and those on tasks that not everyone ran, if the versions say which of them belong
    /// here.
    pub fn runs_with_others(&self, runs: &Runs<'a>) -> Vec<Pair<'a>> {
        let is_named = |place: &Place| matches!(place.versions, Versions::All | Versions::One(_));
        match self.places.iter().all(is_named) {
            true => Self::new(self.agents, self.places.iter().cloned()).runs(runs),
            false => self.runs(runs),
        }
    }

    /// The scores of both agents in both of the two places. Runs without a score are left out, or
    /// have the one that `if_lost` names for their place and agent. `scored` holds the runs that have
    /// one.
    pub fn scores(
        &self,
        all: &Runs<'a>,
        scored: &Runs<'a>,
        if_lost: Option<[[f64; 2]; 2]>,
    ) -> Scores<'a> {
        let there = self.places.iter().flat_map(|place| {
            let of = |agent| all.of(agent, place.harness).keys().copied();
            self.agents.into_iter().flat_map(of)
        });
        let tasks: BTreeSet<&str> = there.collect();
        let on_task = |task| {
            let cells = self.cells(task, all, scored);
            let is_known = |cell: &&Cell| cell.runs.iter().any(|run| run.score.is_some());
            let known = cells.as_flattened().iter().filter(is_known).count();
            // Where all four are known, the question was asked for the right tasks already.
            let is_asked = |tasks: &BTreeSet<&str>| known < 4 || tasks.contains(task);
            if known == 0 || !self.tasks.as_ref().is_none_or(is_asked) {
                return None;
            }
            let mean = |h: usize, a: usize| cells[h][a].mean(if_lost.map(|scores| scores[h][a]));
            let [[a, b], [c, d]] = [0, 1].map(|h| [0, 1].map(|a| mean(h, a)));
            let mut runs = cells.as_flattened().iter().flat_map(|cell| &cell.runs);
            Some((task, (runs.next()?.group.as_str(), [[a?, b?], [c?, d?]])))
        };
        tasks.into_iter().filter_map(on_task).collect()
    }

    /// The runs on a task by place and then by agent. Some are missing if an agent ran the task more
    /// often in the other place, and the other agent did in this one.
    fn cells(&self, task: &str, all: &Runs<'a>, scored: &Runs<'a>) -> [[Cell<'a>; 2]; 2] {
        let in_harness = |h: usize, a: usize| {
            let runs = all.of(self.agents[a], self.places[h].harness).get(task);
            runs.into_iter().flatten().copied()
        };
        let runs = [0, 1].map(|h| {
            [0, 1].map(|a| -> Vec<&Run> {
                let runs = in_harness(h, a);
                runs.filter(|run| self.places[h].could_hold(run, a, scored))
                    .collect()
            })
        });
        let expected = |h: usize, a: usize| repeats(&runs[1 - h][a]).min(repeats(&runs[h][1 - a]));
        [0, 1].map(|h| {
            [0, 1].map(|a| Cell {
                runs: runs[h][a].clone(),
                missing: expected(h, a).saturating_sub(in_harness(h, a).count()),
            })
        })
    }

    /// Whether a report should have this answer to it.
    pub fn is_worth(&self, answer: Answer) -> bool {
        !self.only_yes || answer == Answer::Yes
    }

    /// Whether it is about all tasks that both agents ran in both places.
    pub fn is_about_all_tasks(&self) -> bool {
        self.tasks.is_none()
    }
}

/// Every two agents, once for each two harnesses that both of them used. The list ends early if
/// nobody waits for it any more.
pub fn questions<'a>(
    agents: &'a [String],
    runs: &Runs<'a>,
    is_stopped: impl Fn() -> bool,
) -> Vec<Question<'a>> {
    let names: Vec<&str> = agents.iter().map(String::as_str).collect();
    let mut all = Vec::new();
    for pair in two_of(&names).into_iter().take_while(|_| !is_stopped()) {
        let shared = &runs.harnesses(pair[0]) & &runs.harnesses(pair[1]);
        let shared: Vec<&str> = shared.into_iter().collect();
        let mut found = Vec::new();
        for harness in &shared {
            found.extend(between_versions(runs, pair, harness, shared.len() == 1));
        }
        for harnesses in two_of(&shared) {
            found.extend(between_harnesses(runs, pair, harnesses));
        }
        if found.is_empty() {
            found.push(Question::new(pair, shared.into_iter().map(Place::all)));
        }
        all.extend(found);
    }
    all
}

/// Every two agents, once for each two harnesses that both of them used, if some of their runs
/// there have a score, but one agent has none in one of the harnesses.
pub fn without_scores<'a>(
    agents: &'a [String],
    runs: &Runs<'a>,
    scored: &Runs<'a>,
) -> Vec<Question<'a>> {
    let names: Vec<&str> = agents.iter().map(String::as_str).collect();
    let mut found = Vec::new();
    for pair in two_of(&names) {
        let there = |runs: &Runs<'a>| pair.map(|agent| runs.harnesses(agent));
        let ([a, b], scored) = (there(runs), there(scored));
        let shared: Vec<&str> = (&a & &b).into_iter().collect();
        found.extend(two_of(&shared).into_iter().filter_map(|harnesses| {
            let has_scores =
                |harness: &&str| scored.each_ref().map(|there| there.contains(harness));
            let has_scores = harnesses.each_ref().map(has_scores);
            let is_some = has_scores.as_flattened().contains(&true);
            let is_all = !has_scores.as_flattened().contains(&false);
            (is_some && !is_all).then(|| Question::new(pair, harnesses.map(Place::all)))
        }));
    }
    found
}

/// Every two harnesses that one agent used, and every two versions of one.
pub fn places_of<'a>(agent: &'a str, runs: &Runs<'a>) -> Vec<[Place<'a>; 2]> {
    let harnesses: Vec<&str> = runs.harnesses(agent).into_iter().collect();
    let versions = harnesses.iter().flat_map(|harness| {
        let there = runs.of(agent, harness);
        let parts = by_version([there; 2], there.keys().copied(), runs);
        let pairs = run_again(&parts, there.len()).into_iter();
        pairs.map(|pair| pair.map(|v| Place::new(harness, Versions::One(v))))
    });
    let whole = two_of(&harnesses).into_iter();
    versions
        .chain(whole.map(|pair| pair.map(Place::all)))
        .collect()
}

fn two_of<T: Copy>(all: &[T]) -> Vec<[T; 2]> {
    let all = all.iter().enumerate();
    let pairs = all.clone().flat_map(|(i, a)| {
        let later = all.clone().skip(i + 1);
        later.map(|(_, b)| [*a, *b])
    });
    pairs.collect()
}

/// The versions that two agents have in common on a task, or else what each of them ran in.
fn versions_on<'a>(
    there: [&Tasks<'a>; 2],
    task: &str,
    version: impl Fn(&'a Run) -> Option<&'a str>,
) -> Vec<Versions<'a>> {
    let versions = there.map(|tasks| -> BTreeSet<Option<&str>> {
        tasks[task].iter().map(|run| version(run)).collect()
    });
    let common = &versions[0] & &versions[1];
    if common.iter().all(Option::is_none) {
        return vec![Versions::Apart(versions)];
    }
    common.into_iter().flatten().map(Versions::One).collect()
}

/// Places in a list of tasks.
type Part = Vec<usize>;

/// The tasks that two agents ran in one harness, by the versions that they ran in. A task with several
/// runs can be in several parts.
fn by_version<'a>(
    there: [&Tasks<'a>; 2],
    tasks: impl Iterator<Item = &'a str>,
    runs: &Runs<'a>,
) -> BTreeMap<Versions<'a>, Part> {
    let mut parts: BTreeMap<_, Part> = BTreeMap::new();
    for (i, task) in tasks.enumerate() {
        for versions in versions_on(there, task, |run| runs.version(run)) {
            parts.entry(versions).or_default().push(i);
        }
    }
    parts
}

/// The same for two harnesses. Only one that ran in several versions is named with them.
fn by_versions<'a>(
    there: &[Pair<'a>; 2],
    shared: &Shared<'a>,
    version: impl Fn(&'a Run) -> Option<&'a str> + Copy,
) -> BTreeMap<[Versions<'a>; 2], Part> {
    let mut parts: BTreeMap<[Versions; 2], Part> = BTreeMap::new();
    for (i, (task, _)) in shared.tasks.iter().enumerate() {
        let [x, y] = there
            .each_ref()
            .map(|pair| versions_on(pair.each_ref(), task, version));
        for v in &x {
            for w in &y {
                parts.entry([v.clone(), w.clone()]).or_default().push(i);
            }
        }
    }
    let differs = [0, 1].map(|h| {
        let versions: BTreeSet<&Versions> = parts.keys().map(|versions| &versions[h]).collect();
        versions.len() > 1
    });
    let named = |[x, y]: [Versions<'a>; 2]| {
        let name = |h: usize, versions| if differs[h] { versions } else { Versions::All };
        [name(0, x), name(1, y)]
    };
    let parts = parts.into_iter();
    parts.map(|(v, part)| (named(v), part)).collect()
}

/// Every two versions in which at least half of all tasks ran.
fn run_again<'a>(parts: &BTreeMap<Versions<'a>, Part>, all: usize) -> Vec<[&'a str; 2]> {
    let versions = parts.iter().filter_map(|(versions, part)| match versions {
        Versions::One(version) => Some((*version, part)),
        _ => None,
    });
    let mut pairs = two_of(&versions.collect::<Vec<_>>());
    pairs.retain(|[(_, a), (_, b)]| {
        let both = a.iter().filter(|task| b.binary_search(task).is_ok());
        2 * both.count() >= all
    });
    pairs.into_iter().map(|pair| pair.map(|(v, _)| v)).collect()
}

fn is_large(shared: &Shared, part: &[usize]) -> bool {
    shared.part(part).1 > NOTABLE
}

/// The tasks in none of these parts.
fn others<'p>(shared: &Shared, parts: impl Iterator<Item = &'p Part>) -> Part {
    let taken: BTreeSet<usize> = parts.flatten().copied().collect();
    let all = 0..shared.tasks.len();
    all.filter(|task| !taken.contains(task)).collect()
}

fn names<'a>(shared: &Shared<'a>, part: &[usize]) -> Option<BTreeSet<&'a str>> {
    Some(part.iter().map(|task| shared.tasks[*task].0).collect())
}

/// Compares the versions of one harness with each other, if the agents ran most tasks in both. If
/// there is no other harness, what this leaves out is a question of its own.
fn between_versions<'a>(
    runs: &Runs<'a>,
    agents: [&'a str; 2],
    harness: &'a str,
    is_only_one: bool,
) -> Vec<Question<'a>> {
    let there = agents.map(|agent| runs.of(agent, harness).clone());
    let shared = Shared::new(std::slice::from_ref(&there));
    let tasks = shared.tasks.iter().map(|(task, _)| *task);
    let parts = by_version(there.each_ref(), tasks, runs);
    let pairs = run_again(&parts, shared.tasks.len());
    let place = |version| Place::new(harness, Versions::One(version));
    let mut all: Vec<Question> = pairs
        .iter()
        .map(|pair| Question::new(agents, pair.map(place)))
        .collect();
    if is_only_one && !pairs.is_empty() {
        let is_compared = |versions: &Versions| {
            let mut compared = pairs.iter().flatten();
            compared.any(|v| *versions == Versions::One(v))
        };
        let (compared, mut left): (BTreeMap<_, _>, BTreeMap<_, _>) =
            parts.into_iter().partition(|(v, _)| is_compared(v));
        left.retain(|_, part| is_large(&shared, part));
        let rest = others(&shared, compared.values().chain(left.values()));
        if is_large(&shared, &rest) {
            left.insert(Versions::Others, rest);
        }
        all.extend(left.into_iter().map(|(versions, part)| Question {
            tasks: names(&shared, &part),
            ..Question::new(agents, [Place::new(harness, versions)])
        }));
    }
    all
}

/// Compares two harnesses. Versions with more than a tenth of the tasks are looked at one by one,
/// because a difference that only one of them changes would be lost in the mean. Everything else
/// is one more question if it is more than a tenth together.
///
/// With less than that, not even a complete change could move the mean by 10 points. So such
/// versions stay with the others, and count on their own only if they show one. So do runs that do
/// not say their version, even if only one version is known.
fn between_harnesses<'a>(
    runs: &Runs<'a>,
    agents: [&'a str; 2],
    harnesses: [&'a str; 2],
) -> Vec<Question<'a>> {
    let there = harnesses.map(|harness| agents.map(|agent| runs.of(agent, harness).clone()));
    let shared = Shared::new(&there);
    let parts = by_versions(&there, &shared, |run| runs.version(run));
    let mut as_recorded = by_versions(&there, &shared, Run::version);
    let known: BTreeSet<&Part> = parts.values().collect();
    as_recorded.retain(|_, part| !known.contains(part));
    let (large, small): (BTreeMap<_, _>, BTreeMap<_, _>) = parts
        .into_iter()
        .partition(|(_, part)| is_large(&shared, part));
    let rest = others(&shared, large.values());
    let mixes_versions = is_large(&shared, &rest);

    let whole = Question::new(agents, harnesses.map(Place::all));
    let question = |[x, y]: [Versions<'a>; 2], part: &[usize]| {
        let places = [Place::new(harnesses[0], x), Place::new(harnesses[1], y)];
        Question {
            tasks: names(&shared, part),
            ..Question::new(agents, places)
        }
    };
    let mut all: Vec<Question> = Vec::new();
    if large.len() + usize::from(mixes_versions) < 2 {
        all.push(Question {
            mixes_versions,
            ..whole
        });
    } else {
        let is_named = |h: usize| large.keys().any(|versions| versions[h] != Versions::All);
        let others = [0, 1].map(|h| match is_named(h) {
            true => Versions::Others,
            false => Versions::All,
        });
        let large = large.into_iter();
        all.extend(large.map(|(versions, part)| question(versions, &part)));
        if mixes_versions {
            all.push(Question {
                mixes_versions,
                ..question(others, &rest)
            });
        }
        all.push(Question {
            only_yes: true,
            ..whole
        });
    }
    for (versions, part) in small.into_iter().chain(as_recorded) {
        if shared.part(&part).0 >= MIN_TASKS {
            all.push(Question {
                only_yes: true,
                ..question(versions, &part)
            });
        }
    }
    all
}

/// Runs of two agents in two harnesses, each with its harness and version. If they share only one
/// harness, that is twice the same.
pub type LeftOut<'a> = BTreeMap<[&'a str; 4], BTreeMap<*const Run, String>>;

/// The runs on common tasks that none of these questions is about.
pub fn left_out<'q, 'a: 'q>(
    runs: &Runs<'a>,
    questions: impl Iterator<Item = &'q Question<'a>>,
) -> LeftOut<'a> {
    let mut compared: BTreeMap<_, BTreeSet<*const Run>> = BTreeMap::new();
    for question in questions {
        let ([a, b], places) = (question.agents, &question.places);
        if let (Some(x), Some(y)) = (places.first(), places.last()) {
            let runs = common_runs(&question.runs(runs)).into_iter();
            let compared = compared.entry([a, b, x.harness, y.harness]).or_default();
            compared.extend(runs.map(ptr::from_ref));
        }
    }
    let across: BTreeSet<[&str; 2]> = compared
        .keys()
        .filter(|[_, _, x, y]| x != y)
        .map(|[a, b, _, _]| [*a, *b])
        .collect();
    // With a second harness, it is said there what has no comparison.
    compared.retain(|[a, b, x, y], _| x != y || !across.contains(&[*a, *b]));
    let found = compared.into_iter().map(|(key, compared)| {
        let [a, b, x, y] = key;
        let harnesses = BTreeSet::from([x, y]);
        let whole = Question::new([a, b], harnesses.into_iter().map(Place::all));
        let left = common_runs(&whole.runs(runs)).into_iter();
        let left = left.map(|run| (ptr::from_ref(run), run));
        let left = left.filter(|(run, _)| !compared.contains(run));
        let left = left.map(|(key, run)| {
            let version = runs.version(run).unwrap_or(NOT_RECORDED);
            (key, format!("{} {version}", run.harness))
        });
        (key, left.collect())
    });
    found.collect()
}

/// How many runs were left out, by their version.
pub fn not_compared(left: LeftOut) -> Vec<NotCompared> {
    let left = left.into_iter().filter(|(_, runs)| !runs.is_empty());
    let counted = left.map(|([a, b, x, y], runs)| {
        let mut counts = BTreeMap::new();
        for place in runs.into_values() {
            *counts.entry(place).or_default() += 1;
        }
        let harnesses = BTreeSet::from([x, y]);
        NotCompared {
            agents: [a, b].map(String::from),
            harnesses: harnesses.into_iter().map(String::from).collect(),
            runs: counts,
        }
    });
    counted.collect()
}

/// All runs on tasks that every agent ran in every place.
fn common_runs<'a>(there: &[Pair<'a>]) -> Vec<&'a Run> {
    let shared = Shared::new(there);
    let runs = shared.tasks.iter().flat_map(|(task, _)| {
        let tasks = there.iter().flatten();
        tasks.flat_map(|tasks| &tasks[task])
    });
    runs.copied().collect()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use proptest::prelude::*;

    use super::*;

    /// Runs of A and B in X and Y, one for each version in the list of a task, agent and harness.
    fn runs_in(versions: &[[Vec<u8>; 4]]) -> Vec<Run> {
        let places = [("A", "X"), ("B", "X"), ("A", "Y"), ("B", "Y")];
        let mut runs = Vec::new();
        for (task, versions) in versions.iter().enumerate() {
            for ((agent, harness), versions) in places.into_iter().zip(versions) {
                runs.extend(versions.iter().map(|version| Run {
                    agent: agent.into(),
                    harness: harness.into(),
                    // 0 stands for a run that does not say it.
                    harness_version: (*version > 0).then(|| version.to_string()),
                    task: task.to_string(),
                    group: task.to_string(),
                    ..Run::default()
                }));
            }
        }
        runs
    }

    /// The versions of the runs on each task. Most runs on a task are in the same version.
    fn some_versions() -> impl Strategy<Value = Vec<[Vec<u8>; 4]>> {
        let version = prop_oneof![8 => Just(1u8), 3 => Just(2), 1 => 3..9u8, 1 => Just(0)];
        let run = prop_oneof![12 => Just(None), 1 => version.clone().prop_map(Some)];
        let one = prop::collection::vec(run.clone(), 1);
        let runs = prop_oneof![1 => Just(vec![]), 20 => one, 3 => prop::collection::vec(run, 2)];
        let task = (version, [runs.clone(), runs.clone(), runs.clone(), runs]);
        let task = task.prop_map(|(usual, cells)| {
            cells.map(|runs| {
                runs.into_iter()
                    .map(|other| other.unwrap_or(usual))
                    .collect()
            })
        });
        prop::collection::vec(task, 1..150)
    }

    type Numbers = BTreeSet<usize>;

    /// The tasks with runs in all four cells, by the versions that they ran in: those that A and B
    /// have in common in X and in Y, or else what each of them ran in.
    fn by_kind(versions: &[[Vec<u8>; 4]], counts_as: impl Fn(usize, u8) -> u8) -> Vec<Numbers> {
        let mut kinds: BTreeMap<[String; 2], Numbers> = BTreeMap::new();
        let whole = versions.iter().enumerate();
        for (task, cells) in whole.filter(|(_, cells)| cells.iter().all(|c| !c.is_empty())) {
            let ran_in = |cell: usize| -> BTreeSet<u8> {
                cells[cell].iter().map(|v| counts_as(cell, *v)).collect()
            };
            let [x, y] = [0, 2].map(|cell| {
                let (a, b) = (ran_in(cell), ran_in(cell + 1));
                let common: Vec<String> = (&a & &b)
                    .iter()
                    .filter(|v| **v > 0)
                    .map(|v| v.to_string())
                    .collect();
                if common.is_empty() {
                    vec![format!("{a:?} {b:?}")]
                } else {
                    common
                }
            });
            for (x, y) in x.iter().flat_map(|x| y.iter().map(move |y| (x, y))) {
                kinds
                    .entry([x.clone(), y.clone()])
                    .or_default()
                    .insert(task);
            }
        }
        kinds.into_values().collect()
    }

    proptest! {
        #[test]
        fn no_version_with_more_than_a_tenth_of_the_tasks_is_lost_among_others(
            versions in some_versions(),
        ) {
            let runs = runs_in(&versions);
            let agents = ["A", "B"].map(String::from);
            let runs = Runs::new(&runs, &[]).unwrap();
            let asked = questions(&agents, &runs, || false);
            let is_between = |question: &&Question| {
                let places: Vec<&str> = question.places.iter().map(|p| p.harness).collect();
                places == ["X", "Y"]
            };
            let asked: Vec<&Question> = asked.iter().filter(is_between).collect();
            let tasks_of = |question: &Question| -> Numbers {
                let shared = Shared::new(&question.runs(&runs));
                shared.tasks.iter().map(|(task, _)| task.parse().unwrap()).collect()
            };

            // A run without a version is in the only one that its agent names there.
            let only = [0, 1, 2, 3].map(|cell| {
                let named = versions.iter().flat_map(|cells| &cells[cell]).filter(|v| **v > 0);
                let named: BTreeSet<u8> = named.copied().collect();
                if named.len() == 1 { named.first().copied() } else { None }
            });
            let kinds = by_kind(&versions, |cell, v| if v > 0 { v } else { only[cell].unwrap_or(0) });
            let common: Numbers = kinds.iter().flatten().copied().collect();
            prop_assume!(!common.is_empty());
            let is_large = |tasks: &Numbers| 10 * tasks.len() > common.len();
            let large: Vec<Numbers> =
                kinds.iter().filter(|tasks| is_large(tasks)).cloned().collect();
            let mut expected = large.clone();
            let in_large: Numbers = large.iter().flatten().copied().collect();
            let rest = &common - &in_large;
            let is_mixed = is_large(&rest);
            if is_mixed {
                expected.push(rest.clone());
            }
            if expected.len() < 2 {
                expected = vec![common.clone()];
            }
            expected.sort();

            // What a report shows if no answer is a yes.
            let rows: Vec<&Question> = asked.iter().filter(|q| !q.only_yes).copied().collect();
            let mut found: Vec<Numbers> = rows.iter().map(|row| tasks_of(row)).collect();
            found.sort();
            prop_assert_eq!(&found, &expected);
            let mixed = rows.iter().filter(|row| row.mixes_versions).map(|row| tasks_of(row));
            prop_assert_eq!(mixed.collect::<Vec<_>>(), Vec::from_iter(is_mixed.then_some(rest)));

            // Everything smaller that is large enough to learn from is asked about too, and so are
            // all tasks together.
            let all: BTreeSet<Numbers> = asked.iter().map(|question| tasks_of(question)).collect();
            let as_recorded = by_kind(&versions, |_, v| v);
            let smaller = kinds.iter().chain(&as_recorded).filter(|tasks| !large.contains(tasks));
            let to_learn = smaller.filter(|tasks| tasks.len() >= MIN_TASKS);
            prop_assert!(to_learn.chain([&common]).all(|tasks| all.contains(tasks)));

            // Every run on a common task is compared, or listed as not compared.
            let mut compared = BTreeSet::new();
            for row in &rows {
                compared.extend(common_runs(&row.runs(&runs)).into_iter().map(ptr::from_ref));
            }
            let listed = not_compared(left_out(&runs, rows.iter().copied()));
            let listed = listed.iter().flat_map(|found| found.runs.values());
            let of_task = |task: &usize| versions[*task].iter().map(Vec::len).sum::<usize>();
            let all_runs: usize = common.iter().map(of_task).sum();
            prop_assert_eq!(compared.len() + listed.sum::<usize>(), all_runs);
        }
    }

    #[test]
    fn nobody_asks_on_after_a_stop() {
        let runs = ["A", "B", "C"].map(|agent| Run {
            agent: agent.into(),
            ..Run::default()
        });
        let runs = Runs::unchecked(&runs);
        let agents = ["A", "B", "C"].map(String::from);
        let asked_before_stop = |pairs: usize| {
            let looked = Cell::new(0);
            let is_stopped = || looked.replace(looked.get() + 1) == pairs;
            questions(&agents, &runs, is_stopped).len()
        };
        assert_eq!([0, 1, 2, 9].map(asked_before_stop), [0, 1, 2, 3]);
    }

    #[test]
    fn what_did_not_run_in_two_versions_of_the_only_harness_is_asked_about_too() {
        let asked = |others: &[u8]| {
            let twice = (0..20).map(|_| [vec![1, 2], vec![1, 2], vec![], vec![]]);
            let others = others.iter().map(|v| [vec![*v], vec![*v], vec![], vec![]]);
            let runs = runs_in(&twice.chain(others).collect::<Vec<_>>());
            let runs = Runs::unchecked(&runs);
            let agents = ["A", "B"].map(String::from);
            let asked = questions(&agents, &runs, || false).into_iter();
            asked
                .map(|question| {
                    let places: Vec<String> = question
                        .places
                        .iter()
                        .map(|place| place.to_string())
                        .collect();
                    (places.join(" and "), question.runs(&runs)[0][0].len())
                })
                .collect::<Vec<_>>()
        };
        let both = || ("X 1 and X 2".to_string(), 20);
        assert_eq!(asked(&[]), [both()]);
        // 2 of 22 tasks are too few to mention, and 3 of 23 are not.
        assert_eq!(asked(&[3, 3]), [both()]);
        assert_eq!(asked(&[3, 3, 3]), [both(), ("X 3".into(), 3)]);
        assert_eq!(
            asked(&[3, 4, 5]),
            [both(), ("X (other versions)".into(), 3)]
        );
    }

    #[test]
    fn the_effect_of_a_harness_is_asked_for_versions_only_if_most_tasks_ran_in_both() {
        // Of 20 tasks, this many ran in both versions, and the others in one of these.
        let places = |again: usize, once: [u8; 2]| {
            let versions = |task: usize| match task < again {
                true => vec![1, 2],
                false => vec![once[task % 2]],
            };
            let tasks = (0..20).map(|task| [versions(task), vec![1], vec![1], vec![1]]);
            let runs = runs_in(&tasks.collect::<Vec<_>>());
            let runs = Runs::new(&runs, &[]).unwrap();
            let places = places_of("A", &runs).into_iter();
            places
                .map(|pair| pair.map(|place| place.to_string()).join(" and "))
                .collect::<Vec<_>>()
        };
        assert_eq!(places(9, [1, 1]), ["X and Y"]);
        assert_eq!(places(10, [1, 1]), ["X 1 and X 2", "X and Y"]);
        // Each version has 14 tasks, but only 8 are the same.
        assert_eq!(places(8, [1, 2]), ["X and Y"]);
    }
}
