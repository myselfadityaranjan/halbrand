//! What a distance threshold loses against the best possible rule on the same distances.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::{empty, invalid, EstelResult};
use crate::frontier::range_at;
use crate::limits::{Limits, Meter};
use crate::table::{FrontierTable, Groups};

/// One target of the lookup-against-threshold comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileGapRow {
    /// How many profiles must be matched.
    pub target: usize,
    /// Fewest false matches of any rule on these distances. None if it was not proved in time.
    pub best_lookup: Option<usize>,
    /// Proved bounds on `best_lookup`. Equal once it is proved.
    pub best_lookup_at_least: usize,
    /// `best_lookup` is not higher than this.
    pub best_lookup_at_most: usize,
    /// The smallest distance that must be accepted to match that many. It is -1 if nothing has to
    /// be.
    pub smallest_threshold: i64,
    /// How many profiles this threshold matches.
    pub threshold_pairs: usize,
    /// How many comparisons it accepts that should be rejected.
    pub threshold_false_matches: usize,
    /// False matches that only the threshold is to blame for. None if `best_lookup` is.
    pub threshold_penalty: Option<usize>,
}

/// Separates what the distances can do (`best_lookup`) from what a threshold makes of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileGapReport {
    /// Always `true`: these numbers do not say how a threshold does on new data.
    pub development_only: bool,
    /// Profiles that have a distance.
    pub eligible_pairs: usize,
    /// Profiles that were planned.
    pub assigned_pairs: usize,
    /// Comparisons that should be rejected and have a distance.
    pub eligible_nonmates: usize,
    /// Comparisons that should be rejected, as planned.
    pub assigned_nonmates: usize,
    /// One row for each number of profiles that was asked for.
    pub comparison: Vec<ProfileGapRow>,
}

/// Compares the best threshold with the best rule of any kind, for each target number of profiles.
///
/// `genuine` holds the distances of each enrolled profile, one for each condition: whole numbers
/// from 0. A profile is matched if all of its distances are accepted. `nonmates` holds the distance
/// of each comparison that should be rejected. Those that were planned count as assigned, even if
/// they have no distance.
pub fn profile_threshold_gap(
    genuine: &BTreeMap<String, Vec<i64>>,
    nonmates: &BTreeMap<String, i64>,
    assigned_pairs: usize,
    assigned_nonmates: usize,
    targets: &[usize],
    limits: Limits<'_>,
) -> EstelResult<ProfileGapReport> {
    if genuine.is_empty() || nonmates.is_empty() {
        return empty("nonempty genuine pairs and nonmates required");
    }
    let of_profiles = genuine
        .iter()
        .flat_map(|(id, of)| of.iter().map(move |d| (id, d)));
    let mut distances = of_profiles.chain(nonmates);
    if let Some((id, distance)) = distances.find(|(_, distance)| **distance < 0) {
        return invalid(format!(
            "a distance cannot be negative (got {distance} for '{id}')"
        ));
    }
    if let Some((id, _)) = genuine.iter().find(|(_, distances)| distances.is_empty()) {
        return invalid(format!("profile '{id}' has no distance; leave it out"));
    }
    for (name, assigned, eligible) in [
        ("assigned_pairs", assigned_pairs, genuine.len()),
        ("assigned_nonmates", assigned_nonmates, nonmates.len()),
    ] {
        if assigned < eligible {
            return invalid(format!(
                "{name} is {assigned}, but {eligible} of them have a distance"
            ));
        }
    }
    if let Some(target) = targets.iter().find(|&&t| t > genuine.len()) {
        return invalid(format!(
            "the target is {target} profiles, but only {} are enrolled",
            genuine.len()
        ));
    }
    let row = |d: &i64| (d.to_string(), "match".to_string());
    let groups: Groups = genuine
        .iter()
        .map(|(id, distances)| (id.clone(), distances.iter().map(row).collect()))
        .collect();
    let outsiders = nonmates
        .iter()
        .map(|(id, d)| (id.clone(), Some(d.to_string())))
        .collect();
    let table = FrontierTable::new(groups, BTreeSet::new(), outsiders)?;
    let mut meter = Meter::start(limits);

    let accepted = |threshold: i64| {
        let fits = |distances: &&Vec<i64>| distances.iter().all(|&d| d <= threshold);
        genuine.values().filter(fits).count()
    };
    // The largest distance of each profile, in order: the k-th one is the threshold that matches k.
    let mut needed: Vec<i64> = genuine
        .values()
        .flat_map(|d| d.iter().max())
        .copied()
        .collect();
    needed.sort_unstable();

    let mut comparison = Vec::with_capacity(targets.len());
    for &target in targets {
        // A threshold of -1 accepts nobody.
        let threshold = target.checked_sub(1).map_or(-1, |k| needed[k]);
        let false_matches = nonmates.values().filter(|&&d| d <= threshold).count();
        let (at_least, at_most) = range_at(&table, target, &mut meter);
        // The threshold is itself a rule, so the best rule is never worse.
        let at_most = at_most.min(false_matches);
        let best_lookup = (at_least == at_most).then_some(at_most);
        comparison.push(ProfileGapRow {
            target,
            best_lookup,
            best_lookup_at_least: at_least,
            best_lookup_at_most: at_most,
            smallest_threshold: threshold,
            threshold_pairs: accepted(threshold),
            threshold_false_matches: false_matches,
            threshold_penalty: best_lookup.map(|best| false_matches - best),
        });
    }
    Ok(ProfileGapReport {
        development_only: true,
        eligible_pairs: genuine.len(),
        assigned_pairs,
        eligible_nonmates: nonmates.len(),
        assigned_nonmates,
        comparison,
    })
}
