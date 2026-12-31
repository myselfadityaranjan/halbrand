use halbrand_anor::text::printable;
use halbrand_anor::AnorError;
use thiserror::Error;

use crate::compare::Change;

/// A result of this crate.
pub type HollinResult<T> = Result<T, HollinError>;

/// Why models could not be trained, loaded or scored, and what to do about it.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum HollinError {
    /// The features do not fit the model, or a record is not valid.
    #[error(transparent)]
    Incompatible(#[from] AnorError),

    /// No kind of model has this name.
    #[error("unknown estimator '{found}'; expected one of: {expected}")]
    UnknownEstimator {
        /// The name.
        found: String,
        /// The names of all kinds.
        expected: String,
    },

    /// Another version of Halbrand wrote the model, in another file format.
    #[error("unsupported model format {found}; expected '{expected}'")]
    UnsupportedFormat {
        /// The format of the file.
        found: String,
        /// The format that this version reads.
        expected: &'static str,
    },

    /// The file of a model is damaged.
    #[error("malformed model file: {detail}")]
    MalformedModel {
        /// What is wrong with it.
        detail: String,
    },

    /// A run has more or fewer numbers than its view has features.
    #[error("trial {trial_id} has {found} feature values, but its view has {expected} features")]
    WrongFeatureCount {
        /// The run.
        trial_id: String,
        /// How many features the view has.
        expected: usize,
        /// How many numbers the run has.
        found: usize,
    },

    /// No run in the part `fit` shows enough to learn from.
    #[error("no fit trial has enough evidence for {view}; plan a later cutoff or another view")]
    NoFitEvidence {
        /// The view and the cutoff.
        view: String,
    },

    /// The part `fit` has no labelled run.
    #[error(
        "there are no fit trials to train on; run plan, and check that fit trials have labels"
    )]
    NoFitTrials,

    /// The design of the study rules training out, whatever the data say.
    #[error("{why}")]
    UnfitDesign {
        /// What rules it out.
        why: String,
    },

    /// Some agents share no harness with the others, so a model could learn the harness instead.
    #[error(
        "refusing to train: {why}. Collect the missing trials, or allow a negative control \
         (allow_negative_control) to train a model that is labelled as one"
    )]
    Confounded {
        /// Which agents or harnesses, as part of a sentence.
        why: String,
    },

    /// Nobody recorded which agent made a run that a model should learn from.
    #[error("trial {trial_id} has no label, so it cannot be used for training")]
    NoLabel {
        /// The run.
        trial_id: String,
    },

    /// All runs in the part `fit` are from one agent.
    #[error("{estimator} needs fit trials of at least two agents, but all of them are {agent}")]
    OneAgent {
        /// The model that needs two.
        estimator: &'static str,
        /// The agent.
        agent: String,
    },

    /// The program asked the training to stop.
    #[error("the training was stopped before it was done")]
    Stopped,

    /// The search for the best weights did not end.
    #[error("the logistic model did not settle; check the features for extreme values")]
    NotSettled,

    /// The part `test` has no run of a listed agent.
    #[error(
        "the plan has no test trials of known agents, so there is nothing to score; make a new \
         study with more tasks"
    )]
    NoTestTrials,

    /// The part `test` has no run of a listed agent that is left.
    #[error(
        "all {withdrawn} test trials of known agents were withdrawn, so there is nothing to \
         score; make a new study with new test trials"
    )]
    AllTestTrialsWithdrawn {
        /// How many were withdrawn.
        withdrawn: usize,
    },

    /// `study.toml` has another value than when the models were trained.
    #[error(
        "{} in study.toml changed since training, {change}; train again",
        printable(.name)
    )]
    SettingChanged {
        /// The setting.
        name: String,
        /// Both values.
        change: Change,
    },

    /// The file of a model is not the one that was trained last.
    #[error("model/{name}.json is not the model that report/fit.json describes; train again")]
    OtherModel {
        /// The model.
        name: String,
    },

    /// The runs behind the models are not as they were when the models were trained.
    #[error(
        "the training data changed since training (its recordings, labels, context or splits), so \
         the test would not describe this study; train again"
    )]
    TrainingDataChanged,

    /// Runs in the part `test` were used for training.
    #[error("{reused} test trials were used to train the models; train again")]
    TestTrialsReused {
        /// How many.
        reused: usize,
    },

    /// The model that should be tested was not trained.
    #[error("no model called '{name}' was trained; run fit first, or choose one of: {trained}")]
    NotTrained {
        /// The model.
        name: String,
        /// The models that were trained.
        trained: String,
    },

    /// The result of a test cannot be read.
    #[error("cannot read the evaluation of {run}: {detail}; run test again")]
    MalformedEvaluation {
        /// The study that it belongs to.
        run: String,
        /// What is wrong with it.
        detail: String,
    },
}
