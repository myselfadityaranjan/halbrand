//! Shares out groups of related trials between the parts of a study.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_math::mix;
use serde::{Deserialize, Serialize};

use crate::error::{WestfoldError, WestfoldResult};
use crate::groups::verify_disjoint_splits;

/// The version of the rule that shares out groups. It is stored with the splits.
///
/// 1. Each part gets its share of the groups, rounded, and the test gets the rest.
/// 2. The same, but fit, test and calibration each get a task if there are at least three.
pub(crate) const SPLIT_RULE: u32 = 2;

/// What a trial may be used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitRole {
    /// Models learn from these runs.
    Fit,
    /// They choose between models.
    Selection,
    /// They decide when a model may give a name.
    Calibration,
    /// They are for the test.
    Test,
    /// Runs of outsiders for the audit and for choosing a model.
    OutsiderDev,
    /// Runs of outsiders for the calibration.
    OutsiderCalibration,
    /// Runs of outsiders for the test.
    OutsiderTest,
}

impl SplitRole {
    /// The parts that tasks are shared out between, in the order in which groups fill them.
    pub const PARTS: [Self; 4] = [Self::Fit, Self::Selection, Self::Calibration, Self::Test];
    /// The parts without which a model can be neither trained, trusted nor tested.
    pub(crate) const NEEDED: [Self; 3] = [Self::Fit, Self::Test, Self::Calibration];

    /// The name of the part, as tables and reports write it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fit => "fit",
            Self::Selection => "selection",
            Self::Calibration => "calibration",
            Self::Test => "test",
            Self::OutsiderDev => "outsider_dev",
            Self::OutsiderCalibration => "outsider_calibration",
            Self::OutsiderTest => "outsider_test",
        }
    }

    /// The role of an outsider trial whose task is in this part.
    pub(crate) fn for_outsiders(self) -> Self {
        match self {
            Self::Fit | Self::Selection | Self::OutsiderDev => Self::OutsiderDev,
            Self::Calibration | Self::OutsiderCalibration => Self::OutsiderCalibration,
            Self::Test | Self::OutsiderTest => Self::OutsiderTest,
        }
    }

    /// The part that a task is in, judged by one of its trials.
    pub(crate) fn part(self) -> Self {
        match self {
            Self::OutsiderDev => Self::Fit,
            Self::OutsiderCalibration => Self::Calibration,
            Self::OutsiderTest => Self::Test,
            part => part,
        }
    }
}

/// One row of `splits.parquet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialSplitRow {
    /// The run.
    pub trial_id: String,
    /// The group of related tasks that it belongs to.
    pub group_id: String,
    /// The part that it is in.
    pub role: SplitRole,
    /// Why nothing may use the trial, if that is so.
    #[serde(default)]
    pub excluded_reason: Option<String>,
}

/// Added to the group of outsider trials, because they have other roles than the known ones.
const OUTSIDER_GROUP: &str = "::outsider";

impl TrialSplitRow {
    /// The name that a row stores for a group.
    pub(crate) fn name(group: &str, outsider: bool) -> String {
        match outsider {
            true => format!("{group}{OUTSIDER_GROUP}"),
            false => group.to_owned(),
        }
    }

    pub(crate) fn outsider(&self) -> bool {
        self.role == self.role.for_outsiders()
    }

    /// The group that the trial was split with, as [`Trial::group`](crate::Trial) names it.
    pub(crate) fn group(&self) -> &str {
        let name = self.group_id.as_str();
        match self.outsider() {
            true => name.strip_suffix(OUTSIDER_GROUP).unwrap_or(name),
            false => name,
        }
    }
}

/// The share of the groups that each part gets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SplitFraction {
    /// To learn from.
    pub fit: f64,
    /// To choose a model.
    pub selection: f64,
    /// To decide when a model may give a name.
    pub calibration: f64,
    /// To test the model.
    pub test: f64,
}

impl Default for SplitFraction {
    /// Out of 30 tasks, 16 to learn from, 4 to choose a model, 4 to calibrate it and 6 to test it.
    fn default() -> Self {
        Self {
            fit: 16.0 / 30.0,
            selection: 4.0 / 30.0,
            calibration: 4.0 / 30.0,
            test: 6.0 / 30.0,
        }
    }
}

impl SplitFraction {
    fn validate(&self) -> WestfoldResult<()> {
        let shares = [self.fit, self.selection, self.calibration, self.test];
        let sum: f64 = shares.iter().sum();
        // Written so that a NaN fails as well.
        if (sum - 1.0).abs() <= 1e-6 && shares.iter().all(|share| *share >= 0.0) {
            return Ok(());
        }
        Err(WestfoldError::InvalidConfig {
            detail: format!("split fractions must be nonnegative and sum to 1.0 (got {sum})"),
        })
    }

    fn of(&self, part: SplitRole) -> f64 {
        match part {
            SplitRole::Fit => self.fit,
            SplitRole::Selection => self.selection,
            SplitRole::Calibration => self.calibration,
            _ => self.test,
        }
    }
}

/// Deterministic, so that a split is the same in every language and on every machine.
fn stable_group_hash(seed: u64, group_id: &str) -> u64 {
    let hash = group_id
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325 ^ seed, |h: u64, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    mix(hash)
}

/// The groups in an order that depends only on the seed and their names.
fn shuffled<'a>(groups: impl IntoIterator<Item = &'a str>, seed: u64) -> Vec<&'a str> {
    let mut groups: Vec<&str> = groups.into_iter().collect();
    groups.sort_by_key(|g| (stable_group_hash(seed, g), *g));
    groups
}

/// The part of each of `n` groups: every part gets its rounded share, and the test the rest.
fn rounded_shares(n: usize, fractions: &SplitFraction) -> Vec<SplitRole> {
    let mut parts = Vec::with_capacity(n);
    for part in [SplitRole::Fit, SplitRole::Selection, SplitRole::Calibration] {
        let wanted = (n as f64 * fractions.of(part)).round() as usize;
        parts.extend(std::iter::repeat_n(part, wanted));
    }
    // Rounding can ask for more groups than there are.
    parts.resize(n, SplitRole::Test);
    parts
}

/// Gives each part that a study cannot do without a group with known trials, if it has none.
///
/// The group comes from the selection part, which a study can do without, or else from the part
/// that has the most. `known` says which groups hold trials of listed agents.
fn fill_needed_parts(parts: &mut [SplitRole], known: &[bool], fractions: &SplitFraction) {
    for need in SplitRole::NEEDED {
        let has = |part: SplitRole| {
            let of_part = parts.iter().zip(known).filter(|(p, k)| **p == part && **k);
            of_part.count()
        };
        if fractions.of(need) <= 0.0 || has(need) > 0 {
            continue;
        }
        let from = if has(SplitRole::Selection) > 0 {
            SplitRole::Selection
        } else {
            // The first of those that have the most.
            let others = [SplitRole::Fit, SplitRole::Calibration, SplitRole::Test];
            let most = others.iter().map(|part| has(*part)).max().unwrap_or(0);
            // Nothing works without a part to learn from, so that one may take the last group.
            if most < if need == SplitRole::Fit { 1 } else { 2 } {
                continue;
            }
            match others.into_iter().find(|part| has(*part) == most) {
                Some(part) => part,
                None => continue,
            }
        };
        let last = (0..parts.len()).rfind(|i| parts[*i] == from && known[*i]);
        if let Some(i) = last {
            parts[i] = need;
        }
    }
}

/// The part of each group. `groups` says which of them hold trials of listed agents.
pub(crate) fn share_out(
    groups: &BTreeMap<&str, bool>,
    fractions: &SplitFraction,
    seed: u64,
) -> BTreeMap<String, SplitRole> {
    let order = shuffled(groups.keys().copied(), seed);
    let known: Vec<bool> = order.iter().map(|g| groups[g]).collect();
    let mut parts = rounded_shares(order.len(), fractions);
    fill_needed_parts(&mut parts, &known, fractions);
    order.into_iter().map(str::to_owned).zip(parts).collect()
}

/// Finds a part for groups that came later, without moving any other.
///
/// Each goes to the part that lacks the most groups compared with a fresh split of them all.
/// `groups` has every group, and `parts` has the ones that were placed before.
pub(crate) fn share_out_new(
    groups: &BTreeMap<&str, bool>,
    parts: &mut BTreeMap<String, SplitRole>,
    seed: u64,
) {
    let new: Vec<&str> = groups
        .keys()
        .copied()
        .filter(|g| !parts.contains_key(*g))
        .collect();
    let fractions = SplitFraction::default();
    let mut fresh = rounded_shares(parts.len() + new.len(), &fractions);
    let all_known = vec![true; fresh.len()];
    fill_needed_parts(&mut fresh, &all_known, &fractions);

    let mut lacks: BTreeMap<SplitRole, i64> = SplitRole::PARTS.map(|part| (part, 0)).into();
    for part in fresh {
        *lacks.entry(part).or_default() += 1;
    }
    for part in parts.values() {
        *lacks.entry(*part).or_default() -= 1;
    }
    let has_known = |part: &SplitRole| {
        groups
            .iter()
            .any(|(g, k)| *k && parts.get(*g) == Some(part))
    };
    let mut needed = SplitRole::NEEDED.to_vec();
    needed.retain(|part| !has_known(part));

    for group in shuffled(new, seed) {
        let part = if groups[group] && !needed.is_empty() {
            needed.remove(0)
        } else {
            // The last of equals wins, so ties go to the test first.
            let order = [
                SplitRole::Selection,
                SplitRole::Fit,
                SplitRole::Calibration,
                SplitRole::Test,
            ];
            order
                .into_iter()
                .max_by_key(|part| lacks[part])
                .unwrap_or(SplitRole::Test)
        };
        *lacks.entry(part).or_default() -= 1;
        parts.insert(group.to_owned(), part);
    }
}

/// Splits `(trial, group)` pairs so that all trials of a group land in the same part.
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
    if trials
        .iter()
        .any(|(t, group)| t.is_empty() || group.is_empty())
    {
        return Err(WestfoldError::InvalidConfig {
            detail: "a trial or its group has an empty name".to_string(),
        });
    }
    fractions.validate()?;
    let groups: BTreeSet<&str> = trials.iter().map(|(_, group)| group.as_str()).collect();
    let groups = groups.into_iter().map(|group| (group, true)).collect();
    let parts = share_out(&groups, &fractions, seed);
    let rows: Vec<TrialSplitRow> = trials
        .iter()
        .map(|(trial_id, group_id)| TrialSplitRow {
            trial_id: trial_id.clone(),
            group_id: group_id.clone(),
            role: parts[group_id],
            excluded_reason: None,
        })
        .collect();
    verify_disjoint_splits(&rows)?;
    Ok(rows)
}
