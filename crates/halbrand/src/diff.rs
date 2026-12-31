//! Compares two versions of one agent.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use halbrand_anor::text::{count, printable, wrap};
use halbrand_anor::{SourceGranularity, TerminalStatus};
use halbrand_bundle::{parse_study, Bundle};
use halbrand_check::diff::{self, Versions, USUAL_MARGIN};
use halbrand_check::{Effort, Trials, Watch};
use halbrand_traces::Outcome;
use halbrand_westfold::check_tables;
use serde::Serialize;

use crate::check::{as_trials, may_be_seen, place, recorded, settings};
use crate::error::Result;
use crate::import::{self, ImportOptions};
use crate::results::{self, usual_kind, Kind, Known};
use crate::select::known;
use crate::study::is_study;
use crate::tables::{self, Trial};

/// How to compare two versions.
#[derive(Debug, Clone)]
pub struct DiffOptions {
    /// The agent to look at on the old and on the new side. Without names, each side must hold the
    /// runs of a single agent.
    pub agents: Option<[String; 2]>,
    /// The largest loss that you accept, as a share of the range of scores.
    pub margin: f64,
    /// The lowest and the highest score that a run can get, if that is not from 0 to 1.
    pub scores: Option<[f64; 2]>,
    /// Whether tasks were left out on purpose.
    pub partial: bool,
    /// Whether another version of the harness is part of the change.
    pub with_harness: bool,
    /// How to read a folder of traces.
    pub import: ImportOptions,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            agents: None,
            margin: USUAL_MARGIN,
            scores: None,
            partial: false,
            with_harness: false,
            import: ImportOptions::default(),
        }
    }
}

/// Whether the new version is worse than the old one. Its text form is what `halbrand diff` prints.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiffReport {
    /// What was found out.
    #[serde(flatten)]
    pub found: diff::Report,
    /// What could make the answer say less than it seems to.
    pub warnings: Vec<String>,
}

impl DiffReport {
    /// The same report for a pull request.
    pub fn to_markdown(&self) -> String {
        let mut page = self.found.to_markdown().trim_end().to_owned();
        for warning in &self.warnings {
            // As code, a name in it can neither notify a person nor load an image.
            let warning = printable(warning).replace('`', "'");
            page += &format!("\n\n**Warning:** `{warning}`");
        }
        page + "\n"
    }
}

impl fmt::Display for DiffReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.found.fmt(f)?;
        let mut warnings = self.warnings.iter();
        warnings.try_for_each(|w| writeln!(f, "\n{}", wrap(&format!("Warning: {w}"))))
    }
}

/// Says whether the new version of an agent is worse than the old one, and whether it acts
/// differently. Each side is a study or a folder of traces. Nothing is written.
///
/// Tasks that either study keeps for a sealed test are left out. `progress` hears how much of the
/// comparison is done, in percent, each time that grows.
pub fn diff(
    old: impl AsRef<Path>,
    new: impl AsRef<Path>,
    options: &DiffOptions,
    progress: &(dyn Fn(u8) + Sync),
) -> Result<DiffReport> {
    let [old_agent, new_agent] = match &options.agents {
        Some([old, new]) => [Some(old), Some(new)],
        None => [None, None],
    };
    let mut old = Side::read("old", old.as_ref(), old_agent, &options.import)?;
    let mut new = Side::read("new", new.as_ref(), new_agent, &options.import)?;
    let mut warnings: Vec<String> = Vec::new();
    for warning in old.warnings.drain(..).chain(new.warnings.drain(..)) {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    let sealed = &old.sealed | &new.sealed;
    if !sealed.is_empty() {
        let are = if sealed.len() == 1 { "is" } else { "are" };
        warnings.push(format!(
            "{} {are} kept for a sealed test and not compared.",
            count(sealed.len(), "task")
        ));
    }
    old.leave_out(&sealed);
    new.leave_out(&sealed);
    let results = old.results.values().chain(new.results.values());
    let (kind, unused_results) = usual_kind(results.copied());
    warnings.extend(unused_results);
    let [old, new] = [old, new].map(|side| side.judged_by(kind).measure());
    let versions = Versions {
        margin: options.margin,
        scores: options.scores,
        partial: options.partial,
        with_harness: options.with_harness,
        ..Versions::of(old?, new?)?
    };
    let stop = &options.import.stop;
    stop.check()?;
    let watch = Watch {
        stop: stop.flag(),
        progress,
    };
    let found = diff::compare_watched(versions, Effort::default(), watch)?;
    Ok(DiffReport { found, warnings })
}

/// The runs of one version.
struct Side {
    trials: Trials,
    /// How well its trials did.
    results: BTreeMap<String, Known>,
    /// Tasks that are kept for a sealed test.
    sealed: BTreeSet<String>,
    warnings: Vec<String>,
}

impl Side {
    fn read(which: &str, path: &Path, agent: Option<&String>, how: &ImportOptions) -> Result<Self> {
        if is_study(path) {
            Self::of_study(path, agent, how)
        } else {
            Self::of_traces(which, path, agent, how)
        }
    }

    fn of_study(folder: &Path, agent: Option<&String>, how: &ImportOptions) -> Result<Self> {
        let bundle = Bundle::at(folder);
        let contents = bundle.load()?;
        check_tables(&tables::of_design(&contents)?)?;
        let recorded = recorded(&contents)?;
        known("agent", agent, recorded.iter().map(|t| place(t).0))?;
        let is_run = |t: &&Trial| t.plan.reason.as_deref() != Some(import::NO_TRACE);
        let is_wanted = |t: &&Trial| agent.is_none_or(|agent| agent == place(t).0);
        let runs = recorded.iter().filter(is_run).filter(is_wanted);
        let (open, sealed): (Vec<&Trial>, Vec<&Trial>) =
            runs.partition(|t| may_be_seen(&contents, t));

        let results = results::known(&contents, open.iter().copied());
        let is_imported = contents.manifest.imported_with.is_some();
        let mut trials = as_trials(&contents, &open, &how.stop)?;
        for (run, trial) in trials.trials.iter_mut().zip(&open) {
            run.task = task_name(trial, is_imported);
            run.completed = trial.plan.terminal_status == TerminalStatus::Completed;
            if trial.plan.dropped_events > 0 {
                // What is left of its events does not say how the agent acted.
                run.observations.clear();
            }
        }
        Ok(Self {
            trials,
            results: results
                .into_iter()
                .map(|(trial, known)| (trial.to_owned(), known))
                .collect(),
            sealed: sealed.iter().map(|t| task_name(t, is_imported)).collect(),
            warnings: import::warnings(&bundle)?,
        })
    }

    fn of_traces(
        which: &str,
        folder: &Path,
        agent: Option<&String>,
        how: &ImportOptions,
    ) -> Result<Self> {
        let found = import::read_traces(folder, how)?;
        let report = halbrand_traces::describe(&found)?;
        known("agent", agent, found.runs.iter().map(|run| &*run.agent))?;
        let runs = found.runs.iter();
        let runs: Vec<_> = runs
            .filter(|run| agent.is_none_or(|agent| *agent == run.agent))
            .collect();
        let unreadable = runs.iter().filter(|run| run.trace.is_err()).count();
        let unreadable = (unreadable > 0).then(|| {
            format!(
                "{} of the {which} version cannot be used, because the trace cannot be read or \
                 something other than the agent ended the run. Such a run counts as failed, unless \
                 its score is known.",
                count(unreadable, "run")
            )
        });
        let ids = (1..).map(|n| format!("run-{n}"));
        let results = ids.clone().zip(&runs).map(|(trial, run)| {
            let Outcome { score, solved, .. } = run.outcome;
            (trial, Known { score, solved })
        });
        let results = results.collect();
        let trials = ids.zip(runs).map(|(trial_id, run)| halbrand_check::Trial {
            agent: run.agent.clone(),
            harness: run.harness.clone(),
            harness_version: import::factor(&run.harness_version),
            task: import::lineage(&run.task_name()),
            group: import::factor(&run.group).unwrap_or_else(|| run.task_name()),
            completed: run.trace.is_ok(),
            score: None,
            cost_usd: import::known_cost(run.outcome.cost_usd),
            source_granularity: SourceGranularity::EventStream,
            observations: match &run.trace {
                Ok(actions) => import::observations(&trial_id, &actions.shared).collect(),
                Err(_) => Vec::new(),
            },
            trial_id,
        });
        let trials = trials.collect();
        // The settings that an import would give them.
        let toml = halbrand_traces::study_toml(
            &["old", "new"],
            &how.cutoffs,
            &BTreeSet::new(),
            &BTreeSet::new(),
        )?;
        let ignored = import::ignored(folder, &report);
        let warnings = report.warnings.into_iter();
        Ok(Self {
            trials: Trials {
                trials,
                ..settings(&parse_study(&toml)?)
            },
            results,
            sealed: BTreeSet::new(),
            warnings: warnings.chain(unreadable).chain(ignored).collect(),
        })
    }

    /// Drops the runs of these tasks.
    fn leave_out(&mut self, tasks: &BTreeSet<String>) {
        let results = &mut self.results;
        self.trials.trials.retain(|trial| {
            let is_kept = !tasks.contains(&trial.task);
            if !is_kept {
                results.remove(&trial.trial_id);
            }
            is_kept
        });
    }

    /// The runs, with this kind of result as their score.
    fn judged_by(mut self, kind: Kind) -> Trials {
        for trial in &mut self.trials.trials {
            let known = self.results.get(&trial.trial_id);
            trial.score = known.and_then(|known| known.number(kind));
        }
        self.trials
    }
}

/// The name of a task, which has to be the same in both versions. In an imported study, repeated
/// runs of a task are in blocks of their own.
fn task_name(trial: &Trial, is_imported: bool) -> String {
    let task = trial.context.map(|context| &context.task_lineage);
    if let Some(task) = task.filter(|_| is_imported) {
        return task.clone();
    }
    let block = &trial.plan.block_id;
    match trial.condition() {
        "default" => block.clone(),
        condition => format!("{block} ({condition})"),
    }
}
