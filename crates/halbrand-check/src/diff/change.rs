//! The mean change over tasks, and which true changes it leaves possible.

use super::halves::Halves;
use super::tasks::without_rounding;
use crate::estimate::{student, Estimate};

/// With fewer groups of related tasks than this, even a change in all of them could be chance.
const LEAST_GROUPS: f64 = 5.0;
/// The share of halves that may lie beyond each end of a 95% interval.
const BEYOND: f64 = 0.025;
/// In four of five studies, luck moves the mean by less than this many standard errors to one side.
const FOUR_IN_FIVE: f64 = 0.8416;
/// How far a few large changes on one side stretch the interval there: (1 + 2 z^2) / 6 for the 95%
/// quantile z of the normal distribution (Johnson, 1978).
const LEAN: f64 = 1.447;
/// More groups than anyone will ever run.
const MOST_GROUPS: f64 = 1e12;

/// What decides how far the true change can be from the mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Groups of one size, where each task changed completely or not at all.
    YesNo,
    /// Groups of one size, and anything in between: other scores, and the means of repeated runs.
    Graded,
    /// Groups of different sizes. A few large ones can decide the mean.
    Uneven,
}

/// How much a group of related tasks changed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Group {
    pub tasks: f64,
    /// The sum over its tasks.
    pub change: f64,
}

/// The change of every group. A group counts once, however many tasks it has.
#[derive(Debug, Clone)]
pub struct Changes {
    groups: Vec<Group>,
    tasks: f64,
    kind: Kind,
}

impl Changes {
    /// `yes_no` says that each task changed completely or not at all.
    pub fn new(groups: Vec<Group>, yes_no: bool) -> Self {
        let one_size = groups.iter().all(|g| g.tasks == groups[0].tasks);
        Self {
            tasks: groups.iter().map(|g| g.tasks).sum(),
            groups,
            kind: match (one_size, yes_no) {
                (true, true) => Kind::YesNo,
                (true, false) => Kind::Graded,
                (false, _) => Kind::Uneven,
            },
        }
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

    /// How far each group is from a mean change of `middle`, measured in groups of the usual size.
    fn distances(&self, middle: f64) -> impl Iterator<Item = f64> + '_ {
        let usual = self.tasks / self.count();
        self.groups
            .iter()
            .map(move |g| (g.change - middle * g.tasks) / usual)
    }

    /// How much the changes vary around `middle`.
    fn spread_around(&self, middle: f64) -> f64 {
        self.distances(middle).map(|d| d * d).sum::<f64>() / self.count()
    }

    /// How much the changes vary: around zero for yes and no, where a true change shows in how many
    /// tasks change at all, and else around their mean.
    fn spread(&self) -> f64 {
        self.spread_around(match self.kind {
            Kind::YesNo => 0.0,
            Kind::Graded | Kind::Uneven => self.mean(),
        })
    }

    /// How far a few large changes on one side stretch the interval to that side, times the number of
    /// groups.
    fn lean(&self) -> f64 {
        let power = |n| self.distances(self.mean()).map(|d| d.powi(n)).sum::<f64>();
        match (self.kind, power(2)) {
            (Kind::Graded | Kind::Uneven, squares) if squares > 0.0 => LEAN * power(3) / squares,
            _ => 0.0,
        }
    }

    /// The middle 95% of the mean changes in random halves of the groups. If the changes of groups go
    /// up and down from the true one alike, it is above the mean of any half as often as below, however
    /// large some groups are (Hartigan, 1969). Without limits if there are fewer than six groups.
    fn of_halves(&self, seed: u64) -> (f64, f64) {
        let halves = Halves::new(self.groups.len(), seed);
        let mean = |number| {
            let (mut tasks, mut change) = (0.0, 0.0);
            for (group, inside) in self.groups.iter().zip(halves.half(number)) {
                tasks += f64::from(inside) * group.tasks;
                change += f64::from(inside) * group.change;
            }
            (tasks > 0.0).then_some(change / tasks)
        };
        let mut means: Vec<f64> = (0..halves.count()).filter_map(mean).collect();
        means.sort_unstable_by(f64::total_cmp);
        // The mean of an empty half could be anything, so it is beyond both ends.
        let empty = halves.count() as usize - means.len();
        let beyond = (BEYOND * halves.count() as f64) as usize;
        let Some(cut) = beyond.checked_sub(empty) else {
            return (f64::NEG_INFINITY, f64::INFINITY);
        };
        let size = means[0].abs().max(means[means.len() - 1].abs());
        let (low, high) = (means[cut], means[means.len() - 1 - cut]);
        (without_rounding(low, size), without_rounding(high, size))
    }

    /// The mean and its 95% interval, if results are at most `range` apart.
    pub fn within(&self, range: f64, seed: u64) -> Estimate {
        let (value, n) = (self.mean(), self.count());
        let error = match self.kind {
            Kind::YesNo => (self.spread() / n).sqrt(),
            // A single group does not show how much groups vary, so this is no number for it.
            Kind::Graded | Kind::Uneven => (self.spread() / (n - 1.0)).sqrt(),
        };
        let (low, high) = if n < LEAST_GROUPS {
            (-range, range)
        } else {
            let (low, high) = match self.kind {
                Kind::YesNo | Kind::Graded => {
                    let spread = self.spread() / range / range;
                    let (low, high) = self.expected(value / range, spread, n);
                    (low * range, high * range)
                }
                Kind::Uneven => {
                    let (low, high) = self.of_halves(seed);
                    let unseen = range * unseen(n, self.independent());
                    (low.min(value - unseen), high.max(value + unseen))
                }
            };
            // The other side stays, because a few changes can lean to one side by chance.
            let lean = self.lean() / n;
            (low + lean.min(0.0), high + lean.max(0.0))
        };
        Estimate {
            value,
            error: error.min(range),
            low: low.max(-range).min(value),
            high: high.min(range).max(value),
        }
    }

    /// The mean and its 95% interval, for numbers without a limit. None with fewer groups than
    /// `least`.
    pub fn unlimited(&self, least: usize, seed: u64) -> Option<Estimate> {
        if self.groups.len() < least {
            return None;
        }
        let (value, freedom) = (self.mean(), self.count() - 1.0);
        let error = (self.spread() / freedom).sqrt();
        let (low, high) = match self.kind {
            Kind::Uneven => self.of_halves(seed),
            _ => {
                let half = student(freedom) * error;
                (value - half, value + half)
            }
        };
        Some(Estimate {
            value,
            error,
            low,
            high,
        })
    }

    /// About how many tasks tell a loss of `margin` from no loss at all, four times in five each, if
    /// the changes keep the spread that they have.
    pub fn tasks_needed(&self, range: f64, margin: f64) -> f64 {
        let (spread, margin) = (self.spread() / range / range, margin / range);
        let lean = self.lean() / range;
        let after_a_loss = match self.kind {
            // To solve 5 points less, a version must fail on 5 tasks in 100 at least.
            Kind::YesNo => spread.max(margin),
            Kind::Graded | Kind::Uneven => spread,
        };
        self.least_tasks(|n| {
            let luck = |spread: f64| FOUR_IN_FIVE * (spread / n).sqrt();
            let (low, _) = self.expected(-luck(spread), spread, n);
            let (_, high) = self.expected(luck(after_a_loss) - margin, after_a_loss, n);
            low + lean.min(0.0) / n > -margin && high + lean.max(0.0) / n < 0.0
        })
    }

    /// About how many tasks show that there is a change at all, four times in five, if the true one is
    /// as large as this one.
    pub fn tasks_for_this_change(&self, range: f64) -> f64 {
        // A gain is as hard to see as a loss of the same size.
        let (loss, lean) = match self.mean() {
            mean if mean > 0.0 => (-mean / range, -self.lean() / range),
            mean => (mean / range, self.lean() / range),
        };
        let spread = self.spread() / range / range;
        let around = self.spread_around(self.mean()) / range / range;
        self.least_tasks(|n| {
            let value = loss + FOUR_IN_FIVE * (around / n).sqrt();
            let (_, high) = self.expected(value, spread, n);
            high + lean.max(0.0) / n < 0.0
        })
    }

    /// The interval around a mean change of `value` in `n` groups like these, before a few large
    /// changes stretch it, where results are at most 1 apart. For groups of different sizes, it is what
    /// theirs usually comes to.
    fn expected(&self, value: f64, spread: f64, n: f64) -> (f64, f64) {
        let independent = n * self.independent() / self.count();
        let quantile = student(independent - 1.0);
        match self.kind {
            Kind::YesNo => score_interval(value, spread, n, quantile),
            Kind::Graded | Kind::Uneven => {
                let half = quantile * (spread / (n - 1.0)).sqrt();
                let half = half.max(unseen(n, independent));
                (value - half, value + half)
            }
        }
    }

    /// The smallest number of tasks that is enough, where `enough` gets the number of groups.
    fn least_tasks(&self, enough: impl Fn(f64) -> bool) -> f64 {
        let mut n = LEAST_GROUPS * self.count() / self.independent();
        while !enough(n) && n < MOST_GROUPS {
            n *= 1.02;
        }
        n * self.tasks / self.count()
    }
}

/// How much can change in truth if nothing changed in any of `n` groups. So a loss of everything on a
/// few tasks is not ruled out before there were enough tasks to see one.
fn unseen(n: f64, independent: f64) -> f64 {
    let q = student(independent - 1.0).powi(2);
    q / (n + q)
}

/// The true changes that do not contradict a mean change of `value` in `n` groups that change
/// completely or not at all, where `spread` is the share that did.
///
/// A true change contradicts it if it is too many standard errors away. The standard error follows
/// from the spread that was seen and from the spread that the true change would bring: a version that
/// loses 5 points more must fail in at least 5% more of the groups. That makes this a score interval,
/// like Wilson's for one proportion and Tango's for two.
fn score_interval(value: f64, spread: f64, n: f64, quantile: f64) -> (f64, f64) {
    let least = |value| least(value, spread, n, quantile);
    (least(value), -least(-value))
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

    /// Groups with so many tasks and so much change in all.
    fn groups(of: &[(f64, f64)]) -> Changes {
        let group = |&(tasks, change): &(f64, f64)| Group { tasks, change };
        Changes::new(of.iter().map(group).collect(), false)
    }

    /// Single tasks whose scores changed by so much.
    fn changes(of: &[f64]) -> Changes {
        groups(&of.iter().map(|change| (1.0, *change)).collect::<Vec<_>>())
    }

    /// `n` tasks with one run of each version, of which the first ones were won and then lost.
    fn flipped(n: usize, up: usize, down: usize) -> Changes {
        let change = |i| match i {
            i if i < up => 1.0,
            i if i < up + down => -1.0,
            _ => 0.0,
        };
        let group = |i| Group {
            tasks: 1.0,
            change: change(i),
        };
        Changes::new((0..n).map(group).collect(), true)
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
            let low = least(-lost / n, lost / n, n, quantile);
            assert!(near(-low, middle + half), "{lost} of {n}: {low}");
        }
    }

    #[test]
    fn it_takes_76_tasks_to_rule_out_a_loss_of_five_points_if_nothing_changed() {
        for of in [|n| flipped(n, 0, 0), |n| changes(&vec![0.0; n])] {
            let low = |n| of(n).within(1.0, 0).low;
            assert!(low(75) < -0.05 && low(76) > -0.05);
            assert!(low(37) < -0.1 && low(38) > -0.1);
        }
    }

    #[test]
    fn seven_tasks_that_all_got_worse_are_enough_and_six_are_not() {
        assert!(flipped(6, 0, 6).within(1.0, 0).high > 0.0);
        assert!(flipped(7, 0, 7).within(1.0, 0).high < 0.0);
    }

    #[test]
    fn a_few_groups_say_nothing() {
        let whole = |changes: Changes| {
            let found = changes.within(1.0, 0);
            (found.low, found.high) == (-1.0, 1.0)
        };
        assert!(whole(flipped(4, 0, 4)) && !whole(flipped(5, 0, 5)));
        // Of six groups that all went down, 1 half in 64 is empty. Of five, it is 1 in 32, which is
        // more than 2.5%.
        let uneven = |count: usize| {
            let mut down = vec![(20.0, -20.0); count - 1];
            down.push((21.0, -21.0));
            groups(&down)
        };
        assert!(whole(uneven(5)) && !whole(uneven(6)));
        for (least, enough) in [(7, false), (6, true)] {
            let found = uneven(6).unlimited(least, 0);
            assert_eq!(found.map(|found| found.high), enough.then_some(-1.0));
        }
    }

    #[test]
    fn a_few_uneven_groups_have_the_interval_of_all_their_halves() {
        // Eight groups have 256 halves, so 6 may lie beyond each end, and one of these is empty.
        let of = [1.0, 2.0, 3.0, 1.0, 2.0, 3.0, 1.0, 2.0].map(|tasks| (tasks, tasks * tasks));
        let mean = |half: u32| {
            let inside = || (0..8).filter(|i| half >> i & 1 == 1).map(|i| of[i]);
            inside().map(|(_, change)| change).sum::<f64>()
                / inside().map(|(tasks, _)| tasks).sum::<f64>()
        };
        let mut means: Vec<f64> = (1..256).map(mean).collect();
        means.sort_by(f64::total_cmp);
        let found = groups(&of).unlimited(7, 0).unwrap();
        assert!(near(found.low, means[5]) && near(found.high, means[249]));
        assert!(near(found.low, 1.0) && near(found.high, 2.75), "{found:?}");
    }

    #[test]
    fn halves_whose_changes_cancel_out_do_not_leave_a_tiny_change() {
        // The lower limit comes from halves like -0.3 + 0.1 + 0.2, which is 5.6e-17 for a computer.
        let single = [-0.3, 0.1, 0.2, 0.2, 0.3, 0.4, 0.4].map(|change| (1.0, change));
        let of = [&single[..], &[(2.0, 0.4)]].concat();
        let found = groups(&of).unlimited(7, 0).unwrap();
        assert!(found.low == 0.0 && near(found.high, 0.35), "{found:?}");
    }

    #[test]
    fn large_groups_that_differ_from_the_rest_decide_the_interval() {
        // Two groups of 30 tasks lost 0.2 on each, and 80 single tasks go up and down by 0.1. A
        // quarter of all halves have neither of the two, so no loss at all stays possible.
        let mut mixed = vec![(30.0, -6.0); 2];
        mixed.extend([(1.0, 0.1), (1.0, -0.1)].repeat(40));
        let found = groups(&mixed).within(1.0, 0);
        assert!(found.value < -0.08 && found.high > 0.0, "{found:?}");
        // If every single task lost as much, nothing depends on the two.
        let steady: Vec<(f64, f64)> = mixed.iter().map(|(n, _)| (*n, -0.2 * n)).collect();
        assert!(groups(&steady).within(1.0, 0).high < -0.1);
    }

    #[test]
    fn only_groups_of_one_size_are_read_as_yes_or_no() {
        let kind = |sizes: &[f64], yes_no| {
            let group = |tasks: &f64| Group {
                tasks: *tasks,
                change: 0.0,
            };
            Changes::new(sizes.iter().map(group).collect(), yes_no).kind
        };
        assert_eq!(kind(&[3.0, 3.0], true), Kind::YesNo);
        assert_eq!(kind(&[3.0, 3.0], false), Kind::Graded);
        assert_eq!(kind(&[3.0, 3.0, 1.0], true), Kind::Uneven);
        assert_eq!(kind(&[3.0, 3.0, 1.0], false), Kind::Uneven);
    }

    #[test]
    fn a_single_group_does_not_show_how_much_groups_vary() {
        let one = groups(&[(20.0, -4.0)]).within(1.0, 0);
        assert_eq!((one.value, one.error), (-0.2, 1.0));
    }

    #[test]
    fn a_small_loss_on_every_task_does_not_rule_out_a_large_one_on_a_few() {
        // No loss of everything was seen in 60 tasks, but one task in 20 may still bring one.
        let loss = |n: usize, by: f64| changes(&vec![-by; n]).within(1.0, 0);
        let found = loss(60, 0.01);
        assert!(found.low < -0.05 && found.high > 0.0, "{found:?}");
        let (n, q) = (60.0, student(59.0).powi(2));
        assert!(near(found.high, q / (n + q) - 0.01));
        assert!(loss(100, 0.01).low > -0.05);
        assert!(loss(60, 0.07).high < 0.0);
    }

    #[test]
    fn a_large_group_does_not_count_as_many_if_nothing_changed() {
        // A group of 10 tasks and 20 single ones: as much as 30^2 / (10^2 + 20) = 7.5 equal groups.
        let mut still = vec![(1.0, 0.0); 20];
        still.push((10.0, 0.0));
        let found = groups(&still).within(1.0, 0);
        let q = student(6.5).powi(2);
        assert!(near(found.high, q / (21.0 + q)) && near(found.low, -found.high));
    }

    #[test]
    fn a_few_large_losses_stretch_the_interval_down_and_leave_its_upper_end() {
        // Five of 100 tasks lost everything: mean -0.05, variance 0.0475, third moment -0.04275.
        // The t quantile is 1.98422, and 1.447 / 100 * 0.04275 / 0.0475 is added below.
        let mut lost = vec![0.0; 95];
        lost.extend([-1.0; 5]);
        let found = changes(&lost).within(1.0, 0);
        assert!((found.low + 0.106486).abs() < 1e-5, "{found:?}");
        assert!((found.high + 0.006537).abs() < 1e-5, "{found:?}");
        // The halves of uneven groups are stretched as well.
        let mut uneven = vec![(1.0, 0.0); 90];
        uneven.extend([(2.0, -2.0); 5]);
        let uneven = groups(&uneven);
        let ((low, high), found) = (uneven.of_halves(0), uneven.within(1.0, 0));
        assert!(
            found.low < low - 0.01 && near(found.high, high),
            "{found:?}"
        );
    }

    #[test]
    fn scores_that_vary_a_lot_have_the_textbook_interval() {
        // Half of 200 changes are 0.5 and half are -0.5, so nothing leans to one side.
        let found = changes(&[0.5, -0.5].repeat(100)).within(1.0, 0);
        let textbook = 1.971957 * 0.5 / 199.0_f64.sqrt();
        assert!((found.high - textbook).abs() < 1e-6);
        assert!(near(found.low, -found.high));
        // Halves of the same tasks come close to it: with one task more in one group, they are as
        // good as single ones. A 25th of the standard error is luck.
        let mut nearly = [(1.0, 0.5), (1.0, -0.5)].repeat(100);
        nearly.push((2.0, 0.0));
        let found = groups(&nearly).within(1.0, 0);
        for end in [found.high, -found.low] {
            assert!((end - textbook).abs() < 0.007, "{end} not {textbook}");
        }
    }

    #[test]
    fn numbers_without_a_limit_have_the_textbook_interval() {
        // Mean 3.5, standard deviation 1.870829, and a t quantile of 2.228 for 11 values.
        let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 3.0, 4.0, 3.0, 4.0, 3.5];
        let found = changes(&values).unlimited(7, 0).unwrap();
        let deviation = (values.iter().map(|v| (v - 3.5_f64).powi(2)).sum::<f64>() / 10.0).sqrt();
        assert!(near(found.value, 3.5));
        assert!(near(found.error, deviation / 11.0_f64.sqrt()));
        assert!((found.high - 3.5 - 2.228 * found.error).abs() < 1e-3);
        assert!(near(found.high - 3.5, 3.5 - found.low));
    }

    #[test]
    fn the_number_of_tasks_needed_follows_from_the_spread_and_the_margin() {
        // (1.963 + 0.8416)^2 * 0.25 / 0.05^2 = 786.6, wherever the mean is.
        let needed = |changes: Changes| changes.tasks_needed(1.0, 0.05);
        for middle in [0.0, -0.03, 0.2] {
            let found = needed(changes(&[middle + 0.5, middle - 0.5].repeat(30)));
            assert!((786.0..787.0 * 1.02).contains(&found), "{found}");
        }
        // Groups of three related tasks need three times as many.
        let one = needed(changes(&[0.5, -0.5].repeat(30)));
        let threes = needed(groups(&[(3.0, 1.5), (3.0, -1.5)].repeat(30)));
        assert!(near(threes, 3.0 * one));
    }

    #[test]
    fn uneven_groups_need_more_tasks() {
        // 20 single tasks that go up and down by 1, and a group of 10. That says as much as
        // 30^2 / (20 + 10^2) = 7.5 equal groups instead of 21. Groups have 30 / 21 tasks, so the
        // spread is 20 / 21 / that^2.
        let mut uneven = [(1.0, 1.0), (1.0, -1.0)].repeat(10);
        uneven.push((10.0, 0.0));
        let (size, share) = (30.0 / 21.0, 7.5 / 21.0);
        let spread = 20.0 / 21.0 / size / size;
        let enough = |n: f64| {
            let interval = student(n * share - 1.0) * (spread / (n - 1.0)).sqrt();
            interval + 0.8416 * (spread / n).sqrt() < 0.5
        };
        let found = groups(&uneven).tasks_needed(1.0, 0.5) / size;
        assert!(enough(found) && !enough(found / 1.03), "{found}");
    }

    #[test]
    fn a_few_large_changes_need_more_tasks() {
        // One change in ten is 0.9 up or down: a variance of 0.0729 and a third moment of 0.052488.
        let enough = |n: f64| {
            let interval = student(n - 1.0) * (0.0729 / (n - 1.0)).sqrt();
            let stretch = 1.447 * 0.052488 / 0.0729 / n;
            0.8416 * (0.0729 / n).sqrt() + interval + stretch < 0.1
        };
        for large in [0.9, -0.9] {
            let mut few = vec![0.0; 54];
            few.extend([large; 6]);
            let found = changes(&few).tasks_needed(1.0, 0.1);
            assert!(enough(found) && !enough(found / 1.03), "{found}");
        }
    }

    #[test]
    fn a_change_as_large_as_this_one_takes_the_tasks_that_show_it() {
        // 5 of 50 tasks were won and 20 lost: a mean of -0.3 with a spread of 0.5 around zero and of
        // 0.41 around the mean.
        let enough = |n: f64| {
            let value = -0.3 + 0.8416 * (0.41 / n).sqrt();
            contradicts(0.0, value, 0.5, n, student(n - 1.0))
        };
        let found = flipped(50, 5, 20).tasks_for_this_change(1.0);
        assert!(enough(found) && !enough(found / 1.03), "{found}");
        assert!(near(found, flipped(50, 20, 5).tasks_for_this_change(1.0)));
        // (1.99 + 0.8416)^2 * 0.25 / 0.3^2 = 22.3 for other scores, and a bit more with few tasks.
        let found = changes(&[-0.8, 0.2].repeat(30)).tasks_for_this_change(1.0);
        assert!((22.0..26.0).contains(&found), "{found}");
        // Most tasks lost 0.2 and a few won 0.7: a mean of -0.11, a variance of 0.0729 and a third
        // moment of 0.052488. The few gains stretch the interval towards zero.
        let enough = |n: f64| {
            let interval = student(n - 1.0) * (0.0729 / (n - 1.0)).sqrt();
            let high = -0.11 + 0.8416 * (0.0729 / n).sqrt() + interval;
            high + 1.447 * 0.052488 / 0.0729 / n < 0.0
        };
        let mut few_gains = vec![-0.2; 54];
        few_gains.extend([0.7; 6]);
        let found = changes(&few_gains).tasks_for_this_change(1.0);
        assert!(enough(found) && !enough(found / 1.03), "{found}");
    }

    #[test]
    fn the_number_of_tasks_needed_allows_for_both_answers() {
        for (up, down) in [(0, 0), (0, 1), (2, 3), (10, 15), (30, 20)] {
            let spread = (up + down) as f64 / 50.0;
            let enough = |n: f64| {
                let luck = |spread: f64| 0.8416 * (spread / n).sqrt();
                let quantile = student(n - 1.0);
                let lost = luck(spread.max(0.05)) - 0.05;
                contradicts(-0.05, -luck(spread), spread, n, quantile)
                    && contradicts(0.0, lost, spread.max(0.05), n, quantile)
            };
            let found = flipped(50, up, down).tasks_needed(1.0, 0.05);
            assert!(
                enough(found) && !enough(found / 1.03),
                "{up} {down}: {found}"
            );
        }
    }

    #[test]
    fn a_margin_of_nearly_nothing_does_not_search_for_ever() {
        assert!(flipped(50, 5, 5).tasks_needed(1.0, 1e-9) > 1e6);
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

    /// In how many of all ways to turn groups around the total change is as high as it is, and in how
    /// many as low, if `x` of it is no surprise in any task.
    fn turned(of: &[(f64, f64)], x: f64) -> [f64; 2] {
        let far: Vec<f64> = of
            .iter()
            .map(|(tasks, change)| change - x * tasks)
            .collect();
        let total = |ways: u32| -> f64 {
            let signs = far.iter().enumerate();
            signs
                .map(|(i, far)| if ways >> i & 1 == 1 { -far } else { *far })
                .sum()
        };
        let ways = 1u32 << of.len();
        let share = |is: &dyn Fn(f64) -> bool| {
            (0..ways).filter(|way| is(total(*way) - total(0))).count() as f64 / f64::from(ways)
        };
        [share(&|more| more >= -1e-9), share(&|more| more <= 1e-9)]
    }

    proptest! {
        #[test]
        fn the_interval_holds_what_turning_groups_around_does_not_rule_out(
            of in prop::collection::vec((1u8..9, -8i8..9), 1..10),
        ) {
            let of: Vec<(f64, f64)> = of.iter().map(|(n, c)| (f64::from(*n), f64::from(*c))).collect();
            let (low, high) = groups(&of).of_halves(0);
            for step in -90..=90 {
                let x = f64::from(step) / 10.0 + 0.037;
                let possible = turned(&of, x).iter().all(|share| *share > 0.025);
                prop_assert_eq!(low < x && x < high, possible, "{} in {} to {}", x, low, high);
            }
        }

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
            let found = flipped(n, up, down).within(1.0, 0);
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
            of in prop::collection::vec((1u8..5, -1.0..1.0f64), 1..60), seed: u64,
        ) {
            let side = |sign: f64| {
                let group = |(tasks, change): &(u8, f64)| {
                    (f64::from(*tasks), sign * change * f64::from(*tasks))
                };
                groups(&of.iter().map(group).collect::<Vec<_>>())
            };
            let tasks = |sign| side(sign).tasks_for_this_change(1.0);
            prop_assert!(near(tasks(1.0) / tasks(-1.0), 1.0));
            let (a, b) = (side(1.0).within(1.0, seed), side(-1.0).within(1.0, seed));
            prop_assert!(near(a.low, -b.high) && near(a.high, -b.low) && near(a.value, -b.value));
            prop_assert!(-1.0 <= a.low && a.low <= a.value && a.value <= a.high && a.high <= 1.0);
        }

        #[test]
        fn the_unit_of_the_scores_does_not_matter(
            seen in prop::collection::vec(-1.0..1.0f64, 5..60), unit in 0.1..1000.0f64,
        ) {
            let scaled: Vec<f64> = seen.iter().map(|c| c * unit).collect();
            let (one, other) = (changes(&seen).within(1.0, 0), changes(&scaled).within(unit, 0));
            prop_assert!((one.low * unit - other.low).abs() < 1e-9 * unit);
            prop_assert!((one.high * unit - other.high).abs() < 1e-9 * unit);
        }
    }
}
