//! The mean change over tasks, and which true changes it leaves possible.

use crate::estimate::{student, Estimate};

/// With fewer groups of related tasks than this, even a change in all of them could be chance.
const LEAST_GROUPS: f64 = 5.0;
/// An answer comes out in four of five studies if it still does with this quantile.
const FOUR_IN_FIVE: f64 = 2.8;

/// How much a group of related tasks changed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Group {
    pub tasks: f64,
    /// The sum over its tasks.
    pub change: f64,
    /// The variance of `change` if the versions were alike, from the spread between the runs of
    /// each task.
    pub noise: f64,
}

/// The change of every group. A group counts once, however many tasks it has.
#[derive(Debug, Clone)]
pub struct Changes {
    groups: Vec<Group>,
    tasks: f64,
}

impl Changes {
    pub fn new(groups: Vec<Group>) -> Self {
        let tasks = groups.iter().map(|g| g.tasks).sum();
        Self { groups, tasks }
    }

    /// The mean over all tasks.
    pub fn mean(&self) -> f64 {
        self.groups.iter().map(|g| g.change).sum::<f64>() / self.tasks
    }

    fn count(&self) -> f64 {
        self.groups.len() as f64
    }

    /// How many groups of equal size would say as much.
    fn independent(&self) -> f64 {
        self.tasks.powi(2) / self.groups.iter().map(|g| g.tasks.powi(2)).sum::<f64>()
    }

    /// The mean square of the changes, each measured in groups of the usual size.
    fn square(&self, of: impl Fn(&Group) -> f64) -> f64 {
        let usual = self.tasks / self.count();
        self.groups.iter().map(of).sum::<f64>() / (usual * usual * self.count())
    }

    /// The mean and its 95% interval, if results are at most `range` apart.
    pub fn within(&self, range: f64) -> Estimate {
        let (value, groups) = (self.mean(), self.count());
        let spread = self.spread();
        let independent = self.independent();
        let (low, high) = if independent < LEAST_GROUPS {
            (-range, range)
        } else {
            possible(value, spread, groups, student(independent - 1.0), range)
        };
        Estimate {
            value,
            error: (spread / groups).sqrt(),
            low,
            high,
        }
    }

    /// How much the changes vary around zero. The runs of one task also vary if nothing changed,
    /// and with few runs that may not have shown yet.
    fn spread(&self) -> f64 {
        let seen = self.square(|g| g.change * g.change);
        seen.max(self.square(|g| g.noise))
    }

    /// The mean and its 95% interval, for numbers without a limit.
    pub fn unlimited(&self) -> Option<Estimate> {
        let (value, n) = (self.mean(), self.count());
        let independent = self.independent();
        if independent < LEAST_GROUPS {
            return None;
        }
        let around = self.square(|g| (g.change - value * g.tasks).powi(2));
        let error = (around / (n - 1.0)).sqrt();
        let half = student(independent - 1.0) * error;
        Some(Estimate {
            value,
            error,
            low: value - half,
            high: value + half,
        })
    }

    /// About how many tasks would settle it, four times in five, if the mean and the spread stay as
    /// they are.
    pub fn tasks_needed(&self, range: f64, settled: impl Fn(f64, f64) -> bool) -> f64 {
        let (value, spread, independent) = (self.mean(), self.spread(), self.independent());
        let mut times = 1.02;
        loop {
            let (low, high) = possible(value, spread, self.count() * times, FOUR_IN_FIVE, range);
            let enough = independent * times >= LEAST_GROUPS && settled(low, high);
            if enough || times > 1e6 {
                return self.tasks * times;
            }
            times *= 1.02;
        }
    }
}

/// The true changes that do not contradict a mean change of `value` in `groups` groups.
///
/// A true change contradicts it if it is more than `quantile` standard errors away. The standard
/// error follows from the spread that was seen and from the spread that the true change would bring:
/// a version that loses 5 points more must fail in at least 5% more of the groups. That makes this a
/// score interval, like Wilson's for one proportion and Tango's for two.
fn possible(value: f64, spread: f64, groups: f64, quantile: f64, range: f64) -> (f64, f64) {
    let least = |value| least(value / range, spread / (range * range), groups, quantile);
    (
        (least(value) * range).max(-range),
        (-least(-value) * range).min(range),
    )
}

/// The lowest true change, where results are at most 1 apart.
fn least(value: f64, spread: f64, n: f64, quantile: f64) -> f64 {
    let q = quantile * quantile;
    // Above zero, solve n (value - x)^2 = q (spread - x^2) for the smaller x.
    let over = n * value * value - q * spread;
    if value > 0.0 && over >= 0.0 {
        let half = n * value;
        return (half - (half * half - (n + q) * over).max(0.0).sqrt()) / (n + q);
    }
    // Below zero, a loss of x beyond the one that was seen adds as much to the spread. Solve
    // n (value + x)^2 = q (spread + x - seen - x^2) for the larger x.
    let seen = (-value).max(0.0);
    let half = q / 2.0 - n * value;
    let over = n * value * value - q * (spread - seen);
    -(half + (half * half - (n + q) * over).max(0.0).sqrt()) / (n + q)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn one_task(change: f64) -> Group {
        Group {
            tasks: 1.0,
            change,
            noise: 0.0,
        }
    }

    fn changes(of: &[f64]) -> Changes {
        Changes::new(of.iter().map(|c| one_task(*c)).collect())
    }

    /// `n` tasks, of which the first ones changed by one point up or down.
    fn flipped(n: usize, up: usize, down: usize) -> Changes {
        let change = |i| match i {
            i if i < up => 1.0,
            i if i < up + down => -1.0,
            _ => 0.0,
        };
        changes(&(0..n).map(change).collect::<Vec<_>>())
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_loss_without_any_gain_has_the_interval_of_wilson() {
        let quantile: f64 = 1.96;
        for (lost, n) in [
            (0.0, 5.0),
            (1.0, 20.0),
            (7.0, 50.0),
            (300.0, 1000.0),
            (30.0, 30.0),
        ] {
            let q = quantile * quantile;
            let middle = (lost + q / 2.0) / (n + q);
            let half = quantile / (n + q) * (lost * (n - lost) / n + q / 4.0_f64).sqrt();
            let (low, _) = possible(-lost / n, lost / n, n, quantile, 1.0);
            assert!(near(-low, middle + half), "{lost} of {n}: {low}");
        }
    }

    #[test]
    fn it_takes_76_tasks_to_rule_out_a_loss_of_five_points_if_nothing_changed() {
        let low = |n| flipped(n, 0, 0).within(1.0).low;
        assert!(low(75) < -0.05 && low(76) > -0.05);
        assert!(low(37) < -0.1 && low(38) > -0.1);
    }

    #[test]
    fn seven_tasks_that_all_got_worse_are_enough_and_six_are_not() {
        assert!(flipped(6, 0, 6).within(1.0).high > 0.0);
        assert!(flipped(7, 0, 7).within(1.0).high < 0.0);
    }

    #[test]
    fn fewer_than_five_independent_groups_say_nothing() {
        let whole = |changes: Changes| {
            let found = changes.within(1.0);
            (found.low, found.high) == (-1.0, 1.0) && changes.unlimited().is_none()
        };
        assert!(whole(flipped(4, 0, 4)));
        assert!(!whole(flipped(5, 0, 5)));
        // One group holds most tasks, so ten groups are worth less than two.
        let mut uneven = vec![one_task(-1.0); 9];
        uneven.push(Group {
            tasks: 50.0,
            change: -50.0,
            noise: 0.0,
        });
        assert!(whole(Changes::new(uneven)));
    }

    #[test]
    fn a_large_group_does_not_count_as_many() {
        // 20 single tasks and one group of 20: as much as 40^2 / (20 + 20^2) = 3.8 equal groups.
        // With a group of 10, it is 30^2 / (20 + 10^2) = 7.5.
        let with = |size: f64| {
            let mut groups = vec![one_task(-1.0); 20];
            groups.push(Group {
                tasks: size,
                change: -size,
                noise: 0.0,
            });
            Changes::new(groups)
        };
        assert_eq!(with(20.0).within(1.0).high, 1.0);
        // Every task got worse, so the high end x solves n (1 + x)^2 = q (s - x^2).
        let high = with(10.0).within(1.0).high;
        let (n, q) = (21.0, student(6.5).powi(2));
        let spread = (20.0 + 100.0) / (30.0 / 21.0_f64).powi(2) / 21.0;
        assert!(near(n * (1.0 + high).powi(2), q * (spread - high * high)));
        // The error is that of the mean: the square root of 120, for 30 tasks.
        assert!(near(with(10.0).within(1.0).error, 120.0_f64.sqrt() / 30.0));
    }

    #[test]
    fn one_new_run_that_was_lucky_everywhere_is_not_better() {
        // Every task was solved in 4 of 5 old runs and in its only new run. The changes are all
        // the same, and still each new run could as well have failed.
        let group = Group {
            tasks: 1.0,
            change: 0.2,
            noise: 0.2,
        };
        let found = Changes::new(vec![group; 15]).within(1.0);
        assert!(found.low < 0.0, "{found:?}");
        let certain = Group {
            noise: 0.0,
            ..group
        };
        assert!(Changes::new(vec![certain; 15]).within(1.0).low > 0.0);
    }

    #[test]
    fn numbers_without_a_limit_have_the_textbook_interval() {
        // Mean 3.5, standard deviation 1.870829, and a t quantile of 2.228 for 11 values.
        let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 3.0, 4.0, 3.0, 4.0, 3.5];
        let found = changes(&values).unlimited().unwrap();
        let deviation = (values.iter().map(|v| (v - 3.5_f64).powi(2)).sum::<f64>() / 10.0).sqrt();
        assert!(near(found.value, 3.5));
        assert!(near(found.error, deviation / 11.0_f64.sqrt()));
        assert!((found.high - 3.5 - 2.228 * found.error).abs() < 1e-3);
        assert!(near(found.high - 3.5, 3.5 - found.low));
    }

    #[test]
    fn the_number_of_tasks_needed_is_where_the_answer_would_come() {
        let worse = |_, high| high < 0.0;
        // 6 points down, with a change in 10% of the tasks: 0.1 * (2.8 / 0.06)^2 = 217.8.
        let needed = flipped(50, 1, 4).tasks_needed(1.0, worse);
        assert!((217.7..217.8 * 1.02).contains(&needed), "{needed}");
        // Groups of three related tasks need three times as many.
        let threes = |change| Group {
            tasks: 3.0,
            change: 3.0 * change,
            noise: 0.0,
        };
        let mut groups = vec![threes(0.0); 45];
        groups.extend([
            threes(1.0),
            threes(-1.0),
            threes(-1.0),
            threes(-1.0),
            threes(-1.0),
        ]);
        assert!(near(
            Changes::new(groups).tasks_needed(1.0, worse),
            3.0 * needed
        ));
        // A change of nothing at all never settles that question, and the search still ends.
        assert!(flipped(50, 0, 0).tasks_needed(1.0, worse) > 1e6);
    }

    /// Whether a true change of `x` would bring a mean this far away too rarely.
    fn contradicts(x: f64, value: f64, spread: f64, n: f64, quantile: f64) -> bool {
        // Seen from the side where the true change is below the mean.
        let (value, x) = if x > value { (-value, -x) } else { (value, x) };
        let spread = match x > 0.0 {
            true => spread,
            // A larger loss than the one that was seen makes more tasks change.
            false => spread + (-x) - (-value).max(0.0),
        };
        value - x > quantile * ((spread - x * x).max(0.0) / n).sqrt() + 1e-9
    }

    proptest! {
        #[test]
        fn the_interval_holds_what_the_data_does_not_contradict(
            n in 5usize..200, up in 0.0..1.0f64, down in 0.0..1.0f64,
        ) {
            let up = (up * n as f64) as usize;
            let down = (down * (n - up) as f64) as usize;
            let (value, spread) = (
                (up as f64 - down as f64) / n as f64,
                (up + down) as f64 / n as f64,
            );
            let quantile = student(n as f64 - 1.0);
            let found = flipped(n, up, down).within(1.0);
            prop_assert!(found.low <= value && value <= found.high);
            for step in -100..=100 {
                let x = f64::from(step) / 100.0;
                let outside = x < found.low - 1e-9 || x > found.high + 1e-9;
                let inside = x > found.low + 1e-9 && x < found.high - 1e-9;
                let contradicted = contradicts(x, value, spread, n as f64, quantile);
                prop_assert!(!(outside && !contradicted), "{x} in {found:?}");
                prop_assert!(!(inside && contradicted), "{x} in {found:?}");
            }
        }

        #[test]
        fn swapping_the_versions_turns_the_interval_around(
            groups in prop::collection::vec((1u8..5, -1.0..1.0f64, 0.0..0.5f64), 1..60),
        ) {
            let side = |sign: f64| {
                let group = |(tasks, change, noise): &(u8, f64, f64)| Group {
                    tasks: f64::from(*tasks),
                    change: sign * change * f64::from(*tasks),
                    noise: *noise,
                };
                Changes::new(groups.iter().map(group).collect())
            };
            let (a, b) = (side(1.0).within(1.0), side(-1.0).within(1.0));
            prop_assert!(near(a.low, -b.high) && near(a.high, -b.low) && near(a.value, -b.value));
            prop_assert!(-1.0 <= a.low && a.low <= a.value && a.value <= a.high && a.high <= 1.0);
        }

        #[test]
        fn the_unit_of_the_scores_does_not_matter(
            changes_seen in prop::collection::vec(-1.0..1.0f64, 5..60), unit in 0.1..1000.0f64,
        ) {
            let scaled: Vec<f64> = changes_seen.iter().map(|c| c * unit).collect();
            let (one, other) = (changes(&changes_seen).within(1.0), changes(&scaled).within(unit));
            prop_assert!((one.low * unit - other.low).abs() < 1e-9 * unit);
            prop_assert!((one.high * unit - other.high).abs() < 1e-9 * unit);
        }
    }
}
