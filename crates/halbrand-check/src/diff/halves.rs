//! Random halves of the groups of related tasks.

use halbrand_math::Rng;

/// So many halves are drawn, unless there are fewer in all.
const MOST: u64 = 5000;

/// Halves of a number of groups, each of which is in a half or not as a coin falls. For up to twelve
/// groups, these are all the ways that the coins can fall.
pub struct Halves {
    groups: usize,
    seed: u64,
    count: u64,
}

impl Halves {
    pub fn new(groups: usize, seed: u64) -> Self {
        Self {
            groups,
            seed,
            count: MOST.min(1 << groups.min(63)),
        }
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    /// Whether each group is in the half with this number. Half 0 is always empty.
    pub fn half(&self, number: u64) -> impl Iterator<Item = bool> {
        let mut coins = Rng::new(self.seed, number);
        let drawn = self.count == MOST && number > 0;
        let mut bits = number;
        (0..self.groups).map(move |group| {
            if drawn && group % 64 == 0 {
                bits = coins.bits();
            }
            bits >> (group % 64) & 1 == 1
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn a_few_groups_have_every_half_once() {
        for groups in [0, 1, 5, 12] {
            let halves = Halves::new(groups, 3);
            assert_eq!(halves.count(), 1 << groups);
            let all: BTreeSet<Vec<bool>> = (0..halves.count())
                .map(|number| halves.half(number).collect())
                .collect();
            assert_eq!(all.len(), 1 << groups);
        }
    }

    #[test]
    fn of_many_groups_each_is_in_about_half_of_the_halves() {
        let halves = Halves::new(150, 3);
        assert_eq!(halves.count(), 5000);
        assert!(!halves.half(0).any(|inside| inside));
        // How often group a and group b are in the same half, and how often group a is in one.
        let same = |a: usize, b: usize| {
            let both = |number| {
                let half: Vec<bool> = halves.half(number).collect();
                [half[a] == half[b], half[a]]
            };
            let all: Vec<[bool; 2]> = (1..5000).map(both).collect();
            [0, 1].map(|i| all.iter().filter(|found| found[i]).count())
        };
        // 2500 are expected, with a standard deviation of 35.
        for (a, b) in [(0, 1), (0, 64), (63, 64), (149, 21)] {
            let found = same(a, b);
            assert!(found.iter().all(|n| (2325..2675).contains(n)), "{found:?}");
        }
        assert_eq!(halves.half(1).count(), 150);
        let other = Halves::new(150, 4);
        assert!(!halves.half(1).eq(other.half(1)));
    }
}
