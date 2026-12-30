//! Shrinks a table before the search, without changing any answer.
//!
//! Names that cost nothing are free. Equal groups count as one with a weight, and so do names that
//! are always used together. Small separate parts are solved here for good, which leaves only the
//! large connected parts to search.

use std::collections::{BTreeMap, BTreeSet};

use crate::limits::Meter;
use crate::table::Model;

/// Parts with at most this many names are solved by trying every subset.
const SMALL_PART: usize = 8;
const LARGEST_TABLE: usize = 1 << 26;

/// Names that are always used together.
pub(crate) struct Bundle {
    pub outsiders: i64,
    pub errors: i64,
    /// Bundles with the same number answer one key with different labels, so only one can be used.
    pub rivals: Option<usize>,
    members: Vec<usize>,
}

/// Equal groups.
pub(crate) struct Block {
    pub needs: Vec<usize>,
    pub weight: i64,
}

pub(crate) struct Reduced {
    /// Groups that can be completed for nothing.
    pub free: usize,
    pub bundles: Vec<Bundle>,
    pub blocks: Vec<Block>,
    pub rival_sets: usize,
    pub small: SmallParts,
    pub max_errors: i64,
    /// The mistakes of all names together.
    pub all_errors: i64,
    /// More outsiders than any rule can name.
    pub never: i64,
}

impl Reduced {
    pub fn new(model: &Model, max_known_errors: usize, meter: &mut Meter) -> Self {
        let costs = |n: &usize| model.names[*n].outsiders > 0 || model.names[*n].errors > 0;
        let mut free = 0;
        let mut weights: BTreeMap<Vec<usize>, i64> = BTreeMap::new();
        for group in &model.groups {
            let needs: Vec<usize> = group.needs.iter().copied().filter(costs).collect();
            if needs.is_empty() {
                free += 1;
            } else {
                *weights.entry(needs).or_default() += 1;
            }
        }
        let (mut bundles, blocks) = bundle_up(model, weights);
        let (parts, core) = split(&bundles, &blocks);

        let never = bundles.iter().map(|b| b.outsiders).sum::<i64>() + 1;
        let all_errors = bundles.iter().map(|b| b.errors).sum::<i64>();
        // More mistakes than the whole table offers are never needed.
        let max_errors = all_errors.min(i64::try_from(max_known_errors).unwrap_or(i64::MAX));
        // If the limits do not allow this, the search takes the small parts too.
        let solve =
            |part| (meter.left() > 0).then(|| choices(part, &bundles, &blocks, max_errors, meter));
        let options: Option<Vec<Vec<Choice>>> = parts.iter().map(solve).collect();
        let small = options.and_then(|o| SmallParts::new(o, max_errors, never, meter));
        let (small, core) = match small {
            Some(small) => (small, core),
            None => (SmallParts::none(), (0..bundles.len()).collect()),
        };

        // Number the bundles, rivals and blocks of the core from zero.
        let mut place = vec![None; bundles.len()];
        core.iter()
            .enumerate()
            .for_each(|(i, &b)| place[b] = Some(i));
        let blocks: Vec<Block> = blocks
            .into_iter()
            .filter_map(|block| {
                let needs: Option<Vec<usize>> = block.needs.iter().map(|&b| place[b]).collect();
                needs.map(|needs| Block { needs, ..block })
            })
            .collect();
        let mut kept = place.iter();
        bundles.retain(|_| kept.next().is_some_and(Option::is_some));
        let mut rivals: BTreeMap<usize, usize> = BTreeMap::new();
        for set in bundles.iter_mut().filter_map(|b| b.rivals.as_mut()) {
            let next = rivals.len();
            *set = *rivals.entry(*set).or_insert(next);
        }
        Self {
            free,
            bundles,
            blocks,
            rival_sets: rivals.len(),
            small,
            max_errors,
            all_errors,
            never,
        }
    }

    /// Groups in the core and the small parts together.
    pub fn groups(&self) -> usize {
        let core: i64 = self.blocks.iter().map(|b| b.weight).sum();
        core as usize + self.small.groups
    }

    /// How many bundles the blocks need, counted for each block.
    pub fn links(&self) -> usize {
        self.blocks.iter().map(|block| block.needs.len()).sum()
    }

    /// The names behind a set of bundles, and behind the small parts that take it to `target`.
    pub fn names(&self, used: &[bool], target: usize) -> Vec<usize> {
        let met = |block: &&Block| block.needs.iter().all(|&n| used[n]);
        let groups: i64 = self.blocks.iter().filter(met).map(|b| b.weight).sum();
        let bundles = || self.bundles.iter().zip(used).filter(|x| *x.1).map(|x| x.0);
        let errors: i64 = bundles().map(|b| b.errors).sum();
        let left = target.saturating_sub(groups as usize);
        let mut names = self.small.names(left, self.max_errors - errors);
        names.extend(bundles().flat_map(|b| &b.members));
        names.sort_unstable();
        names
    }
}

/// Merges names that the same groups use. Names whose key has another label are kept apart.
fn bundle_up(model: &Model, weights: BTreeMap<Vec<usize>, i64>) -> (Vec<Bundle>, Vec<Block>) {
    let mut users: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (block, needs) in weights.keys().enumerate() {
        for &name in needs {
            users.entry(name).or_default().push(block);
        }
    }
    let mut labels: BTreeMap<&str, usize> = BTreeMap::new();
    for &name in users.keys() {
        *labels.entry(model.names[name].key).or_default() += 1;
    }
    let mut rival_sets: BTreeMap<&str, usize> = BTreeMap::new();
    let mut merged: BTreeMap<(Vec<usize>, Option<usize>), Bundle> = BTreeMap::new();
    for (name, blocks) in users {
        let found = &model.names[name];
        let contested = labels[found.key] > 1;
        let next = rival_sets.len();
        let bundle = merged
            .entry((blocks, contested.then_some(name)))
            .or_insert_with(|| Bundle {
                outsiders: 0,
                errors: 0,
                rivals: contested.then(|| *rival_sets.entry(found.key).or_insert(next)),
                members: Vec::new(),
            });
        bundle.outsiders += found.outsiders as i64;
        bundle.errors += found.errors as i64;
        bundle.members.push(name);
    }
    let mut blocks: Vec<Block> = weights
        .into_values()
        .map(|weight| Block {
            needs: Vec::new(),
            weight,
        })
        .collect();
    for (b, (users, _)) in merged.keys().enumerate() {
        users.iter().for_each(|&u| blocks[u].needs.push(b));
    }
    (merged.into_values().collect(), blocks)
}

/// One part of the table that shares no block and no key with the rest.
struct Part {
    bundles: Vec<usize>,
    blocks: Vec<usize>,
}

/// The small parts, and the bundles of the large ones.
fn split(bundles: &[Bundle], blocks: &[Block]) -> (Vec<Part>, Vec<usize>) {
    let mut parent: Vec<usize> = (0..bundles.len()).collect();
    fn root(parent: &mut [usize], mut b: usize) -> usize {
        while parent[b] != b {
            parent[b] = parent[parent[b]];
            b = parent[b];
        }
        b
    }
    let mut join = |a: usize, b: usize| {
        let (a, b) = (root(&mut parent, a), root(&mut parent, b));
        parent[a.max(b)] = a.min(b);
    };
    for block in blocks {
        block.needs.windows(2).for_each(|w| join(w[0], w[1]));
    }
    let mut first: BTreeMap<usize, usize> = BTreeMap::new();
    for (b, bundle) in bundles.iter().enumerate() {
        if let Some(set) = bundle.rivals {
            join(*first.entry(set).or_insert(b), b);
        }
    }
    let mut parts: BTreeMap<usize, Part> = BTreeMap::new();
    for b in 0..bundles.len() {
        let part = parts.entry(root(&mut parent, b)).or_insert(Part {
            bundles: Vec::new(),
            blocks: Vec::new(),
        });
        part.bundles.push(b);
    }
    for (i, block) in blocks.iter().enumerate() {
        let home = root(&mut parent, block.needs[0]);
        if let Some(part) = parts.get_mut(&home) {
            part.blocks.push(i);
        }
    }
    let (small, large): (Vec<Part>, Vec<Part>) = parts
        .into_values()
        .partition(|part| part.bundles.len() <= SMALL_PART);
    let mut core: Vec<usize> = large.into_iter().flat_map(|p| p.bundles).collect();
    core.sort_unstable();
    (small, core)
}

/// One useful way to answer the keys of a small part.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice {
    groups: usize,
    errors: i64,
    outsiders: i64,
    names: Vec<usize>,
}

/// Every choice that no other choice beats. The first one uses no names.
fn choices(
    part: &Part,
    bundles: &[Bundle],
    blocks: &[Block],
    max_errors: i64,
    meter: &mut Meter,
) -> Vec<Choice> {
    let mut found: BTreeMap<(usize, i64), Choice> = BTreeMap::new();
    for subset in 0..1usize << part.bundles.len() {
        let used: BTreeSet<usize> = (0..part.bundles.len())
            .filter(|i| subset >> i & 1 == 1)
            .map(|i| part.bundles[i])
            .collect();
        let rivals: Vec<usize> = used.iter().filter_map(|&b| bundles[b].rivals).collect();
        let distinct: BTreeSet<usize> = rivals.iter().copied().collect();
        let errors = used.iter().map(|&b| bundles[b].errors).sum();
        if errors > max_errors || distinct.len() < rivals.len() {
            continue;
        }
        let met = part.blocks.iter().map(|&i| &blocks[i]);
        let met = met.filter(|block| block.needs.iter().all(|b| used.contains(b)));
        let choice = Choice {
            groups: met.map(|block| block.weight as usize).sum(),
            errors,
            outsiders: used.iter().map(|&b| bundles[b].outsiders).sum(),
            names: used
                .iter()
                .flat_map(|&b| &bundles[b].members)
                .copied()
                .collect(),
        };
        let best = found
            .entry((choice.groups, errors))
            .or_insert_with(|| choice.clone());
        if choice.outsiders < best.outsiders {
            *best = choice;
        }
    }
    meter.spend((1 << part.bundles.len()) * (part.blocks.len() + 1));
    let beaten = |a: &Choice| {
        found.values().any(|b| {
            b != a && b.groups >= a.groups && b.errors <= a.errors && b.outsiders <= a.outsiders
        })
    };
    found.values().filter(|c| !beaten(c)).cloned().collect()
}

/// Every small part together: the fewest outsiders for any number of groups and mistakes.
pub(crate) struct SmallParts {
    parts: Vec<Vec<Choice>>,
    /// Most groups the small parts can complete.
    pub groups: usize,
    /// Most mistakes that make a difference here.
    errors: usize,
    /// For at most `e` mistakes and at least `t` groups, at `e * (groups + 1) + t`.
    cheapest: Vec<i64>,
    /// The choice behind each entry, one table for each part added.
    picks: Vec<Vec<u8>>,
}

impl SmallParts {
    fn none() -> Self {
        Self {
            parts: Vec::new(),
            groups: 0,
            errors: 0,
            cheapest: vec![0],
            picks: Vec::new(),
        }
    }

    /// None if the table would take too much memory or work.
    fn new(
        parts: Vec<Vec<Choice>>,
        max_errors: i64,
        never: i64,
        meter: &mut Meter,
    ) -> Option<Self> {
        let most_groups = |part: &Vec<Choice>| part.iter().map(|c| c.groups).max().unwrap_or(0);
        let most_errors = |part: &Vec<Choice>| part.iter().map(|c| c.errors).max().unwrap_or(0);
        let groups: usize = parts.iter().map(most_groups).sum();
        let errors = parts.iter().map(most_errors).sum::<i64>().min(max_errors) as usize;
        let size = (groups + 1).checked_mul(errors + 1)?;
        if size.checked_mul(parts.len() + 1)? > LARGEST_TABLE {
            return None;
        }
        let row = groups + 1;
        let mut cheapest = vec![never; size];
        cheapest.iter_mut().step_by(row).for_each(|c| *c = 0);
        let mut picks = Vec::with_capacity(parts.len());
        for part in &parts {
            let mut next = vec![never; size];
            let mut pick = vec![0u8; size];
            for (i, choice) in part.iter().enumerate() {
                if meter.left() == 0 {
                    return None;
                }
                meter.spend(size);
                let skipped = choice.errors as usize;
                for e in skipped..=errors {
                    for t in 0..row {
                        let rest = (e - skipped) * row + t.saturating_sub(choice.groups);
                        let cost = cheapest[rest] + choice.outsiders;
                        if cost < next[e * row + t] {
                            next[e * row + t] = cost;
                            pick[e * row + t] = i as u8;
                        }
                    }
                }
            }
            cheapest = next;
            picks.push(pick);
        }
        Some(Self {
            parts,
            groups,
            errors,
            cheapest,
            picks,
        })
    }

    fn at(&self, groups: usize, errors: i64) -> usize {
        (errors as usize).min(self.errors) * (self.groups + 1) + groups
    }

    /// Fewest outsiders for at least 0, 1, 2, ... groups with at most `errors` mistakes.
    pub fn cheapest(&self, errors: i64) -> &[i64] {
        let start = self.at(0, errors);
        &self.cheapest[start..=start + self.groups]
    }

    fn names(&self, mut groups: usize, mut errors: i64) -> Vec<usize> {
        let mut names = Vec::new();
        for (part, pick) in self.parts.iter().zip(&self.picks).rev() {
            let choice = &part[pick[self.at(groups, errors)] as usize];
            names.extend(&choice.names);
            groups = groups.saturating_sub(choice.groups);
            errors -= choice.errors;
        }
        names
    }

    /// What one more group costs at least, for every group the parts can complete, cheapest first.
    /// An outsider costs `outsider` and a mistake `error`.
    pub fn steps(&self, outsider: i64, error: i64) -> Vec<Step> {
        let mut steps = Vec::new();
        for part in &self.parts {
            let price = |c: &Choice| c.outsiders * outsider + c.errors * error;
            // From choice to choice, always along the least steep way.
            let (mut groups, mut paid, mut errors) = (0, 0, 0);
            let next = |groups: usize, paid: i64| {
                part.iter()
                    .filter(|c| c.groups > groups)
                    .map(|c| ((price(c) - paid).div_euclid((c.groups - groups) as i64), c))
                    .min_by_key(|(cost, c)| (*cost, usize::MAX - c.groups))
            };
            while let Some((cost, choice)) = next(groups, paid) {
                let more = choice.groups - groups;
                let step = Step {
                    cost,
                    errors: (choice.errors - errors) as f64 / more as f64,
                };
                steps.extend(std::iter::repeat_n(step, more));
                (groups, paid, errors) = (choice.groups, price(choice), choice.errors);
            }
        }
        steps.sort_by_key(|step| step.cost);
        steps
    }
}

/// One more group from the small parts.
#[derive(Clone, Copy)]
pub(crate) struct Step {
    pub cost: i64,
    /// Mistakes that come with it, on average.
    pub errors: f64,
}
