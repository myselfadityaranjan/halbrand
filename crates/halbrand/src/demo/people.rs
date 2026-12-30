//! People who are compared with an enrolled profile, before and after they change their device.

use std::collections::BTreeMap;

/// Whether the person is the enrolled one, and how far apart the two are. There is no distance if
/// the later session has too few samples.
pub type Compared = (bool, Option<i64>);

/// Made-up people whose typing rhythm is one whole number, for the arithmetic of Protocol B.
/// Nothing in it is random.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rhythms {
    /// How many people each of the two groups has.
    pub people: usize,
    /// Samples that a session needs. Every eleventh person has only one, and the others three.
    pub min_samples: usize,
    /// How many milliseconds the changed device adds to every time.
    pub shift: i32,
}

impl Default for Rhythms {
    fn default() -> Self {
        Self {
            people: 30,
            min_samples: 3,
            shift: 6,
        }
    }
}

/// Every person compared with their own profile and with that of the person before them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rhythm {
    /// People for choosing a threshold, on the device they enrolled with.
    pub dev_familiar: Vec<Compared>,
    /// The same people on a changed device.
    pub dev_shifted: Vec<Compared>,
    /// Other people for testing that threshold, on the device they enrolled with.
    pub eval_familiar: Vec<Compared>,
    /// Those other people on a changed device.
    pub eval_shifted: Vec<Compared>,
    /// For each person of the first group who can be compared on both devices, the two distances
    /// from their own profile.
    pub gap_genuine: BTreeMap<String, [i64; 2]>,
    /// The distances from somebody else's profile.
    pub gap_nonmates: BTreeMap<String, i64>,
    /// How many people `gap_genuine` would hold if all of them could be compared.
    pub assigned_pairs: usize,
    /// How many distances `gap_nonmates` would hold if all of them could be measured.
    pub assigned_nonmates: usize,
}

impl Rhythms {
    /// Makes the comparisons.
    pub fn compare(&self) -> Rhythm {
        let dev_familiar = self.group(3, 2, 0);
        let dev_shifted = self.group(3, 2, self.shift.into());
        let mut gap_genuine = BTreeMap::new();
        let mut gap_nonmates = BTreeMap::new();
        for (i, (familiar, shifted)) in dev_familiar.iter().zip(&dev_shifted).enumerate() {
            let person = i / 2;
            match (*familiar, *shifted) {
                ((true, Some(before)), (_, Some(after))) => {
                    gap_genuine.insert(person.to_string(), [before, after]);
                }
                ((true, _), _) => {}
                ((false, before), (_, after)) => {
                    for (device, distance) in [before, after].into_iter().enumerate() {
                        let name = format!("{person}/{device}");
                        gap_nonmates.extend(distance.map(|distance| (name, distance)));
                    }
                }
            }
        }
        Rhythm {
            dev_familiar,
            dev_shifted,
            eval_familiar: self.group(0, 1, 0),
            eval_shifted: self.group(0, 1, self.shift.into()),
            gap_genuine,
            gap_nonmates,
            assigned_pairs: self.people,
            assigned_nonmates: 2 * self.people,
        }
    }

    /// Compares the people of one group. `offset` and `drift` tell the two groups apart.
    fn group(&self, offset: usize, drift: usize, shift: i64) -> Vec<Compared> {
        let usual = |person: usize| 60 + ((7 * person + offset) % 31) as i64;
        let everyone = 0..self.people;
        let compared = everyone.flat_map(|enrolled| {
            let next = (enrolled + 1) % self.people;
            [enrolled, next].map(|person| {
                let today = ((5 * person + drift) % 9) as i64 - 4;
                let middle = usual(person) + today + shift;
                // The samples are the middle one and its neighbours, or only the lowest of them.
                let (samples, median) = match person.is_multiple_of(11) {
                    true => (1, middle - 1),
                    false => (3, middle),
                };
                let enough = samples >= self.min_samples;
                let distance = enough.then(|| (median - usual(enrolled)).abs());
                (person == enrolled, distance)
            })
        });
        compared.collect()
    }
}
