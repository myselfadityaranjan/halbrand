use halbrand_anor::printable;
use thiserror::Error;

use crate::splits::SplitRole;

pub type WestfoldResult<T> = Result<T, WestfoldError>;

/// Why a study cannot be planned or split. Names in the messages can come from someone else, so
/// their invisible characters are shown as codes.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WestfoldError {
    #[error("invalid split configuration: {}", printable(.detail))]
    InvalidConfig { detail: String },

    #[error("this design cannot be planned: {}", printable(.detail))]
    InvalidDesign { detail: String },

    #[error("the study has no runs yet; write the assignments first, then plan again")]
    NoTrials,

    #[error("every run of this study was withdrawn, so nothing is left to plan")]
    AllWithdrawn,

    #[error(
        "no run of a known agent is in this study, so there is nothing to compare; plan runs of \
         the agents under candidates as 'known', then plan again"
    )]
    NoKnownTrials,

    #[error(
        "no run of a listed agent has both a label and a context record yet, so nothing says which \
         harnesses to compare; write both for at least one run, even if it has not happened yet, \
         then plan again"
    )]
    NothingToCompare,

    #[error(
        "known trial {} is labelled '{}', which is not in candidates; list it there or plan the \
         trial as an outsider",
        printable(.trial_id), printable(.label)
    )]
    NotACandidate { trial_id: String, label: String },

    #[error(
        "outsider trial {} is labelled '{}', which is in candidates",
        printable(.trial_id), printable(.label)
    )]
    OutsiderIsCandidate { trial_id: String, label: String },

    #[error(
        "group_by uses {}, but trial {} does not record it, and the other runs of task {} record \
         no value or several; record it for this trial, then plan again",
        printable(.field), printable(.trial_id), printable(.block_id)
    )]
    GroupNotRecorded {
        field: String,
        trial_id: String,
        block_id: String,
    },

    #[error(
        "this study lacks {missing} runs, because every agent is expected to run its {tasks} tasks \
         under {runners} runners and {conditions} conditions; if the runner or the condition \
         differs from run to run, record that in another context field; otherwise study fewer \
         agents, runners or tasks at once"
    )]
    TooManyMissing {
        missing: usize,
        tasks: usize,
        runners: usize,
        conditions: usize,
    },

    #[error("trial {} has more than one row in the split table", printable(.trial_id))]
    TwoSplits { trial_id: String },

    /// The group is left out, because its name can be any text.
    #[error(
        "split leakage detected: trials '{}' ({}) and '{}' ({}) belong to one group, so they need \
         the same part of the study; correct the splits if you made them yourself, or make a new \
         study",
        printable(&.trials[0]), .roles[0].as_str(), printable(&.trials[1]), .roles[1].as_str()
    )]
    SplitLeakage {
        trials: [String; 2],
        roles: [SplitRole; 2],
    },

    #[error(
        "the splits were made with {}, but study.toml now says {}; make a new study to split the \
         trials differently",
        printable(.made_with), printable(.now)
    )]
    SettingsChanged { made_with: String, now: String },

    #[error(
        "the splits no longer fit the tables: {}. Undo that change, or make a new study to split \
         the trials again",
        printable(.what)
    )]
    TablesChanged { what: String },

    #[error(
        "{} have no row in the split table. Halbrand did not make these splits, so it cannot place \
         them: add a row for each with write_splits, with an excluded_reason to leave it out",
        printable(.trials)
    )]
    NoSuppliedSplit { trials: String },

    #[error("this study has no splits yet; run plan first")]
    NotSplit,

    #[error(
        "no plan has placed {} yet, because they were added or labelled after the last one; run \
         plan again",
        printable(.trials)
    )]
    NotPlaced { trials: String },

    #[error(
        "{} were added after the test set was opened, so they can no longer join this study; take \
         them out again, or make a new study with all trials",
        printable(.trials)
    )]
    AddedAfterTest { trials: String },
}
