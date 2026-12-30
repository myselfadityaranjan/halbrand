//! What a rule must cost at least, when some of its bundles are already decided.
//!
//! Take a rule that completes exactly `target` groups, and let every bundle it uses share its cost
//! among those groups. If no bundle gives away more than it costs, the shares add up to at most
//! the cost of the rule. So no rule is cheaper than the `target` groups with the smallest shares.
//! A mistake costs something too, and so does a label for a key that has several. How many of these
//! a rule may use is known, so what it can spend on them is added to the budget.
//!
//! The bound is strong when many groups need the same few keys, because a bundle only has to give
//! to as many groups as it can serve within the budget. That number is found here as well: a
//! bundle that would serve more groups leaves too little for the rest.
//!
//! The bound holds for any shares. They follow from prices that are found roughly, and are then
//! rounded down to whole numbers, so a bound is a proof and not a rounded guess.

use crate::limits::Meter;
use crate::prices::{Part, Point, ROUNDS};
use crate::reduce::{Reduced, Step};

/// What one outsider costs, in the smallest whole numbers. Enormous tables use less.
const FINEST: i64 = 1 << 20;
/// Keeps every sum of costs far below the largest 64-bit integer.
const LARGEST_SUM: i64 = 1 << 56;
/// A bundle gives away a little less than it costs, by more than rounding can add.
const SAFE: f64 = 1.0 - 1e-8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pick {
    Open,
    Used,
    Unused,
}

/// Whether some rule completes `target` groups and names at most `budget` outsiders.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Question {
    pub target: usize,
    pub budget: i64,
    /// False if outsiders cost nothing, and only the mistakes and labels are limited.
    pub outsiders_count: bool,
}

/// Part of the search: some bundles are decided.
#[derive(Clone)]
pub(crate) struct Node {
    pub picks: Vec<Pick>,
    /// How many of the `target` groups each bundle can serve.
    pub most: Vec<usize>,
    pub point: Point,
}

impl Node {
    pub fn new(table: &Reduced) -> Self {
        let mut most = vec![0; table.bundles.len()];
        for block in &table.blocks {
            for &n in &block.needs {
                most[n] += block.weight as usize;
            }
        }
        let (blocks, bundles) = (table.blocks.len(), table.bundles.len());
        Self {
            picks: vec![Pick::Open; bundles],
            most,
            point: Point::zero(blocks, bundles, table.links(), table.rival_sets),
        }
    }

    /// Rules out bundles that no longer fit, and returns what is left of the limits. None if the
    /// used bundles are already too much.
    fn follow(&mut self, table: &Reduced, budget: i64) -> Option<Left> {
        let mut left = Left {
            outsiders: budget,
            errors: table.max_errors,
        };
        let mut answered = vec![false; table.rival_sets];
        for (bundle, _) in (table.bundles.iter().zip(&self.picks)).filter(|x| *x.1 == Pick::Used) {
            left.outsiders -= bundle.outsiders;
            left.errors -= bundle.errors;
            if let Some(set) = bundle.rivals {
                if std::mem::replace(&mut answered[set], true) {
                    return None;
                }
            }
        }
        for (bundle, pick) in table.bundles.iter().zip(&mut self.picks) {
            let fits = left.fits(bundle.outsiders, bundle.errors)
                && !bundle.rivals.is_some_and(|set| answered[set]);
            if *pick == Pick::Open && !fits {
                *pick = Pick::Unused;
            }
        }
        left.fits(0, 0).then_some(left)
    }
}

/// What the undecided bundles may still spend.
pub(crate) struct Left {
    outsiders: i64,
    errors: i64,
}

impl Left {
    pub fn fits(&self, outsiders: i64, errors: i64) -> bool {
        outsiders <= self.outsiders && errors <= self.errors
    }
}

/// Finds bounds for one table.
pub(crate) struct Relaxation<'a> {
    table: &'a Reduced,
    /// What one outsider costs.
    unit: i64,
    /// What all outsiders, all mistakes or all labels together may cost at most. Every group may
    /// have to pay that much.
    largest: i64,
}

impl<'a> Relaxation<'a> {
    pub fn new(table: &'a Reduced) -> Self {
        let largest = LARGEST_SUM / (table.groups() as i64 + 1);
        let unit = (largest / table.never).clamp(1, FINEST);
        Self {
            table,
            unit,
            largest,
        }
    }

    /// Improves the prices of a node and returns what they prove. None if no rule below the node
    /// answers the question.
    pub fn look(&self, node: &mut Node, question: &Question, meter: &mut Meter) -> Option<Bound> {
        let table = self.table;
        let left = node.follow(table, question.budget)?;
        let part = Part::new(table, node, &left, question.outsiders_count);
        let outsider = self.outsider(question);
        let point = &mut node.point;
        if !part.bundles.is_empty() && question.target > 0 {
            let small = table.small.steps(outsider, self.mistake(point.error));
            part.improve(point, question.target, left.errors, &small, self.unit);
        }
        let fractions = part.fractions(point);

        // What a rule may spend, and what each bundle costs.
        let mut limit = left.outsiders * outsider;
        let bundles = || part.bundles.iter().map(|&n| &table.bundles[n]);
        let mut own: Vec<i64> = bundles().map(|b| b.outsiders * outsider).collect();
        for (set, open) in &part.rivals {
            let label = self.whole(point.rivals[*set], table.bundles.len() as i64);
            limit += label;
            open.iter().for_each(|&j| own[j] += label);
        }
        let mistake = if point.error > 0.0 {
            let groups = part.shares(&fractions, &own);
            self.price_mistakes(point.error, &groups, left.errors, question)
        } else {
            0
        };
        limit += left.errors * mistake;
        for (own, bundle) in own.iter_mut().zip(bundles()) {
            *own += bundle.errors * mistake;
        }

        let small = table.small.steps(outsider, mistake);
        let bound = Bound::new(part, &fractions, own, limit, &small);
        meter.spend(5 * table.links() + 3 * ROUNDS * bound.part.links.len());
        meter.spend(40 * bound.groups.len());
        let cheapest = *bound.sums.get(question.target)?;
        (cheapest <= bound.limit).then_some(bound)
    }

    fn outsider(&self, question: &Question) -> i64 {
        if question.outsiders_count {
            self.unit
        } else {
            0
        }
    }

    /// A price as a whole number, small enough to be paid `times` times.
    fn whole(&self, price: f64, times: i64) -> i64 {
        // The conversion ends at the largest integer, so it cannot overflow.
        ((price * self.unit as f64) as i64).min(self.largest / (times + 1))
    }

    fn mistake(&self, price: f64) -> i64 {
        self.whole(price, self.table.all_errors)
    }

    /// The price of a mistake that gives the best bound, if all other prices stay. That is where
    /// the cheapest groups make just as many mistakes as are left. Each group of the core comes
    /// with its other costs and its mistakes.
    fn price_mistakes(
        &self,
        price: f64,
        groups: &[(f64, f64)],
        left: i64,
        question: &Question,
    ) -> i64 {
        let target = question.target;
        let too_low = |price: f64| {
            let mistake = self.mistake(price);
            let small = (self.table.small).steps(self.outsider(question), mistake);
            let small = small.iter().map(|step| (step.cost as f64, step.errors));
            let core = groups.iter().map(|g| (g.0 + g.1 * mistake as f64, g.1));
            let mut all: Vec<(f64, f64)> = small.chain(core).collect();
            if (1..all.len()).contains(&target) {
                all.select_nth_unstable_by(target - 1, |a, b| a.0.total_cmp(&b.0));
            }
            let made: f64 = all.iter().take(target).map(|group| group.1).sum();
            made > left as f64
        };
        let highest = self.table.never as f64;
        let (mut low, mut high) = (0.0, price);
        while high < highest && too_low(high) {
            low = high;
            high *= 2.0;
        }
        for _ in 0..4 {
            let middle = 0.5 * (low + high);
            if too_low(middle) {
                low = middle;
            } else {
                high = middle;
            }
        }
        self.mistake(0.5 * (low + high))
    }

    /// The fewest outsiders for each number of groups, from a bound within `budget` in which no
    /// bundle was limited to fewer groups than need it.
    pub fn fewest<'b>(&self, bound: &'b Bound, budget: i64) -> impl Iterator<Item = i64> + 'b {
        let unit = self.unit;
        let sums = bound.sums.iter();
        sums.map(move |sum| budget - (bound.limit - sum).div_euclid(unit))
    }
}

/// What the prices of a node prove.
pub(crate) struct Bound {
    part: Part,
    /// What each open bundle costs.
    own: Vec<i64>,
    /// What one group takes over from the bundle, for each link.
    share: Vec<i64>,
    /// What one group of each block takes over from all its bundles.
    total: Vec<i64>,
    /// Every group that can be completed, cheapest first, with its block. Groups of the small
    /// parts have none.
    groups: Vec<(i64, Option<usize>)>,
    /// What the cheapest 0, 1, 2, ... groups cost.
    sums: Vec<i64>,
    /// What a rule within the limits costs at most.
    limit: i64,
}

/// What trying every open bundle showed.
pub(crate) struct Tried {
    /// Whether a bundle was decided, or can serve clearly fewer groups than before.
    pub progress: bool,
    /// The bundles still open, and how much of the gap closes at least without and with each.
    pub open: Vec<(usize, [f64; 2])>,
}

impl Bound {
    /// Shares what each bundle costs among the groups, and adds up the cheapest ones.
    fn new(part: Part, fractions: &[f64], own: Vec<i64>, limit: i64, small: &[Step]) -> Self {
        let share: Vec<i64> = (part.needs.iter().zip(fractions))
            .map(|(&j, fraction)| (own[j] as f64 * fraction * SAFE) as i64)
            .collect();
        let total: Vec<i64> = (0..part.blocks.len())
            .map(|i| share[part.links_of(i)].iter().sum())
            .collect();
        let mut groups: Vec<(i64, Option<usize>)> = small.iter().map(|s| (s.cost, None)).collect();
        for (i, &total) in total.iter().enumerate() {
            groups.extend((0..part.weight[i] as usize).map(|_| (total, Some(i))));
        }
        groups.sort_unstable();
        let mut sums = vec![0];
        for (at, group) in groups.iter().enumerate() {
            sums.push(sums[at] + group.0);
        }
        Self {
            part,
            own,
            share,
            total,
            groups,
            sums,
            limit,
        }
    }

    /// How far the bound is from closing the node.
    pub fn gap(&self, target: usize) -> i64 {
        self.limit - self.sums[target]
    }

    /// The blocks that can still be completed.
    pub fn blocks(&self) -> &[usize] {
        &self.part.blocks
    }

    /// Bounds the cost with and without each open bundle, and decides those for which only one is
    /// within the limits. None if neither is.
    pub fn try_bundles(&self, node: &mut Node, target: usize, meter: &mut Meter) -> Option<Tried> {
        let part = &self.part;
        let mut place = vec![0; part.blocks.len()];
        for (at, group) in self.groups.iter().enumerate().rev() {
            if let Some(block) = group.1 {
                place[block] = at;
            }
        }
        let mut served = vec![Vec::new(); part.bundles.len()];
        for i in 0..part.blocks.len() {
            for k in part.links_of(i) {
                served[part.needs[k]].push((i, k));
            }
        }
        let gap = self.gap(target);
        let mut progress = false;
        let mut open = Vec::new();
        for (j, served) in served.iter().enumerate() {
            // The groups that need this bundle: where they are in the list, and what they cost
            // besides this bundle.
            let mut own = Vec::new();
            let mut rest = Vec::new();
            for &(i, k) in served {
                for copy in 0..part.weight[i] as usize {
                    own.push((place[i] + copy, self.total[i]));
                    rest.push(self.total[i] - self.share[k]);
                }
            }
            own.sort_unstable();
            rest.sort_unstable();
            meter.spend(8 * (own.len() + 1));
            let mut others = Others {
                sums: &self.sums,
                left_out: &own,
                passed: 0,
                passed_sum: 0,
            };
            let without = others.cheapest(target).unwrap_or(i64::MAX);
            let mut with = i64::MAX;
            let mut most = 0;
            let mut cost = self.own[j];
            for (served, more) in (1..=target.min(node.most[part.bundles[j]])).zip(rest) {
                cost += more;
                if let Some(others) = others.cheapest(target - served) {
                    with = with.min(cost + others);
                    if cost + others <= self.limit {
                        most = served;
                    }
                }
            }

            let n = part.bundles[j];
            node.picks[n] = match (without <= self.limit, most > 0) {
                (false, false) => return None,
                (false, true) => Pick::Used,
                (true, false) => Pick::Unused,
                (true, true) => {
                    let gain = |cost: i64| {
                        let gain = cost.saturating_sub(self.sums[target]).clamp(0, gap);
                        gain as f64 / gap.max(1) as f64
                    };
                    open.push((n, [gain(without), gain(with)]));
                    Pick::Open
                }
            };
            progress |= node.picks[n] != Pick::Open || (most as f64) < 0.95 * part.most[j];
            node.most[n] = most.max(1);
        }
        Some(Tried { progress, open })
    }
}

/// Adds up the cheapest groups that do not need one bundle.
struct Others<'a> {
    sums: &'a [i64],
    /// Places and costs of the groups that do need it.
    left_out: &'a [(usize, i64)],
    passed: usize,
    passed_sum: i64,
}

impl Others<'_> {
    /// None if there are not so many. Fast if each call asks for a few less than the last one.
    fn cheapest(&mut self, count: usize) -> Option<i64> {
        if count + self.left_out.len() >= self.sums.len() {
            return None;
        }
        let place = |i: usize| self.left_out[i].0;
        while self.passed < self.left_out.len() && place(self.passed) < count + self.passed {
            self.passed_sum += self.left_out[self.passed].1;
            self.passed += 1;
        }
        while self.passed > 0 && place(self.passed - 1) >= count + self.passed - 1 {
            self.passed -= 1;
            self.passed_sum -= self.left_out[self.passed].1;
        }
        Some(self.sums[count + self.passed] - self.passed_sum)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use proptest::prelude::*;

    use super::{Others, Relaxation};
    use crate::limits::{Limits, Meter};
    use crate::reduce::Reduced;
    use crate::table::{FrontierTable, Model};

    /// The largest table that is accepted: every group and every outsider needs one key.
    #[test]
    fn prices_can_be_added_up_in_the_largest_table() {
        const MOST: i64 = 10_000_000;
        let row = ("k".to_string(), "A".to_string());
        let table = FrontierTable::new(
            BTreeMap::from([("g".to_string(), vec![row])]),
            BTreeSet::new(),
            BTreeMap::from([("o".to_string(), Some("k".to_string()))]),
        )
        .unwrap();
        // Without work the table is not solved here, but left to the search.
        let no_work = Limits {
            work: 0,
            ..Limits::default()
        };
        let mut table = Reduced::new(&Model::new(&table, 0), 0, &mut Meter::start(no_work));
        table.blocks[0].weight = MOST;
        table.bundles[0].outsiders = MOST;
        table.never = MOST + 1;
        let relaxation = Relaxation::new(&table);
        for times in [0, 1, MOST] {
            // Outsiders, mistakes and labels are at most paid by every group.
            let label = relaxation.whole(f64::MAX, times) * times.max(1);
            let outsiders = relaxation.unit * table.never;
            let all = (label + label + outsiders).checked_mul(MOST);
            assert!(all.is_some(), "{label} {outsiders}");
        }
    }

    proptest! {
        #[test]
        fn others_adds_up_the_cheapest_groups_left(
            groups in prop::collection::vec((0i64..20, any::<bool>()), 0..12)
        ) {
            let mut groups = groups;
            groups.sort_unstable();
            let mut sums = vec![0];
            sums.extend(groups.iter().scan(0, |sum, group| {
                *sum += group.0;
                Some(*sum)
            }));
            let places = groups.iter().enumerate().filter(|(_, group)| group.1);
            let left_out: Vec<_> = places.map(|(place, group)| (place, group.0)).collect();
            let kept: Vec<i64> = groups.iter().filter(|group| !group.1).map(|group| group.0).collect();
            let mut others = Others { sums: &sums, left_out: &left_out, passed: 0, passed_sum: 0 };
            for count in (0..=groups.len()).rev() {
                let expected = kept.get(..count).map(|cheapest| cheapest.iter().sum());
                prop_assert_eq!(others.cheapest(count), expected);
            }
        }
    }
}
