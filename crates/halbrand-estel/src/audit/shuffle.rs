//! Whether names that mean nothing would pass the audit too.
//!
//! In a table where nearly every trial has a key of its own, a lookup table "names" anything. So
//! the names are shuffled among the trials of each block in the same harness and condition, and
//! the shuffled tables are asked the same question. A pass says something about the agents only if
//! shuffled names do not reach it.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_math::Rng;
use rayon::prelude::*;

use super::answer::ShuffleCheck;
use super::evidence::{Evidence, PlannedTrial};
use super::{InputKind, Request};
use crate::error::EstelResult;
use crate::frontier::within_budget;
use crate::limits::{Limits, StopReason};

/// If names meant nothing, the right ones would beat all of 19 shuffles 1 time in 20.
const SHUFFLES: usize = 19;

/// The shuffled labels of the known trials. Every view is checked with the same ones.
pub(super) struct Shuffles<'a> {
    labels: Vec<Vec<Option<&'a str>>>,
}

impl<'a> Shuffles<'a> {
    pub fn new(known: &'a [PlannedTrial], seed: u64) -> Self {
        let mut cells: BTreeMap<(&str, &str, &str), Vec<usize>> = BTreeMap::new();
        for (i, trial) in known.iter().enumerate().filter(|(_, t)| t.label.is_some()) {
            let cell = (&*trial.block_id, &*trial.runner, &*trial.condition);
            cells.entry(cell).or_default().push(i);
        }
        let label = |i: usize| known[i].label.as_deref();
        cells.retain(|_, trials| {
            let agents: BTreeSet<_> = trials.iter().map(|&i| label(i)).collect();
            agents.len() > 1
        });
        if cells.is_empty() {
            return Self { labels: Vec::new() };
        }
        let mut rng = Rng::new(seed, 0);
        let labels = (0..SHUFFLES).map(|_| {
            let mut labels: Vec<_> = (0..known.len()).map(label).collect();
            for trials in cells.values() {
                let mut dealt: Vec<_> = trials.iter().map(|&i| label(i)).collect();
                rng.shuffle(&mut dealt);
                trials
                    .iter()
                    .zip(dealt)
                    .for_each(|(&i, new)| labels[i] = new);
            }
            labels
        });
        Self {
            labels: labels.collect(),
        }
    }

    /// How many of the shuffled tables meet the request. None if there is nothing to shuffle.
    pub fn check(
        &self,
        evidence: &Evidence<'a>,
        kind: InputKind,
        request: Request,
        limits: Limits<'_>,
    ) -> EstelResult<Option<ShuffleCheck>> {
        if self.labels.is_empty() {
            return Ok(None);
        }
        let limits = share_of(limits);
        let answers = self.labels.par_iter().map(|labels| {
            let table = evidence.table(kind, labels)?;
            let Request {
                target,
                budget,
                max_known_errors,
            } = request;
            Ok(within_budget(
                &table,
                max_known_errors,
                target,
                budget,
                limits,
            ))
        });
        let answers: Vec<Result<bool, StopReason>> = answers.collect::<EstelResult<_>>()?;
        Ok(Some(ShuffleCheck {
            shuffles: SHUFFLES,
            passed: answers.iter().filter(|&&answer| answer == Ok(true)).count(),
            undecided: answers.iter().filter(|answer| answer.is_err()).count(),
            stopped_by: answers.iter().find_map(|answer| answer.err()),
        }))
    }
}

/// What one shuffle may take, so that all of them take no longer than the table itself.
fn share_of(limits: Limits<'_>) -> Limits<'_> {
    Limits {
        work: limits.work / SHUFFLES as u64,
        time: limits.time.map(|time| time / SHUFFLES as u32),
        ..limits
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_shuffles_share_the_limits_of_the_table() {
        let limits = Limits {
            work: 1900,
            time: Some(Duration::from_secs(38)),
            ..Limits::default()
        };
        let share = share_of(limits);
        assert_eq!(
            (share.work, share.time),
            (100, Some(Duration::from_secs(2)))
        );
        assert_eq!(share_of(Limits::default()).time, None);
    }

    fn trial(id: usize, block: &str, runner: &str, label: Option<&str>) -> PlannedTrial {
        PlannedTrial {
            trial_id: id.to_string(),
            block_id: block.to_string(),
            label: label.map(String::from),
            runner: runner.to_string(),
            condition: "default".to_string(),
            terminal_status: "completed".to_string(),
            dropped_events: 0,
        }
    }

    #[test]
    fn names_only_move_within_a_block_and_a_harness() {
        let mut known = Vec::new();
        for block in ["b0", "b1", "b2"] {
            for (runner, names) in [("x", ["A", "A", "B"]), ("y", ["C", "D", "D"])] {
                for name in names {
                    known.push(trial(known.len(), block, runner, Some(name)));
                }
            }
            known.push(trial(known.len(), block, "x", None));
        }
        let shuffles = Shuffles::new(&known, 7).labels;
        assert_eq!(shuffles.len(), SHUFFLES);
        let original: Vec<_> = known.iter().map(|t| t.label.as_deref()).collect();
        for labels in &shuffles {
            for cell in 0..3 {
                let x = cell * 7;
                let mut first = labels[x..x + 3].to_vec();
                let mut second = labels[x + 3..x + 6].to_vec();
                first.sort_unstable();
                second.sort_unstable();
                assert_eq!(first, [Some("A"), Some("A"), Some("B")]);
                assert_eq!(second, [Some("C"), Some("D"), Some("D")]);
                assert_eq!(labels[x + 6], None);
            }
        }
        assert!(shuffles.iter().any(|labels| *labels != original));
        assert_eq!(shuffles, Shuffles::new(&known, 7).labels);
        assert_ne!(shuffles, Shuffles::new(&known, 8).labels);
    }

    #[test]
    fn names_stay_in_their_condition() {
        let mut known = [
            trial(0, "b0", "x", Some("A")),
            trial(1, "b0", "x", Some("B")),
        ];
        assert!(!Shuffles::new(&known, 1).labels.is_empty());
        known[1].condition = "slow".to_string();
        assert!(Shuffles::new(&known, 1).labels.is_empty());
    }

    #[test]
    fn nothing_is_shuffled_if_every_harness_saw_one_agent() {
        let known = [
            trial(0, "b0", "x", Some("A")),
            trial(1, "b0", "x", Some("A")),
            trial(2, "b0", "y", Some("B")),
            trial(3, "b1", "x", Some("B")),
        ];
        assert!(Shuffles::new(&known, 1).labels.is_empty());
    }
}
