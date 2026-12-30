//! How likely a change is if the versions are alike.
//!
//! If they are, each task could as well have come out with the versions swapped. So the changes of
//! each group are given a random sign, many times over, and the question is how often the sum gets
//! as large as the real one. This needs no assumption on how the numbers are spread.

use rayon::prelude::*;

use crate::rng::Rng;

const LEAST_FLIPS: usize = 4999;
/// With many tests, each must be rarer to count, and rarer things take more flips to see.
const FLIPS_PER_TEST: usize = 100;

/// One question: columns with one change per group, which are judged together.
pub type Test = Vec<Vec<f64>>;

/// For each test, the chance of changes as large as these if the versions are alike.
pub fn chances(tests: &[Test], groups: usize, seed: u64) -> Vec<f64> {
    let table = Table::new(tests, groups);
    let real = table.sizes(|_| 1.0);
    let flips = LEAST_FLIPS.max(FLIPS_PER_TEST * tests.len()) as u64;
    let flipped = (0..flips).into_par_iter().map(|i| {
        let mut rng = Rng::new(seed, i);
        let signs: Vec<f64> = (0..groups).map(|_| rng.sign()).collect();
        let sizes = table.sizes(|group| signs[group]);
        let reached = sizes.iter().zip(&real);
        // The same sum can differ in its last digits if it is added up with other signs.
        let reached = reached.map(|(size, real)| u64::from(*size >= real - 1e-9));
        reached.collect::<Vec<u64>>()
    });
    let add = |a: Vec<u64>, b: Vec<u64>| a.iter().zip(&b).map(|(a, b)| a + b).collect();
    let counts = flipped.reduce(|| vec![0; tests.len()], add);
    let chance = |count: u64| (count + 1) as f64 / (flips + 1) as f64;
    counts.into_iter().map(chance).collect()
}

/// All columns next to each other, one row per group, so that adding them up is fast.
struct Table {
    values: Vec<f64>,
    /// The number of columns of each test.
    widths: Vec<usize>,
}

impl Table {
    /// Columns are scaled to equal size, so that no action counts more because it is common.
    fn new(tests: &[Test], groups: usize) -> Self {
        let size = |column: &Vec<f64>| column.iter().map(|v| v * v).sum::<f64>().sqrt();
        let moved = |test: &Test| {
            let sized = test.iter().map(|c| (c.clone(), size(c)));
            sized.filter(|(_, size)| *size > 0.0).collect::<Vec<_>>()
        };
        let tests: Vec<_> = tests.iter().map(moved).collect();
        let row = |g: usize| tests.iter().flatten().map(move |(c, size)| c[g] / size);
        Self {
            values: (0..groups).flat_map(row).collect(),
            widths: tests.iter().map(Vec::len).collect(),
        }
    }

    /// For each test, the sum over its columns of the squared total change.
    fn sizes(&self, sign: impl Fn(usize) -> f64) -> Vec<f64> {
        let width = self.widths.iter().sum::<usize>();
        let mut totals = vec![0.0; width];
        for (g, row) in self.values.chunks_exact(width.max(1)).enumerate() {
            let sign = sign(g);
            for (total, value) in totals.iter_mut().zip(row) {
                *total += sign * value;
            }
        }
        let mut rest = &totals[..];
        let widths = self.widths.iter().map(|&width| {
            let (these, others) = rest.split_at(width);
            rest = others;
            these.iter().map(|t| t * t).sum()
        });
        widths.collect()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn ten_changes_in_one_direction_come_up_twice_in_1024() {
        let p = chances(&[vec![vec![1.0; 10]]], 10, 0)[0];
        assert!((p - 2.0 / 1024.0).abs() < 0.002, "{p}");
        let one_against = [vec![1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, -1.0]];
        let p = chances(&[one_against.to_vec()], 10, 0)[0];
        assert!((p - 22.0 / 1024.0).abs() < 0.008, "{p}");
    }

    #[test]
    fn no_change_at_all_is_certain_to_come_up() {
        assert_eq!(chances(&[vec![vec![0.0; 8]], vec![]], 8, 0), [1.0, 1.0]);
    }

    #[test]
    fn with_many_tests_a_chance_can_still_be_small_enough_for_each() {
        let tests = vec![vec![vec![1.0; 40]]; 300];
        let p = chances(&tests, 40, 0);
        assert!(p.iter().all(|p| *p < 0.025 / 300.0), "{}", p[0]);
    }

    #[test]
    fn a_common_action_does_not_drown_a_rare_one() {
        let common: Vec<f64> = (0..20)
            .map(|g| if g % 2 == 0 { 500.0 } else { -500.0 })
            .collect();
        let p = chances(&[vec![common, vec![0.1; 20]]], 20, 0)[0];
        assert!(p < 0.001, "{p}");
    }

    /// Every way to give out the signs, one after the other.
    fn exact(test: &Test, groups: usize) -> f64 {
        let size = |signs: u32| -> f64 {
            let sum = |column: &Vec<f64>| -> f64 {
                let sign = |g: usize| if signs >> g & 1 == 0 { 1.0 } else { -1.0 };
                let scale = column.iter().map(|v| v * v).sum::<f64>();
                (0..groups)
                    .map(|g| sign(g) * column[g])
                    .sum::<f64>()
                    .powi(2)
                    / scale
            };
            test.iter().map(sum).sum()
        };
        let reached = (0..1 << groups).filter(|s| size(*s) >= size(0) - 1e-9);
        reached.count() as f64 / f64::from(1 << groups)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(40))]
        #[test]
        fn the_chance_is_that_over_all_signs(
            test in prop::collection::vec(prop::collection::vec(-3i8..4, 9), 1..4), seed: u64,
        ) {
            let numbers = |column: Vec<i8>| column.into_iter().map(f64::from).collect::<Vec<_>>();
            let test: Test = test.into_iter().map(numbers).collect();
            prop_assume!(test.iter().all(|c| c.iter().any(|v| *v != 0.0)));
            let found = chances(std::slice::from_ref(&test), 9, seed)[0];
            // Five standard errors of the share among 4999 draws.
            prop_assert!((found - exact(&test, 9)).abs() < 0.036);
        }
    }
}
