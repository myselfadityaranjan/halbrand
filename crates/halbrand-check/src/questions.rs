//! What a check asks: which two agents it compares, and in which harnesses or versions of one.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ptr;

use crate::check::{MIN_TASKS, NOTABLE};
use crate::report::{Answer, NotCompared};
use crate::runs::{Pair, Run, Runs, Shared, Tasks};

/// Where runs took place: a harness, or some versions of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place<'a> {
    harness: &'a str,
    versions: Versions<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Versions<'a> {
    All,
    One(&'a str),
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
    pub fn runs(&self, runs: &Runs<'a>, agent: &str) -> Tasks<'a> {
        let mut tasks = runs.of(agent, self.harness).clone();
        if let Versions::One(version) = self.versions {
            for runs in tasks.values_mut() {
                runs.retain(|run| run.version() == Some(version));
            }
            tasks.retain(|_, runs| !runs.is_empty());
        }
        tasks
    }
}

impl fmt::Display for Place<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.harness)?;
        match self.versions {
            Versions::All => Ok(()),
            Versions::One(version) => write!(f, " {version}"),
            Versions::Others => f.write_str(" (other versions)"),
        }
    }
}

/// Could the harness explain a difference between these agents?
#[derive(Debug)]
pub struct Question<'a> {
    pub agents: [&'a str; 2],
    /// Two places to compare, or fewer if the agents do not share two.
    pub places: Vec<Place<'a>>,
    /// The only tasks that count, unless all do.
    tasks: Option<BTreeSet<&'a str>>,
    /// It is about so few tasks that only a yes matters.
    is_minor: bool,
}

impl<'a> Question<'a> {
    fn new(agents: [&'a str; 2], places: impl IntoIterator<Item = Place<'a>>) -> Self {
        Self {
            agents,
            places: places.into_iter().collect(),
            tasks: None,
            is_minor: false,
        }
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

    /// The runs of both agents in the same harnesses, whatever their version.
    pub fn whole(&self, runs: &Runs<'a>) -> Vec<Pair<'a>> {
        let harnesses = self.places.iter().map(|place| Place::all(place.harness));
        Self::new(self.agents, harnesses).runs(runs)
    }

    /// Whether a report should have this answer to it.
    pub fn is_worth(&self, answer: Answer) -> bool {
        !self.is_minor || answer == Answer::Yes
    }
}

/// Every two agents, once for each two harnesses that both of them used.
pub fn questions<'a>(agents: &'a [String], runs: &Runs<'a>) -> Vec<Question<'a>> {
    let names: Vec<&str> = agents.iter().map(String::as_str).collect();
    let mut all = Vec::new();
    for pair in two_of(&names) {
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

/// Every two harnesses that one agent used, and every two versions of one.
pub fn places_of<'a>(agent: &'a str, runs: &Runs<'a>) -> Vec<[Place<'a>; 2]> {
    let harnesses: Vec<&str> = runs.harnesses(agent).into_iter().collect();
    let versions = harnesses.iter().flat_map(|harness| {
        let tasks = by_version(&[runs.of(agent, harness)]);
        let pairs = run_again(&tasks, runs.of(agent, harness).len());
        pairs
            .into_iter()
            .map(|pair| pair.map(|v| Place::new(harness, Versions::One(v))))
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

/// The versions in which all of these agents ran a task. There is always an entry: `None` if they
/// have no version in common, or do not say it.
fn common_versions<'a>(there: &[&Tasks<'a>], task: &str) -> BTreeSet<Option<&'a str>> {
    let versions = there.iter().map(|tasks| -> BTreeSet<Option<&str>> {
        let runs = tasks[task].iter();
        runs.map(|run| run.version()).collect()
    });
    let mut common = versions.reduce(|a, b| &a & &b).unwrap_or_default();
    common.remove(&None);
    if common.is_empty() {
        common.insert(None);
    }
    common
}

type ByVersion<'a, V> = BTreeMap<V, BTreeSet<&'a str>>;

/// The tasks that all of these agents ran in one harness, by the version that they have in common.
fn by_version<'a>(there: &[&Tasks<'a>]) -> ByVersion<'a, Option<&'a str>> {
    let mut found = ByVersion::new();
    let tasks = there[0].keys();
    for task in tasks.filter(|task| there.iter().all(|t| t.contains_key(*task))) {
        for version in common_versions(there, task) {
            found.entry(version).or_default().insert(*task);
        }
    }
    found
}

/// Every two versions in which at least half of `tasks` ran.
fn run_again<'a>(tasks: &ByVersion<'a, Option<&'a str>>, all: usize) -> Vec<[&'a str; 2]> {
    let versions: Vec<&str> = tasks.keys().copied().flatten().collect();
    let mut pairs = two_of(&versions);
    pairs.retain(|[v, w]| {
        let both = tasks[&Some(*v)].intersection(&tasks[&Some(*w)]);
        2 * both.count() >= all
    });
    pairs
}

/// Compares the versions of one harness with each other, if the agents ran most tasks in both. If
/// there is no other harness, a version that this leaves out is a question of its own.
fn between_versions<'a>(
    runs: &Runs<'a>,
    agents: [&'a str; 2],
    harness: &'a str,
    is_only_one: bool,
) -> Vec<Question<'a>> {
    let there = agents.map(|agent| runs.of(agent, harness));
    let tasks = by_version(&there);
    let all: BTreeSet<&str> = tasks.values().flatten().copied().collect();
    let pairs = run_again(&tasks, all.len());
    if pairs.is_empty() {
        return Vec::new();
    }
    let place = |version| Place::new(harness, Versions::One(version));
    let alone = tasks.iter().filter_map(|(version, tasks)| {
        let version = (*version)?;
        let is_large = tasks.len() as f64 > NOTABLE * all.len() as f64;
        let is_left_out = !pairs.iter().flatten().any(|v| *v == version);
        (is_only_one && is_large && is_left_out).then(|| Question::new(agents, [place(version)]))
    });
    let pairs = pairs.iter().map(|pair| pair.map(place));
    pairs
        .map(|pair| Question::new(agents, pair))
        .chain(alone)
        .collect()
}

/// Compares two harnesses. Versions with more than a tenth of the tasks are looked at one by one,
/// and so is everything else together, because a difference that only one of them changes would be
/// lost in the mean. With less than that, not even a complete change could move the mean by 10
/// points. So such versions stay with the others, and count on their own only if they show one.
fn between_harnesses<'a>(
    runs: &Runs<'a>,
    agents: [&'a str; 2],
    harnesses: [&'a str; 2],
) -> Vec<Question<'a>> {
    let whole = Question::new(agents, harnesses.map(Place::all));
    let there = harnesses.map(|harness| agents.map(|agent| runs.of(agent, harness).clone()));
    let shared = Shared::new(&there);
    let mut tasks: ByVersion<[Option<&str>; 2]> = ByVersion::new();
    for (task, _) in &shared.tasks {
        let [x, y] = there
            .each_ref()
            .map(|t| common_versions(&t.each_ref(), task));
        for v in &x {
            for w in &y {
                tasks.entry([*v, *w]).or_default().insert(*task);
            }
        }
    }
    let differs = [0, 1].map(|h| {
        let versions: BTreeSet<_> = tasks.keys().map(|versions| versions[h]).collect();
        versions.len() > 1
    });
    let is_large = |tasks: &BTreeSet<&str>| shared.share(|task| tasks.contains(task)) > NOTABLE;
    let (mut large, mut small) = (Vec::new(), Vec::new());
    let mut others: BTreeSet<&str> = shared.tasks.iter().map(|(task, _)| *task).collect();
    for (versions, tasks) in &tasks {
        let place = |h: usize| match (differs[h], versions[h]) {
            (false, _) => Some(Place::all(harnesses[h])),
            (true, version) => Some(Place::new(harnesses[h], Versions::One(version?))),
        };
        let (Some(x), Some(y)) = (place(0), place(1)) else {
            continue;
        };
        let mut question = Question::new(agents, [x, y]);
        if is_large(tasks) {
            large.push(question);
            others.retain(|task| !tasks.contains(task));
        } else if shared.groups_of(|task| tasks.contains(task)) >= MIN_TASKS {
            question.is_minor = true;
            small.push(question);
        }
    }
    if is_large(&others) {
        let place = |h: usize| match differs[h] {
            true => Place::new(harnesses[h], Versions::Others),
            false => Place::all(harnesses[h]),
        };
        large.push(Question {
            tasks: Some(others),
            ..Question::new(agents, [0, 1].map(place))
        });
    }
    if large.len() < 2 {
        large = vec![whole];
    }
    large.extend(small);
    large
}

/// Runs of two agents in two harnesses. If they share only one harness, that is twice the same.
pub type LeftOut<'a> = BTreeMap<[&'a str; 4], BTreeMap<*const Run, &'a Run>>;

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
        let all = common_runs(&whole.runs(runs)).into_iter();
        let left = all.map(|run| (ptr::from_ref(run), run));
        let left = left.filter(|(run, _)| !compared.contains(run));
        (key, left.collect())
    });
    found.collect()
}

/// How many runs were left out, by their version.
pub fn not_compared(left: LeftOut) -> Vec<NotCompared> {
    let left = left.into_iter().filter(|(_, runs)| !runs.is_empty());
    let counted = left.map(|([a, b, x, y], runs)| {
        let mut counts = BTreeMap::new();
        for run in runs.into_values() {
            let version = run.version().unwrap_or("(version not recorded)");
            let place = format!("{} {version}", run.harness);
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

    fn some_versions() -> impl Strategy<Value = Vec<[Vec<u8>; 4]>> {
        // Most runs are in version 1, so that there are large and small versions.
        let version = prop_oneof![6 => Just(1u8), 2 => Just(2), 1 => Just(3), 1 => Just(0)];
        let runs = prop::collection::vec(version, 0..3);
        prop::collection::vec([runs.clone(), runs.clone(), runs.clone(), runs], 1..60)
    }

    proptest! {
        #[test]
        fn every_run_on_a_common_task_is_compared_or_listed(versions in some_versions()) {
            let runs = runs_in(&versions);
            let agents = ["A", "B"].map(String::from);
            let runs = Runs::new(&runs, &[]).unwrap();
            let asked = questions(&agents, &runs);
            let is_between = |question: &&Question| {
                let places: Vec<&str> = question.places.iter().map(|p| p.harness).collect();
                places == ["X", "Y"]
            };
            let asked: Vec<&Question> = asked.iter().filter(is_between).collect();
            let tasks_in = |has: &dyn Fn(&[Vec<u8>; 4]) -> bool| -> BTreeSet<String> {
                let tasks = versions.iter().enumerate();
                tasks.filter(|(_, runs)| has(runs)).map(|(task, _)| task.to_string()).collect()
            };
            let common = tasks_in(&|runs| runs.iter().all(|runs| !runs.is_empty()));

            let mut compared = BTreeSet::new();
            for question in &asked {
                let runs = common_runs(&question.runs(&runs));
                compared.extend(runs.into_iter().map(ptr::from_ref));
            }
            let listed = not_compared(left_out(&runs, asked.iter().copied()));
            let listed = listed.iter().flat_map(|found| found.runs.values());
            let on_common = versions.iter().enumerate();
            let on_common = on_common.filter(|(task, _)| common.contains(&task.to_string()));
            let all: usize = on_common.flat_map(|(_, runs)| runs).map(Vec::len).sum();
            prop_assert_eq!(compared.len() + listed.sum::<usize>(), all);

            // Versions in which more than a tenth of the tasks ran have a row of their own, unless
            // there is only one.
            let is_large = |tasks: &BTreeSet<String>| 10 * tasks.len() > common.len();
            let rows = asked.iter().filter(|question| !question.is_minor);
            let rows: Vec<BTreeSet<String>> = rows
                .map(|row| {
                    let tasks = Shared::new(&row.runs(&runs)).tasks;
                    tasks.into_iter().map(|(task, _)| task.to_string()).collect()
                })
                .collect();
            if let [row] = &rows[..] {
                prop_assert_eq!(row, &common);
            } else {
                prop_assert!(rows.iter().all(is_large));
            }
            let pairs = (1..=3).flat_map(|v| (1..=3).map(move |w| [v, v, w, w]));
            let large = pairs.map(|versions| {
                tasks_in(&|runs| runs.iter().zip(versions).all(|(runs, v)| runs.contains(&v)))
            });
            let large: Vec<_> = large.filter(is_large).collect();
            if large.len() > 1 {
                prop_assert!(large.iter().all(|tasks| rows.contains(tasks)));
            }
        }
    }

    #[test]
    fn the_effect_of_a_harness_is_asked_for_versions_only_if_most_tasks_ran_in_both() {
        let places = |again: usize| {
            let once = || [vec![1], vec![1], vec![1], vec![1]];
            let twice = || [vec![1, 2], vec![1], vec![1], vec![1]];
            let tasks = (0..20).map(|task| if task < again { twice() } else { once() });
            let runs = runs_in(&tasks.collect::<Vec<_>>());
            let runs = Runs::new(&runs, &[]).unwrap();
            let places = places_of("A", &runs).into_iter();
            places
                .map(|pair| pair.map(|place| place.to_string()).join(" and "))
                .collect::<Vec<_>>()
        };
        assert_eq!(places(9), ["X and Y"]);
        assert_eq!(places(10), ["X 1 and X 2", "X and Y"]);
    }
}
