//! The tables of a study, as far as its design depends on them.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::{LabelSource, PlannedRole, TerminalStatus};
use serde::{Deserialize, Serialize};

use crate::error::{WestfoldError, WestfoldResult};
use crate::groups::{name_groups, EarlierGroups};
use crate::outsiders::AgentRoles;
use crate::splits::TrialSplitRow;

/// The settings in `study.toml` that the design depends on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// The agents that are compared.
    pub candidates: Vec<String>,
    /// Context fields that were changed on purpose.
    pub vary: Vec<String>,
    /// Context fields that define related trials. Empty means the task lineage.
    pub group_by: Vec<String>,
    /// Decides everything that is left to chance.
    pub seed: u64,
    /// Whether the study is meant to test unlisted agents.
    pub outside_candidate_test: bool,
}

/// One planned trial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedTrial {
    /// The run.
    pub trial_id: String,
    /// Its task.
    pub block_id: String,
    /// Whether its agent is listed.
    pub planned_role: PlannedRole,
    /// How it ended.
    pub terminal_status: TerminalStatus,
    /// Events that the recorder lost. Old tables do not say.
    #[serde(default)]
    pub dropped_events: Option<u64>,
}

/// What a context record says about one trial, by field. A field can be empty.
pub type ContextFields = BTreeMap<String, Option<String>>;

/// Context records by trial.
pub type Context = BTreeMap<String, ContextFields>;

/// Which agent made a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    /// The run.
    pub trial_id: String,
    /// The agent.
    pub target: String,
    /// How someone knows.
    pub source: LabelSource,
    /// False if whoever wrote the label had doubts about it.
    pub is_sure: bool,
}

/// What Halbrand made the stored splits with. Splits from elsewhere have none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeWith {
    /// The setting `seed` at that time.
    pub seed: u64,
    /// The setting `group_by` at that time.
    pub group_by: Vec<String>,
    /// The version of the splitting rule.
    #[serde(default = "first_rule")]
    pub rule: u32,
    /// How many trials joined after the first split.
    #[serde(default)]
    pub added_trials: usize,
    /// The splits that each outsider agent may be used in. Old studies do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outsider_agents: Option<AgentRoles>,
}

fn first_rule() -> u32 {
    1
}

/// How old a study is, and how old it may get.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Retention {
    /// The setting `retention_days`.
    pub days: u32,
    /// Old studies do not say when they were created.
    #[serde(default)]
    pub age_s: Option<f64>,
}

/// Everything that a plan depends on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StudyTables {
    /// The settings.
    pub settings: Settings,
    /// Every run that was planned.
    pub trials: Vec<PlannedTrial>,
    /// The runs that were withdrawn.
    pub withdrawn: BTreeSet<String>,
    /// The circumstances of each run.
    pub context: Context,
    /// Which agent made each run.
    pub labels: Vec<Label>,
    /// Empty if the study was not split yet.
    pub splits: Vec<TrialSplitRow>,
    /// What Halbrand made the splits with. `None` if there are none, or if you made them.
    pub splits_made_with: Option<MadeWith>,
    /// Whether any model was scored on the test set.
    pub test_opened: bool,
    /// Whether `check` compared the agents on all tasks, before some were kept for the test.
    #[serde(default)]
    pub checked_before_split: bool,
    /// In which ways the recordings look incomplete.
    #[serde(default)]
    pub incomplete: Vec<String>,
    /// How old the study is, and how old it may get.
    pub retention: Retention,
}

/// A trial that was not withdrawn, with everything the tables say about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trial<'a> {
    /// Its name.
    pub id: &'a str,
    /// Its task.
    pub block: &'a str,
    /// Whether its agent is listed.
    pub planned: PlannedRole,
    /// It finished and no event was lost. Nothing learns from the other trials.
    pub usable: bool,
    /// The agent that made it, if there is a label.
    pub agent: Option<&'a str>,
    /// Its circumstances, if they were recorded.
    pub context: Option<&'a ContextFields>,
    /// Trials of one group must stay on one side of a split.
    pub group: String,
}

impl<'a> Trial<'a> {
    /// Whether its agent is one of those that are compared.
    pub fn known(&self) -> bool {
        self.planned == PlannedRole::Known
    }

    /// Whether its agent is one that a model must not name.
    pub fn outsider(&self) -> bool {
        self.planned == PlannedRole::Outsider
    }

    /// Whether the study knows which agent this was, and under which runner.
    pub(crate) fn recorded(&self) -> bool {
        self.agent.is_some() && self.runner().is_some()
    }

    /// Whether it can be compared with other runs.
    pub(crate) fn comparable(&self) -> bool {
        self.usable && self.recorded()
    }

    /// The harness, if it was recorded.
    pub fn runner(&self) -> Option<&'a str> {
        self.context?.get("runner")?.as_deref()
    }

    /// The condition, which is `default` if none was recorded.
    pub fn condition(&self) -> &'a str {
        let condition = self.context.and_then(|c| c.get("condition")?.as_deref());
        condition.unwrap_or("default")
    }

    /// The value of a context field, unless it is missing or empty.
    pub fn field(&self, name: &str) -> Option<&'a str> {
        recorded(self.context?, name)
    }
}

/// The value of a context field, unless it is missing or empty.
pub(crate) fn recorded<'a>(context: &'a ContextFields, name: &str) -> Option<&'a str> {
    context.get(name)?.as_deref().filter(|v| !v.is_empty())
}

impl StudyTables {
    /// Joins the tables, and refuses labels that contradict `candidates`.
    pub fn join(&self) -> WestfoldResult<Vec<Trial<'_>>> {
        let agents: BTreeMap<&str, &str> = self
            .labels
            .iter()
            .map(|l| (l.trial_id.as_str(), l.target.as_str()))
            .collect();
        let listed: BTreeSet<&str> = self
            .settings
            .candidates
            .iter()
            .map(String::as_str)
            .collect();
        let planned = || {
            self.trials
                .iter()
                .filter(|t| !self.withdrawn.contains(&t.trial_id))
        };
        for t in planned() {
            let Some(label) = agents.get(t.trial_id.as_str()) else {
                continue;
            };
            let (trial_id, label) = (t.trial_id.clone(), (*label).to_owned());
            match (t.planned_role, listed.contains(&*label)) {
                (PlannedRole::Known, false) => {
                    return Err(WestfoldError::NotACandidate { trial_id, label })
                }
                (PlannedRole::Outsider, true) => {
                    return Err(WestfoldError::OutsiderIsCandidate { trial_id, label })
                }
                _ => {}
            }
        }
        let groups = self.groups()?;
        let joined = planned().map(|t| Trial {
            id: &t.trial_id,
            block: &t.block_id,
            planned: t.planned_role,
            usable: t.terminal_status == TerminalStatus::Completed
                && t.dropped_events.unwrap_or(0) == 0,
            agent: agents.get(t.trial_id.as_str()).copied(),
            context: self.context.get(&t.trial_id),
            group: groups[&*t.trial_id].clone(),
        });
        Ok(joined.collect())
    }

    /// The group of related trials that each trial belongs to, unless it was withdrawn.
    pub fn groups(&self) -> WestfoldResult<BTreeMap<&str, String>> {
        let ids = self.trials.iter().map(|t| (&*t.trial_id, &*t.block_id));
        let ids: Vec<(&str, &str)> = ids
            .filter(|(id, _)| !self.withdrawn.contains(*id))
            .collect();
        let group_by = &self.settings.group_by;
        let names = name_groups(&ids, &self.context, group_by, &self.earlier_groups())?;
        Ok(ids.into_iter().map(|(id, _)| id).zip(names).collect())
    }

    /// Groups in splits from elsewhere may have any name, so they say nothing here.
    fn earlier_groups(&self) -> EarlierGroups<'_> {
        let mut groups = EarlierGroups::new();
        if self.splits_made_with.is_some() {
            let trials = self.trials.iter();
            let blocks: BTreeMap<&str, &str> =
                trials.map(|t| (&*t.trial_id, &*t.block_id)).collect();
            for row in &self.splits {
                if let Some(block) = blocks.get(&*row.trial_id) {
                    groups.entry(block).or_default().insert(row.group());
                }
            }
        }
        groups
    }
}
