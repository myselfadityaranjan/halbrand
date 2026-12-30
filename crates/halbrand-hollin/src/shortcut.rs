//! How well agents can be told apart from the recording setup alone.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::error::HollinResult;
use crate::linear::LinearModel;
use crate::numeric::Matrix;

const MOST_FOLDS: usize = 5;
/// Names that are unique to a trial or a task say nothing about the setup.
const NOT_SETUP: [&str; 2] = ["trial_id", "task_lineage"];

/// The setup of one trial and the agent that made it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SetupRow {
    pub context: BTreeMap<String, String>,
    pub label: String,
    pub group: String,
}

/// Share of trials whose agent can be guessed from the setup, on groups of trials that were not
/// used to learn it. `None` with fewer than two groups or two agents.
///
/// A high share means that agents and setups are mixed up, so a model could learn the setup.
pub fn setup_shortcut(rows: &[SetupRow]) -> HollinResult<Option<f64>> {
    let agents: BTreeSet<&str> = rows.iter().map(|r| r.label.as_str()).collect();
    let folds = fold_of_each_group(rows);
    let count = folds.values().collect::<BTreeSet<_>>().len();
    if count < 2 || agents.len() < 2 {
        return Ok(None);
    }
    let mut right = 0;
    for fold in 0..count {
        let held_out = |r: &&SetupRow| folds[r.group.as_str()] == fold;
        let (test, fit): (Vec<&SetupRow>, Vec<&SetupRow>) = rows.iter().partition(held_out);
        right += count_right(&fit, &test)?;
    }
    Ok(Some(right as f64 / rows.len() as f64))
}

/// Puts the largest groups first and each one into the emptiest fold, as scikit-learn does.
fn fold_of_each_group(rows: &[SetupRow]) -> BTreeMap<&str, usize> {
    let mut sizes: BTreeMap<&str, usize> = BTreeMap::new();
    for row in rows {
        *sizes.entry(&row.group).or_default() += 1;
    }
    let mut filled = vec![0; sizes.len().min(MOST_FOLDS)];
    let mut groups: Vec<(&str, usize)> = sizes.into_iter().collect();
    groups.sort_by_key(|(_, size)| *size);
    let mut folds = BTreeMap::new();
    for (group, size) in groups.into_iter().rev() {
        let emptiest = (0..filled.len())
            .min_by_key(|fold| filled[*fold])
            .unwrap_or(0);
        filled[emptiest] += size;
        folds.insert(group, emptiest);
    }
    folds
}

/// Learns from `fit` which setup belongs to which agent, and counts right guesses on `test`.
fn count_right(fit: &[&SetupRow], test: &[&SetupRow]) -> HollinResult<usize> {
    let agents: BTreeSet<&str> = fit.iter().map(|r| r.label.as_str()).collect();
    let agents: Vec<&str> = agents.into_iter().collect();
    if let [only] = agents[..] {
        return Ok(test.iter().filter(|r| r.label == only).count());
    }
    let setups: BTreeSet<(&str, &str)> = fit.iter().flat_map(|r| setup(r)).collect();
    let encode = |row: &SetupRow| -> Vec<f64> {
        let own: BTreeSet<_> = setup(row).collect();
        setups
            .iter()
            .map(|s| f64::from(u8::from(own.contains(s))))
            .collect()
    };
    let x = Matrix::from_rows(setups.len(), fit.iter().map(|r| encode(r)));
    let labels = fit
        .iter()
        .filter_map(|r| agents.binary_search(&r.label.as_str()).ok());
    let model = LinearModel::fit(&x, &labels.collect::<Vec<_>>(), agents.len())?;
    let is_right = |r: &&&SetupRow| agents[model.predict(&encode(r))] == r.label;
    Ok(test.iter().filter(is_right).count())
}

fn setup(row: &SetupRow) -> impl Iterator<Item = (&str, &str)> {
    let fields = row.context.iter().map(|(k, v)| (k.as_str(), v.as_str()));
    fields.filter(|(field, _)| !NOT_SETUP.contains(field))
}
