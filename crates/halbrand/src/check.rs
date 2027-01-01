//! Asks whether a comparison between agents could be about their harness.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use halbrand_anor::text::{wrap, SCREEN};
use halbrand_anor::StudyConfig;
use halbrand_bundle::{json_line, BundleError, Contents};
use halbrand_check::{check_watched, CheckError, Effort, Trials, Watch};
use halbrand_gil::ExtractOptions;
use halbrand_traces::ImportError;
use halbrand_westfold::{check_tables, SplitRole};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::features;
use crate::import::{self, ImportOptions, ImportReport};
use crate::results::{self, usual_kind};
use crate::select::Selection;
use crate::stop::StopSignal;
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

/// A command can add this many lines without changing the report above them.
const BELOW: usize = 3;

impl fmt::Display for CheckReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.ending_with(None))
    }
}

impl CheckReport {
    /// The text of the report with something to say after it, all on one screen if it fits. Warnings
    /// come on top, because the numbers must not make room for them.
    pub(crate) fn ending_with(&self, last: Option<&str>) -> String {
        let paragraph = |text: &str| format!("\n{}\n", wrap(text));
        let warnings = self.warnings.iter();
        let warnings: String = warnings
            .map(|w| paragraph(&format!("Warning: {w}")))
            .collect();
        let last = last.map(paragraph).unwrap_or_default();
        let most = SCREEN.saturating_sub(last.lines().count().max(BELOW));
        self.found.in_lines(most) + &warnings + &last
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
        self.check_some(&Selection::default(), &|_| ())
    }

    /// Checks some of the agents or harnesses, as [`check`](Self::check) does with all of them.
    /// The report is not stored then, because it is not about the whole study. `progress` hears how
    /// much of the check is done, in percent, each time that grows.
    pub fn check_some(
        &self,
        only: &Selection,
        progress: &(dyn Fn(u8) + Sync),
    ) -> Result<CheckReport> {
        self.stop.check()?;
        let mut contents = self.bundle.load()?;
        let is_imported = contents.manifest.imported_with.is_some();
        let checked = check_contents(&contents, is_imported, only, &self.stop, progress)?;
        let mut report = CheckReport {
            scope: checked.scope,
            found: checked.found,
            warnings: [import::warnings(&self.bundle, only)?, checked.warnings].concat(),
        };
        let not_stored = self.store_if_possible(&mut contents, |update| {
            if checked.scope == CheckScope::AllTasks {
                // The report can be replaced or withdrawn, but the tasks stay seen.
                update.saw_all_tasks();
            }
            match only.is_everything() {
                true => update.report("check.json", &report, &checked.trials),
                false => Ok(()),
            }
        })?;
        report.warnings.extend(not_stored);
        Ok(report)
    }
}

/// Imports a folder of traces in memory and checks it like a [`Study`]. Nothing is written. The
/// second report says what was found in the whole folder.
pub fn check_traces(
    traces: impl AsRef<Path>,
    options: &ImportOptions,
    only: &Selection,
    progress: &(dyn Fn(u8) + Sync),
) -> Result<(CheckReport, ImportReport)> {
    options.stop.check()?;
    let import = import::read(traces.as_ref(), options).map_err(|error| match error {
        // Its message is about outsiders, which a check does not have.
        Error::Import(ImportError::OneAgent { .. }) => CheckError::OneAgent.into(),
        other => other,
    })?;
    let contents = Contents::in_memory(&import.study_toml, &import::records(&import.trials))?;
    let checked = check_contents(&contents, true, only, &options.stop, progress)?;
    let report = CheckReport {
        scope: checked.scope,
        found: checked.found,
        warnings: [
            import::warnings_about(&import.report, only),
            checked.warnings,
        ]
        .concat(),
    };
    Ok((report, import.report))
}

struct Checked {
    scope: CheckScope,
    found: halbrand_check::Report,
    /// Those that the answers come from.
    trials: BTreeSet<String>,
    /// What is missing from them, or was not used.
    warnings: Vec<String>,
}

/// In an imported study, repeated runs of a task are in blocks of their own.
fn check_contents(
    contents: &Contents,
    is_imported: bool,
    only: &Selection,
    stop: &StopSignal,
    progress: &(dyn Fn(u8) + Sync),
) -> Result<Checked> {
    tables::with_design(contents, check_tables)?;
    let recorded = recorded(contents)?;
    only.check(recorded.iter().map(place))?;
    let chosen = recorded.iter().filter(|t| only.has(place(t).0, place(t).1));
    let (mut used, kept): (Vec<&Trial>, Vec<&Trial>) =
        chosen.partition(|t| may_be_seen(contents, t));
    if used.is_empty() {
        return Err(Error::NothingToCheck);
    }
    let results = results::known(contents, used.iter().copied());
    let (kind, unused_results) = usual_kind(results.values().copied());
    let score = |trial: &Trial| results.get(trial.id())?.number(kind);
    let is_missing = |trial: &Trial| trial.plan.reason.as_deref() == Some(import::NO_TRACE);
    used.retain(|trial| !is_missing(trial) || score(trial).is_some());
    let candidates = contents.study.candidates.iter();
    let mut trials = Trials {
        agents: candidates
            .filter(|agent| only.keeps(agent, recorded.iter().map(place)))
            .cloned()
            .collect(),
        tasks_held_back: held_back(&kept, &used).len(),
        ..as_trials(contents, &used, stop)?
    };
    for (run, trial) in trials.trials.iter_mut().zip(&used) {
        run.score = score(trial);
        let task = trial.context.filter(|_| is_imported);
        run.repeat_of = task.map(|context| context.task_lineage.clone());
        // Nothing says that a run failed if only its trace is missing.
        run.completed |= is_missing(trial);
    }
    let completed = trials.trials.iter().filter(|run| run.completed).count();
    let study = trials.measure().map_err(Error::from)?;
    stop.check()?;
    let used = ids(used.iter().map(|t| t.id()));
    let incomplete = contents.incomplete.clone().among(&used);
    let explained = incomplete.without_events.len() + incomplete.without_start.len();
    let incomplete = incomplete.warnings();
    let watch = Watch {
        stop: stop.flag(),
        progress,
    };
    let found = check_watched(study, Effort::default(), watch).map_err(|error| match error {
        CheckError::NoRuns | CheckError::NoneUsable(_)
            if explained > 0 && 2 * explained >= completed =>
        {
            Error::NothingUsable(incomplete.join("; "))
        }
        error => error.into(),
    })?;
    Ok(Checked {
        scope: match contents.tables.splits.is_empty() {
            true => CheckScope::AllTasks,
            false => CheckScope::DevelopmentTasks,
        },
        trials: used,
        warnings: (found.warnings().into_iter())
            .chain(incomplete)
            .chain(unused_results)
            .collect(),
        found,
    })
}

/// The runs of listed agents, as far as the study says what they are and was not told to forget
/// them.
pub(crate) fn recorded(contents: &Contents) -> Result<Vec<Trial<'_>>> {
    let trials = tables::join(contents)?.into_iter();
    let is_recorded =
        |t: &Trial| t.is_known() && !t.withdrawn && t.label.is_some() && t.context.is_some();
    Ok(trials.filter(is_recorded).collect())
}

/// The agent and the harness of a run.
pub(crate) fn place<'a>(trial: &Trial<'a>) -> (&'a str, &'a str) {
    (trial.label.unwrap_or_default(), trial.runner())
}

/// Whether it is not kept for later. Before the tasks are split, none of them are.
pub(crate) fn may_be_seen(contents: &Contents, trial: &Trial) -> bool {
    contents.tables.splits.is_empty()
        || matches!(trial.role, Some(SplitRole::Fit | SplitRole::Selection))
}

/// The groups of tasks that are kept for later, and of which none was looked at.
fn held_back<'t>(kept: &[&'t Trial], used: &[&'t Trial]) -> BTreeSet<&'t str> {
    let groups = |trials: &[&'t Trial]| -> BTreeSet<&'t str> {
        let split = trials.iter().filter(|t| t.role.is_some());
        split.filter_map(|t| t.group.as_deref()).collect()
    };
    &groups(kept) - &groups(used)
}

/// The trials with their events, in the form that the check reads. Their scores are still missing.
pub(crate) fn as_trials(contents: &Contents, used: &[&Trial], stop: &StopSignal) -> Result<Trials> {
    let costs = contents.tables.outcomes.iter();
    let costs: BTreeMap<&str, f64> = costs
        .filter_map(|outcome| Some((&*outcome.trial_id, outcome.cost_usd?)))
        .collect();
    let events = features::events(contents, used, stop)?;
    let groups: BTreeSet<&String> = used.iter().filter_map(|t| t.group.as_ref()).collect();
    let tasks = used.iter().filter_map(|t| Some(&t.context?.task_lineage));
    let tasks = tasks.collect::<BTreeSet<_>>().len();
    let names_groups = !contents.study.group_by.is_empty();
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
            repeat_of: None,
            group: trial.group.clone().unwrap_or_default(),
            completed: trial.is_complete(),
            score: None,
            cost_usd: costs.get(trial.id()).copied(),
            source_granularity: trial.source_granularity(),
            observations: events.observations,
        })
    });
    Ok(Trials {
        trials: trials.collect::<Result<_>>()?,
        tasks_in_groups: (names_groups || groups.len() < tasks).then_some(tasks),
        ..settings(&contents.study)
    })
}

/// What a study asks about its trials, without the trials.
pub(crate) fn settings(study: &StudyConfig) -> Trials {
    Trials {
        agents: study.candidates.clone(),
        views: study.views.clone(),
        cutoffs: study.cutoffs().to_vec(),
        unit: study.cutoff_unit().to_owned(),
        extract: ExtractOptions::from(&study.extract),
        trials: Vec::new(),
        tasks_held_back: 0,
        tasks_in_groups: None,
        seed: study.seed,
    }
}
