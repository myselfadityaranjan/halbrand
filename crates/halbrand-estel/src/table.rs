//! The table a feasibility question is asked about, and what a rule can do with it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::{empty, invalid, EstelResult};

/// Rows of `(visible key, right label)` for each group.
pub type Groups = BTreeMap<String, Vec<(String, String)>>;

/// Keeps every sum and product of the solver far below the largest 64-bit integer.
const MAX_ROWS: usize = 10_000_000;

/// A checked table: groups of known rows, and outsiders that no rule should name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontierTable {
    pub(crate) groups: Groups,
    pub(crate) incomplete: BTreeSet<String>,
    pub(crate) outsiders: BTreeMap<String, Option<String>>,
}

impl FrontierTable {
    /// An `incomplete` group misses some evidence. It counts toward the total and its rows can
    /// still be named wrongly, but no rule can complete it. An outsider without a key can never be
    /// named.
    pub fn new(
        groups: Groups,
        incomplete: BTreeSet<String>,
        outsiders: BTreeMap<String, Option<String>>,
    ) -> EstelResult<Self> {
        if groups.is_empty() {
            return empty("at least one group required");
        }
        if let Some((name, _)) = groups
            .iter()
            .find(|(name, rows)| rows.is_empty() && !incomplete.contains(*name))
        {
            return empty(format!(
                "group '{name}' has no rows and is not marked incomplete"
            ));
        }
        if let Some(name) = incomplete.iter().find(|name| !groups.contains_key(*name)) {
            return invalid(format!("incomplete group '{name}' is not in the table"));
        }
        let known: usize = groups.values().map(Vec::len).sum();
        if known.max(groups.len()).max(outsiders.len()) > MAX_ROWS {
            return invalid(format!("a table can hold at most {MAX_ROWS} rows"));
        }
        Ok(Self {
            groups,
            incomplete,
            outsiders,
        })
    }

    /// Every label seen with each key, with its number of rows.
    fn labels(&self) -> BTreeMap<&str, BTreeMap<&str, usize>> {
        let mut labels: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
        for (key, label) in self.groups.values().flatten() {
            *labels.entry(key).or_default().entry(label).or_default() += 1;
        }
        labels
    }
}

/// One key answered with one label.
pub(crate) struct Name<'a> {
    pub key: &'a str,
    /// Outsiders that have this key, and would be named too.
    pub outsiders: usize,
    /// Known rows that have this key and another label.
    pub errors: usize,
}

/// A group that some rule can complete, and the names it needs.
pub(crate) struct Group<'a> {
    pub id: &'a str,
    pub needs: Vec<usize>,
}

/// The names and groups that are left once every hopeless group is gone.
pub(crate) struct Model<'a> {
    pub names: Vec<Name<'a>>,
    pub groups: Vec<Group<'a>>,
    pub conflicting_keys: Vec<String>,
    pub blocked_groups: Vec<String>,
}

/// What a set of names achieves, counted on the table itself.
pub(crate) struct Outcome<'a> {
    pub names: Vec<usize>,
    pub groups_met: Vec<&'a str>,
    pub outsiders: usize,
    pub errors: usize,
}

impl<'a> Model<'a> {
    pub fn new(table: &'a FrontierTable, max_known_errors: usize) -> Self {
        let labels = table.labels();
        // Many groups can share a key, so its rows are counted once.
        let rows_with: BTreeMap<&str, usize> = labels
            .iter()
            .map(|(key, seen)| (*key, seen.values().sum()))
            .collect();
        let errors =
            |&(key, label): &(&str, &str)| -> usize { rows_with[key] - labels[key][label] };
        let mut needs: Vec<(&str, BTreeSet<(&str, &str)>)> = Vec::new();
        let mut blocked_groups = Vec::new();
        for (id, rows) in &table.groups {
            if table.incomplete.contains(id) {
                continue;
            }
            let names: BTreeSet<(&str, &str)> =
                rows.iter().map(|(k, l)| (k.as_str(), l.as_str())).collect();
            let keys: BTreeSet<&str> = names.iter().map(|n| n.0).collect();
            let consistent = keys.len() == names.len();
            if consistent && names.iter().map(errors).sum::<usize>() <= max_known_errors {
                needs.push((id, names));
            } else {
                blocked_groups.push(id.clone());
            }
        }

        let mut burden: BTreeMap<&str, usize> = BTreeMap::new();
        for key in table.outsiders.values().flatten() {
            *burden.entry(key).or_default() += 1;
        }
        let used: BTreeSet<(&str, &str)> = needs.iter().flat_map(|(_, n)| n).copied().collect();
        let index: BTreeMap<(&str, &str), usize> =
            used.iter().enumerate().map(|(i, &n)| (n, i)).collect();
        Self {
            names: used
                .iter()
                .map(|name| Name {
                    key: name.0,
                    outsiders: burden.get(name.0).copied().unwrap_or(0),
                    errors: errors(name),
                })
                .collect(),
            groups: needs
                .into_iter()
                .map(|(id, names)| Group {
                    id,
                    needs: names.iter().map(|n| index[n]).collect(),
                })
                .collect(),
            conflicting_keys: labels
                .iter()
                .filter(|(_, seen)| seen.len() > 1)
                .map(|(key, _)| (*key).to_string())
                .collect(),
            blocked_groups,
        }
    }

    pub fn distinct_keys(&self) -> usize {
        // Names are sorted by key.
        self.names.chunk_by(|a, b| a.key == b.key).count()
    }

    /// Completes every group it can with the chosen names, and drops the names that did not help.
    pub fn outcome(&self, chosen: &[bool]) -> Outcome<'a> {
        let mut used = vec![false; self.names.len()];
        let mut groups_met = Vec::new();
        for group in &self.groups {
            if group.needs.iter().all(|&n| chosen[n]) {
                groups_met.push(group.id);
                group.needs.iter().for_each(|&n| used[n] = true);
            }
        }
        let names: Vec<usize> = (0..used.len()).filter(|&n| used[n]).collect();
        Outcome {
            groups_met,
            outsiders: names.iter().map(|&n| self.names[n].outsiders).sum(),
            errors: names.iter().map(|&n| self.names[n].errors).sum(),
            names,
        }
    }
}

/// What can be completed without naming an outsider or getting a known row wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZeroBudgetReport {
    /// How many groups there are.
    pub total_groups: usize,
    /// Keys that have only one label and that no outsider has.
    pub safe_keys: Vec<String>,
    /// Groups in which every key is safe.
    pub safe_groups: Vec<String>,
    /// Keys that rows with different labels share.
    pub conflicting_keys: Vec<String>,
}

/// Counts the groups whose keys all have a single label and belong to no outsider.
///
/// Rows of an incomplete group still create conflicts, but the group is never safe.
pub fn zero_budget_intersection(table: &FrontierTable) -> ZeroBudgetReport {
    let labels = table.labels();
    let outside: BTreeSet<&str> = table
        .outsiders
        .values()
        .flatten()
        .map(String::as_str)
        .collect();
    let safe_keys: BTreeSet<&str> = labels
        .iter()
        .filter(|(key, seen)| seen.len() == 1 && !outside.contains(*key))
        .map(|(key, _)| *key)
        .collect();
    ZeroBudgetReport {
        total_groups: table.groups.len(),
        safe_groups: table
            .groups
            .iter()
            .filter(|(id, rows)| {
                !table.incomplete.contains(*id)
                    && rows.iter().all(|(key, _)| safe_keys.contains(key.as_str()))
            })
            .map(|(id, _)| id.clone())
            .collect(),
        safe_keys: safe_keys.into_iter().map(String::from).collect(),
        conflicting_keys: labels
            .iter()
            .filter(|(_, seen)| seen.len() > 1)
            .map(|(key, _)| (*key).to_string())
            .collect(),
    }
}
