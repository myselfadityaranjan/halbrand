//! Random numbers that are the same on every platform.

/// Random numbers that are the same on every platform for the same seed. The generator is
/// SplitMix64 (Vigna, 2015).
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// An independent stream for each `stream` of the same seed.
    pub fn new(seed: u64, stream: u64) -> Self {
        let mut rng = Self(seed);
        let start = rng.next() ^ stream;
        let mut rng = Self(start);
        rng.next();
        rng
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A whole number from 0 up to, but not including, `n`.
    pub fn below(&mut self, n: usize) -> usize {
        ((u128::from(self.next()) * n as u128) >> 64) as usize
    }

    /// 1 or -1, by the toss of a coin.
    pub fn sign(&mut self) -> f64 {
        if self.next() >> 63 == 0 {
            1.0
        } else {
            -1.0
        }
    }

    /// Whether something happens that has this chance, from 0 for never to 1 for always.
    pub fn chance(&mut self, chance: f64) -> bool {
        // The upper 53 bits make a number from 0 up to, but not including, 1.
        ((self.next() >> 11) as f64) * f64::EPSILON / 2.0 < chance
    }

    /// Puts items into a random order.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_are_those_of_splitmix64() {
        // The first numbers of the reference implementation (Vigna, 2015) for this seed.
        let mut rng = Rng(1_234_567);
        let first = [
            6_457_827_717_110_365_317,
            3_203_168_211_198_807_973,
            9_817_491_932_198_370_423,
            4_593_380_528_125_082_431,
            16_408_922_859_458_223_821,
        ];
        assert_eq!(first.map(|_| rng.next()), first);
    }

    #[test]
    fn a_chance_is_met_as_often_as_it_says() {
        let mut rng = Rng::new(7, 0);
        let mut met = |chance| (0..10_000).filter(|_| rng.chance(chance)).count();
        assert_eq!((met(0.0), met(1.0)), (0, 10_000));
        // 800 and 5000 are expected, with standard deviations of 27 and 50.
        assert!((692..908).contains(&met(0.08)));
        assert!((4800..5200).contains(&met(0.5)));
    }

    #[test]
    fn every_order_is_as_likely_as_any_other() {
        let mut rng = Rng::new(1, 0);
        let mut seen = std::collections::BTreeMap::new();
        for _ in 0..6000 {
            let mut items = [0, 1, 2];
            rng.shuffle(&mut items);
            *seen.entry(items).or_insert(0) += 1;
        }
        assert_eq!(seen.len(), 6);
        // 1000 of each are expected, with a standard deviation of 29.
        assert!(seen.values().all(|n| (880..1120).contains(n)), "{seen:?}");
    }
}
