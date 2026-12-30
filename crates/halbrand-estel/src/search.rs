//! Proves the fewest outsiders for each number of groups, by branch and bound.
//!
//! The search only ever asks whether some rule stays within a budget. Knowing the budget rules out
//! a lot, so this is much easier than asking for the best rule. Each budget that is proved too
//! small raises the lower end of the answer, and each rule that is found lowers the upper end,
//! until they meet.

use std::rc::Rc;

use crate::frontier::First;
use crate::limits::Meter;
use crate::reduce::Reduced;
use crate::relax::{Bound, Node, Pick, Question, Relaxation};

/// Bundles for which both choices are tried before one is chosen to branch on. The averages of
/// earlier tries say which.
const TRIALS: usize = 3;
/// A budget is clearly too small if no more than this many nodes prove it.
const EASY: usize = 8;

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
pub(crate) fn prove_curve(table: &Reduced, first: Option<First>, meter: &mut Meter) -> Proof {
    let mut search = Search::new(table, meter);
    let top = table.groups();
    if let Some(First { target, budget }) = first.filter(|first| first.target <= top) {
        let rest = search.meter.left() / 2;
        if let Some(budget) = budget {
            search.decide(target, budget, rest / 2);
        }
        search.settle(target, search.meter.left().saturating_sub(rest));
    }
    // Every open target gets an equal share, so that a hard one does not starve the others. Those
    // that need more get twice as much in the next round.
    let mut share = 0;
    loop {
        let open: Vec<usize> = (0..=top).filter(|&t| search.proof.is_open(t)).collect();
        if open.is_empty() || search.meter.left() == 0 {
            let proof = search.proof;
            debug_assert!((0..=top).all(|t| proof.at_least[t] <= proof.at_most[t]));
            return proof;
        }
        share = (2 * share).max(search.meter.left() / open.len() as u64);
        for target in open {
            if search.meter.left() > 0 && search.proof.is_open(target) {
                search.settle(target, share);
            }
        }
    }
}

/// The proved bounds for a single number of groups.
pub(crate) fn bounds_at(table: &Reduced, target: usize, meter: &mut Meter) -> (i64, i64) {
    if target > table.groups() {
        return (table.never, table.never);
    }
    let mut search = Search::new(table, meter);
    search.settle(target, search.meter.left());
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
    let mut search = Search::new(table, meter);
    search.decide(target, budget, search.meter.left())
}

/// What became of a node.
enum Next {
    /// No rule below this node answers the question.
    Closed,
    Found,
    OutOfWork,
    Branch {
        bundle: usize,
        first: Pick,
    },
}

/// The average of what was seen so far, or 0.
#[derive(Clone, Copy, Default)]
struct Mean {
    sum: f64,
    count: f64,
}

impl Mean {
    fn add(&mut self, value: f64) {
        self.sum += value;
        self.count += 1.0;
    }

    fn mean(self) -> f64 {
        self.sum / self.count.max(1.0)
    }
}

struct Search<'a, 'm, 'l> {
    table: &'a Reduced,
    relaxation: Relaxation<'a>,
    meter: &'m mut Meter<'l>,
    proof: Proof,
    /// The top of the search, with good prices from the last question.
    top: Node,
    /// How much of the gap closed when each bundle was left out or used.
    past_gains: Vec<[Mean; 2]>,
    /// The meter reading at which the current target has used up its share.
    stop_at: u64,
}

impl<'a, 'm, 'l> Search<'a, 'm, 'l> {
    fn new(table: &'a Reduced, meter: &'m mut Meter<'l>) -> Self {
        let points = table.groups() + 1;
        let nothing = Rc::new(vec![false; table.bundles.len()]);
        let mut search = Self {
            table,
            relaxation: Relaxation::new(table),
            proof: Proof {
                at_least: vec![0; points],
                at_most: vec![table.never; points],
                rules: (0..points).map(|_| nothing.clone()).collect(),
                steps: 0,
            },
            top: Node::new(table),
            past_gains: vec![[Mean::default(); 2]; table.bundles.len()],
            stop_at: u64::MAX,
            meter,
        };
        search.offer(&nothing);
        if table.bundles.is_empty() {
            // The small parts are the whole table, and they are solved.
            search.proof.at_least = search.proof.at_most.clone();
        } else if table.rival_sets == 0 {
            search.offer(&vec![true; table.bundles.len()]);
        }
        search
    }

    fn out_of_work(&self) -> bool {
        self.meter.left() == 0 || self.meter.used() >= self.stop_at
    }

    /// Whether `budget` outsiders are enough. None if `work` more steps do not tell.
    fn decide(&mut self, target: usize, budget: usize, work: u64) -> Option<bool> {
        self.stop_at = self.meter.used().saturating_add(work);
        let budget = i64::try_from(budget).unwrap_or(i64::MAX);
        let question = Question {
            target,
            budget: budget.min(self.table.never - 1),
            outsiders_count: true,
        };
        let answer = self.answer(&question, usize::MAX);
        if answer == Some(false) {
            self.raise(target, question.budget + 1);
        }
        answer
    }

    /// Searches until the answer for `target` is proved or `work` more steps are spent.
    fn settle(&mut self, target: usize, work: u64) {
        let never = self.table.never;
        let end = self.meter.used().saturating_add(work);
        self.stop_at = end;
        let within = |budget| Question {
            target,
            budget,
            outsiders_count: true,
        };
        self.bound_all(&within(never - 1));
        if self.proof.at_most[target] == never {
            // Is there any rule at all, whatever it costs?
            let any_rule = Question {
                outsiders_count: false,
                ..within(never - 1)
            };
            self.stop_at = end - work / 2;
            if self.answer(&any_rule, usize::MAX) == Some(false) {
                return self.raise(target, never);
            }
        }

        // While budgets are clearly too small, take longer and longer strides.
        self.stop_at = end;
        let mut stride = 1;
        while self.proof.is_open(target) {
            let low = self.proof.at_least[target];
            let budget = (low + stride - 1).min(self.proof.at_most[target] - 1);
            let nodes = if stride > 1 { EASY } else { usize::MAX };
            let before = self.proof.steps;
            match self.answer(&within(budget), nodes) {
                Some(true) => stride = 1,
                Some(false) => {
                    self.raise(target, budget + 1);
                    let easy = self.proof.steps <= before + EASY;
                    stride = if easy { 2 * stride } else { 1 };
                }
                None if stride > 1 && !self.out_of_work() => stride /= 2,
                None => return,
            }
        }
    }

    /// Bounds every number of groups at once, without a budget to help.
    fn bound_all(&mut self, question: &Question) {
        let mut node = self.top.clone();
        let mut last = i64::MAX;
        while !self.out_of_work() {
            let Some(bound) = self.relaxation.look(&mut node, question, self.meter) else {
                return self.raise(question.target, self.table.never);
            };
            let fewest = self.relaxation.fewest(&bound, question.budget);
            for (known, fewest) in self.proof.at_least.iter_mut().zip(fewest) {
                *known = (*known).max(fewest.min(self.table.never));
            }
            self.top.point.clone_from(&node.point);
            let gap = bound.gap(question.target);
            if gap as f64 >= 0.999 * last as f64 {
                return;
            }
            last = gap;
        }
    }

    /// Completing more groups never costs less.
    fn raise(&mut self, target: usize, at_least: i64) {
        for known in &mut self.proof.at_least[target..] {
            *known = (*known).max(at_least);
        }
    }

    /// Whether some rule answers the question. None if that was not settled with the work left, or
    /// within `nodes` nodes.
    fn answer(&mut self, question: &Question, nodes: usize) -> Option<bool> {
        if self.answered(question) {
            return Some(true);
        }
        let mut open = vec![self.top.clone()];
        let mut visited = 0;
        while let Some(mut node) = open.pop() {
            if visited == nodes {
                return None;
            }
            let next = self.visit(&mut node, question);
            if visited == 0 {
                self.top.point.clone_from(&node.point);
            }
            visited += 1;
            match next {
                Next::Closed => {}
                Next::Found => return Some(true),
                Next::OutOfWork => return None,
                Next::Branch { bundle, first } => {
                    let mut later = node.clone();
                    later.picks[bundle] = if first == Pick::Used {
                        Pick::Unused
                    } else {
                        Pick::Used
                    };
                    node.picks[bundle] = first;
                    open.push(later);
                    open.push(node);
                }
            }
        }
        Some(false)
    }

    fn answered(&self, question: &Question) -> bool {
        self.proof.at_most[question.target] <= question.budget
    }

    /// Closes a node, or chooses a bundle to split it by.
    fn visit(&mut self, node: &mut Node, question: &Question) -> Next {
        self.proof.steps += 1;
        let target = question.target;
        let mut last = i64::MAX;
        loop {
            if self.out_of_work() {
                return Next::OutOfWork;
            }
            let Some(bound) = self.relaxation.look(node, question, self.meter) else {
                return Next::Closed;
            };
            self.complete(node, &bound, target);
            if self.answered(question) {
                return Next::Found;
            }
            let Some(tried) = bound.try_bundles(node, target, self.meter) else {
                return Next::Closed;
            };
            let gap = bound.gap(target);
            let moving = (gap as f64) < 0.9 * last as f64;
            last = last.min(gap);
            if tried.progress || moving {
                continue;
            }
            if let Some(next) = self.choose(node, question, gap, tried.open) {
                return next;
            }
        }
    }

    /// Looks one step ahead with the bundles that promise most. None if that decided some.
    fn choose(
        &mut self,
        node: &mut Node,
        question: &Question,
        gap: i64,
        mut open: Vec<(usize, [f64; 2])>,
    ) -> Option<Next> {
        // Every choice is worth a little, so that a bundle with one good side still counts.
        let score = |gains: [f64; 2]| (gains[0] + 0.02) * (gains[1] + 0.02);
        for (bundle, gains) in &mut open {
            for (gain, past) in gains.iter_mut().zip(&self.past_gains[*bundle]) {
                *gain = gain.max(past.mean());
            }
        }
        open.sort_by(|a, b| score(b.1).total_cmp(&score(a.1)));
        let mut decided = false;
        let mut best: Option<(f64, usize, Pick)> = None;
        for (bundle, _) in open.into_iter().take(TRIALS) {
            let mut gain = |pick: Pick| {
                let mut trial = node.clone();
                trial.picks[bundle] = pick;
                let bound = self.relaxation.look(&mut trial, question, self.meter)?;
                let gain = (gap - bound.gap(question.target)).max(0);
                Some(gain as f64 / gap.max(1) as f64)
            };
            let gains = [gain(Pick::Unused), gain(Pick::Used)];
            for (past, gain) in self.past_gains[bundle].iter_mut().zip(gains) {
                past.add(gain.unwrap_or(1.0));
            }
            match gains {
                [None, None] => return Some(Next::Closed),
                [Some(_), None] => node.picks[bundle] = Pick::Unused,
                [None, Some(_)] => node.picks[bundle] = Pick::Used,
                [Some(without), Some(with)] => {
                    let score = score([without, with]);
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
            decided |= node.picks[bundle] != Pick::Open;
        }
        match best {
            _ if decided => None,
            Some((_, bundle, first)) => Some(Next::Branch { bundle, first }),
            // Nothing is open, and what is used was already offered as a rule.
            None => Some(Next::Closed),
        }
    }

    /// Completes blocks in the order in which the point uses them, and offers the result.
    fn complete(&mut self, node: &Node, bound: &Bound, target: usize) {
        let table = self.table;
        let mut order = bound.blocks().to_vec();
        let share = |b: usize| node.point.blocks[b];
        order.sort_by(|&a, &b| share(b).total_cmp(&share(a)));
        let mut used: Vec<bool> = node.picks.iter().map(|&p| p == Pick::Used).collect();
        let mut errors_left = table.max_errors;
        let mut answered = vec![false; table.rival_sets];
        for (bundle, _) in table.bundles.iter().zip(&used).filter(|x| *x.1) {
            errors_left -= bundle.errors;
            if let Some(set) = bundle.rivals {
                answered[set] = true;
            }
        }
        let mut groups = 0;
        for b in order {
            let small = table.small.cheapest(errors_left);
            if groups + small.partition_point(|&cost| cost < table.never) > target {
                break;
            }
            let block = &table.blocks[b];
            let missing = || block.needs.iter().filter(|&&n| !used[n]);
            let errors: i64 = missing().map(|&n| table.bundles[n].errors).sum();
            let taken = |n: &usize| table.bundles[*n].rivals.is_some_and(|set| answered[set]);
            if errors > errors_left || missing().any(taken) {
                continue;
            }
            errors_left -= errors;
            groups += block.weight as usize;
            for &n in &block.needs {
                used[n] = true;
                if let Some(set) = table.bundles[n].rivals {
                    answered[set] = true;
                }
            }
        }
        self.offer(&used);
    }

    /// Records what a set of bundles achieves together with the small parts, if it is allowed.
    fn offer(&mut self, used: &[bool]) {
        let table = self.table;
        let bundles = || table.bundles.iter().zip(used).filter(|x| *x.1).map(|x| x.0);
        let outsiders: i64 = bundles().map(|b| b.outsiders).sum();
        let errors: i64 = bundles().map(|b| b.errors).sum();
        self.meter.spend(table.links() + table.groups());
        if errors > table.max_errors {
            return;
        }
        let met = (table.blocks.iter()).filter(|block| block.needs.iter().all(|&n| used[n]));
        let groups = met.map(|block| block.weight).sum::<i64>() as usize;
        let small = table.small.cheapest(table.max_errors - errors);
        let rule = Rc::new(used.to_vec());
        for target in 0..groups + small.len() {
            let more = small[target.saturating_sub(groups)];
            if more < table.never && outsiders + more < self.proof.at_most[target] {
                self.proof.at_most[target] = outsiders + more;
                self.proof.rules[target] = Rc::clone(&rule);
            }
        }
    }
}
