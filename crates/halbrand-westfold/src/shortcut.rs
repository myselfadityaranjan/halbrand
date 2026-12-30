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

/// What a classifier gets right that sees only the context records.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SetupShortcut {
    /// Measured on tasks that the classifier did not learn from. `None` if there is only one
    /// task or one agent.
    pub accuracy: Option<f64>,
    /// What always naming the most common agent gets right.
    pub chance: Option<f64>,
    /// Whether the setup is right clearly more often than chance: always, or by at least 10 points
    /// and in so many tasks that luck would do it less than once in 20 times.
    pub clear: bool,
    /// The context fields that do so on their own, best first.
    pub fields: Vec<SetupField>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupField {
    pub field: String,
    pub accuracy: f64,
}

/// One context field and its value.
type Token<'a> = (&'a str, Option<&'a str>);

fn setup_of<'a>(run: &Trial<'a>) -> Vec<Token<'a>> {
    let fields = run.context.into_iter().flatten();
    fields
        .map(|(name, value)| (name.as_str(), value.as_deref()))
        .filter(|(name, _)| !NOT_SETUP.contains(name))
        .collect()
}

fn only<'a>(rows: &[Vec<Token<'a>>], name: &str) -> Vec<Vec<Token<'a>>> {
    let of_field = |row: &Vec<Token<'a>>| {
        let tokens = row.iter().copied();
        tokens.filter(|(field, _)| *field == name).collect()
    };
    rows.iter().map(of_field).collect()
}

/// Asks how well the context records of labelled runs name the agent.
pub fn setup_shortcut(runs: &[&Trial]) -> SetupShortcut {
    let labelled: Vec<(&Trial, &str)> = runs.iter().filter_map(|t| Some((*t, t.agent?))).collect();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, agent) in &labelled {
        *counts.entry(agent).or_default() += 1;
    }
    let Some(most) = counts.values().copied().max() else {
        return SetupShortcut::default();
    };
    let names: Vec<&str> = counts.keys().copied().collect();
    let common = names.iter().position(|a| counts[a] == most).unwrap_or(0);
    let agents: Vec<usize> = labelled
        .iter()
        .filter_map(|(_, agent)| names.binary_search(agent).ok())
        .collect();
    let table = Table {
        folds: folds(&labelled),
        groups: labelled.iter().map(|(t, _)| t.group.as_str()).collect(),
        classes: names.len(),
        common,
        agents,
    };
    let share = |hits: usize| hits as f64 / labelled.len() as f64;
    let chance = share(most);
    let clear = |hits: &[bool], tests: usize| {
        let luck = table.chance_of_luck(hits) * tests as f64;
        let certain = count(hits) == hits.len() || luck < SIGNIFICANT;
        share(count(hits)) >= chance + NOTABLE - 1e-9 && certain
    };

    let everything: Vec<Vec<Token>> = labelled.iter().map(|(t, _)| setup_of(t)).collect();
    let Some(hits) = table.held_out_hits(&everything) else {
        return SetupShortcut {
            chance: Some(chance),
            ..SetupShortcut::default()
        };
    };
    let names: BTreeSet<&str> = everything.iter().flatten().map(|(name, _)| *name).collect();
    let alone = names
        .into_iter()
        .map(|name| (name, only(&everything, name)));
    // A field that is only recorded for some runs can give the agent away as well.
    let varying: Vec<(&str, Vec<Vec<Token>>)> = alone
        .filter(|(_, rows)| rows.iter().any(|row| *row != rows[0]))
        .collect();
    let mut fields: Vec<SetupField> = varying
        .iter()
        .filter_map(|(name, rows)| {
            let hits = table.held_out_hits(rows)?;
            clear(&hits, varying.len()).then(|| SetupField {
                field: (*name).to_owned(),
                accuracy: share(count(&hits)),
            })
        })
        .collect();
    fields.sort_by(|a, b| b.accuracy.total_cmp(&a.accuracy));
    SetupShortcut {
        accuracy: Some(share(count(&hits))),
        chance: Some(chance),
        clear: clear(&hits, 1),
        fields,
    }
}

struct Table<'a> {
    /// The fold in which each run is held out, if there are at least two tasks.
    folds: Option<Vec<usize>>,
    groups: Vec<&'a str>,
    classes: usize,
    /// The most common class.
    common: usize,
    /// The class of each run.
    agents: Vec<usize>,
}

impl Table<'_> {
    /// Which runs are named correctly by a classifier that did not see their task.
    fn held_out_hits<T: Ord>(&self, tokens: &[Vec<T>]) -> Option<Vec<bool>> {
        let folds = self.folds.as_ref().filter(|_| self.classes > 1)?;
        let distinct: BTreeSet<&T> = tokens.iter().flatten().collect();
        let index: BTreeMap<&T, usize> = distinct.into_iter().zip(0..).collect();
        let rows: Vec<Vec<usize>> = tokens
            .iter()
            .map(|row| row.iter().map(|token| index[token]).collect())
            .collect();

        let mut hits = vec![false; rows.len()];
        for fold in 0..=folds.iter().copied().max()? {
            let mut learned: BTreeMap<&[usize], Vec<f64>> = BTreeMap::new();
            let mut seen = BTreeSet::new();
            for (i, row) in rows.iter().enumerate().filter(|(i, _)| folds[*i] != fold) {
                let counts = learned
                    .entry(row)
                    .or_insert_with(|| vec![0.0; self.classes]);
                counts[self.agents[i]] += 1.0;
                seen.insert(self.agents[i]);
            }
            let classes = Vec::from_iter(seen);
            let model = (classes.len() > 1).then(|| fit(&learned, index.len(), &classes));
            let mut named: BTreeMap<&[usize], usize> = BTreeMap::new();
            for (i, row) in rows.iter().enumerate().filter(|(i, _)| folds[*i] == fold) {
                let guess = *named.entry(row).or_insert_with(|| {
                    let model = model.as_ref();
                    classes[model.map_or(0, |model| most_likely(model, row, index.len()))]
                });
                hits[i] = guess == self.agents[i];
            }
        }
        Some(hits)
    }

    /// A sign test across tasks: how likely is it that the classifier beats always naming the most
    /// common agent in this many tasks by luck? Runs of one task are not independent, so each task
    /// counts once.
    fn chance_of_luck(&self, hits: &[bool]) -> f64 {
        let mut gain: BTreeMap<&str, i64> = BTreeMap::new();
        for ((group, hit), agent) in self.groups.iter().zip(hits).zip(&self.agents) {
            let by_chance = *agent == self.common;
            *gain.entry(group).or_default() += i64::from(*hit) - i64::from(by_chance);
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

fn count(hits: &[bool]) -> usize {
    hits.iter().filter(|hit| **hit).count()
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
