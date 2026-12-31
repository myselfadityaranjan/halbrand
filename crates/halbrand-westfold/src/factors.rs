//! Whether every agent was really seen under every value of what was changed on purpose.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::tables::Trial;

/// What the runs say about a field in `vary`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactorStatus {
    /// No run has the field.
    NotRecorded,
    /// All runs have the same value.
    Constant,
    /// Every agent ran under every value.
    Crossed,
    /// Some agent never ran under some value.
    NotCrossed,
}

/// How the runs used one factor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactorUse {
    /// What the runs say about the field.
    pub status: FactorStatus,
    /// How many different values were recorded.
    pub values: usize,
    /// The agents that never ran under a value, for each value that some agent missed.
    pub missing: BTreeMap<String, Vec<String>>,
}

/// Looks at one context field of labelled runs.
pub fn check_factor(name: &str, runs: &[&Trial]) -> FactorUse {
    let agents: BTreeSet<&str> = runs.iter().filter_map(|t| t.agent).collect();
    let mut seen: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for run in runs {
        if let (Some(value), Some(agent)) = (run.field(name), run.agent) {
            seen.entry(value).or_default().insert(agent);
        }
    }
    let missing: BTreeMap<String, Vec<String>> = seen
        .iter()
        .filter(|(_, found)| **found != agents)
        .map(|(value, found)| {
            let absent = agents.difference(found).map(|agent| (*agent).to_owned());
            ((*value).to_owned(), absent.collect())
        })
        .collect();
    let status = match seen.len() {
        0 => FactorStatus::NotRecorded,
        1 => FactorStatus::Constant,
        _ if missing.is_empty() => FactorStatus::Crossed,
        _ => FactorStatus::NotCrossed,
    };
    FactorUse {
        status,
        values: seen.len(),
        missing,
    }
}
