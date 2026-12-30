//! Creates a study from a folder of traces.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use halbrand_anor::{
    AssignmentRecord, ClockDomain, ContextRecord, Factor, ImportedWith, InputMode, LabelRecord,
    LabelSource, ObservationRecord, OutcomeRecord, PhysicalUnit, PlannedRole, SourceGranularity,
    TerminalStatus,
};
use halbrand_bundle::{Bundle, BundleError, NewStudy, Records, StoredReport, Trust};
use halbrand_traces::{
    plan_study, read_folder_until, Action, Failure, Found, Import, ImportError, Layout, ToolMap,
    Trial, CUTOFFS,
};

use crate::error::{Error, Result};
use crate::select::Selection;
use crate::stop::StopSignal;
use crate::study::Study;

const REPORT: &str = "import.json";
/// Why a planned run failed that nobody found a trace of.
pub(crate) const NO_TRACE: &str = "no_trace";

/// What an import found. Its text form is what `halbrand import` prints.
pub type ImportReport = halbrand_traces::Report;

/// How to read a folder of traces.
#[derive(Debug, Clone)]
pub struct ImportOptions {
    /// Where the path of a file names the harness, the agent and the task.
    pub layout: Layout,
    /// Agents that are only used to test for unknown agents.
    pub outsiders: BTreeSet<String>,
    /// The numbers of steps after which the study looks at a run.
    pub cutoffs: Vec<i64>,
    /// What tools do that Halbrand does not know.
    pub tools: ToolMap,
    /// Stops the import, and later the steps of the new study.
    pub stop: StopSignal,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            layout: Layout::default(),
            outsiders: BTreeSet::new(),
            cutoffs: CUTOFFS.to_vec(),
            tools: ToolMap::default(),
            stop: StopSignal::default(),
        }
    }
}

impl Study {
    /// Creates a study in `folder` from every trace in `traces`, and says what was found.
    ///
    /// Each agent is expected on every task, under each harness it was used with. A run without a
    /// usable trace stays in the study as failed. The study appears in `folder` once it is whole.
    pub fn import(
        traces: impl AsRef<Path>,
        folder: impl Into<PathBuf>,
        options: &ImportOptions,
    ) -> Result<(Self, ImportReport)> {
        let folder = folder.into();
        Bundle::check_is_free(&folder)?;
        let stop = &options.stop;
        let planned = read(traces.as_ref(), options, &Selection::default())?;
        let unfinished = Unfinished::start(&folder)?;
        write(&unfinished.study(), &planned, options)?;
        stop.check()?;
        unfinished.finish(&folder)?;
        let study = Self {
            bundle: Bundle::at(folder),
            stop: stop.clone(),
        };
        Ok((study, planned.report))
    }
}

/// The study that an import of some of these traces makes.
pub(crate) fn read(traces: &Path, options: &ImportOptions, only: &Selection) -> Result<Import> {
    let mut found = read_traces(traces, options)?;
    found.known_tools()?;
    only.check(found.runs.iter().map(|run| (&*run.agent, &*run.harness)))?;
    found.runs.retain(|run| only.has(&run.agent, &run.harness));
    Ok(plan_study(&found, &options.outsiders, &options.cutoffs)?)
}

/// Every run in a folder, whether or not it is known what the tools of the agents do.
pub(crate) fn read_traces(traces: &Path, options: &ImportOptions) -> Result<Found> {
    let stop = options.stop.flag();
    let found = read_folder_until(traces, &options.layout, &options.tools, stop);
    found.map_err(|problem| match problem {
        ImportError::Stopped => Error::Stopped,
        other => other.into(),
    })
}

/// Says how many files of a folder were left out. Only an import lists them otherwise.
pub(crate) fn ignored(folder: &Path, report: &ImportReport) -> Option<String> {
    let example = report.ignored_examples.first()?;
    let folder = folder.display();
    Some(match report.ignored_files {
        1 => format!(
            "1 file in {folder} was ignored, because it is not a trace or does not fit the \
             layout: {example}."
        ),
        n => format!(
            "{n} files in {folder} were ignored, because they are not traces or do not fit the \
             layout, for example {example}."
        ),
    })
}

/// What the import of a study warned about, which holds for every later result as well.
pub(crate) fn warnings(bundle: &Bundle) -> Result<Vec<String>> {
    let mut stored = bundle.reports(&[REPORT])?;
    let report = match stored.reports.remove(REPORT) {
        Some(StoredReport::Text(text)) => serde_json::from_str::<ImportReport>(&text).ok(),
        Some(StoredReport::Withdrawn) => None,
        Some(StoredReport::NotWritten) | None if stored.manifest.imported_with.is_none() => {
            return Ok(Vec::new());
        }
        Some(StoredReport::NotWritten) | None => None,
    };
    Ok(match report {
        Some(report) => report.warnings,
        None => vec![
            "What the import of the traces warned about is no longer known, because some of the \
             trials were withdrawn."
                .to_owned(),
        ],
    })
}

/// A folder beside the study in which it is made. Only one import at a time can use it, and the
/// next one removes what a program left there that was killed.
pub(crate) struct Unfinished {
    folder: PathBuf,
    /// Held until the import is done or the program ends.
    _lock: File,
}

impl Unfinished {
    pub fn start(study: &Path) -> Result<Self> {
        let mut name = OsString::from(".");
        name.push(study.file_name().unwrap_or_default());
        name.push(".unfinished");
        let folder = study.with_file_name(name);
        fs::create_dir_all(&folder).map_err(at(&folder))?;
        let path = folder.join("lock");
        let lock = File::create(&path).map_err(at(&path))?;
        match lock.try_lock() {
            Err(TryLockError::WouldBlock) => {
                return Err(Error::Setting(format!(
                    "another import is writing {}; wait for it, or choose another path",
                    study.display()
                )));
            }
            // Some network drives have no locks.
            Err(TryLockError::Error(e)) if e.kind() == io::ErrorKind::Unsupported => {}
            Err(TryLockError::Error(e)) => return Err(at(&path)(e)),
            Ok(()) => {}
        }
        let unfinished = Self {
            folder,
            _lock: lock,
        };
        let left = unfinished.study();
        if left.exists() {
            fs::remove_dir_all(&left).map_err(at(&left))?;
        }
        Ok(unfinished)
    }

    /// Where the study is made.
    pub fn study(&self) -> PathBuf {
        self.folder.join("study")
    }

    /// Gives the study its name.
    pub fn finish(self, study: &Path) -> Result<()> {
        Bundle::check_is_free(study)?;
        if study.exists() {
            fs::remove_dir(study).map_err(at(study))?;
        }
        fs::rename(self.study(), study).map_err(at(study))
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        // If this fails, the next import tries again.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |error| BundleError::Io { path, error }.into()
}

fn write(folder: &Path, planned: &Import, options: &ImportOptions) -> Result<()> {
    let bundle = Bundle::create(folder, &planned.study_toml, NewStudy::default())?;
    let records = records(&planned.trials);
    bundle.write_assignments(&records.assignments)?;
    bundle.write_observations(&records.observations)?;
    bundle.write_context(&records.context)?;
    let trust = Trust {
        self_declared: true,
        ..Trust::default()
    };
    bundle.write_labels(&records.labels, trust)?;
    if !records.outcomes.is_empty() {
        bundle.write_outcomes(&records.outcomes)?;
    }
    let trials = planned.trials.iter();
    let sources = trials.map(|trial| trial.trial_id.clone()).collect();
    bundle.store(&mut bundle.load()?, |update| {
        update.imported_with(ImportedWith {
            halbrand: env!("CARGO_PKG_VERSION").to_owned(),
            layout: options.layout.to_string(),
            tools: options.tools.own_rules(),
        });
        update.report(REPORT, &planned.report, &sources)
    })?;
    Ok(())
}

pub(crate) fn records(trials: &[Trial]) -> Records {
    Records {
        assignments: trials.iter().map(assignment).collect(),
        observations: trials
            .iter()
            .flat_map(|trial| observations(&trial.trial_id, &trial.actions))
            .collect(),
        context: trials.iter().map(context).collect(),
        labels: trials.iter().map(label).collect(),
        outcomes: trials.iter().filter_map(outcome).collect(),
    }
}

fn assignment(trial: &Trial) -> AssignmentRecord {
    AssignmentRecord {
        trial_id: trial.trial_id.clone(),
        block_id: trial.block_id.clone(),
        planned_role: if trial.outsider {
            PlannedRole::Outsider
        } else {
            PlannedRole::Known
        },
        source_revision: "v1".to_owned(),
        started_ms: 0,
        terminal_status: match trial.failed {
            Some(_) => TerminalStatus::Failed,
            None => TerminalStatus::Completed,
        },
        reason: trial.failed.map(|failure| {
            let reason = match failure {
                Failure::NoTrace => NO_TRACE,
                Failure::UnreadableTrace => "unreadable_trace",
            };
            reason.to_owned()
        }),
        participant_id: None,
        dropped_events: 0,
    }
}

/// The actions of a trial as events. The number of a step stands in for its time.
pub(crate) fn observations<'a>(
    trial_id: &'a str,
    actions: &'a [(u32, Action)],
) -> impl Iterator<Item = ObservationRecord> + 'a {
    (0..)
        .zip(actions)
        .map(|(seq, (step, action))| ObservationRecord {
            trial_id: trial_id.to_owned(),
            stream_id: "main".to_owned(),
            seq,
            event_kind: action.to_string(),
            occurred_ms: i64::from(*step),
            available_ms: i64::from(*step),
            device_ms: None,
            clock_domain: ClockDomain::StepOrder,
            unit: PhysicalUnit::Count,
            value: None,
            dx: None,
            dy: None,
            segment_id: 0,
            input_mode: InputMode::Programmatic,
            quality_flags: Vec::new(),
            revision: 1,
        })
}

fn context(trial: &Trial) -> ContextRecord {
    let version = trial
        .harness_version
        .as_ref()
        .filter(|text| !text.is_empty());
    let version = version.map(|text| ("harness_version".to_owned(), text.clone()));
    ContextRecord {
        trial_id: trial.trial_id.clone(),
        task_lineage: trial.task.clone(),
        application_family: "default".to_owned(),
        runner: trial.harness.clone(),
        input_mode: InputMode::Programmatic,
        condition: "default".to_owned(),
        platform: String::new(),
        protocol: String::new(),
        source_granularity: SourceGranularity::EventStream,
        factors: version
            .into_iter()
            .map(|(name, text)| (name, Some(Factor::Text(text))))
            .collect(),
    }
}

fn label(trial: &Trial) -> LabelRecord {
    LabelRecord {
        trial_id: trial.trial_id.clone(),
        interval_start_ms: 0,
        interval_end_ms: 0,
        target: trial.agent.clone(),
        source: LabelSource::SelfDeclared,
        confidence: 1.0,
        segment_id: None,
    }
}

/// How a run ended, if its trace says so.
fn outcome(trial: &Trial) -> Option<OutcomeRecord> {
    let outcome = trial.outcome?;
    let record = OutcomeRecord {
        trial_id: trial.trial_id.clone(),
        score: outcome.score,
        solved: outcome.solved,
        cost_usd: known_cost(outcome.cost_usd),
    };
    let is_known = record.score.is_some() || record.solved.is_some() || record.cost_usd.is_some();
    is_known.then_some(record)
}

/// A negative cost stands for one that the harness does not know.
pub(crate) fn known_cost(cost_usd: Option<f64>) -> Option<f64> {
    cost_usd.filter(|cost| *cost >= 0.0)
}
