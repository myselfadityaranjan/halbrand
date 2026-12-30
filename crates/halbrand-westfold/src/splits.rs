use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type WestfoldResult<T> = Result<T, WestfoldError>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WestfoldError {
    #[error("split leakage detected: lineage group '{group_id}' appears in multiple partitions ({partitions:?})")]
    SplitLeakage {
        group_id: String,
        partitions: Vec<String>,
    },

    #[error("trial {trial_id} has more than one row in the split table")]
    TwoSplits { trial_id: String },

    #[error("invalid split configuration: {detail}")]
    InvalidConfig { detail: String },
}

/// Immutable experimental partition role assigned at the group/lineage level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitRole {
    Fit,
    Selection,
    Calibration,
    Test,
    OutsiderDev,
    OutsiderCalibration,
    OutsiderTest,
}

/// Partition assignment row persisted to `splits.parquet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialSplitRow {
    pub trial_id: String,
    pub group_id: String,
    pub role: SplitRole,
    #[serde(default)]
    pub excluded_reason: Option<String>,
}

/// Desired fractional allocation across standard development and sealed partitions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SplitFraction {
    pub fit: f64,
    pub selection: f64,
    pub calibration: f64,
    pub test: f64,
}

impl Default for SplitFraction {
    fn default() -> Self {
        // Blueprint p. 24 sizing rehearsal ratio: 16 / 4 / 4 / 6 out of 30 lineages.
        Self {
            fit: 16.0 / 30.0,
            selection: 4.0 / 30.0,
            calibration: 4.0 / 30.0,
            test: 6.0 / 30.0,
        }
    }
}

/// Deterministic splitmix64 PRNG so group shuffling is 100% reproducible across Rust/Python/WASM.
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

fn stable_group_hash(seed: u64, group_id: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325 ^ seed;
    for b in group_id.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    splitmix64(h)
}

/// Assigns `(trial_id, group_id)` items into disjoint partitions such that all trials
/// sharing a `group_id` (task lineage, application family, or participant) land in the
/// exact same split role.
pub fn assign_grouped_splits(
    trials: &[(String, String)],
    fractions: SplitFraction,
    seed: u64,
) -> WestfoldResult<Vec<TrialSplitRow>> {
    if trials.is_empty() {
        return Err(WestfoldError::InvalidConfig {
            detail: "cannot partition empty trial list".to_string(),
        });
    }
    let sum = fractions.fit + fractions.selection + fractions.calibration + fractions.test;
    if (sum - 1.0).abs() > 1e-6
        || fractions.fit < 0.0
        || fractions.selection < 0.0
        || fractions.calibration < 0.0
        || fractions.test < 0.0
    {
        return Err(WestfoldError::InvalidConfig {
            detail: format!("split fractions must be nonnegative and sum to 1.0 (got {sum})"),
        });
    }

    let mut unique_groups: Vec<String> = trials
        .iter()
        .map(|(_, g)| g.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    // Deterministically permute groups via keyed hash of (seed, group_id).
    unique_groups.sort_by_key(|g| (stable_group_hash(seed, g), g.clone()));

    let n = unique_groups.len();
    let n_fit = ((n as f64) * fractions.fit).round() as usize;
    let n_sel = ((n as f64) * fractions.selection).round() as usize;
    let n_cal = ((n as f64) * fractions.calibration).round() as usize;
    let n_fit = n_fit.min(n);
    let n_sel = n_sel.min(n.saturating_sub(n_fit));
    let n_cal = n_cal.min(n.saturating_sub(n_fit + n_sel));

    let mut group_role: BTreeMap<String, SplitRole> = BTreeMap::new();
    for (idx, g) in unique_groups.into_iter().enumerate() {
        let role = if idx < n_fit {
            SplitRole::Fit
        } else if idx < n_fit + n_sel {
            SplitRole::Selection
        } else if idx < n_fit + n_sel + n_cal {
            SplitRole::Calibration
        } else {
            SplitRole::Test
        };
        group_role.insert(g, role);
    }

    let out: Vec<TrialSplitRow> = trials
        .iter()
        .map(|(trial_id, group_id)| TrialSplitRow {
            trial_id: trial_id.clone(),
            group_id: group_id.clone(),
            role: group_role[group_id],
            excluded_reason: None,
        })
        .collect();

    verify_disjoint_splits(&out)?;
    Ok(out)
}

/// Verifies that every trial has one row, and that no `group_id` (task lineage, clone, sibling
/// window, or participant) crosses partition boundaries.
pub fn verify_disjoint_splits(rows: &[TrialSplitRow]) -> WestfoldResult<()> {
    let mut seen = BTreeSet::new();
    let mut group_roles: BTreeMap<&str, BTreeSet<SplitRole>> = BTreeMap::new();
    for row in rows {
        if !seen.insert(row.trial_id.as_str()) {
            return Err(WestfoldError::TwoSplits {
                trial_id: row.trial_id.clone(),
            });
        }
        if row.excluded_reason.is_some() {
            continue;
        }
        group_roles
            .entry(row.group_id.as_str())
            .or_default()
            .insert(row.role);
    }
    for (group_id, roles) in group_roles {
        if roles.len() > 1 {
            return Err(WestfoldError::SplitLeakage {
                group_id: group_id.to_string(),
                partitions: roles.into_iter().map(|r| format!("{r:?}")).collect(),
            });
        }
    }
    Ok(())
}
