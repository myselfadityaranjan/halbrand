use halbrand_anor::printable;
use thiserror::Error;

use crate::splits::SplitRole;

/// A result of this crate.
pub type WestfoldResult<T> = Result<T, WestfoldError>;

/// Why a study cannot be planned or split. Names in the messages can come from someone else, so
/// their invisible characters are shown as codes.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WestfoldError {
    /// The runs cannot be divided into parts like this.
    #[error("invalid split configuration: {}", printable(.detail))]
    InvalidConfig {
        /// Why not.
        detail: String,
    },

    /// The runs do not make up a study that can be planned.
    #[error("this design cannot be planned: {}", printable(.detail))]
    InvalidDesign {
        /// Why not.
        detail: String,
    },

    /// The study has no runs.
    #[error("the study has no runs yet; write the assignments first, then plan again")]
    NoTrials,

    /// The study has no runs that are left.
    #[error("every run of this study was withdrawn, so nothing is left to plan")]
    AllWithdrawn,

    /// The study has no run of a listed agent.
    #[error(
        "no run of a known agent is in this study, so there is nothing to compare; plan runs of \
         the agents under candidates as 'known', then plan again"
    )]
    NoKnownTrials,

    /// No run of a listed agent has both a label and a context record.
    #[error(
        "no run of a listed agent has both a label and a context record yet, so nothing says which \
         harnesses to compare; write both for at least one run, even if it has not happened yet, \
         then plan again"
    )]
    NothingToCompare,

    /// A run is planned as `known`, but its agent is not listed.
    #[error(
        "known trial {} is labelled '{}', which is not in candidates; list it there or plan the \
         trial as an outsider",
        printable(.trial_id), printable(.label)
    )]
    NotACandidate {
        /// The run.
        trial_id: String,
        /// Its agent.
        label: String,
    },

    /// A run is planned as `outsider`, but its agent is listed.
    #[error(
        "outsider trial {} is labelled '{}', which is in candidates",
        printable(.trial_id), printable(.label)
    )]
    OutsiderIsCandidate {
        /// The run.
        trial_id: String,
        /// Its agent.
        label: String,
    },

    /// A run lacks a field that `group_by` names, so nothing says which tasks it is related to.
    #[error(
        "group_by uses {}, but trial {} does not record it, and the other runs of task {} record \
         no value or several; record it for this trial, then plan again",
        printable(.field), printable(.trial_id), printable(.block_id)
    )]
    GroupNotRecorded {
        /// The field.
        field: String,
        /// The run.
        trial_id: String,
        /// Its task.
        block_id: String,
    },

    /// The study lacks more runs than anyone could collect, so something is recorded in the wrong
    /// place.
    #[error(
        "this study lacks {missing} runs, because every agent is expected to run its {tasks} tasks \
         under {runners} runners and {conditions} conditions; if the runner or the condition \
         differs from run to run, record that in another context field; otherwise study fewer \
         agents, runners or tasks at once"
    )]
    TooManyMissing {
        /// How many runs are missing.
        missing: usize,
        /// How many tasks there are.
        tasks: usize,
        /// How many harnesses there are.
        runners: usize,
        /// How many conditions there are.
        conditions: usize,
    },

    /// The table of parts has two rows for one run.
    #[error("trial {} has more than one row in the split table", printable(.trial_id))]
    TwoSplits {
        /// The run.
        trial_id: String,
    },

    /// The group is left out, because its name can be any text.
    #[error(
        "split leakage detected: trials '{}' ({}) and '{}' ({}) belong to one group, so they need \
         the same part of the study; correct the splits if you made them yourself, or make a new \
         study",
        printable(&.trials[0]), .roles[0].as_str(), printable(&.trials[1]), .roles[1].as_str()
    )]
    SplitLeakage {
        /// One run of each part.
        trials: [String; 2],
        /// The parts that these two runs are in.
        roles: [SplitRole; 2],
    },

    /// `study.toml` asks for other parts than those that the study has.
    #[error(
        "the splits were made with {}, but study.toml now says {}; make a new study to split the \
         trials differently",
        printable(.made_with), printable(.now)
    )]
    SettingsChanged {
        /// The settings that the parts were made with.
        made_with: String,
        /// The settings in `study.toml`.
        now: String,
    },

    /// The records changed in a way that contradicts the parts of the study.
    #[error(
        "the splits no longer fit the tables: {}. Undo that change, or make a new study to split \
         the trials again",
        printable(.what)
    )]
    TablesChanged {
        /// What does not fit, as a sentence.
        what: String,
    },

    /// You divided the tasks yourself, and some runs have no part.
    #[error(
        "{} have no row in the split table. Halbrand did not make these splits, so it cannot place \
         them: add a row for each with write_splits, with an excluded_reason to leave it out",
        printable(.trials)
    )]
    NoSuppliedSplit {
        /// How many runs, with examples.
        trials: String,
    },

    /// Nobody has planned the study yet.
    #[error("this study has no splits yet; run plan first")]
    NotSplit,

    /// Some runs came after the last plan.
    #[error(
        "no plan has placed {} yet, because they were added or labelled after the last one; run \
         plan again",
        printable(.trials)
    )]
    NotPlaced {
        /// How many runs, with examples.
        trials: String,
    },

    /// Some runs came after a model was tested.
    #[error(
        "{} were added after the test set was opened, so they can no longer join this study; take \
         them out again, or make a new study with all trials",
        printable(.trials)
    )]
    AddedAfterTest {
        /// How many runs, with examples.
        trials: String,
    },

    /// Someone asked the plan to stop.
    #[error("the plan was stopped before it was done")]
    Stopped,
}
