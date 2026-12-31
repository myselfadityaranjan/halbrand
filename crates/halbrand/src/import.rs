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
/// Why a run failed whose trace cannot be read.
pub(crate) const UNREADABLE_TRACE: &str = "unreadable_trace";

/// What an import found. Its text form is what `halbrand import` prints.
pub type ImportReport = halbrand_traces::Report;

/// How to read a folder of traces.
#[derive(Debug, Clone)]
pub struct ImportOptions {
    /// Where the path of a file names the harness, the agent and the task.
    pub layout: Layout,
    /// Agents that a model must not name. They only test whether it stays silent about outsiders.
    pub outsiders: BTreeSet<String>,
    /// The numbers of steps after which the study looks at a run.
    pub cutoffs: Vec<i64>,
    /// What tools do that Halbrand does not know.
    pub tools: ToolMap,
    /// Stops every call that is given these options, and the steps of every study that was imported
    /// with them. [`Study::stop_signal`] stops one study alone.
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
    /// Creates a study in the folder `out` from every trace in `traces`, and says what was found.
    ///
    /// Each agent is expected on every task, under each harness it was used with. A run without a
    /// usable trace stays in the study as failed. The study appears in `out` once it is whole. The
    /// folder must be empty or not exist.
    pub fn import(
        traces: impl AsRef<Path>,
        out: impl AsRef<Path>,
        options: &ImportOptions,
    ) -> Result<(Self, ImportReport)> {
        // Without a dot or a slash at its end, which would hide the name of the folder.
        let out: PathBuf = out.as_ref().components().collect();
        if out.as_os_str().is_empty() {
            let problem = "out is empty; give the folder of the new study, such as study.hb";
            return Err(Error::Setting(problem.to_owned()));
        }
        Bundle::check_is_free(&out)?;
        let stop = &options.stop;
        let planned = read(traces.as_ref(), options)?;
        let unfinished = Unfinished::start(&out)?;
        write(&unfinished.study(), &planned, options)?;
        stop.check()?;
        unfinished.finish(&out)?;
        let study = Self::new(Bundle::at(out), stop.child());
        Ok((study, planned.report))
    }
}

/// The study that an import of these traces makes.
pub(crate) fn read(traces: &Path, options: &ImportOptions) -> Result<Import> {
    let found = read_traces(traces, options)?;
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

/// What an import warned about, as far as it is about these runs.
pub(crate) fn warnings_about(report: &ImportReport, only: &Selection) -> Vec<String> {
    report.warnings_about(|cell| only.has(&cell.agent, &cell.harness))
}

/// What the import of a study warned about, as far as it is about these runs. It holds for every
/// later result as well.
pub(crate) fn warnings(bundle: &Bundle, only: &Selection) -> Result<Vec<String>> {
    let mut stored = bundle.reports(&[REPORT])?;
    if let Some(StoredReport::Text(text)) = stored.reports.remove(REPORT) {
        return Ok(match serde_json::from_str::<ImportReport>(&text) {
            Ok(report) => warnings_about(&report, only),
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
pub(crate) struct Unfinished {
    folder: PathBuf,
    /// Held until the import is done or the program ends.
    _lock: File,
}

impl Unfinished {
    pub fn start(study: &Path) -> Result<Self> {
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

    /// Where the study is made.
    pub fn study(&self) -> PathBuf {
        self.folder.join("study")
    }

    /// Puts the study where it belongs.
    pub fn finish(self, study: &Path) -> Result<()> {
        Bundle::check_is_free(study)?;
        let made = self.study();
        if !study.exists() {
            return fs::rename(made, study).map_err(at(study));
        }
        // An empty folder stays the same one, because somebody can be in it.
        move_all(&made, study)
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        // If this fails, the next import tries again.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Moves the files of a study into another folder.
fn move_all(made: &Path, study: &Path) -> Result<()> {
    let entries = fs::read_dir(made).map_err(at(made))?;
    let names: io::Result<Vec<_>> = entries.map(|entry| Ok(entry?.file_name())).collect();
    let mut names = names.map_err(at(made))?;
    // Nothing takes it for a study before it has its manifest.
    names.sort_by_key(|name| name == "manifest.json");
    for name in names {
        let to = study.join(&name);
        fs::rename(made.join(&name), &to).map_err(at(&to))?;
    }
    Ok(())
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
    if study.file_name().is_none() {
        let problem = format!("{} does not end in the name of a folder", study.display());
        return Err(Error::Setting(problem));
    }
    Ok(study.to_owned())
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
            warnings: planned.report.warnings.len(),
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
                Failure::UnreadableTrace => UNREADABLE_TRACE,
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
    let factors = [
        ("harness_version", &trial.harness_version),
        ("group", &trial.group),
    ];
    let factors = factors
        .into_iter()
        .filter_map(|(name, text)| Some((name.to_owned(), Some(Factor::Text(factor(text)?)))));
    ContextRecord {
        trial_id: trial.trial_id.clone(),
        task_lineage: lineage(&trial.task),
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

/// The name of a task as a study has it.
pub(crate) fn lineage(task: &str) -> String {
    one_line(task, LONGEST_TEXT)
}

/// What else a trace says about its run, as a study has it.
pub(crate) fn factor(text: &Option<String>) -> Option<String> {
    let text = text.as_deref().map(str::trim);
    let text = text.filter(|text| !text.is_empty())?;
    Some(one_line(text, LONGEST_FACTOR))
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
        cost_usd: known_cost(outcome.cost_usd),
    };
    let is_known = record.score.is_some() || record.solved.is_some() || record.cost_usd.is_some();
    is_known.then_some(record)
}

/// A negative cost stands for one that the harness does not know.
pub(crate) fn known_cost(cost_usd: Option<f64>) -> Option<f64> {
    cost_usd.filter(|cost| *cost >= 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_of_a_study_has_no_manifest() {
        let folder = tempfile::tempdir().unwrap();
        let (made, study) = (folder.path().join("made"), folder.path().join("study"));
        for name in ["context", "manifest.json", "report", "study.toml"] {
            fs::create_dir_all(made.join(name)).unwrap();
        }
        // This one is in the way of the report.
        fs::create_dir_all(study.join("report/mine")).unwrap();
        move_all(&made, &study).unwrap_err();
        assert!(!study.join("manifest.json").exists());

        fs::remove_dir_all(study.join("report")).unwrap();
        move_all(&made, &study).unwrap();
        assert!(study.join("manifest.json").exists() && study.join("report").exists());
    }
}
