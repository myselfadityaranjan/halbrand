//! How well the recording setup alone gives the agent away.
//!
//! If a runner, a platform or a version names the agent, a model can learn that instead of what
//! the agent does.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_math::largest;
use halbrand_math::logistic::{Flags, Model, Problem};
use serde::{Deserialize, Serialize};

use crate::tables::Trial;

const FOLDS: usize = 5;
/// How far above chance the setup must get before it is worth a warning.
const NOTABLE: f64 = 0.10;
const SIGNIFICANT: f64 = 0.05;
/// Names that are unique to a trial or task say nothing about new ones.
const NOT_SETUP: [&str; 2] = ["trial_id", "task_lineage"];

/// How well the context records alone name the agent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SetupShortcut {
    /// What a classifier that sees all fields gets right on tasks that it did not learn from.
    /// `None` if there is only one task or one agent.
    pub accuracy: Option<f64>,
    /// What always naming the most common agent gets right.
    pub chance: Option<f64>,
    /// Whether that is clearly more than chance: at least 10 points more, and either always right
    /// or better in so many tasks that luck would do it less than once in 20 times.
    pub clear: bool,
    /// The context fields that do so on their own, best first.
    pub fields: Vec<SetupField>,
    /// The pairs of fields that say clearly more together than on their own, best first.
    pub pairs: Vec<SetupPair>,
    /// How many tasks it takes to judge pairs of fields, if there are fewer.
    pub pairs_need_tasks: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupField {
    pub field: String,
    pub accuracy: f64,
}

/// Two context fields that name the agent together, clearly better than each of them alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupPair {
    pub fields: [String; 2],
    pub accuracy: f64,
}

impl SetupShortcut {
    /// What the best of these classifiers gets right.
    pub(crate) fn best_accuracy(&self) -> Option<f64> {
        let fields = self.fields.iter().map(|f| f.accuracy);
        let clear = fields.chain(self.pairs.iter().map(|p| p.accuracy));
        Some(clear.fold(self.accuracy?, f64::max))
    }
}

/// The value of one context field in each run, or `None` where it was not recorded.
type Column<'a> = Vec<Option<Option<&'a str>>>;

/// The context fields that could say something about new runs.
fn columns<'a>(runs: &[(&Trial<'a>, &str)]) -> BTreeMap<&'a str, Column<'a>> {
    let mut columns = BTreeMap::new();
    for (i, (run, _)) in runs.iter().enumerate() {
        for (name, value) in run.context.into_iter().flatten() {
            if !NOT_SETUP.contains(&name.as_str()) {
                let column = columns.entry(name.as_str());
                column.or_insert_with(|| vec![None; runs.len()])[i] = Some(value.as_deref());
            }
        }
    }
    columns
}

/// Asks how well the context records of labelled runs name the agent.
pub fn setup_shortcut(runs: &[&Trial]) -> SetupShortcut {
    let labelled: Vec<(&Trial, &str)> = runs.iter().filter_map(|t| Some((*t, t.agent?))).collect();
    let Some(table) = Table::of(&labelled) else {
        return SetupShortcut::default();
    };
    let columns = columns(&labelled);
    let everything = |run: usize| {
        let recorded = columns
            .iter()
            .filter_map(move |(name, c)| Some((name, c[run]?)));
        recorded.collect()
    };
    let chance = share(&table.by_chance);
    let Some(hits) = table.held_out_hits(everything) else {
        return SetupShortcut {
            chance: Some(chance),
            ..SetupShortcut::default()
        };
    };

    // A field that is only recorded for some runs can give the agent away as well.
    let varying = columns.iter().filter(|(_, c)| c.iter().any(|v| *v != c[0]));
    let varying = Vec::from_iter(varying);
    let looked_at = varying.iter();
    let fields: Vec<Field> = looked_at
        .filter_map(|(name, values)| table.look_at(name, values, varying.len()))
        .collect();
    let mut telling: Vec<SetupField> = fields
        .iter()
        .filter(|field| field.tells)
        .map(|field| SetupField {
            field: field.name.to_owned(),
            accuracy: share(&field.hits),
        })
        .collect();
    telling.sort_by(|a, b| b.accuracy.total_cmp(&a.accuracy));
    let pairs = fields.len() * fields.len().saturating_sub(1) / 2;
    let tasks = BTreeSet::from_iter(&table.groups).len();
    SetupShortcut {
        accuracy: Some(share(&hits)),
        chance: Some(chance),
        clear: is_notable(&hits, &table.by_chance)
            && (share(&hits) == 1.0 || table.chance_of_luck(&hits, &table.by_chance) < SIGNIFICANT),
        fields: telling,
        pairs: table.telling_pairs(&fields, pairs),
        pairs_need_tasks: Some(tasks_to_judge(pairs)).filter(|needed| *needed > tasks),
    }
}

/// A context field that is not the same in all runs.
struct Field<'a> {
    name: &'a str,
    values: &'a Column<'a>,
    /// Which runs it names correctly on tasks that are held out.
    hits: Vec<bool>,
    /// The same if every task is judged by the ones before it.
    in_order: Vec<bool>,
    /// How likely luck is to be as good as that.
    luck: f64,
    /// Whether it gives the agent away on its own.
    tells: bool,
}

struct Table<'a> {
    /// The fold in which each run is held out, if there are at least two tasks.
    folds: Option<Vec<usize>>,
    groups: Vec<&'a str>,
    classes: usize,
    /// The most common class.
    common: usize,
    /// Which runs belong to it, so that always naming it is right.
    by_chance: Vec<bool>,
    /// The class of each run.
    agents: Vec<usize>,
}

impl<'a> Table<'a> {
    /// `None` without a run.
    fn of(runs: &'a [(&Trial, &str)]) -> Option<Self> {
        let names: BTreeSet<&str> = runs.iter().map(|(_, agent)| *agent).collect();
        let class: BTreeMap<&str, usize> = names.into_iter().zip(0..).collect();
        let agents: Vec<usize> = runs.iter().map(|(_, agent)| class[agent]).collect();
        let mut counts = vec![0_usize; class.len()];
        for agent in &agents {
            counts[*agent] += 1;
        }
        let common = most_frequent(&counts)?;
        Some(Self {
            folds: folds(runs),
            groups: runs.iter().map(|(run, _)| run.group.as_str()).collect(),
            classes: counts.len(),
            common,
            by_chance: agents.iter().map(|agent| *agent == common).collect(),
            agents,
        })
    }

    /// Asks whether one of `tests` fields gives the agent away on its own.
    fn look_at<'f>(&self, name: &'f str, values: &'f Column, tests: usize) -> Option<Field<'f>> {
        let hits = self.held_out_hits(|run| values[run].into_iter().collect())?;
        let in_order = self.hits_in_order(|run| values[run]);
        // Such as a platform that two of four agents always ran on, and the others never.
        let mut of_agent = vec![None; self.classes];
        let mut runs = values.iter().zip(&self.agents);
        let one_per_agent = runs.all(|(value, i)| *of_agent[*i].get_or_insert(value) == value);
        let luck = self
            .luck_without_mistakes(values, &hits)
            .unwrap_or_else(|| self.chance_of_luck(&in_order, &self.by_chance));
        let certain = one_per_agent || share(&hits) == 1.0;
        Some(Field {
            tells: is_notable(&hits, &self.by_chance)
                && (certain || luck * (tests as f64) < SIGNIFICANT),
            name,
            values,
            hits,
            in_order,
            luck,
        })
    }

    /// How likely luck is to make a field right in every run that records it, or `None` if it is
    /// wrong in one. The first task with a value shows which agent it stands for, and each other
    /// task with that value is a toss of a coin.
    fn luck_without_mistakes(&self, values: &Column, hits: &[bool]) -> Option<f64> {
        let mut told = BTreeSet::new();
        let recorded = (0..hits.len()).filter(|run| values[*run].is_some());
        for run in recorded {
            if !hits[run] {
                return None;
            }
            told.insert((values[run], self.groups[run]));
        }
        let distinct = BTreeSet::from_iter(told.iter().map(|(value, _)| value));
        let tosses = told.len() - distinct.len();
        Some(chance_of_at_least(tosses, tosses))
    }

    /// A classifier that adds fields up misses agents that swap sides: A on a Mac in one harness
    /// and on Linux in the other, and B the other way round. So each pair of values is a value of
    /// its own here. `tests` is the number of pairs.
    fn telling_pairs(&self, fields: &[Field], tests: usize) -> Vec<SetupPair> {
        let telling = |a: &Field, b: &Field| {
            let values = |run: usize| (a.values[run], b.values[run]);
            // A field that says a little on its own must not put the blame on its partner.
            let telling = [a, b].into_iter().filter(|field| field.luck < SIGNIFICANT);
            let mut known = telling
                .map(|field| &field.in_order)
                .chain([&self.by_chance]);
            // In the few runs of a small study, one of many pairs is always right by luck.
            let in_order = self.hits_in_order(values);
            if known
                .any(|known| self.chance_of_luck(&in_order, known) * tests as f64 >= SIGNIFICANT)
            {
                return None;
            }
            let hits = self.held_out_hits(|run| vec![values(run)])?;
            let named = [a, b].into_iter().filter(|field| field.tells);
            let mut known = named.map(|field| &field.hits).chain([&self.by_chance]);
            known
                .all(|known| is_notable(&hits, known))
                .then(|| SetupPair {
                    fields: [a.name.to_owned(), b.name.to_owned()],
                    accuracy: share(&hits),
                })
        };
        let mut found = Vec::new();
        for (i, first) in fields.iter().enumerate() {
            let pairs = fields[i + 1..].iter();
            found.extend(pairs.filter_map(|second| telling(first, second)));
        }
        found.sort_by(|a, b| b.accuracy.total_cmp(&a.accuracy));
        found
    }

    /// Which runs are named correctly by a classifier that did not see their task. `tokens` says
    /// what it sees of each run.
    fn held_out_hits<T: Ord>(&self, tokens: impl Fn(usize) -> Vec<T>) -> Option<Vec<bool>> {
        let folds = self.folds.as_ref().filter(|_| self.classes > 1)?;
        let tokens: Vec<Vec<T>> = (0..folds.len()).map(tokens).collect();
        let distinct: BTreeSet<&T> = tokens.iter().flatten().collect();
        let index: BTreeMap<&T, usize> = distinct.into_iter().zip(0..).collect();
        let rows: Vec<Vec<usize>> = tokens
            .iter()
            .map(|row| row.iter().map(|token| index[token]).collect())
            .collect();

        let mut hits = vec![false; rows.len()];
        for held_out in 0..=folds.iter().copied().max()? {
            let mut learned: BTreeMap<&[usize], Vec<f64>> = BTreeMap::new();
            let mut seen = BTreeSet::new();
            let teachers = rows.iter().enumerate();
            for (i, row) in teachers.filter(|(i, _)| folds[*i] != held_out) {
                let counts = learned
                    .entry(row)
                    .or_insert_with(|| vec![0.0; self.classes]);
                counts[self.agents[i]] += 1.0;
                seen.insert(self.agents[i]);
            }
            let classes = Vec::from_iter(seen);
            let model = (classes.len() > 1).then(|| fit(&learned, index.len(), &classes));
            let only = classes.first().copied().unwrap_or(self.common);
            let mut named: BTreeMap<&[usize], usize> = BTreeMap::new();
            let judged = rows.iter().enumerate();
            for (i, row) in judged.filter(|(i, _)| folds[*i] == held_out) {
                let guess = *named.entry(row).or_insert_with(|| match &model {
                    Some(model) => classes[most_likely(model, row, index.len())],
                    None => only,
                });
                hits[i] = guess == self.agents[i];
            }
        }
        Some(hits)
    }

    /// Which runs are named correctly if every task is judged by the tasks before it, where a value
    /// stands for the agent that had it most often. In a tie it is the first of them, because
    /// agents that share a value have it equally often if each one ran every task.
    ///
    /// Held-out tasks have learned from each other, so that luck spreads from one to the next. Here
    /// each task is a new toss of the coin.
    fn hits_in_order<T: Ord>(&self, value: impl Fn(usize) -> T) -> Vec<bool> {
        let mut tasks: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (run, task) in self.groups.iter().enumerate() {
            tasks.entry(task).or_default().push(run);
        }
        let mut seen: BTreeMap<T, Vec<usize>> = BTreeMap::new();
        let mut hits = vec![false; self.agents.len()];
        for runs in tasks.values() {
            for &run in runs {
                let guess = seen
                    .get(&value(run))
                    .and_then(|counts| most_frequent(counts));
                hits[run] = guess.unwrap_or(self.common) == self.agents[run];
            }
            for &run in runs {
                let counts = seen
                    .entry(value(run))
                    .or_insert_with(|| vec![0; self.classes]);
                counts[self.agents[run]] += 1;
            }
        }
        hits
    }

    /// A sign test across tasks: how likely is it that `hits` beat what is `known` in this many
    /// tasks by luck? Runs of one task are not independent, so each task counts once.
    fn chance_of_luck(&self, hits: &[bool], known: &[bool]) -> f64 {
        let mut gain: BTreeMap<&str, i64> = BTreeMap::new();
        for ((group, hit), known) in self.groups.iter().zip(hits).zip(known) {
            *gain.entry(group).or_default() += i64::from(*hit) - i64::from(*known);
        }
        let better = gain.values().filter(|g| **g > 0).count();
        let worse = gain.values().filter(|g| **g < 0).count();
        chance_of_at_least(better, better + worse)
    }
}

/// Learns the agents from what is on in each kind of row, and how often each class had it.
fn fit(learned: &BTreeMap<&[usize], Vec<f64>>, columns: usize, classes: &[usize]) -> Model {
    let rows = Flags {
        columns,
        on: learned.keys().copied().collect(),
    };
    let counts = learned.values();
    let seen: Vec<f64> = counts
        .flat_map(|counts| classes.iter().map(|class| counts[*class]))
        .collect();
    let problem = Problem {
        rows: &rows,
        seen: &seen,
        classes: classes.len(),
        intercepts: true,
        stop: None,
    };
    problem.solve().unwrap_or_else(|last| last.closest)
}

/// The class with the highest score, and the first of them in a tie.
fn most_likely(model: &Model, on: &[usize], columns: usize) -> usize {
    let row = Flags {
        columns,
        on: vec![on],
    };
    largest(&model.scores(&row, 0)).map_or(0, |(class, _)| class)
}

/// The position of the largest count, and the first of them in a tie.
fn most_frequent(counts: &[usize]) -> Option<usize> {
    let most = counts.iter().max()?;
    counts.iter().position(|count| count == most)
}

/// Whether `hits` are enough above what is `known` to be worth a warning.
fn is_notable(hits: &[bool], known: &[bool]) -> bool {
    share(hits) >= share(known) + NOTABLE - 1e-9
}

/// How many tasks it takes before luck cannot explain the best of `tests` fields or pairs. The
/// first task only shows what a value stands for.
fn tasks_to_judge(tests: usize) -> usize {
    let mut tasks = 1;
    while chance_of_at_least(tasks - 1, tasks - 1) * tests as f64 >= SIGNIFICANT {
        tasks += 1;
    }
    tasks
}

fn share(hits: &[bool]) -> f64 {
    hits.iter().filter(|hit| **hit).count() as f64 / hits.len() as f64
}

/// The chance that at least `k` of `n` coin tosses show heads.
fn chance_of_at_least(k: usize, n: usize) -> f64 {
    // Adding logarithms keeps the binomial coefficients of large n finite.
    let mut log_of_one = -(n as f64) * std::f64::consts::LN_2;
    let mut sum = 0.0;
    for i in 0..=n {
        if i >= k {
            sum += log_of_one.exp();
        }
        log_of_one += ((n - i) as f64).ln() - ((i + 1) as f64).ln();
    }
    sum
}

/// Holds out each group once: the largest groups first, each in the fold with the fewest runs.
///
/// These are the folds of scikit-learn's `GroupKFold`.
fn folds(runs: &[(&Trial, &str)]) -> Option<Vec<usize>> {
    let mut sizes: BTreeMap<&str, usize> = BTreeMap::new();
    for (run, _) in runs {
        *sizes.entry(&run.group).or_default() += 1;
    }
    if sizes.len() < 2 {
        return None;
    }
    let mut filled = vec![0; FOLDS.min(sizes.len())];
    let mut by_size: Vec<(&str, usize)> = sizes.into_iter().collect();
    by_size.sort_by_key(|(_, size)| *size);
    let mut fold_of: BTreeMap<&str, usize> = BTreeMap::new();
    for (group, size) in by_size.into_iter().rev() {
        let lightest = (0..filled.len()).min_by_key(|fold| filled[*fold])?;
        filled[lightest] += size;
        fold_of.insert(group, lightest);
    }
    Some(
        runs.iter()
            .map(|(run, _)| fold_of[run.group.as_str()])
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use halbrand_anor::PlannedRole;

    use super::*;

    /// Expected folds come from `GroupKFold(5)` of scikit-learn 1.10.
    #[test]
    fn tasks_are_held_out_as_scikit_learn_does() {
        for (sizes, expected) in [
            ([1, 4, 2, 2, 3, 1, 2], [3, 0, 4, 3, 1, 2, 2]),
            ([1, 1, 1, 1, 1, 1, 1], [1, 0, 4, 3, 2, 1, 0]),
        ] {
            let run = |group: usize| Trial {
                id: "",
                block: "",
                planned: PlannedRole::Known,
                usable: true,
                agent: None,
                context: None,
                group: format!("g{group}"),
            };
            let groups = (0..7).flat_map(|group| std::iter::repeat_n(group, sizes[group]));
            let runs: Vec<Trial> = groups.clone().map(run).collect();
            let runs: Vec<(&Trial, &str)> = runs.iter().map(|run| (run, "")).collect();
            let expected: Vec<usize> = groups.map(|group| expected[group]).collect();
            assert_eq!(folds(&runs), Some(expected));
        }
    }

    #[test]
    fn luck_is_counted_with_coin_tosses() {
        for (k, n, expected) in [
            (0, 0, 1.0),
            (0, 3, 1.0),
            (5, 5, 1.0 / 32.0),
            (4, 5, 6.0 / 32.0),
            (6, 10, 386.0 / 1024.0),
        ] {
            let found = chance_of_at_least(k, n);
            assert!((found - expected).abs() < 1e-12, "{k} of {n}: {found}");
        }
        assert!((chance_of_at_least(5000, 9999) - 0.5).abs() < 1e-9);
    }
}
