//! Finds good prices for a bound, by solving a linear program roughly.
//!
//! In the linear program, blocks and bundles may be used in part. No block may be more complete
//! than a bundle it needs is used, and no bundle may serve more groups than it can. Every such
//! rule has a price for breaking it. A primal-dual method raises the prices of the rules that the
//! current amounts break, and moves the amounts away from high prices. That a key gets only one
//! label is left out, because a price for it did not make the search faster.

use std::ops::Range;

use crate::reduce::{Reduced, Step};
use crate::relax::{Left, Node, Pick};

/// Rounds of the method between two looks at the bound.
pub(crate) const ROUNDS: usize = 15;
/// How fast prices move compared with amounts, and how much of a price step follows the cost of
/// its own bundle. Both were chosen by timing tables of many shapes.
const PACE: f64 = 3.0;
const OWN_COST: f64 = 0.7;

/// Where the method stands: how much of each block and bundle is used, and the prices.
#[derive(Clone)]
pub(crate) struct Point {
    pub blocks: Vec<f64>,
    bundles: Vec<f64>,
    /// For each bundle that a block needs: the price of using more of the block than of the bundle.
    links: Vec<f64>,
    /// For each bundle: the price of serving more groups than it can.
    spread: Vec<f64>,
    /// The price of a missing group, and of a mistake.
    group: f64,
    pub error: f64,
}

impl Point {
    pub fn zero(blocks: usize, bundles: usize, links: usize) -> Self {
        Self {
            blocks: vec![0.0; blocks],
            bundles: vec![0.0; bundles],
            links: vec![0.0; links],
            spread: vec![0.0; bundles],
            group: 0.0,
            error: 0.0,
        }
    }

    fn add(&mut self, other: &Self) {
        let add = |to: &mut [f64], from: &[f64]| to.iter_mut().zip(from).for_each(|(a, b)| *a += b);
        add(&mut self.blocks, &other.blocks);
        add(&mut self.bundles, &other.bundles);
        add(&mut self.links, &other.links);
        add(&mut self.spread, &other.spread);
        self.group += other.group;
        self.error += other.error;
    }
}

/// The blocks that can still be completed, and the open bundles they need.
pub(crate) struct Part {
    pub blocks: Vec<usize>,
    pub weight: Vec<f64>,
    /// Where the links of each block start, and where the last ones end.
    first: Vec<usize>,
    /// For each link its bundle, as a place in `bundles`, and its place among all links.
    pub needs: Vec<usize>,
    pub links: Vec<usize>,
    pub bundles: Vec<usize>,
    pub outsiders: Vec<f64>,
    pub errors: Vec<f64>,
    pub most: Vec<f64>,
}

impl Part {
    pub fn new(table: &Reduced, node: &Node, left: &Left, outsiders_count: bool) -> Self {
        let mut part = Self {
            blocks: Vec::new(),
            weight: Vec::new(),
            first: vec![0],
            needs: Vec::new(),
            links: Vec::new(),
            bundles: Vec::new(),
            outsiders: Vec::new(),
            errors: Vec::new(),
            most: Vec::new(),
        };
        let mut place = vec![None; table.bundles.len()];
        let mut link = 0;
        for (b, block) in table.blocks.iter().enumerate() {
            let links = link..link + block.needs.len();
            link = links.end;
            let open = || block.needs.iter().filter(|&&n| node.picks[n] == Pick::Open);
            let outsiders = open().map(|&n| table.bundles[n].outsiders).sum();
            let errors = open().map(|&n| table.bundles[n].errors).sum();
            let lost = block.needs.iter().any(|&n| node.picks[n] == Pick::Unused);
            if lost || !left.fits(outsiders, errors) {
                continue;
            }
            for (link, &n) in links.zip(&block.needs) {
                if node.picks[n] != Pick::Open {
                    continue;
                }
                part.needs.push(*place[n].get_or_insert_with(|| {
                    let bundle = &table.bundles[n];
                    let cost = if outsiders_count { bundle.outsiders } else { 0 };
                    part.bundles.push(n);
                    part.outsiders.push(cost as f64);
                    part.errors.push(bundle.errors as f64);
                    part.most.push(node.most[n] as f64);
                    part.bundles.len() - 1
                }));
                part.links.push(link);
            }
            part.first.push(part.needs.len());
            part.blocks.push(b);
            part.weight.push(block.weight as f64);
        }
        part
    }

    pub fn links_of(&self, block: usize) -> Range<usize> {
        self.first[block]..self.first[block + 1]
    }

    /// For each link, the part of the bundle's cost that one group of the block takes over. A
    /// bundle never gives away more than all of it, whichever groups it serves.
    pub fn fractions(&self, point: &Point) -> Vec<f64> {
        let mut load: Vec<f64> = self.bundles.iter().map(|&n| point.spread[n]).collect();
        for (&j, &link) in self.needs.iter().zip(&self.links) {
            load[j] += point.links[link];
        }
        let mut fractions = vec![0.0; self.links.len()];
        for i in 0..self.blocks.len() {
            for k in self.links_of(i) {
                let j = self.needs[k];
                if load[j] > 1e-9 {
                    let same = point.spread[self.bundles[j]] / self.most[j];
                    let own = point.links[self.links[k]] / self.weight[i];
                    fractions[k] = (same + own) / load[j];
                }
            }
        }
        fractions
    }

    /// Moves the point toward the best one, and leaves the average of all rounds. The groups of
    /// the small parts come cheapest first, and an outsider costs `unit` there.
    pub fn improve(
        &self,
        whole: &mut Point,
        target: usize,
        errors_left: i64,
        small: &[Step],
        unit: i64,
    ) {
        let (blocks, bundles) = (self.blocks.len(), self.bundles.len());
        let pick = |from: &[f64], places: &[usize]| places.iter().map(|&i| from[i]).collect();
        let mut now = Point {
            blocks: pick(&whole.blocks, &self.blocks),
            bundles: pick(&whole.bundles, &self.bundles),
            links: pick(&whole.links, &self.links),
            spread: pick(&whole.spread, &self.bundles),
            ..*whole
        };

        // Mistakes that come with the first groups of the small parts.
        let mut small_errors = vec![0.0];
        for (i, step) in small.iter().enumerate() {
            small_errors.push(small_errors[i] + step.errors);
        }
        let all_errors = self.errors.iter().sum::<f64>() + small_errors[small.len()];
        let allowed = errors_left as f64;
        let outsiders_matter = self.outsiders.iter().any(|&o| o > 0.0);
        let errors_matter = all_errors > allowed;
        now.error = match (errors_matter, outsiders_matter) {
            (false, _) => 0.0,
            (true, false) => 1.0,
            (true, true) => now.error,
        };

        // The size of each step follows from the rows and columns of the linear program.
        let target = target as f64;
        let all_groups = self.weight.iter().sum::<f64>() + small.len() as f64;
        let mut groups = vec![0.0; bundles];
        let mut users = vec![0.0; bundles];
        for i in 0..blocks {
            for &j in &self.needs[self.links_of(i)] {
                groups[j] += self.weight[i];
                users[j] += 1.0;
            }
        }
        let cost = |j: usize| self.outsiders[j] + self.errors[j] * now.error;
        let mean = ((0..bundles).map(cost).sum::<f64>() / bundles as f64).max(0.1);
        let pace = PACE * mean * (all_groups / target).max(1.0);
        let own_pace: Vec<f64> = (0..bundles)
            .map(|j| pace * (1.0 - OWN_COST + OWN_COST * cost(j) / mean))
            .collect();
        let error_scale = allowed.max(1.0);
        let block_step: Vec<f64> = (0..blocks)
            .map(|i| {
                let needs = self.needs[self.links_of(i)].iter();
                let rows = needs.map(|&j| own_pace[j] * (1.0 + self.weight[i] / self.most[j]));
                1.0 / (rows.sum::<f64>() + pace * self.weight[i] / target)
            })
            .collect();
        let bundle_step: Vec<f64> = (0..bundles)
            .map(|j| 1.0 / (own_pace[j] * (users[j] + 1.0) + pace * self.errors[j] / error_scale))
            .collect();
        let spread_step: Vec<f64> = (0..bundles)
            .map(|j| own_pace[j] / (groups[j] / self.most[j] + 1.0))
            .collect();
        let group_step = pace / (all_groups * target);
        let error_step = pace / (all_errors * error_scale);

        let mut sum = Point::zero(blocks, bundles, self.links.len());
        let mut pull = vec![0.0; bundles];
        let mut same = vec![0.0; bundles];
        // Each amount plus its last change, which keeps amounts and prices from circling.
        let mut block_ahead = vec![0.0; blocks];
        let mut bundle_ahead = vec![0.0; bundles];
        let mut served = vec![0.0; bundles];
        for _ in 0..ROUNDS {
            for j in 0..bundles {
                pull[j] = self.outsiders[j] + self.errors[j] * now.error - now.spread[j];
                same[j] = now.spread[j] / self.most[j];
            }
            for i in 0..blocks {
                let (mut own, mut all) = (0.0, -now.group);
                let links = self.links_of(i);
                for (&j, price) in self.needs[links.clone()].iter().zip(&now.links[links]) {
                    own += price;
                    all += same[j];
                    pull[j] -= price;
                }
                let last = now.blocks[i];
                let next = last - block_step[i] * (own + self.weight[i] * all);
                now.blocks[i] = next.clamp(0.0, 1.0);
                block_ahead[i] = 2.0 * now.blocks[i] - last;
            }
            for j in 0..bundles {
                let last = now.bundles[j];
                now.bundles[j] = (last - bundle_step[j] * pull[j]).clamp(0.0, 1.0);
                bundle_ahead[j] = 2.0 * now.bundles[j] - last;
            }

            let price = (now.group * unit as f64) as i64;
            let from_small = small.partition_point(|step| step.cost <= price);
            let mut completed = from_small as f64;
            served.fill(0.0);
            for (i, &ahead) in block_ahead.iter().enumerate() {
                let here = self.weight[i] * ahead;
                completed += here;
                let links = self.links_of(i);
                for (&j, price) in self.needs[links.clone()].iter().zip(&mut now.links[links]) {
                    served[j] += here;
                    *price = (*price + 0.5 * own_pace[j] * (ahead - bundle_ahead[j])).max(0.0);
                }
            }
            let mut made = small_errors[from_small];
            for j in 0..bundles {
                let over = served[j] / self.most[j] - bundle_ahead[j];
                now.spread[j] = (now.spread[j] + spread_step[j] * over).max(0.0);
                made += self.errors[j] * bundle_ahead[j];
            }
            now.group = (now.group + group_step * (target - completed)).max(0.0);
            if errors_matter && outsiders_matter {
                now.error = (now.error + error_step * (made - allowed)).max(0.0);
            }
            sum.add(&now);
        }

        let mean = |sum: f64| sum / ROUNDS as f64;
        let put = |to: &mut [f64], places: &[usize], from: &[f64]| {
            (places.iter().zip(from)).for_each(|(&i, &value)| to[i] = mean(value));
        };
        put(&mut whole.blocks, &self.blocks, &sum.blocks);
        put(&mut whole.bundles, &self.bundles, &sum.bundles);
        put(&mut whole.links, &self.links, &sum.links);
        put(&mut whole.spread, &self.bundles, &sum.spread);
        whole.group = mean(sum.group);
        whole.error = mean(sum.error);
    }
}
