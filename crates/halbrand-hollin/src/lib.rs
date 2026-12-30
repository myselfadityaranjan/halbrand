//! Models that name agents by their behaviour, and the rules for believing them.
//!
//! A model learns from the `fit` trials. Its gate is calibrated on other trials and stays closed
//! unless naming is worth more than silence and unknown agents are rarely named. Models are
//! compared on `selection` trials and scored once on the sealed `test` trials.

mod compare;
mod error;
mod estimator;
mod features;
mod gate;
mod interval;
mod linear;
mod model;
mod numeric;
mod scorecard;
mod shortcut;
mod slices;
mod study;
mod text;
mod tree;
mod trial;

pub use compare::{compare_runs, Change, Comparison, Counts, LeftOut, PairedTest, Run};
pub use error::{HollinError, HollinResult};
pub use estimator::{EstimatorName, ModelInput};
pub use gate::{Calibration, GateRules, GateStatus, LimitCheck, Named, ScoreLimits, Scored};
pub use interval::{share_interval, Interval, IntervalMethod};
pub use model::{Decision, FitTrials, GateReport, Model, Reason, RuleReport, MODEL_FORMAT};
pub use scorecard::{
    AgentScore, JointSuccess, KnownScore, Outcome, OutsiderScore, PairedSensitivity, Reliability,
    ReliabilityBin, ScoreCalibration, Scorecard, ScoredTrial, Uncertainty, WithdrawnTrial,
};
pub use shortcut::{setup_shortcut, SetupRow};
pub use slices::{KnownCounts, OutsiderCounts, Slice, Slices, WideField};
pub use study::{
    fit_models, why_evaluation_is_stale, Cutoff, EvaluationReport, FitReport, FitRequest,
    FittedModel, GateSettings, ModelResult, Prediction, SealedTest, SelectedBecause,
    SelectionResult, Settings, StoredModel, TestRequest, TestSet,
};
pub use text::markdown_lines;
pub use trial::{
    count_by_agent, recording_digest, records_digest, OutsiderAgent, Trial, TrialRecord,
};
