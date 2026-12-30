use thiserror::Error;

use crate::splits::SplitRole;

pub type WestfoldResult<T> = Result<T, WestfoldError>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WestfoldError {
    #[error("invalid split configuration: {detail}")]
    InvalidConfig { detail: String },

    #[error("this design cannot be planned: {detail}")]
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
        "known trial {trial_id} is labelled '{label}', which is not in candidates; list it there \
         or plan the trial as an outsider"
    )]
    NotACandidate { trial_id: String, label: String },

    #[error("outsider trial {trial_id} is labelled '{label}', which is in candidates")]
    OutsiderIsCandidate { trial_id: String, label: String },

    #[error(
        "group_by uses {field}, but trial {trial_id} does not record it, and the other runs of \
         task {block_id} record no value or several; record it for this trial, then plan again"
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

    #[error("trial {trial_id} has more than one row in the split table")]
    TwoSplits { trial_id: String },

    /// The group is left out, because its name can be any text.
    #[error(
        "split leakage detected: trials '{}' ({}) and '{}' ({}) belong to one group, so they need \
         the same part of the study; correct the splits if you made them yourself, or make a new \
         study",
        .trials[0], .roles[0].as_str(), .trials[1], .roles[1].as_str()
    )]
    SplitLeakage {
        trials: [String; 2],
        roles: [SplitRole; 2],
    },

    #[error(
        "the splits were made with {made_with}, but study.toml now says {now}; make a new study \
         to split the trials differently"
    )]
    SettingsChanged { made_with: String, now: String },

    #[error(
        "the splits no longer fit the tables: {what}. Undo that change, or make a new study to \
         split the trials again"
    )]
    TablesChanged { what: String },

    #[error(
        "{trials} have no row in the split table. Halbrand did not make these splits, so it cannot \
         place them: add a row for each with write_splits, with an excluded_reason to leave it out"
    )]
    NoSuppliedSplit { trials: String },

    #[error("this study has no splits yet; run plan first")]
    NotSplit,

    #[error(
        "no plan has placed {trials} yet, because they were added or labelled after the last one; \
         run plan again"
    )]
    NotPlaced { trials: String },

    #[error(
        "{trials} were added after the test set was opened, so they can no longer join this study; \
         take them out again, or make a new study with all trials"
    )]
    AddedAfterTest { trials: String },
}
