//! Tries every subset. Simple enough to check by eye, and fast enough for narrow tables.

use crate::limits::Meter;
use crate::table::Model;

/// Widest table that may be enumerated: about a million subsets.
pub const MAX_ENUM_WIDTH: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Units {
    Groups,
    Keys,
}

/// The narrower way to enumerate a table without conflicts, where each key has one name.
pub(crate) fn units(model: &Model) -> (Units, usize) {
    if model.groups.len() < model.names.len() {
        (Units::Groups, model.groups.len())
    } else {
        (Units::Keys, model.names.len())
    }
}

pub(crate) fn subsets(width: usize) -> usize {
    1 << width
}

/// Steps needed to try every subset.
pub(crate) fn work(model: &Model, width: usize) -> u64 {
    let per_subset = (model.groups.len() + width) * words(model.names.len());
    (subsets(width) as u64).saturating_mul(per_subset as u64)
}

/// The best names for completing at least 0, 1, 2, ... groups, as far as that is possible. None if
/// the time ran out.
///
/// Of several equally cheap sets it takes the one that completes the most groups, then the one with
/// the fewest names, then the first in order.
pub(crate) fn best_names(
    model: &Model,
    units: Units,
    width: usize,
    meter: &mut Meter,
) -> Option<Vec<Best>> {
    let bits = model.names.len();
    let groups: Vec<Vec<u64>> = model
        .groups
        .iter()
        .map(|g| bitset(bits, &g.needs))
        .collect();
    let single: Vec<Vec<u64>>;
    let parts = match units {
        Units::Groups => &groups,
        Units::Keys => {
            single = (0..bits).map(|n| bitset(bits, &[n])).collect();
            &single
        }
    };
    // For completing exactly so many groups.
    let mut best: Vec<Option<Best>> = vec![None; groups.len() + 1];
    for subset in 0..subsets(width) {
        if meter.left() == 0 {
            return None;
        }
        meter.spend((groups.len() + width) * words(bits));
        let mut chosen = vec![0u64; words(bits)];
        for (i, part) in parts.iter().enumerate() {
            if subset >> i & 1 == 1 {
                chosen.iter_mut().zip(part).for_each(|(a, b)| *a |= b);
            }
        }
        let met = groups.iter().filter(|g| contains(&chosen, g)).count();
        let names: Vec<usize> = (0..bits)
            .filter(|n| chosen[n / 64] >> (n % 64) & 1 == 1)
            .collect();
        let found = Best {
            outsiders: names.iter().map(|&n| model.names[n].outsiders).sum(),
            size: names.len(),
            names,
        };
        if best[met].as_ref().is_none_or(|old| found < *old) {
            best[met] = Some(found);
        }
    }
    // One pass from the end, because there can be far more groups than keys.
    let mut at_least: Vec<Best> = Vec::new();
    for found in best.into_iter().rev() {
        let more = at_least.last();
        let cheaper = found.filter(|f| more.is_none_or(|more| f.outsiders < more.outsiders));
        let next = cheaper.or_else(|| more.cloned());
        at_least.extend(next);
    }
    at_least.reverse();
    Some(at_least)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Best {
    pub outsiders: usize,
    size: usize,
    pub names: Vec<usize>,
}

fn words(bits: usize) -> usize {
    bits.div_ceil(64).max(1)
}

fn bitset(bits: usize, members: &[usize]) -> Vec<u64> {
    let mut set = vec![0u64; words(bits)];
    members.iter().for_each(|&m| set[m / 64] |= 1 << (m % 64));
    set
}

fn contains(set: &[u64], part: &[u64]) -> bool {
    set.iter().zip(part).all(|(s, p)| p & !s == 0)
}
