//! Tells whether a comparison between AI agents could be about the harness they ran in.

mod check;
mod estimate;
mod logistic;
mod paired;
mod report;
mod rng;
mod runs;
mod trials;

pub use check::{check, Effort, Study, MIN_TASKS, NOTABLE};
pub use estimate::Estimate;
pub use report::{
    Answer, AtCutoff, Comparison, HarnessEffect, Report, ScoreComparison, ScoreVerdict, Verdict,
};
pub use runs::{CheckError, Measure, Run};
pub use trials::{Trial, Trials};
