//! The best any rule can score on a table, however it was found.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{empty, EstelResult};

/// The best score on a table for a rule that must answer every row, and rows that look the same
/// must get the same answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CeilingReport {
    /// How many rows there are.
    pub n: usize,
    /// How many different keys they have.
    pub distinct_keys: usize,
    /// How many keys occur only once.
    pub singleton_keys: usize,
    /// The most rows that a rule can get right.
    pub best_forced_correct: usize,
    /// The rows that it then gets wrong.
    pub unavoidable_errors: usize,
    /// Keys that rows with different labels share.
    pub conflicting_keys: Vec<String>,
}

/// Gives each key its most frequent label. A rule that knew the whole table by heart would still
/// make `unavoidable_errors` mistakes on it.
pub fn empirical_ceiling(rows: &[(String, String)]) -> EstelResult<CeilingReport> {
    if rows.is_empty() {
        return empty("a ceiling needs at least one row");
    }

    let mut table: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
    for (key, label) in rows {
        *table
            .entry(key.as_str())
            .or_default()
            .entry(label.as_str())
            .or_insert(0) += 1;
    }

    let mut best_forced_correct = 0usize;
    let mut singleton_keys = 0usize;
    let mut conflicting_keys = Vec::new();

    for (key, counts) in &table {
        let total: usize = counts.values().sum();
        if total == 1 {
            singleton_keys += 1;
        }
        if counts.len() > 1 {
            conflicting_keys.push((*key).to_string());
        }
        let max_label = counts.values().copied().max().unwrap_or(0);
        best_forced_correct += max_label;
    }

    let n = rows.len();
    Ok(CeilingReport {
        n,
        distinct_keys: table.len(),
        singleton_keys,
        best_forced_correct,
        unavoidable_errors: n - best_forced_correct,
        conflicting_keys,
    })
}
