//! Proves the fewest outsiders for each number of groups, by branch and bound.
//!
//! The question is: use bundles so that enough groups are complete and few enough known rows are
//! wrong, and name as few outsiders as possible. Put a price on each group that is missing, on
//! each mistake, and on giving a key two labels, and only prices are left to weigh against each
//! other. The best answer to that easier question is a smallest cut, and it can never cost more
//! than the real answer. Better prices give better bounds; what remains open is split in two, with
//! some bundle used or not.
//!
//! Prices and bounds are whole numbers (in units of 1 / `SCALE` outsider), so a bound is a proof
//! and not a rounded guess.

use std::rc::Rc;

use crate::flow::{Flow, Network};
use crate::limits::Meter;
use crate::reduce::{Bundle, Reduced};

const SCALE: i64 = 1 << 12;
/// Price changes to try at the start of a search, at each later step, and to compare branches.
const FIRST_ROUNDS: usize = 200;
const ROUNDS: usize = 30;
const TRIAL_ROUNDS: usize = 4;
/// Bundles compared before one is chosen to branch on.
const TRIALS: usize = 6;

/// Places in a list of prices. The prices for rival labels follow.
const GROUP: usize = 0;
const ERROR: usize = 1;
const RIVALS: usize = 2;

/// What was proved, for each number of groups.
pub(crate) struct Proof {
    pub at_least: Vec<i64>,
    /// `never` if no way to complete that many groups is known.
    pub at_most: Vec<i64>,
    /// The bundles behind `at_most`.
    pub rules: Vec<Rc<Vec<bool>>>,
    pub steps: usize,
}

impl Proof {
    pub fn is_open(&self, target: usize) -> bool {
        self.at_least[target] < self.at_most[target]
    }
}

/// Proves as much of the curve as the meter allows, starting with `first`.
pub(crate) fn prove_curve(table: &Reduced, first: Option<usize>, meter: &mut Meter) -> Proof {
    let mut search = Search::new(table, meter);
    let top = table.groups();
    if let Some(target) = first.filter(|&t| t <= top) {
        search.settle(target, None, search.meter.left() / 2);
    }
    // Every target gets an equal share, so that a hard one does not starve the others. What the
    // easy ones leave over goes to those still open.
    let mut last_share = 0;
    loop {
        let open: Vec<usize> = (0..=top).filter(|&t| search.proof.is_open(t)).collect();
        let share = search.meter.left() / (open.len() as u64).max(1);
        if open.is_empty() || share < 2 * last_share || share == 0 {
            return search.proof;
        }
        for target in open {
            if search.proof.is_open(target) {
                search.settle(target, None, share);
            }
        }
        last_share = share;
    }
}

/// The proved bounds for a single number of groups.
pub(crate) fn bounds_at(table: &Reduced, target: usize, meter: &mut Meter) -> (i64, i64) {
    if target > table.groups() {
        return (table.never, table.never);
    }
    let mut search = Search::new(table, meter);
    search.settle(target, None, search.meter.left());
    (search.proof.at_least[target], search.proof.at_most[target])
}

/// Whether `target` groups can be completed with at most `budget` outsiders. None if unproved.
pub(crate) fn within_budget(
    table: &Reduced,
    target: usize,
    budget: usize,
    meter: &mut Meter,
) -> Option<bool> {
    if target > table.groups() {
        return Some(false);
    }
    let budget = i64::try_from(budget).unwrap_or(i64::MAX);
    let mut search = Search::new(table, meter);
    search.settle(target, Some(budget), search.meter.left());
    let (at_least, at_most) = (search.proof.at_least[target], search.proof.at_most[target]);
    if at_most <= budget && at_most < table.never {
        Some(true)
    } else if at_least > budget || at_least == table.never {
        Some(false)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    Open,
    Used,
    Unused,
}

/// Part of the search: some bundles are decided, and the prices that were best so far.
#[derive(Clone)]
struct Node {
    picks: Vec<Pick>,
    prices: Vec<i64>,
    /// How often recent answers used each bundle. Those near one half are the hard ones.
    lean: Vec<f64>,
    /// No answer below this node names fewer outsiders.
    at_least: i64,
}

/// The easier question at some prices.
struct Priced {
    flow: Flow,
    /// The bound is the value of the flow plus this.
    rest: i64,
    small_groups: i64,
    small_errors: i64,
}

impl Priced {
    fn bound(&self) -> i64 {
        self.flow.value + self.rest
    }
}

/// How the choice of a bundle to branch on went.
enum Next {
    /// Nothing better is left below this node.
    Closed,
    /// Some bundle was decided for good, so look at the node again.
    Again,
    Branch {
        bundle: usize,
        first: Pick,
    },
}

struct Search<'a, 'm, 'l> {
    table: &'a Reduced,
    net: Network,
    meter: &'m mut Meter<'l>,
    proof: Proof,
    /// Groups in the core.
    core_groups: i64,
    /// Good prices from the last target, to start the next one with.
    prices: Vec<i64>,
    /// The meter reading at which the current target has used up its share.
    stop_at: u64,
}

impl<'a, 'm, 'l> Search<'a, 'm, 'l> {
    fn new(table: &'a Reduced, meter: &'m mut Meter<'l>) -> Self {
        let points = table.groups() + 1;
        let nothing = Rc::new(vec![false; table.bundles.len()]);
        let mut prices = vec![0; RIVALS + table.rival_sets];
        prices[GROUP] = SCALE;
        let mut search = Self {
            table,
            net: Network::new(&table.blocks, table.bundles.len()),
            meter,
            proof: Proof {
                at_least: vec![0; points],
                at_most: vec![table.never; points],
                rules: vec![Rc::clone(&nothing); points],
                steps: 0,
            },
            core_groups: table.blocks.iter().map(|b| b.weight).sum(),
            prices,
            stop_at: 0,
        };
        search.offer(&nothing);
        if table.bundles.is_empty() {
            // The small parts are the whole table, and they are solved.
            search.proof.at_least = search.proof.at_most.clone();
        }
        search
    }

    fn out_of_work(&self) -> bool {
        self.meter.left() == 0 || self.meter.used() >= self.stop_at
    }

    /// A node is of no use once it cannot beat this.
    fn cut(&self, target: usize, budget: Option<i64>) -> i64 {
        let best = self.proof.at_most[target];
        budget.map_or(best, |b| best.min(b.saturating_add(1)))
    }

    /// Searches until the answer for `target` is proved or `work` more steps are spent. With a
    /// budget it stops as soon as it knows on which side of the budget the answer lies.
    fn settle(&mut self, target: usize, budget: Option<i64>, work: u64) {
        self.stop_at = self.meter.used().saturating_add(work);
        let mut open = vec![Node {
            picks: vec![Pick::Open; self.table.bundles.len()],
            prices: self.prices.clone(),
            lean: vec![0.5; self.table.bundles.len()],
            at_least: self.proof.at_least[target],
        }];
        let mut first = true;
        while let Some(node) = open.pop() {
            let cut = self.cut(target, budget);
            if node.at_least >= cut {
                continue;
            }
            if self.out_of_work() {
                open.push(node);
                break;
            }
            self.expand(node, target, budget, first, &mut open);
            first = false;
        }
        let cut = self.cut(target, budget);
        let proved = open.iter().map(|n| n.at_least).fold(cut, i64::min);
        self.raise(target, proved);
    }

    /// Completing more groups never costs less.
    fn raise(&mut self, target: usize, at_least: i64) {
        for known in &mut self.proof.at_least[target..] {
            *known = (*known).max(at_least);
        }
    }

    /// Closes a node, or splits it in two.
    fn expand(
        &mut self,
        mut node: Node,
        target: usize,
        budget: Option<i64>,
        first: bool,
        open: &mut Vec<Node>,
    ) {
        self.proof.steps += 1;
        if !self.follow(&mut node.picks) {
            return;
        }
        let rounds = if first { FIRST_ROUNDS } else { ROUNDS };
        let priced = self.improve(&mut node, target, budget, rounds, first);
        if first && priced.bound() < self.table.never * SCALE {
            self.prices.clone_from(&node.prices);
        }
        self.complete(&priced, &node, target);
        if node.at_least >= self.cut(target, budget) {
            return;
        }
        if !self.decide(&priced, &mut node, target, budget) {
            return;
        }
        match self.choose(&priced, &mut node, target, budget) {
            Next::Closed => {}
            Next::Again => open.push(node),
            Next::Branch { bundle, first } => {
                let other = if first == Pick::Used {
                    Pick::Unused
                } else {
                    Pick::Used
                };
                let mut later = node.clone();
                later.picks[bundle] = other;
                node.picks[bundle] = first;
                open.push(later);
                open.push(node);
            }
        }
    }

    /// Rules out bundles that no longer fit. False if what is already used does not fit.
    fn follow(&self, picks: &mut [Pick]) -> bool {
        let bundles = &self.table.bundles;
        let mut left = self.table.max_errors;
        let mut answers = vec![0; self.table.rival_sets];
        for (bundle, _) in with(bundles, picks, Pick::Used) {
            left -= bundle.errors;
            if let Some(set) = bundle.rivals {
                answers[set] += 1;
            }
        }
        for (bundle, pick) in bundles.iter().zip(picks) {
            let answered = bundle.rivals.is_some_and(|set| answers[set] > 0);
            if *pick == Pick::Open && (answered || bundle.errors > left) {
                *pick = Pick::Unused;
            }
        }
        left >= 0 && answers.iter().all(|&n| n < 2)
    }

    /// Keys with several labels still open. Only those need a price.
    fn contested(&self, picks: &[Pick]) -> Vec<bool> {
        let mut open = vec![0; self.table.rival_sets];
        for (bundle, _) in with(&self.table.bundles, picks, Pick::Open) {
            if let Some(set) = bundle.rivals {
                open[set] += 1;
            }
        }
        open.into_iter().map(|n| n > 1).collect()
    }

    /// Solves the easier question at the given prices.
    fn price(&mut self, picks: &[Pick], prices: &[i64], target: usize) -> Priced {
        let table = self.table;
        let contested = self.contested(picks);
        let costs = table.bundles.iter().zip(picks).map(|(bundle, pick)| {
            let rival = match bundle.rivals {
                Some(set) if contested[set] && *pick == Pick::Open => prices[RIVALS + set],
                _ => 0,
            };
            bundle.outsiders * SCALE + bundle.errors * prices[ERROR] + rival
        });
        let costs: Vec<i64> = costs.collect();
        let made: i64 = with(&table.bundles, picks, Pick::Used)
            .map(|(b, _)| b.errors)
            .sum();
        let errors_left = table.max_errors - made;
        let lost = table.blocks.iter().map(|block| {
            let open = block.needs.iter().filter(|&&n| picks[n] == Pick::Open);
            block.needs.iter().any(|&n| picks[n] == Pick::Unused)
                || open.map(|&n| table.bundles[n].errors).sum::<i64>() > errors_left
        });
        let mut flow = self.net.start(
            table
                .blocks
                .iter()
                .map(|b| b.weight * prices[GROUP])
                .collect(),
            costs,
            picks.iter().map(|&p| p == Pick::Used).collect(),
            lost.collect(),
        );
        for bundle in (0..picks.len()).filter(|&n| picks[n] == Pick::Unused) {
            flow.forbid(bundle);
        }
        self.fill(&mut flow);
        let (small, small_groups, small_errors) =
            table.small.priced(SCALE, prices[GROUP], prices[ERROR]);
        let rivals: i64 = (contested.iter().zip(&prices[RIVALS..]))
            .filter(|x| *x.0)
            .map(|(_, price)| price)
            .sum();
        Priced {
            flow,
            rest: small + prices[GROUP] * (target as i64 - self.core_groups)
                - prices[ERROR] * table.max_errors
                - rivals,
            small_groups,
            small_errors,
        }
    }

    fn fill(&mut self, flow: &mut Flow) {
        self.net.fill(flow);
        self.meter.spend(self.net.take_steps() + self.net.edges());
    }

    /// Moves the prices toward a higher bound (a subgradient method), and leaves the best ones in
    /// the node. Every answer seen on the way may also be a better rule.
    fn improve(
        &mut self,
        node: &mut Node,
        target: usize,
        budget: Option<i64>,
        rounds: usize,
        whole: bool,
    ) -> Priced {
        let table = self.table;
        let contested = self.contested(&node.picks);
        let ceiling = SCALE * table.never * 2;
        let mut prices = node.prices.clone();
        for (price, _) in prices[RIVALS..].iter_mut().zip(&contested).filter(|x| !x.1) {
            *price = 0;
        }
        let mut best = self.price(&node.picks, &prices, target);
        node.prices.clone_from(&prices);
        let mut push = vec![0.0; prices.len()];
        let mut speed = 1.0;
        let mut stalled = 0;
        let mut now: Option<Priced> = None;
        for _ in 0..rounds {
            let priced = now.as_ref().unwrap_or(&best);
            if whole {
                self.raise_all(priced.bound(), prices[GROUP], target);
            }
            let few = priced.flow.smallest().to_vec();
            let many = self.net.largest(&priced.flow);
            let few_groups = (self.offer(&few) + priced.small_groups) as f64;
            let many_groups = (self.offer(&many) + priced.small_groups) as f64;
            node.at_least = node.at_least.max(round_up(best.bound()));
            if node.at_least >= self.cut(target, budget) || self.out_of_work() {
                break;
            }

            // Mix the two answers so that together they complete `target` groups, if they can.
            let goal = target as f64;
            let share = if many_groups <= goal {
                0.0
            } else if few_groups >= goal {
                1.0
            } else {
                (many_groups - goal) / (many_groups - few_groups)
            };
            let mixed = |n: usize| {
                f64::from(u8::from(few[n])) * share + f64::from(u8::from(many[n])) * (1.0 - share)
            };
            let mut pull = vec![0.0; prices.len()];
            pull[GROUP] = goal - (share * few_groups + (1.0 - share) * many_groups);
            pull[ERROR] = (priced.small_errors - table.max_errors) as f64;
            for (set, _) in contested.iter().enumerate().filter(|x| *x.1) {
                pull[RIVALS + set] = -1.0;
            }
            for (n, bundle) in table.bundles.iter().enumerate() {
                node.lean[n] = node.lean[n] * 0.85 + mixed(n) * 0.15;
                pull[ERROR] += mixed(n) * bundle.errors as f64;
                if let Some(set) = bundle.rivals.filter(|&set| contested[set]) {
                    pull[RIVALS + set] += mixed(n);
                }
            }
            for ((push, pull), &price) in push.iter_mut().zip(&pull).zip(&prices) {
                *push = pull + 0.4 * *push;
                if price == 0 && *push < 0.0 {
                    *push = 0.0;
                }
            }
            let length: f64 = push.iter().map(|p| p * p).sum();
            if length < 1e-9 {
                break;
            }
            let gap = (self.proof.at_most[target] * SCALE - priced.bound()) as f64;
            let step = speed * gap.max(SCALE as f64 / 2.0) / length;
            for (price, push) in prices.iter_mut().zip(&push) {
                *price = ((*price as f64 + step * push).round() as i64).clamp(0, ceiling);
            }

            let found = self.price(&node.picks, &prices, target);
            if found.bound() > best.bound() {
                best = found;
                now = None;
                node.prices.clone_from(&prices);
                stalled = 0;
                continue;
            }
            now = Some(found);
            stalled += 1;
            if stalled == 4 {
                speed *= 0.6;
                if speed < 0.02 {
                    break;
                }
                stalled = 0;
                now = None;
                prices.clone_from(&node.prices);
                push.fill(0.0);
            }
        }
        node.at_least = node.at_least.max(round_up(best.bound()));
        best
    }

    /// One set of prices bounds every number of groups at once.
    fn raise_all(&mut self, bound: i64, group_price: i64, target: usize) {
        self.meter.spend(self.proof.at_least.len());
        for (groups, known) in self.proof.at_least.iter_mut().enumerate() {
            let here = bound + group_price * (groups as i64 - target as i64);
            *known = (*known).max(round_up(here).min(self.table.never));
        }
    }

    /// Records what a set of bundles achieves together with the small parts, if it is allowed.
    /// Returns the groups it completes in the core.
    fn offer(&mut self, used: &[bool]) -> i64 {
        let table = self.table;
        let (mut outsiders, mut errors) = (0, 0);
        let mut allowed = true;
        let mut answered = vec![false; table.rival_sets];
        for (bundle, _) in table.bundles.iter().zip(used).filter(|x| *x.1) {
            outsiders += bundle.outsiders;
            errors += bundle.errors;
            if let Some(set) = bundle.rivals {
                allowed &= !std::mem::replace(&mut answered[set], true);
            }
        }
        let blocks = table.blocks.iter();
        let met = blocks.filter(|block| block.needs.iter().all(|&n| used[n]));
        let groups: i64 = met.map(|block| block.weight).sum();
        self.meter.spend(self.net.edges());
        if !allowed || errors > table.max_errors {
            return groups;
        }
        let small = table.small.cheapest(table.max_errors - errors);
        let mut rule: Option<Rc<Vec<bool>>> = None;
        for target in 0..groups as usize + small.len() {
            let more = small[target.saturating_sub(groups as usize)];
            if more < table.never && outsiders + more < self.proof.at_most[target] {
                self.proof.at_most[target] = outsiders + more;
                let rule = rule.get_or_insert_with(|| Rc::new(used.to_vec()));
                self.proof.rules[target] = Rc::clone(rule);
            }
        }
        self.meter.spend(groups as usize + small.len());
        groups
    }

    /// Grows the smallest answer to `target` groups, taking the cheapest block each time.
    fn complete(&mut self, priced: &Priced, node: &Node, target: usize) {
        let table = self.table;
        let mut used = priced.flow.smallest().to_vec();
        let mut errors = 0;
        let mut answered = vec![false; table.rival_sets];
        for (bundle, _) in table.bundles.iter().zip(&used).filter(|x| *x.1) {
            errors += bundle.errors;
            if let Some(set) = bundle.rivals {
                if std::mem::replace(&mut answered[set], true) {
                    return;
                }
            }
        }
        while errors <= table.max_errors && self.offer(&used) < target as i64 {
            let mut best: Option<(f64, usize)> = None;
            for (b, block) in table.blocks.iter().enumerate() {
                let missing = || block.needs.iter().filter(|&&n| !used[n]);
                let fits = missing().all(|&n| {
                    let taken = table.bundles[n].rivals.is_some_and(|set| answered[set]);
                    node.picks[n] != Pick::Unused && !taken
                });
                let more: i64 = missing().map(|&n| table.bundles[n].errors).sum();
                if !fits || missing().next().is_none() || errors + more > table.max_errors {
                    continue;
                }
                let price: i64 = missing()
                    .map(|&n| table.bundles[n].outsiders * SCALE)
                    .sum::<i64>()
                    + more * node.prices[ERROR];
                let price = price as f64 / block.weight as f64;
                if best.is_none_or(|(least, _)| price < least) {
                    best = Some((price, b));
                }
            }
            self.meter.spend(self.net.edges());
            let Some((_, block)) = best else { return };
            for &n in &table.blocks[block].needs {
                if !std::mem::replace(&mut used[n], true) {
                    errors += table.bundles[n].errors;
                    if let Some(set) = table.bundles[n].rivals {
                        answered[set] = true;
                    }
                }
            }
        }
    }

    /// Decides every bundle for which the other choice is already too expensive. False if that
    /// closes the node.
    fn decide(
        &mut self,
        priced: &Priced,
        node: &mut Node,
        target: usize,
        budget: Option<i64>,
    ) -> bool {
        let many = self.net.largest(&priced.flow);
        let few = priced.flow.smallest();
        for n in 0..node.picks.len() {
            // Both choices are equally good for a bundle that only one of the answers uses.
            if node.picks[n] != Pick::Open || few[n] != many[n] {
                continue;
            }
            if self.out_of_work() {
                return true;
            }
            let mut other = priced.flow.clone();
            if many[n] {
                other.forbid(n);
            } else {
                other.force(n);
            }
            self.fill(&mut other);
            if round_up(other.value + priced.rest) >= self.cut(target, budget) {
                node.picks[n] = if many[n] { Pick::Used } else { Pick::Unused };
                if !self.follow(&mut node.picks) {
                    return false;
                }
            }
        }
        true
    }

    /// Tries both choices for the bundles that recent answers disagree on most.
    fn choose(
        &mut self,
        priced: &Priced,
        node: &mut Node,
        target: usize,
        budget: Option<i64>,
    ) -> Next {
        let unsure = |n: usize| (node.lean[n] - 0.5).abs();
        let mut open: Vec<usize> = (0..node.picks.len()).collect();
        open.retain(|&n| node.picks[n] == Pick::Open);
        if open.is_empty() {
            let used: Vec<bool> = node.picks.iter().map(|&p| p == Pick::Used).collect();
            self.offer(&used);
            return Next::Closed;
        }
        open.sort_by(|&a, &b| unsure(a).total_cmp(&unsure(b)).then(a.cmp(&b)));
        let mut best: Option<(f64, usize, Pick)> = None;
        for bundle in open.into_iter().take(TRIALS) {
            if node.picks[bundle] != Pick::Open {
                continue;
            }
            if self.out_of_work() {
                return Next::Again;
            }
            let mut gain = [None; 2];
            for (gain, pick) in gain.iter_mut().zip([Pick::Unused, Pick::Used]) {
                let mut trial = node.clone();
                trial.picks[bundle] = pick;
                if self.follow(&mut trial.picks) {
                    let found = self.improve(&mut trial, target, budget, TRIAL_ROUNDS, false);
                    if trial.at_least < self.cut(target, budget) {
                        let more = (found.bound() - priced.bound()).max(0) + SCALE / 16;
                        *gain = Some(more as f64);
                    }
                }
            }
            match gain {
                [None, None] => return Next::Closed,
                [Some(_), None] => node.picks[bundle] = Pick::Unused,
                [None, Some(_)] => {
                    node.picks[bundle] = Pick::Used;
                    if !self.follow(&mut node.picks) {
                        return Next::Closed;
                    }
                }
                [Some(without), Some(with)] => {
                    let score = without * with;
                    if best.is_none_or(|(most, ..)| score > most) {
                        let first = if with < without {
                            Pick::Used
                        } else {
                            Pick::Unused
                        };
                        best = Some((score, bundle, first));
                    }
                }
            }
        }
        match best {
            Some((_, bundle, first)) if node.picks[bundle] == Pick::Open => {
                Next::Branch { bundle, first }
            }
            _ => Next::Again,
        }
    }
}

fn with<'a>(
    bundles: &'a [Bundle],
    picks: &'a [Pick],
    pick: Pick,
) -> impl Iterator<Item = (&'a Bundle, &'a Pick)> {
    bundles.iter().zip(picks).filter(move |x| *x.1 == pick)
}

fn round_up(scaled: i64) -> i64 {
    // Rounding toward zero already rounds negative values up.
    scaled / SCALE + i64::from(scaled % SCALE > 0)
}
