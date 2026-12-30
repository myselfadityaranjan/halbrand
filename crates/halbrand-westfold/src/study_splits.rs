//! Which part of a study each trial belongs to, from the first plan to the last.
//!
//! A trial never changes its part. Trials that come later join the part of their task, and new
//! tasks are shared out so that the parts keep their shares.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{WestfoldError, WestfoldResult};
use crate::groups::{check_groups_are_not_split, verify_disjoint_splits};
use crate::outsiders::{give_roles, roles_in_use, why_excluded, AgentRoles, AGENT_UNKNOWN};
use crate::splits::{
    share_out, share_out_new, SplitFraction, SplitRole, TrialSplitRow, SPLIT_RULE,
};
use crate::tables::{MadeWith, Settings, StudyTables, Trial};
use crate::text::some_of;

/// The splits of a study after a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudySplits {
    pub rows: Vec<TrialSplitRow>,
    /// `None` if somebody else made the splits.
    pub made_with: Option<MadeWith>,
    /// Whether they differ from the stored ones.
    pub changed: bool,
}

impl StudySplits {
    /// Splits a study that has no splits yet, or finds a part for every trial that has none.
    pub fn settle(tables: &StudyTables, trials: &[Trial]) -> WestfoldResult<Self> {
        let settled = if tables.splits.is_empty() {
            Self::fresh(&tables.settings, trials)
        } else {
            Self::stored(tables, trials)?.with_the_rest(tables, trials)?
        };
        settled.checked(trials)
    }

    /// The stored splits, if every trial has a part and they still fit the tables.
    pub fn in_force(tables: &StudyTables, trials: &[Trial]) -> WestfoldResult<Self> {
        if tables.splits.is_empty() {
            return Err(WestfoldError::NotSplit);
        }
        let stored = Self::stored(tables, trials)?;
        match stored.not_placed(tables, trials)?[..] {
            [] => stored.checked(trials),
            ref added => Err(WestfoldError::NotPlaced {
                trials: names(added),
            }),
        }
    }

    /// The trials that have no part yet, unless they can never get one in these splits.
    fn not_placed<'t, 'a>(
        &self,
        tables: &StudyTables,
        trials: &'t [Trial<'a>],
    ) -> WestfoldResult<Vec<&'t Trial<'a>>> {
        let placed: BTreeSet<&str> = self.rows.iter().map(|r| r.trial_id.as_str()).collect();
        let added: Vec<_> = trials.iter().filter(|t| !placed.contains(t.id)).collect();
        if added.is_empty() {
            return Ok(added);
        }
        let trials = names(&added);
        match self.made_with {
            None => Err(WestfoldError::NoSuppliedSplit { trials }),
            Some(_) if tables.test_opened => Err(WestfoldError::AddedAfterTest { trials }),
            Some(_) => Ok(added),
        }
    }

    /// The role of every trial that may be used.
    pub fn roles(&self) -> BTreeMap<&str, SplitRole> {
        let used = self.rows.iter().filter(|r| r.excluded_reason.is_none());
        used.map(|r| (r.trial_id.as_str(), r.role)).collect()
    }

    fn fresh(settings: &Settings, trials: &[Trial]) -> Self {
        let parts = share_out(&groups_of(trials), &SplitFraction::default(), settings.seed);
        let mut agents = AgentRoles::new();
        give_roles(&mut agents, &outsider_agents(trials), settings.seed);
        Self {
            rows: trials.iter().map(|t| row(t, &parts, &agents)).collect(),
            made_with: Some(MadeWith {
                seed: settings.seed,
                group_by: settings.group_by.clone(),
                rule: SPLIT_RULE,
                added_trials: 0,
                outsider_agents: Some(agents),
            }),
            changed: true,
        }
    }

    /// Refuses stored splits that Halbrand made from tables or settings that changed since.
    fn stored(tables: &StudyTables, trials: &[Trial]) -> WestfoldResult<Self> {
        let mut splits = Self {
            rows: tables.splits.clone(),
            made_with: tables.splits_made_with.clone(),
            changed: false,
        };
        verify_disjoint_splits(&splits.rows)?;
        let Some(made_with) = &splits.made_with else {
            return Ok(splits);
        };
        let now = &tables.settings;
        if (made_with.seed, &made_with.group_by) != (now.seed, &now.group_by) {
            let said = |seed: u64, group_by: &[String]| {
                format!("seed = {seed} and group_by = {group_by:?}")
            };
            return Err(WestfoldError::SettingsChanged {
                made_with: said(made_with.seed, &made_with.group_by),
                now: said(now.seed, &now.group_by),
            });
        }
        let agents = splits.agent_roles(trials);
        let by_trial: BTreeMap<&str, &Trial> = trials.iter().map(|t| (t.id, t)).collect();
        for row in &mut splits.rows {
            // Trials that were withdrawn keep their row.
            let Some(trial) = by_trial.get(row.trial_id.as_str()) else {
                continue;
            };
            if let Some(what) = contradiction(row, trial, &agents) {
                return Err(WestfoldError::TablesChanged { what });
            }
            if task_of(row) == trial.block {
                row.group_id = group_id(trial);
            }
        }
        Ok(splits)
    }

    fn agent_roles(&self, trials: &[Trial]) -> AgentRoles {
        let Some(made_with) = &self.made_with else {
            return AgentRoles::new();
        };
        made_with.outsider_agents.clone().unwrap_or_else(|| {
            let agents = trials.iter().filter_map(|t| Some((t.id, t.agent?)));
            roles_in_use(&self.rows, &agents.collect(), made_with.seed)
        })
    }

    /// Finds a part for trials that were added, and for outsiders whose agent is now known.
    fn with_the_rest(mut self, tables: &StudyTables, trials: &[Trial]) -> WestfoldResult<Self> {
        let added = self.not_placed(tables, trials)?;
        if self.made_with.is_none() || tables.test_opened {
            return Ok(self);
        }

        let seed = tables.settings.seed;
        let mut agents = self.agent_roles(trials);
        give_roles(&mut agents, &outsider_agents(trials), seed);
        let mut parts = self.parts();
        share_out_new(&groups_of(trials), &mut parts, seed);

        let added_trials = added.len();
        let new_rows: Vec<TrialSplitRow> = added.iter().map(|t| row(t, &parts, &agents)).collect();
        let by_trial: BTreeMap<&str, &Trial> = trials.iter().map(|t| (t.id, t)).collect();
        for row in &mut self.rows {
            if row.excluded_reason.as_deref() != Some(AGENT_UNKNOWN) {
                continue;
            }
            let agent = by_trial.get(row.trial_id.as_str()).and_then(|t| t.agent);
            if agent.is_some() {
                row.excluded_reason = why_excluded(agent, row.role, &agents).map(str::to_owned);
                self.changed = true;
            }
        }
        self.changed |= added_trials > 0;
        self.rows.extend(new_rows);
        if let Some(made_with) = self.made_with.as_mut().filter(|_| self.changed) {
            made_with.added_trials += added_trials;
            made_with.outsider_agents = Some(agents);
        }
        Ok(self)
    }

    /// The part of every group that has a row, including groups whose trials were withdrawn.
    fn parts(&self) -> BTreeMap<String, SplitRole> {
        let mut parts = BTreeMap::new();
        // A listed agent's trial says more about its task than an outsider's: fit or selection.
        let (outsiders, known): (Vec<_>, Vec<_>) = self
            .rows
            .iter()
            .partition(|r| r.role == r.role.for_outsiders());
        for row in known {
            parts.insert(row.group_id.clone(), row.role);
        }
        for row in outsiders {
            let task = task_of(row).to_owned();
            parts.entry(task).or_insert(row.role.part());
        }
        parts
    }

    fn checked(self, trials: &[Trial]) -> WestfoldResult<Self> {
        check_groups_are_not_split(trials, &self.roles())?;
        Ok(self)
    }
}

fn names(trials: &[&Trial]) -> String {
    some_of(trials.iter().map(|t| t.id), "trial")
}

/// Added to the group of outsider trials, because they have other roles than the known ones.
const OUTSIDER_GROUP: &str = "::outsider";

fn group_id(trial: &Trial) -> String {
    match trial.outsider() {
        true => format!("{}{OUTSIDER_GROUP}", trial.group),
        false => trial.group.clone(),
    }
}

/// The group that a row was split with, as `Trial::group` names it.
fn task_of(row: &TrialSplitRow) -> &str {
    let group = row.group_id.as_str();
    match row.role == row.role.for_outsiders() {
        true => group.strip_suffix(OUTSIDER_GROUP).unwrap_or(group),
        false => group,
    }
}

fn row(trial: &Trial, parts: &BTreeMap<String, SplitRole>, agents: &AgentRoles) -> TrialSplitRow {
    let part = parts[&trial.group];
    if !trial.outsider() {
        return TrialSplitRow {
            trial_id: trial.id.to_owned(),
            group_id: group_id(trial),
            role: part,
            excluded_reason: None,
        };
    }
    let role = part.for_outsiders();
    TrialSplitRow {
        trial_id: trial.id.to_owned(),
        group_id: group_id(trial),
        role,
        excluded_reason: why_excluded(trial.agent, role, agents).map(str::to_owned),
    }
}

/// What changed about a trial since Halbrand split it, if that matters for the split.
fn contradiction(row: &TrialSplitRow, trial: &Trial, agents: &AgentRoles) -> Option<String> {
    let id = trial.id;
    let split_as_outsider = row.role == row.role.for_outsiders();
    if split_as_outsider != trial.outsider() {
        let [was, now] = match split_as_outsider {
            true => ["an outsider", "a known trial"],
            false => ["a known trial", "an outsider"],
        };
        return Some(format!(
            "trial {id} was split as {was} and is now planned as {now}"
        ));
    }
    let group = task_of(row);
    // The block stands for the task until its lineage is recorded.
    if group != trial.group && ![group, trial.group.as_str()].contains(&trial.block) {
        return Some(format!(
            "trial {id} was split with the group '{group}' and now belongs to '{}'",
            trial.group
        ));
    }
    let stored = row.excluded_reason.as_deref();
    if split_as_outsider
        && stored != Some(AGENT_UNKNOWN)
        && stored != why_excluded(trial.agent, row.role, agents)
    {
        return Some(format!(
            "the label of outsider trial {id} is not the one it was split with"
        ));
    }
    None
}

/// Every group, and whether it holds a trial of a listed agent.
fn groups_of<'t>(trials: &'t [Trial]) -> BTreeMap<&'t str, bool> {
    let mut groups = BTreeMap::new();
    for trial in trials {
        *groups.entry(trial.group.as_str()).or_default() |= trial.known();
    }
    groups
}

fn outsider_agents<'a>(trials: &[Trial<'a>]) -> BTreeSet<&'a str> {
    let outsiders = trials.iter().filter(|t| t.outsider());
    outsiders.filter_map(|t| t.agent).collect()
}
