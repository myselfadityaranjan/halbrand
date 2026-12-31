//! How likely luck makes a field go with the agents as closely as it does.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use halbrand_math::{Rng, TIE};

/// How many runs get another agent, over all shuffles for one field. In a small study only a few
/// results are possible, and more shuffles tell them apart.
const RUNS_TO_SHUFFLE: usize = 1_000_000;
/// How many shuffles at least are as good as the real agents, for a field at the limit.
const AS_GOOD_AT_THE_LIMIT: f64 = 5.0;

/// Swaps the agents of each task at random. If a field has nothing to do with the agents, it goes
/// with the swapped ones as closely as with the real ones.
///
/// All runs of an agent in a task move together, because they can share a value for another reason,
/// such as the day. The same holds for a group of related tasks.
pub(crate) struct Swaps {
    /// The agent of each part. A part is all runs of one agent in one group.
    agents: Vec<usize>,
    /// The part that each run belongs to.
    part_of: Vec<usize>,
    /// The parts that can swap agents: those of one group. Groups that only one agent ran swap
    /// with each other.
    together: Vec<Range<usize>>,
    classes: usize,
}

impl Swaps {
    /// Takes the group and the agent of each run. Agents are numbers below `classes`.
    pub fn new(groups: &[&str], agents: &[usize], classes: usize) -> Self {
        let runs = groups.iter().copied().zip(agents.iter().copied());
        let parts: BTreeSet<(&str, usize)> = runs.clone().collect();
        let mut agents_in: BTreeMap<&str, usize> = BTreeMap::new();
        for (group, _) in &parts {
            *agents_in.entry(group).or_default() += 1;
        }
        let shared = |part: &(&'_ str, usize)| agents_in[part.0] > 1;
        let (mut parts, alone): (Vec<_>, Vec<_>) = parts.into_iter().partition(shared);
        parts.extend(alone);

        let mut end = 0;
        let together = parts.chunk_by(|a, b| a.0 == b.0 || !shared(a) && !shared(b));
        let together = together.map(|parts| {
            end += parts.len();
            end - parts.len()..end
        });
        let place: BTreeMap<_, usize> = parts.iter().copied().zip(0..).collect();
        Self {
            together: together.collect(),
            agents: parts.iter().map(|(_, agent)| *agent).collect(),
            part_of: runs.map(|run| place[&run]).collect(),
            classes,
        }
    }

    /// Whether a swap can change what the values say. It cannot for a harness in which every agent
    /// ran every task.
    pub fn matter_to<T: Ord>(&self, values: &[T]) -> bool {
        let mut in_part = vec![Vec::new(); self.agents.len()];
        for (value, part) in values.iter().zip(&self.part_of) {
            in_part[*part].push(value);
        }
        for values in &mut in_part {
            values.sort();
        }
        let mut together = self.together.iter().map(|parts| &in_part[parts.clone()]);
        together.any(|parts| parts.iter().any(|values| *values != parts[0]))
    }

    /// The share of random swaps after which the values go with the agents at least as closely as
    /// they really do. It is only a rough number if it is clearly above `limit`.
    pub fn luck<T: Ord>(&self, values: &[T], limit: f64) -> f64 {
        let mut parts_with: BTreeMap<&T, Vec<usize>> = BTreeMap::new();
        for (value, part) in values.iter().zip(&self.part_of) {
            parts_with.entry(value).or_default().push(*part);
        }
        let parts_with = Vec::from_iter(parts_with.into_values());
        let real = self.closeness(&parts_with, &self.agents);

        let fewest = (AS_GOOD_AT_THE_LIMIT / limit) as usize;
        let shuffles = fewest.max(RUNS_TO_SHUFFLE / values.len().max(1));
        let mut agents = self.agents.clone();
        let mut rng = Rng::new(0, 0);
        let mut as_good = 0;
        for shuffle in 1..=shuffles {
            for parts in &self.together {
                rng.shuffle(&mut agents[parts.clone()]);
            }
            as_good += usize::from(self.closeness(&parts_with, &agents) >= real - TIE);
            if as_good as f64 > limit * shuffles as f64 {
                return as_good as f64 / shuffle as f64;
            }
        }
        // The real agents are one of the ways to swap them.
        (as_good + 1) as f64 / (shuffles + 1) as f64
    }

    /// How closely values and agents go together, as in Pearson's chi-squared test. It is largest
    /// if each value belongs to one agent, or if each agent has only one value.
    fn closeness(&self, parts_with: &[Vec<usize>], agents: &[usize]) -> f64 {
        let count = |parts: &[usize]| {
            let mut runs = vec![0.0; self.classes];
            for part in parts {
                runs[agents[*part]] += 1.0;
            }
            runs
        };
        let all = count(&self.part_of);
        let of_value = |parts: &Vec<usize>| {
            let runs = count(parts);
            let shares = runs.iter().zip(&all).map(|(n, all)| n * n / all);
            shares.sum::<f64>() / parts.len() as f64
        };
        parts_with.iter().map(of_value).sum()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// Pearson's chi-squared statistic, from the expected number of runs in each cell.
    fn chi_squared(values: &[usize], agents: &[usize]) -> f64 {
        let count =
            |of: &dyn Fn(usize) -> bool| (0..values.len()).filter(|i| of(*i)).count() as f64;
        let mut sum = 0.0;
        for value in BTreeSet::from_iter(values) {
            for agent in BTreeSet::from_iter(agents) {
                let found = count(&|i| values[i] == *value && agents[i] == *agent);
                let rows = count(&|i| values[i] == *value) * count(&|i| agents[i] == *agent);
                let expected = rows / values.len() as f64;
                sum += (found - expected).powi(2) / expected;
            }
        }
        sum
    }

    /// Every way to give the agents of a group its parts again, for one group after the other.
    fn every_swap(groups: &[&str], agents: &[usize]) -> Vec<Vec<usize>> {
        let mut found = vec![agents.to_vec()];
        for group in BTreeSet::from_iter(groups) {
            let here = (0..groups.len()).filter(|i| groups[*i] == *group);
            let there = Vec::from_iter(here.clone().map(|i| agents[i]).collect::<BTreeSet<_>>());
            let mut next = Vec::new();
            for order in orders(&there) {
                let new = |agent| order[there.iter().position(|a| *a == agent).unwrap()];
                next.extend(found.iter().map(|agents| {
                    let mut agents = agents.clone();
                    here.clone().for_each(|i| agents[i] = new(agents[i]));
                    agents
                }));
            }
            found = next;
        }
        found
    }

    fn orders(items: &[usize]) -> Vec<Vec<usize>> {
        let Some((first, rest)) = items.split_first() else {
            return vec![vec![]];
        };
        let mut all = Vec::new();
        for order in orders(rest) {
            for place in 0..=order.len() {
                let mut order = order.clone();
                order.insert(place, *first);
                all.push(order);
            }
        }
        all
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(40))]

        /// Three agents ran each of three groups, some of them more than once.
        #[test]
        fn luck_agrees_with_trying_every_swap(
            values in prop::collection::vec(0..4_usize, 18),
            more in prop::collection::vec(0..3_usize, 9),
        ) {
            let agents: Vec<usize> = (0..9).map(|i| i / 3).chain(more).collect();
            let groups: Vec<&str> = (0..18).map(|i| ["a", "b", "c"][i % 3]).collect();
            let real = chi_squared(&values, &agents);
            let all = every_swap(&groups, &agents);
            let as_good = all.iter().filter(|agents| chi_squared(&values, agents) >= real - 1e-6);
            let expected = as_good.count() as f64 / all.len() as f64;

            let swaps = Swaps::new(&groups, &agents, 3);
            // 55,555 shuffles are off by 0.002 at most in two of three cases.
            let found = swaps.luck(&values, 1.0);
            prop_assert!((found - expected).abs() < 0.012, "{} {}", found, expected);
            let changes = |swapped: &Vec<usize>| {
                let table = |agents: &[usize]| {
                    let mut runs = Vec::from_iter(groups.iter().zip(agents).zip(&values));
                    runs.sort();
                    format!("{runs:?}")
                };
                table(swapped) != table(&agents)
            };
            prop_assert_eq!(swaps.matter_to(&values), all.iter().any(changes));
        }
    }

    /// In a study of 1,000 runs, 1,000 shuffles are not enough to be sure at a limit of 1 in 2,048.
    #[test]
    fn a_low_limit_gets_more_shuffles() {
        let names: Vec<String> = (0..500).map(|group| format!("g{group}")).collect();
        let groups: Vec<&str> = names.iter().flat_map(|name| [name.as_str(); 2]).collect();
        let agents: Vec<usize> = (0..1000).map(|run| run % 2).collect();
        let swaps = Swaps::new(&groups, &agents, 2);
        // Five times 2,048 shuffles, and none is as good.
        assert_eq!(swaps.luck(&agents, 1.0 / 2048.0), 1.0 / 10_241.0);
    }

    /// Agent 0 ran five groups and agent 1 five others. All ten can swap: two of 252 ways are as
    /// good as the real one.
    #[test]
    fn groups_of_one_agent_swap_with_each_other() {
        let groups = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
        let agents = [0, 1, 0, 1, 0, 1, 0, 1, 0, 1];
        let swaps = Swaps::new(&groups, &agents, 2);
        assert!(swaps.matter_to(&agents));
        assert!(!swaps.matter_to(&[7; 10]));
        let luck = swaps.luck(&agents, 0.001);
        assert!((0.004..0.012).contains(&luck), "{luck}");

        // A group that both agents ran does not swap with them.
        let groups = ["a", "a", "b", "c"];
        let swaps = Swaps::new(&groups, &[0, 1, 0, 1], 2);
        assert!(!swaps.matter_to(&[1, 1, 2, 2]));
        assert!(swaps.matter_to(&[1, 1, 2, 3]));
        assert!(swaps.matter_to(&[1, 2, 3, 3]));
    }
}
