//! Creates a study from a folder of traces.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use halbrand_anor::{
    sha256_hex, AssignmentRecord, ClockDomain, ContextRecord, Factor, ImportedWith, InputMode,
    LabelRecord, LabelSource, ObservationRecord, OutcomeRecord, PhysicalUnit, PlannedRole,
    SourceGranularity, TerminalStatus, LONGEST_FACTOR, LONGEST_TEXT,
};
use halbrand_bundle::{Bundle, BundleError, NewStudy, StoredReport, Trust};
use halbrand_traces::{
    plan_study, read_folder_until, Failure, Import, ImportError, Layout, ToolMap, Trial, CUTOFFS,
};

use crate::error::{Error, Result};
use crate::stop::StopSignal;
use crate::study::Study;

const REPORT: &str = "import.json";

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
        let found = read_folder_until(
            traces.as_ref(),
            &options.layout,
            &options.tools,
            stop.flag(),
        );
        let found = found.map_err(|problem| match problem {
            ImportError::Stopped => Error::Stopped,
            other => other.into(),
        })?;
        let planned = plan_study(&found, &options.outsiders, &options.cutoffs)?;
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

/// What the import of a study warned about, which holds for every later result as well.
pub(crate) fn warnings(bundle: &Bundle) -> Result<Vec<String>> {
    let mut stored = bundle.reports(&[REPORT])?;
    if let Some(StoredReport::Text(text)) = stored.reports.remove(REPORT) {
        return Ok(match serde_json::from_str::<ImportReport>(&text) {
            Ok(report) => report.warnings,
            Err(problem) => vec![format!(
                "Halbrand cannot tell what the import warned about, because it cannot read \
                 report/{REPORT}: {problem}."
            )],
        });
    }
    // The report falls with the first trial that is withdrawn.
    let count = stored.manifest.imported_with.map_or(0, |i| i.warnings);
    if count == 0 {
        return Ok(Vec::new());
    }
    let s = if count == 1 { "" } else { "s" };
    Ok(vec![format!(
        "The import gave {count} warning{s} about the traces. The text is no longer available, \
         because some of the trials were withdrawn."
    )])
}

/// A folder beside the study in which it is made. Only one import at a time can use it, and the
/// next one removes what a program left there that was killed.
struct Unfinished {
    folder: PathBuf,
    /// Held until the import is done or the program ends.
    _lock: File,
}

impl Unfinished {
    fn start(study: &Path) -> Result<Self> {
        let place = real_path(study)?;
        let mut name = OsString::from(".");
        name.push(place.file_name().unwrap_or_default());
        name.push(".unfinished");
        let folder = place.with_file_name(name);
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

    fn study(&self) -> PathBuf {
        self.folder.join("study")
    }

    /// Puts the study where it belongs.
    fn finish(self, study: &Path) -> Result<()> {
        Bundle::check_is_free(study)?;
        let made = self.study();
        if !study.exists() {
            return fs::rename(made, study).map_err(at(study));
        }
        // An empty folder stays the same one, because somebody can be in it.
        let entries = fs::read_dir(&made).map_err(at(&made))?;
        let names: io::Result<Vec<_>> = entries.map(|entry| Ok(entry?.file_name())).collect();
        let mut names = names.map_err(at(&made))?;
        // Nothing takes it for a study before it has its manifest.
        names.sort_by_key(|name| name == "manifest.json");
        for name in names {
            let to = study.join(&name);
            fs::rename(made.join(&name), &to).map_err(at(&to))?;
        }
        Ok(())
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        // If this fails, the next import tries again.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Where a study goes that is named by a link, or by a path without a name such as `.`.
fn real_path(study: &Path) -> Result<PathBuf> {
    if study.exists() {
        return fs::canonicalize(study).map_err(at(study));
    }
    if study.is_symlink() {
        return Err(Error::Setting(format!(
            "{} is a link to a folder that does not exist; create that folder, or choose another \
             path",
            study.display()
        )));
    }
    Ok(study.to_owned())
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |error| BundleError::Io { path, error }.into()
}

fn write(folder: &Path, planned: &Import, options: &ImportOptions) -> Result<()> {
    let bundle = Bundle::create(folder, &planned.study_toml, NewStudy::default())?;
    let trials = &planned.trials;
    let assignments: Vec<_> = trials.iter().map(assignment).collect();
    bundle.write_assignments(&assignments)?;
    let observations: Vec<_> = trials.iter().flat_map(observations).collect();
    bundle.write_observations(&observations)?;
    let context: Vec<_> = trials.iter().map(context).collect();
    bundle.write_context(&context)?;
    let labels: Vec<_> = trials.iter().map(label).collect();
    let trust = Trust {
        self_declared: true,
        ..Trust::default()
    };
    bundle.write_labels(&labels, trust)?;
    let outcomes: Vec<_> = trials.iter().filter_map(outcome).collect();
    if !outcomes.is_empty() {
        bundle.write_outcomes(&outcomes)?;
    }
    let sources = trials.iter().map(|trial| trial.trial_id.clone()).collect();
    bundle.store(&mut bundle.load()?, |update| {
        update.imported_with(ImportedWith {
            halbrand: env!("CARGO_PKG_VERSION").to_owned(),
            layout: options.layout.to_string(),
            tools: options.tools.own_rules(),
            warnings: planned.report.warnings.len(),
        });
        update.report(REPORT, &planned.report, &sources)
    })?;
    Ok(())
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
                Failure::NoTrace => "no_trace",
                Failure::UnreadableTrace => "unreadable_trace",
            };
            reason.to_owned()
        }),
        participant_id: None,
        dropped_events: 0,
    }
}

/// The actions of a trial as events. The number of a step stands in for its time.
fn observations(trial: &Trial) -> impl Iterator<Item = ObservationRecord> + '_ {
    (0..)
        .zip(&trial.actions)
        .map(|(seq, (step, action))| ObservationRecord {
            trial_id: trial.trial_id.clone(),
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
    let factors = [
        ("harness_version", &trial.harness_version),
        ("group", &trial.group),
    ];
    let factors = factors.into_iter().filter_map(|(name, text)| {
        let text = text
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())?;
        let text = one_line(text, LONGEST_FACTOR);
        Some((name.to_owned(), Some(Factor::Text(text))))
    });
    ContextRecord {
        trial_id: trial.trial_id.clone(),
        task_lineage: one_line(&trial.task, LONGEST_TEXT),
        application_family: "default".to_owned(),
        runner: trial.harness.clone(),
        input_mode: InputMode::Programmatic,
        condition: "default".to_owned(),
        platform: String::new(),
        protocol: String::new(),
        source_granularity: SourceGranularity::EventStream,
        factors: factors.collect(),
    }
}

/// A text as a record can hold it. If it does not fit, it gets a digest, so that two texts that
/// differ stay different.
fn one_line(text: &str, longest: usize) -> String {
    if text.chars().count() <= longest && !text.chars().any(char::is_control) {
        return text.to_owned();
    }
    let digest = &sha256_hex(text.as_bytes())[..12];
    let start = text.chars().take(longest - digest.len() - 1);
    let start: String = start
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("{start}-{digest}")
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
        // A negative cost stands for one that the harness does not know.
        cost_usd: outcome.cost_usd.filter(|cost| *cost >= 0.0),
    };
    let is_known = record.score.is_some() || record.solved.is_some() || record.cost_usd.is_some();
    is_known.then_some(record)
}
