//! Which part of a study each trial belongs to, from the first plan to the last.
//!
//! A trial never changes its part. Trials that come later join the part of their task, and new
//! tasks are shared out so that the parts keep their shares.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{WestfoldError, WestfoldResult};
use crate::groups::{check_groups_are_not_split, same_group, verify_disjoint_splits};
use crate::outsiders::{give_roles, roles_in_use, why_excluded, AgentRoles};
use crate::splits::{
    share_out, share_out_new, SplitFraction, SplitRole, TrialSplitRow, SPLIT_RULE,
};
use crate::tables::{MadeWith, Settings, StudyTables, Trial};
use halbrand_anor::text::with_examples;

/// The splits of a study after a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudySplits {
    /// One row for each run.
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

    /// The stored splits, if they still fit the tables and another plan would not change them.
    pub fn in_force(tables: &StudyTables, trials: &[Trial]) -> WestfoldResult<Self> {
        if tables.splits.is_empty() {
            return Err(WestfoldError::NotSplit);
        }
        let stored = Self::stored(tables, trials)?;
        let planned = stored.clone().with_the_rest(tables, trials)?;
        let rows = planned.rows.iter().enumerate();
        let changed: Vec<&str> = rows
            .filter(|(i, row)| stored.rows.get(*i) != Some(row))
            .map(|(_, row)| row.trial_id.as_str())
            .collect();
        match changed[..] {
            [] => stored.checked(trials),
            _ => Err(WestfoldError::NotPlaced {
                trials: with_examples(&changed, "trial"),
            }),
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
            if let Some(what) = contradiction(row, trial, &agents, &now.group_by) {
                return Err(WestfoldError::TablesChanged { what });
            }
            row.group_id = TrialSplitRow::name(&trial.group, trial.outsider());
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

    /// Finds a part for trials that were added, and looks again at the outsiders that were left
    /// out. Nothing has used those, so their labels may still change.
    fn with_the_rest(mut self, tables: &StudyTables, trials: &[Trial]) -> WestfoldResult<Self> {
        let placed: BTreeSet<&str> = self.rows.iter().map(|r| r.trial_id.as_str()).collect();
        let added: Vec<&Trial> = trials.iter().filter(|t| !placed.contains(t.id)).collect();
        if self.made_with.is_none() || tables.test_opened {
            if added.is_empty() {
                return Ok(self);
            }
            let added: Vec<&str> = added.iter().map(|t| t.id).collect();
            let trials = with_examples(&added, "trial");
            return Err(match self.made_with {
                None => WestfoldError::NoSuppliedSplit { trials },
                Some(_) => WestfoldError::AddedAfterTest { trials },
            });
        }

        let seed = tables.settings.seed;
        let mut agents = self.agent_roles(trials);
        give_roles(&mut agents, &outsider_agents(trials), seed);
        let mut parts = self.parts();
        share_out_new(&groups_of(trials), &mut parts, seed);

        let added_trials = added.len();
        let new_rows: Vec<TrialSplitRow> = added.iter().map(|t| row(t, &parts, &agents)).collect();
        let by_trial: BTreeMap<&str, &Trial> = trials.iter().map(|t| (t.id, t)).collect();
        for row in self.rows.iter_mut().filter(|r| r.excluded_reason.is_some()) {
            if let Some(trial) = by_trial.get(row.trial_id.as_str()) {
                let reason = why_excluded(trial.agent, row.role, &agents).map(str::to_owned);
                self.changed |= row.excluded_reason != reason;
                row.excluded_reason = reason;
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
        let (outsiders, known): (Vec<_>, Vec<_>) = self.rows.iter().partition(|r| r.outsider());
        for row in known {
            parts.insert(row.group_id.clone(), row.role);
        }
        for row in outsiders {
            let group = row.group().to_owned();
            parts.entry(group).or_insert(row.role.part());
        }
        parts
    }

    fn checked(self, trials: &[Trial]) -> WestfoldResult<Self> {
        check_groups_are_not_split(trials, &self.roles())?;
        Ok(self)
    }
}

fn row(trial: &Trial, parts: &BTreeMap<String, SplitRole>, agents: &AgentRoles) -> TrialSplitRow {
    let part = parts[&trial.group];
    let (role, excluded) = match trial.outsider() {
        true => {
            let role = part.for_outsiders();
            (role, why_excluded(trial.agent, role, agents))
        }
        false => (part, None),
    };
    TrialSplitRow {
        trial_id: trial.id.to_owned(),
        group_id: TrialSplitRow::name(&trial.group, trial.outsider()),
        role,
        excluded_reason: excluded.map(str::to_owned),
    }
}

/// What changed about a trial since Halbrand split it, if that matters for the split.
fn contradiction(
    row: &TrialSplitRow,
    trial: &Trial,
    agents: &AgentRoles,
    group_by: &[String],
) -> Option<String> {
    let id = trial.id;
    if row.outsider() != trial.outsider() {
        let [was, now] = match row.outsider() {
            true => ["an outsider", "a known trial"],
            false => ["a known trial", "an outsider"],
        };
        return Some(format!(
            "trial {id} was split as {was} and is now planned as {now}"
        ));
    }
    let group = row.group();
    if !same_group(group, &trial.group, trial.block, group_by) {
        return Some(format!(
            "trial {id} was split with the group '{group}' and now belongs to '{}'",
            trial.group
        ));
    }
    let used = trial.outsider() && row.excluded_reason.is_none();
    (used && why_excluded(trial.agent, row.role, agents).is_some())
        .then(|| format!("the label of outsider trial {id} is not the one it was split with"))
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
