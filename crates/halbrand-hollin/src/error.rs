use halbrand_anor::AnorError;
use thiserror::Error;

pub type HollinResult<T> = Result<T, HollinError>;

/// Why models could not be trained, loaded or scored, and what to do about it.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum HollinError {
    #[error(transparent)]
    Incompatible(#[from] AnorError),

    #[error("unknown estimator '{found}'; expected one of: {expected}")]
    UnknownEstimator { found: String, expected: String },

    #[error("unsupported model format {found}; expected '{expected}'")]
    UnsupportedFormat {
        found: String,
        expected: &'static str,
    },

    #[error("malformed model file: {detail}")]
    MalformedModel { detail: String },

    #[error("trial {trial_id} has {found} feature values, but its view has {expected} features")]
    WrongFeatureCount {
        trial_id: String,
        expected: usize,
        found: usize,
    },

    #[error("no fit trial has enough evidence for {view}; plan a later cutoff or another view")]
    NoFitEvidence { view: String },

    #[error(
        "there are no fit trials to train on; run plan, and check that fit trials have labels"
    )]
    NoFitTrials,

    /// The design of the study rules training out, whatever the data say.
    #[error("{why}")]
    UnfitDesign { why: String },

    #[error(
        "refusing to train: {why}. Collect the missing trials, or allow a negative control \
         (allow_negative_control) to train a model that is labelled as one"
    )]
    Confounded { why: String },

    #[error("trial {trial_id} has no label, so it cannot be used for training")]
    NoLabel { trial_id: String },

    #[error("{estimator} needs fit trials of at least two agents, but all of them are {agent}")]
    OneAgent {
        estimator: &'static str,
        agent: String,
    },

    #[error("the logistic model did not settle; check the features for extreme values")]
    NotSettled,

    #[error(
        "the plan has no test trials of known agents, so there is nothing to score; make a new \
         study with more tasks"
    )]
    NoTestTrials,

    #[error(
        "all {withdrawn} test trials of known agents were withdrawn, so there is nothing to \
         score; make a new study with new test trials"
    )]
    AllTestTrialsWithdrawn { withdrawn: usize },

    #[error("{name} in study.toml changed since training, from {from} to {to}; train again")]
    SettingChanged {
        name: String,
        from: String,
        to: String,
    },

    #[error("model/{name}.json is not the model that report/fit.json describes; train again")]
    OtherModel { name: String },

    #[error(
        "the training data changed since training (its recordings, labels, context or splits), so \
         the test would not describe this study; train again"
    )]
    TrainingDataChanged,

    #[error("{reused} test trials were used to train the models; train again")]
    TestTrialsReused { reused: usize },

    #[error("no model called '{name}' was trained; run fit first, or choose one of: {trained}")]
    NotTrained { name: String, trained: String },

    #[error(
        "{run} was tested by an earlier version of Halbrand, which did not record what each \
         trial looked like; run test again before comparing it"
    )]
    OldEvaluation { run: String },

    #[error("cannot read the evaluation of {run}: {detail}; run test again")]
    MalformedEvaluation { run: String, detail: String },
}
