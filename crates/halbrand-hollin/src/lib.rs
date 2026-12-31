//! Models that name agents by their behaviour, and the rules for believing them.

#![warn(unnameable_types)]

//!
//! A model learns from the `fit` trials. Its gate is calibrated on other trials and stays closed
//! unless naming is worth more than silence and unknown agents are rarely named. Models are
//! compared on `selection` trials and scored once on the sealed `test` trials.

mod compare;
pub mod continuity;
mod error;
mod estimator;
mod features;
mod gate;
mod linear;
mod model;
mod scorecard;
mod slices;
mod stale;
mod study;
mod text;
mod tree;
mod trial;

pub use compare::{
    compare_runs, Change, ComparisonReport, Counts, LeftOut, OutsiderComparison, PairedTest, Run,
    TrainingData,
};
pub use error::{HollinError, HollinResult};
pub use estimator::{EstimatorName, ModelInput};
pub use gate::{Calibration, GateRules, GateStatus, LimitCheck, Named, ScoreLimits, Scored};
pub use model::{Decision, FitTrials, GateReport, Model, Reason, RuleReport, MODEL_FORMAT};
pub use scorecard::{
    AgentScore, JointSuccess, KnownScore, LeftOutTrial, Outcome, OutsiderScore, PairedSensitivity,
    Reliability, ReliabilityBin, ScoreCalibration, Scorecard, ScoredTrial, Uncertainty,
    WithdrawnTrial,
};
pub use slices::{KnownCounts, OutsiderCounts, Slice, Slices, WideField};
pub use stale::{Stale, StoredEvaluation};
pub use study::{
    fit_models, fit_models_until, Cutoff, Design, EvaluationReport, FitReport, FitRequest,
    FittedModel, GateSettings, ModelResult, Prediction, SealedTest, SelectedBecause,
    SelectionResult, Settings, StoredModel, StudySettings, TestRequest, TestSet,
};
pub use text::markdown_lines;
pub use trial::{
    count_by_agent, recording_digest, records_digest, OutsiderAgent, Trial, TrialRecord,
};
