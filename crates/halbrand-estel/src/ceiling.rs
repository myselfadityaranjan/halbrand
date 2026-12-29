use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::frontier::{EstelError, EstelResult};

/// Empirical ceiling on deterministic forced accuracy for a fixed finite table and view
/// (Blueprint p. 17, CORELS equivalent-point bound).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CeilingReport {
    pub n: usize,
    pub distinct_keys: usize,
    pub singleton_keys: usize,
    pub best_forced_correct: usize,
    pub unavoidable_errors: usize,
    pub conflicting_keys: Vec<String>,
}

/// Groups exactly equal visible keys and sums the majority-class count in each equivalence class.
///
/// Even perfect memorization of this development table incurs at least `unavoidable_errors`
/// deterministic forced errors.
pub fn empirical_ceiling(rows: &[(String, String)]) -> EstelResult<CeilingReport> {
    if rows.is_empty() {
        return Err(EstelError::EmptyInput {
            detail: "cannot compute empirical ceiling on an empty sample".to_string(),
        });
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
