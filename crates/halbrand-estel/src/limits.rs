//! Limits on a solve. Work is counted in steps, so a solve gives the same answer on every machine.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// About ten seconds on a laptop, and enough for every table of the public SWE-bench study, even if
/// one known trial in ten may get a wrong name. Hundreds of blocks that compete for few keys can
/// need more.
pub const DEFAULT_WORK_LIMIT: u64 = 5_000_000_000;

const STEPS_BETWEEN_LOOKS: u64 = 1 << 20;

/// When a solve must stop and report what it has proved.
#[derive(Debug, Clone, Copy)]
pub struct Limits<'a> {
    /// Steps of work. This limit gives the same result on every run.
    pub work: u64,
    /// A safety stop for slow machines. The report says if it was needed.
    pub time: Option<Duration>,
    /// Lets the caller stop a solve from another thread.
    pub cancel: Option<&'a AtomicBool>,
}

impl Default for Limits<'_> {
    fn default() -> Self {
        Self {
            work: DEFAULT_WORK_LIMIT,
            time: None,
            cancel: None,
        }
    }
}

/// Why some points were left unproved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum StopReason {
    /// The table is too wide to enumerate, and the search was not allowed.
    EnumerationLimit,
    /// The limit on the work was reached.
    WorkLimit,
    /// The limit on the time was reached, or the caller stopped it.
    TimeLimit,
}

/// Counts the work of one solve.
pub(crate) struct Meter<'a> {
    used: u64,
    limit: u64,
    next_look: u64,
    deadline: Option<Instant>,
    cancel: Option<&'a AtomicBool>,
    out_of_time: bool,
}

impl<'a> Meter<'a> {
    pub fn start(limits: Limits<'a>) -> Self {
        let mut meter = Self {
            used: 0,
            limit: limits.work,
            next_look: 0,
            deadline: limits.time.and_then(|t| Instant::now().checked_add(t)),
            cancel: limits.cancel,
            out_of_time: false,
        };
        meter.spend(0);
        meter
    }

    pub fn spend(&mut self, steps: usize) {
        self.used = self.used.saturating_add(steps as u64);
        if self.used >= self.next_look && !self.out_of_time {
            self.next_look = self.used.saturating_add(STEPS_BETWEEN_LOOKS);
            self.out_of_time = self.deadline.is_some_and(|end| Instant::now() >= end)
                || self.cancel.is_some_and(|stop| stop.load(Ordering::Relaxed));
        }
    }

    pub fn used(&self) -> u64 {
        self.used
    }

    pub fn left(&self) -> u64 {
        if self.out_of_time {
            0
        } else {
            self.limit.saturating_sub(self.used)
        }
    }

    pub fn reason(&self) -> StopReason {
        if self.out_of_time {
            StopReason::TimeLimit
        } else {
            StopReason::WorkLimit
        }
    }
}
