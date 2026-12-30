//! Asks whether a comparison between agents could be about their harness.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use halbrand_anor::OutcomeRecord;
use halbrand_bundle::{json_line, BundleError, Contents};
use halbrand_check::{check_watched, CheckError, Effort, Trials, Watch};
use halbrand_gil::ExtractOptions;
use halbrand_westfold::{check_tables, SplitRole};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::features;
use crate::import;
use crate::study::{ids, Study};
use crate::tables::{self, Trial};

/// The content of `check.json`. Its text form is what `halbrand check` prints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckReport {
    /// Which tasks were looked at.
    pub scope: CheckScope,
    /// What was found out about them.
    #[serde(flatten)]
    pub found: halbrand_check::Report,
    /// What could make the answers say less, or something else, than they seem to.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Which tasks a check looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckScope {
    /// All of them, because the study was not split yet.
    AllTasks,
    /// Those that are not kept for the sealed test.
    DevelopmentTasks,
}

impl fmt::Display for CheckReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.found.fmt(f)?;
        let mut warnings = self.warnings.iter();
        warnings.try_for_each(|warning| write!(f, "\nWarning: {warning}\n"))
    }
}

impl Study {
    /// Asks whether a comparison between the candidates could be about their harness.
    ///
    /// For every two agents in every two harnesses, a classifier learns from some tasks which run
    /// belongs to which agent, and is tested on other tasks in the same harness and in the other
    /// one. If it only works where it learned, what sets the agents apart depends on the harness.
    ///
    /// A study without splits is checked on all of its tasks. One that keeps tasks for a sealed
    /// test is checked on the others.
    pub fn check(&self) -> Result<CheckReport> {
        self.check_with_progress(&|_| ())
    }

    /// Like [`Study::check`], for a check that takes long. `progress` hears how much of it is done,
    /// in percent, each time that grows.
    pub fn check_with_progress(&self, progress: &(dyn Fn(u8) + Sync)) -> Result<CheckReport> {
        let mut contents = self.bundle.load()?;
        check_tables(&tables::of_design(&contents)?)?;
        let recorded: Vec<Trial> = tables::join(&contents)?
            .into_iter()
            .filter(|t| t.is_known() && !t.withdrawn && t.label.is_some() && t.context.is_some())
            .collect();
        let was_split = !contents.tables.splits.is_empty();
        let may_be_seen = |t: &&Trial| {
            !was_split || matches!(t.role, Some(SplitRole::Fit | SplitRole::Selection))
        };
        let used: Vec<&Trial> = recorded.iter().filter(may_be_seen).collect();
        if used.is_empty() {
            return Err(Error::NothingToCheck);
        }
        let used_ids = ids(used.iter().map(|t| t.id()));
        let trials = self.recorded(&contents, &recorded, &used)?;
        let study = trials.measure().map_err(Error::from)?;
        self.stop.check()?;
        let watch = Watch {
            stop: self.stop.flag(),
            progress,
        };
        let incomplete = contents.incomplete.clone().among(&used_ids).warnings();
        let found =
            check_watched(study, Effort::default(), watch).map_err(|error| match error {
                CheckError::NoRuns if !incomplete.is_empty() => {
                    Error::NothingUsable(incomplete.join("; "))
                }
                error => error.into(),
            })?;
        let mut report = CheckReport {
            scope: if was_split {
                CheckScope::DevelopmentTasks
            } else {
                CheckScope::AllTasks
            },
            found,
            warnings: [import::warnings(&self.bundle)?, incomplete].concat(),
        };
        let not_stored = self.store_if_possible(&mut contents, |update| {
            if !was_split {
                // The report can be replaced or withdrawn, but the tasks stay seen.
                update.saw_all_tasks();
            }
            update.report("check.json", &report, &used_ids)
        })?;
        report.warnings.extend(not_stored);
        Ok(report)
    }

    /// The trials with their events, in the form that the check reads.
    fn recorded(&self, contents: &Contents, recorded: &[Trial], used: &[&Trial]) -> Result<Trials> {
        let study = &contents.study;
        let seen: BTreeSet<&String> = used.iter().filter_map(|t| t.group.as_ref()).collect();
        let tasks = used.iter().filter_map(|t| Some(&t.context?.task_lineage));
        let tasks = tasks.collect::<BTreeSet<_>>().len();
        let split = recorded.iter().filter(|t| t.role.is_some());
        let split: BTreeSet<&String> = split.filter_map(|t| t.group.as_ref()).collect();
        let scores = scores(contents, used);
        let costs = contents.tables.outcomes.iter();
        let costs: BTreeMap<&str, f64> = costs
            .filter_map(|outcome| Some((&*outcome.trial_id, outcome.cost_usd?)))
            .collect();
        let events = features::events(contents, used, &self.stop)?;
        let trials = used.iter().zip(events).map(|(trial, events)| {
            let task = [trial.plan.block_id.as_str(), trial.condition()];
            Ok(halbrand_check::Trial {
                trial_id: trial.id().to_owned(),
                agent: trial.label.unwrap_or_default().to_owned(),
                harness: trial.runner().to_owned(),
                harness_version: trial.factor("harness_version"),
                task: json_line(&task).map_err(|e| BundleError::Unreadable {
                    file: "assignments.parquet".to_owned(),
                    problem: e.to_string(),
                })?,
                group: trial.group.clone().unwrap_or_default(),
                completed: trial.is_complete(),
                score: scores.get(trial.id()).copied(),
                cost_usd: costs.get(trial.id()).copied(),
                source_granularity: trial.source_granularity(),
                observations: events.observations,
            })
        });
        Ok(Trials {
            agents: study.candidates.clone(),
            views: study.views.clone(),
            cutoffs: study.cutoffs().to_vec(),
            unit: study.cutoff_unit().to_owned(),
            extract: ExtractOptions::from(&study.extract),
            trials: trials.collect::<Result<_>>()?,
            tasks_held_back: split.difference(&seen).count(),
            tasks_in_groups: (seen.len() < tasks).then_some(tasks),
            seed: study.seed,
        })
    }
}

/// How well each of these trials did. Whether a run solved its task counts as 1 or 0, but only if
/// no run has a score, because the two cannot be compared with each other.
fn scores<'a>(contents: &'a Contents, used: &[&Trial]) -> BTreeMap<&'a str, f64> {
    let used: BTreeSet<&str> = used.iter().map(|trial| trial.id()).collect();
    let outcomes = contents.tables.outcomes.iter();
    let outcomes: Vec<&OutcomeRecord> = outcomes
        .filter(|outcome| used.contains(&*outcome.trial_id))
        .collect();
    let has_scores = outcomes.iter().any(|outcome| outcome.score.is_some());
    let score = |outcome: &OutcomeRecord| match outcome.solved {
        Some(solved) if !has_scores => Some(f64::from(u8::from(solved))),
        _ => outcome.score,
    };
    let scores = outcomes.into_iter();
    scores
        .filter_map(|outcome| Some((outcome.trial_id.as_str(), score(outcome)?)))
        .collect()
}
