//! The mean change over tasks, and which true changes it leaves possible.

use crate::estimate::{student, Estimate};

/// With fewer groups of related tasks than this, even a change in all of them could be chance.
const LEAST_GROUPS: f64 = 5.0;
/// In four of five studies, luck moves the mean by less than this many standard errors to one side.
const FOUR_IN_FIVE: f64 = 0.8416;
/// How far a few large changes on one side stretch the interval there: (1 + 2 z^2) / 6 for the 95%
/// quantile z of the normal distribution (Johnson, 1978).
const LEAN: f64 = 1.447;
/// More groups than anyone will ever run.
const MOST_GROUPS: f64 = 1e12;

/// What the change of one task can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// All or nothing: one run of each version, which is solved or not.
    YesNo,
    /// Anything in between: other scores, and the means of repeated runs.
    Graded,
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

    /// How far each group is from a mean change of `middle`, measured in groups of the usual size.
    fn distances(&self, middle: f64) -> impl Iterator<Item = f64> + '_ {
        let usual = self.tasks / self.count();
        self.groups
            .iter()
            .map(move |g| (g.change - middle * g.tasks) / usual)
    }

    /// How much the changes vary: around zero for yes and no, where a true change shows in how many
    /// tasks change at all, and else around their mean.
    fn spread(&self, kind: Kind) -> f64 {
        let middle = match kind {
            Kind::YesNo => 0.0,
            Kind::Graded => self.mean(),
        };
        self.distances(middle).map(|d| d * d).sum::<f64>() / self.count()
    }

    /// How far a few large changes on one side stretch the interval to that side, times the number of
    /// groups.
    fn lean(&self, kind: Kind) -> f64 {
        let power = |n| self.distances(self.mean()).map(|d| d.powi(n)).sum::<f64>();
        match (kind, power(2)) {
            (Kind::Graded, squares) if squares > 0.0 => LEAN * power(3) / squares,
            _ => 0.0,
        }
    }

    /// The mean and its 95% interval, if results are at most `range` apart.
    pub fn within(&self, range: f64, kind: Kind) -> Estimate {
        let (value, n) = (self.mean(), self.count());
        let (spread, independent) = (self.spread(kind), self.independent());
        let (low, high) = if independent < LEAST_GROUPS {
            (-range, range)
        } else {
            let (low, high) = limits(kind, value / range, spread / range / range, n, independent);
            // The other side stays, because a few changes can lean to one side by chance.
            let lean = self.lean(kind) / n;
            (low * range + lean.min(0.0), high * range + lean.max(0.0))
        };
        Estimate {
            value,
            error: (spread / n).sqrt(),
            low: low.max(-range).min(value),
            high: high.min(range).max(value),
        }
    }

    /// The mean and its 95% interval, for numbers without a limit.
    pub fn unlimited(&self) -> Option<Estimate> {
        let independent = self.independent();
        if independent < LEAST_GROUPS {
            return None;
        }
        let value = self.mean();
        let error = (self.spread(Kind::Graded) / (self.count() - 1.0)).sqrt();
        let half = student(independent - 1.0) * error;
        Some(Estimate {
            value,
            error,
            low: value - half,
            high: value + half,
        })
    }

    /// About how many tasks tell a loss of `margin` from no loss at all, four times in five each, if
    /// the changes keep the spread that they have.
    pub fn tasks_needed(&self, range: f64, kind: Kind, margin: f64) -> f64 {
        let (spread, margin) = (self.spread(kind) / range / range, margin / range);
        let lean = self.lean(kind) / range;
        let after_a_loss = match kind {
            // To solve 5 points less, a version must fail on 5 tasks in 100 at least.
            Kind::YesNo => spread.max(margin),
            Kind::Graded => spread,
        };
        self.least_tasks(|n, independent| {
            let luck = |spread: f64| FOUR_IN_FIVE * (spread / n).sqrt();
            let (low, _) = limits(kind, -luck(spread), spread, n, independent);
            let value = luck(after_a_loss) - margin;
            let (_, high) = limits(kind, value, after_a_loss, n, independent);
            low + lean.min(0.0) / n > -margin && high + lean.max(0.0) / n < 0.0
        })
    }

    /// About how many tasks show that there is a change at all, four times in five, if the true one is
    /// as large as this one.
    pub fn tasks_for_this_change(&self, range: f64, kind: Kind) -> f64 {
        // A gain is as hard to see as a loss of the same size.
        let (loss, lean) = match self.mean() {
            mean if mean > 0.0 => (-mean / range, -self.lean(kind) / range),
            mean => (mean / range, self.lean(kind) / range),
        };
        let spread = self.spread(kind) / range / range;
        let around = self.spread(Kind::Graded) / range / range;
        self.least_tasks(|n, independent| {
            let value = loss + FOUR_IN_FIVE * (around / n).sqrt();
            let (_, high) = limits(kind, value, spread, n, independent);
            high + lean.max(0.0) / n < 0.0
        })
    }

    /// The smallest number of tasks that is enough. `enough` gets the number of groups, and how many
    /// of equal size would say as much.
    fn least_tasks(&self, enough: impl Fn(f64, f64) -> bool) -> f64 {
        let share = self.independent() / self.count();
        let mut n = LEAST_GROUPS / share;
        while !enough(n, n * share) && n < MOST_GROUPS {
            n *= 1.02;
        }
        n * self.tasks / self.count()
    }
}

/// The true changes that do not contradict a mean change of `value` in `n` groups, where results
/// are at most 1 apart.
///
/// For yes and no, a true change contradicts it if it is too many standard errors away. The standard
/// error follows from the spread that was seen and from the spread that the true change would bring:
/// a version that loses 5 points more must fail in at least 5% more of the groups. That makes this a
/// score interval, like Wilson's for one proportion and Tango's for two.
///
/// Otherwise, it is the interval of Student's t test, but never narrower than the one for yes and no
/// where nothing changed. So a loss of everything on a few tasks is not ruled out before there were
/// enough tasks to see one.
fn limits(kind: Kind, value: f64, spread: f64, n: f64, independent: f64) -> (f64, f64) {
    let quantile = student(independent - 1.0);
    let least = |value, spread| least(value, spread, n, quantile);
    match kind {
        Kind::YesNo => (least(value, spread), -least(-value, spread)),
        Kind::Graded => {
            let half = (quantile * (spread / (n - 1.0)).sqrt()).max(-least(0.0, 0.0));
            (value - half, value + half)
        }
    }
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

    use super::Kind::{Graded, YesNo};
    use super::*;

    fn one_task(change: f64) -> Group {
        Group { tasks: 1.0, change }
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
            let low = least(-lost / n, lost / n, n, quantile);
            assert!(near(-low, middle + half), "{lost} of {n}: {low}");
        }
    }

    #[test]
    fn it_takes_76_tasks_to_rule_out_a_loss_of_five_points_if_nothing_changed() {
        for kind in [YesNo, Graded] {
            let low = |n| flipped(n, 0, 0).within(1.0, kind).low;
            assert!(low(75) < -0.05 && low(76) > -0.05);
            assert!(low(37) < -0.1 && low(38) > -0.1);
        }
    }

    #[test]
    fn seven_tasks_that_all_got_worse_are_enough_and_six_are_not() {
        assert!(flipped(6, 0, 6).within(1.0, YesNo).high > 0.0);
        assert!(flipped(7, 0, 7).within(1.0, YesNo).high < 0.0);
    }

    #[test]
    fn fewer_than_five_independent_groups_say_nothing() {
        let whole = |changes: Changes| {
            let found = changes.within(1.0, YesNo);
            (found.low, found.high) == (-1.0, 1.0) && changes.unlimited().is_none()
        };
        assert!(whole(flipped(4, 0, 4)));
        assert!(!whole(flipped(5, 0, 5)));
        // One group holds most tasks, so ten groups are worth less than two.
        let mut uneven = vec![one_task(-1.0); 9];
        uneven.push(Group {
            tasks: 50.0,
            change: -50.0,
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
            });
            Changes::new(groups)
        };
        assert_eq!(with(20.0).within(1.0, YesNo).high, 1.0);
        // Every task got worse, so the high end x solves n (1 + x)^2 = q (s - x^2).
        let high = with(10.0).within(1.0, YesNo).high;
        let (n, q) = (21.0, student(6.5).powi(2));
        let spread = (20.0 + 100.0) / (30.0 / 21.0_f64).powi(2) / 21.0;
        assert!(near(n * (1.0 + high).powi(2), q * (spread - high * high)));
        // The error is that of the mean: the square root of 120, for 30 tasks.
        assert!(near(
            with(10.0).within(1.0, YesNo).error,
            120.0_f64.sqrt() / 30.0
        ));
    }

    #[test]
    fn a_small_loss_on_every_task_does_not_rule_out_a_large_one_on_a_few() {
        // No loss of everything was seen in 60 tasks, but one task in 20 may still bring one.
        let loss = |n: usize, by: f64| changes(&vec![-by; n]).within(1.0, Graded);
        let found = loss(60, 0.01);
        assert!(found.low < -0.05 && found.high > 0.0, "{found:?}");
        let (n, q) = (60.0, student(59.0).powi(2));
        assert!(near(found.high, q / (n + q) - 0.01));
        assert!(loss(100, 0.01).low > -0.05);
        assert!(loss(60, 0.07).high < 0.0);
    }

    #[test]
    fn a_few_large_losses_stretch_the_interval_down_and_leave_its_upper_end() {
        // Five of 100 tasks lost everything: mean -0.05, variance 0.0475, third moment -0.04275.
        // The t quantile is 1.98422, and 1.447 / 100 * 0.04275 / 0.0475 is added below.
        let mut lost = vec![0.0; 95];
        lost.extend([-1.0; 5]);
        let found = changes(&lost).within(1.0, Graded);
        assert!((found.low + 0.106486).abs() < 1e-5, "{found:?}");
        assert!((found.high + 0.006537).abs() < 1e-5, "{found:?}");
    }

    #[test]
    fn scores_that_vary_a_lot_have_the_textbook_interval() {
        // Half of 200 changes are 0.5 and half are -0.5, so nothing leans to one side.
        let found = changes(&[0.5, -0.5].repeat(100)).within(1.0, Graded);
        assert!((found.high - 1.971957 * 0.5 / 199.0_f64.sqrt()).abs() < 1e-6);
        assert!(near(found.low, -found.high));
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
    fn numbers_of_related_tasks_have_a_wider_interval() {
        // 20 single tasks that go up and down by 1, and a group of 10 without a change. That says
        // as much as 7.5 equal groups, and the mean has an error of sqrt(20 / 900 * 21 / 20).
        let mut groups: Vec<Group> = [1.0, -1.0].repeat(10).into_iter().map(one_task).collect();
        groups.push(Group {
            tasks: 10.0,
            change: 0.0,
        });
        let found = Changes::new(groups).unlimited().unwrap();
        assert!(near(found.value, 0.0));
        assert!(near(found.error, (21.0_f64 / 900.0).sqrt()));
        assert!(near(found.high, student(6.5) * found.error) && near(found.low, -found.high));
    }

    #[test]
    fn the_number_of_tasks_needed_follows_from_the_spread_and_the_margin() {
        // (1.963 + 0.8416)^2 * 0.25 / 0.05^2 = 786.6, wherever the mean is.
        let needed = |changes: Changes| changes.tasks_needed(1.0, Graded, 0.05);
        for middle in [0.0, -0.03, 0.2] {
            let found = needed(changes(&[middle + 0.5, middle - 0.5].repeat(30)));
            assert!((786.0..787.0 * 1.02).contains(&found), "{found}");
        }
        // Groups of three related tasks need three times as many.
        let one = needed(changes(&[0.5, -0.5].repeat(30)));
        let threes = [1.5, -1.5].repeat(30).into_iter();
        let threes = threes.map(|change| Group { tasks: 3.0, change });
        assert!(near(needed(Changes::new(threes.collect())), 3.0 * one));
    }

    #[test]
    fn uneven_groups_need_more_tasks() {
        // 20 single tasks that go up and down by 1, and a group of 10. That says as much as 7.5
        // equal groups instead of 21. Groups have 30 / 21 tasks, so the spread is 20 / 21 / that^2.
        let mut groups: Vec<Group> = [1.0, -1.0].repeat(10).into_iter().map(one_task).collect();
        groups.push(Group {
            tasks: 10.0,
            change: 0.0,
        });
        let (size, share) = (30.0 / 21.0, 7.5 / 21.0);
        let spread = 20.0 / 21.0 / size / size;
        let enough = |n: f64| {
            let interval = student(n * share - 1.0) * (spread / (n - 1.0)).sqrt();
            interval + 0.8416 * (spread / n).sqrt() < 0.5
        };
        let found = Changes::new(groups).tasks_needed(1.0, Graded, 0.5) / size;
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
            let found = changes(&few).tasks_needed(1.0, Graded, 0.1);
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
        let found = flipped(50, 5, 20).tasks_for_this_change(1.0, YesNo);
        assert!(enough(found) && !enough(found / 1.03), "{found}");
        assert!(near(
            found,
            flipped(50, 20, 5).tasks_for_this_change(1.0, YesNo)
        ));
        // (1.99 + 0.8416)^2 * 0.25 / 0.3^2 = 22.3 for other scores, and a bit more with few tasks.
        let found = changes(&[-0.8, 0.2].repeat(30)).tasks_for_this_change(1.0, Graded);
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
        let found = changes(&few_gains).tasks_for_this_change(1.0, Graded);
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
            let found = flipped(50, up, down).tasks_needed(1.0, YesNo, 0.05);
            assert!(
                enough(found) && !enough(found / 1.03),
                "{up} {down}: {found}"
            );
        }
    }

    #[test]
    fn a_margin_of_nearly_nothing_does_not_search_for_ever() {
        assert!(flipped(50, 5, 5).tasks_needed(1.0, YesNo, 1e-9) > 1e6);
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
            let found = flipped(n, up, down).within(1.0, YesNo);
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
            groups in prop::collection::vec((1u8..5, -1.0..1.0f64), 1..60),
        ) {
            let side = |sign: f64| {
                let group = |(tasks, change): &(u8, f64)| Group {
                    tasks: f64::from(*tasks),
                    change: sign * change * f64::from(*tasks),
                };
                Changes::new(groups.iter().map(group).collect())
            };
            let tasks = |sign| side(sign).tasks_for_this_change(1.0, Graded);
            prop_assert!(near(tasks(1.0) / tasks(-1.0), 1.0));
            let (a, b) = (side(1.0).within(1.0, Graded), side(-1.0).within(1.0, Graded));
            prop_assert!(near(a.low, -b.high) && near(a.high, -b.low) && near(a.value, -b.value));
            prop_assert!(-1.0 <= a.low && a.low <= a.value && a.value <= a.high && a.high <= 1.0);
        }

        #[test]
        fn the_unit_of_the_scores_does_not_matter(
            changes_seen in prop::collection::vec(-1.0..1.0f64, 5..60), unit in 0.1..1000.0f64,
        ) {
            let scaled: Vec<f64> = changes_seen.iter().map(|c| c * unit).collect();
            let (one, other) = (changes(&changes_seen).within(1.0, Graded), changes(&scaled).within(unit, Graded));
            prop_assert!((one.low * unit - other.low).abs() < 1e-9 * unit);
            prop_assert!((one.high * unit - other.high).abs() < 1e-9 * unit);
        }
    }
}
