//! Tells whether a comparison between AI agents could be about the harness they ran in, and whether
//! a new version of an agent is worse than the old one ([`diff`]).

// Whoever gets a value from here can also name its type.
#![warn(unnameable_types, missing_docs)]

mod check;
pub mod diff;
mod estimate;
mod paired;
mod questions;
mod report;
mod runs;
mod table;
mod trials;
mod watch;

pub use check::{check, check_watched, Effort, Study, MIN_TASKS, NOTABLE};
pub use estimate::Estimate;
pub use report::{
    Answer, AtCutoff, Comparison, HarnessEffect, LengthAlone, LostRuns, NotCompared, OutlyingScore,
    Report, ScoreComparison, ScoreVerdict, TooFewScores, Verdict, WholeRuns,
};
pub use runs::{CheckError, Measure, Run};
pub use trials::{Trial, Trials};
pub use watch::Watch;
