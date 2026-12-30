//! A study in its folder.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use halbrand_anor::{
    validate_identifier, validate_label_trust, validate_one_row_per_trial,
    validate_one_target_per_trial, AnorError, AssignmentRecord, ClockDomain, ContextRecord,
    LabelRecord, ObservationRecord, OutcomeRecord, RunManifest, StudyConfig, TestOpening,
    WithdrawalAuditEntry, WithdrawalImpact, WithdrawalLedger, BUNDLE_FORMAT,
};
use halbrand_gil::GIL_EXTRACTOR_REVISION;
use halbrand_westfold::TrialSplitRow;
use serde_json::Value as Json;

use crate::error::{At, BundleError, Result};
use crate::files::{is_inside, Change, Files, Snapshot};
use crate::json;
use crate::record::{check_each, columns_of, from_table, to_table, Record};
use crate::study;
use crate::table::{Column, Table, Texts};
use crate::time::now;
use crate::trials::IncompleteTrials;

const LEDGER: &str = "withdrawal_ledger.json";

/// A study in its folder, usually called something like `run-01.hb`.
///
/// Every file is recorded with its checksum in `manifest.json` and checked when it is read. That
/// catches accidents and stale files. It does not stop someone who also edits the manifest.
/// Each method that writes does all of its work or none of it, one program at a time.
#[derive(Debug, Clone)]
pub struct Bundle {
    files: Files,
}

/// What `manifest.json` says about a new study.
#[derive(Debug, Clone, Copy)]
pub struct NewStudy<'a> {
    pub revision: &'a str,
    pub owner: &'a str,
    pub scope: &'a str,
}

/// Which labels a study accepts besides those that a lab verified.
#[derive(Debug, Clone, Copy, Default)]
pub struct Trust {
    pub inferred: bool,
    pub self_declared: bool,
}

/// The values from `study.toml` that later steps go by.
#[derive(Debug, Clone, PartialEq)]
struct Accepted {
    study_sha256: String,
    seed: u64,
    retention_days: u32,
}

/// A newly accepted `study.toml`, and the one before it.
#[derive(Debug, Clone)]
pub struct AcceptedStudy {
    before: Accepted,
    after: Accepted,
}

/// What [`Bundle::delete_withdrawn`] deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deleted {
    /// How many trials lost their data.
    pub trials: usize,
    /// The models and reports that are gone.
    pub artifacts: Vec<String>,
}

/// How much the test set was used before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestUse {
    /// How often it was opened, this time included.
    pub times_opened: usize,
    /// How many other models were tested on it.
    pub other_models_tested_before: usize,
}

/// Every table of a study.
#[derive(Debug, Clone)]
pub struct Tables {
    pub assignments: Vec<AssignmentRecord>,
    pub observations: Observations,
    pub context: Vec<ContextRecord>,
    pub labels: Vec<LabelRecord>,
    pub splits: Vec<TrialSplitRow>,
    pub outcomes: Vec<OutcomeRecord>,
}

/// The events of a study. They stay packed until someone asks for those of a trial.
#[derive(Debug, Clone)]
pub struct Observations {
    table: Table,
    rows: BTreeMap<String, Vec<u32>>,
}

impl Observations {
    fn new(table: Table) -> Self {
        let mut rows: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        if let Some(trials) = table.texts("trial_id") {
            let mut by_place = vec![Vec::new(); trials.distinct().len()];
            for row in 0..table.len() {
                if let (Some(place), Ok(row)) = (trials.place_of(row), u32::try_from(row)) {
                    by_place[place].push(row);
                }
            }
            rows.extend(trials.distinct().iter().cloned().zip(by_place));
        }
        Self { table, rows }
    }

    /// How many events there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.table.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    /// Every trial that has events, in order of its name.
    pub fn trials(&self) -> impl Iterator<Item = &str> {
        self.rows.keys().map(String::as_str)
    }

    /// The events of one trial, in the order in which they were stored.
    pub fn of_trial(&self, trial_id: &str) -> Result<Vec<ObservationRecord>> {
        let rows = self.rows.get(trial_id).into_iter().flatten();
        rows.map(|row| from_table(&self.table, *row as usize))
            .collect()
    }
}

/// The texts in a column, in the order of the rows.
fn texts_in<'a>(table: &'a Table, column: &str) -> impl Iterator<Item = Option<&'a str>> {
    table.texts(column).into_iter().flat_map(Texts::iter)
}

impl Bundle {
    /// The bundle in a folder. Nothing is read yet.
    #[must_use]
    pub fn at(root: impl Into<PathBuf>) -> Self {
        let files = Files::new(root);
        Self { files }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        self.files.root()
    }

    /// Refuses a place that holds anything, so that a new study never replaces a file.
    pub fn check_is_free(path: &Path) -> Result<()> {
        if path.join("manifest.json").exists() {
            return Err(BundleError::AlreadyAStudy(path.to_owned()));
        }
        let taken =
            path.exists() && (!path.is_dir() || std::fs::read_dir(path).at(path)?.next().is_some());
        if taken {
            return Err(BundleError::NotEmpty(path.to_owned()));
        }
        Ok(())
    }

    /// Creates a study without any records in a new or empty folder.
    pub fn create(root: impl Into<PathBuf>, study_toml: &str, new: NewStudy) -> Result<Self> {
        let study = study::parse_supported(study_toml)?;
        let bundle = Self::at(root);
        Self::check_is_free(bundle.root())?;
        let versions = [
            ("halbrand_core", env!("CARGO_PKG_VERSION")),
            ("gil", GIL_EXTRACTOR_REVISION),
        ];
        let manifest = RunManifest {
            schema_version: BUNDLE_FORMAT,
            study_revision: new.revision.to_owned(),
            study_sha256: study::checksum(study_toml),
            input_snapshot_sha256: String::new(),
            extractor_versions: versions
                .map(|(name, version)| (name.to_owned(), version.to_owned()))
                .into(),
            seed: study.seed,
            scope: new.scope.to_owned(),
            owner: new.owner.to_owned(),
            created_at: Some(now()),
            retention_days: study.privacy.retention_days,
            allowed_outputs: ["plan", "audit", "model", "report"]
                .map(str::to_owned)
                .into(),
            view_descriptors: BTreeMap::new(),
            artifact_checksums: BTreeMap::new(),
            splits_made_with: None,
            test_set_openings: Vec::new(),
            changes: 0,
            other: BTreeMap::new(),
        };
        bundle.files.create(manifest, study_toml, |change| {
            write_ledger(change, &WithdrawalLedger::new())
        })?;
        Ok(bundle)
    }

    pub fn manifest(&self) -> Result<RunManifest> {
        self.files.manifest()
    }

    /// Stores a manifest that was read before and then changed.
    pub fn write_manifest(&self, manifest: RunManifest) -> Result<()> {
        self.files.change(|change| {
            let stored = &change.manifest;
            if manifest.changes != stored.changes {
                return Err(BundleError::Conflict);
            }
            if manifest.artifact_checksums != stored.artifact_checksums {
                return Err(BundleError::OtherChecksums);
            }
            if !manifest
                .test_set_openings
                .starts_with(&stored.test_set_openings)
            {
                return Err(BundleError::LostOpenings);
            }
            change.manifest = manifest;
            Ok(())
        })
    }

    /// The study as the last plan accepted it.
    pub fn study(&self) -> Result<StudyConfig> {
        self.files.read(accepted_study)
    }

    /// The clock of events that do not name one.
    pub fn usual_clock(&self) -> Result<ClockDomain> {
        Ok(study::usual_clock(&self.study()?))
    }

    /// Accepts the current `study.toml` for later steps.
    pub fn accept_study(&self) -> Result<AcceptedStudy> {
        self.files.change(|change| {
            let text = change.before().study_toml()?;
            let study = study::parse_supported(&text)?;
            let stored = read_columns::<ObservationRecord>(change.before(), &["clock_domain"])?;
            study::check_clocks(texts_in(&stored, "clock_domain"), &study)?;
            let after = Accepted {
                study_sha256: study::checksum(&text),
                seed: study.seed,
                retention_days: study.privacy.retention_days,
            };
            let before = Accepted::of(&change.manifest);
            after.clone().put_into(&mut change.manifest);
            Ok(AcceptedStudy { before, after })
        })
    }

    /// Goes back to the `study.toml` before `accepted`, unless another one was accepted since.
    pub fn take_back(&self, accepted: &AcceptedStudy) -> Result<()> {
        self.files.change(|change| {
            if Accepted::of(&change.manifest) == accepted.after {
                accepted.before.clone().put_into(&mut change.manifest);
            }
            Ok(())
        })
    }

    pub fn ledger(&self) -> Result<WithdrawalLedger> {
        self.files.read(ledger)
    }

    /// Stores a ledger that was read before and then got more entries. To replace an entry, use
    /// [`Bundle::register`].
    pub fn write_ledger(&self, new: &WithdrawalLedger) -> Result<()> {
        self.files.change(|change| {
            if !new.keeps(&ledger(change.before())?) {
                return Err(BundleError::LostEntries);
            }
            write_ledger(change, &new.clone().completed())
        })
    }

    /// Records what an artifact was made from, replacing any earlier record of it.
    pub fn register(&self, id: &str, kind: &str, parents: &BTreeSet<String>) -> Result<()> {
        self.files
            .change(|change| register(change, id, kind, parents))
    }

    /// Withdraws a trial or participant, along with everything made from it.
    pub fn revoke(&self, record_id: &str, reason: &str) -> Result<WithdrawalImpact> {
        self.files.change(|change| {
            let mut ledger = ledger(change.before())?;
            for trial in read_records::<AssignmentRecord>(change.before())? {
                let parents: Vec<String> = trial.participant_id.into_iter().collect();
                let known = ledger.graph.get(&trial.trial_id);
                if known.is_none_or(|node| !node.revoked && node.parents != parents) {
                    ledger.register(&trial.trial_id, "trial", parents);
                }
            }
            if !ledger.graph.mentions(record_id) {
                return Err(BundleError::NothingToWithdraw(record_id.to_owned()));
            }
            let impact = ledger.revoke(record_id, reason);
            write_ledger(change, &ledger)?;
            Ok(impact)
        })
    }

    /// Fails if a record or artifact was withdrawn.
    pub fn ensure_permitted(&self, id: &str) -> Result<()> {
        Ok(self.ledger()?.ensure_permitted(id)?)
    }

    /// Trials that were withdrawn themselves or belong to a withdrawn participant.
    pub fn withdrawn_trials(&self) -> Result<BTreeSet<String>> {
        self.files.read(|snapshot| {
            let assignments = read_table::<AssignmentRecord>(snapshot)?;
            withdrawn_trials(&ledger(snapshot)?, &assignments)
        })
    }

    /// Deletes withdrawn trials' data, and the models and reports made from them.
    ///
    /// The assignment and split tables keep a row per trial, so its block still counts as
    /// incomplete, but nothing says whose trial it was. This cannot be undone.
    pub fn delete_withdrawn(&self) -> Result<Deleted> {
        self.files.change(|change| {
            let mut ledger = ledger(change.before())?;
            let mut assignments = read_table::<AssignmentRecord>(change.before())?;
            let gone = withdrawn_trials(&ledger, &assignments)?;

            if change.before().records(AssignmentRecord::FILE) {
                redact(&mut assignments, &gone);
                write_table::<AssignmentRecord>(change, &assignments)?;
            }
            delete_rows::<ObservationRecord>(change, &gone)?;
            delete_rows::<ContextRecord>(change, &gone)?;
            delete_rows::<LabelRecord>(change, &gone)?;
            delete_rows::<OutcomeRecord>(change, &gone)?;

            let mut artifacts = Vec::new();
            for node in ledger.graph.revoked() {
                let id = &node.artifact_id;
                let names = [id.clone(), format!("{id}.json")];
                let stored: Vec<_> = names
                    .iter()
                    .filter(|name| change.before().records(name))
                    .collect();
                if !stored.is_empty() {
                    artifacts.push(id.clone());
                }
                for name in stored {
                    change.delete(name);
                }
            }
            ledger.audit_log.push(WithdrawalAuditEntry {
                record_id: "*".to_owned(),
                reason: "delete_withdrawn".to_owned(),
                affected_artifacts: artifacts.clone(),
                action: format!("deleted_data_of_{}_trials", gone.len()),
            });
            write_ledger(change, &ledger)?;
            Ok(Deleted {
                trials: gone.len(),
                artifacts,
            })
        })
    }

    /// Stores a model, given as JSON text, and returns its path inside the bundle.
    pub fn write_model(&self, name: &str, json: &str) -> Result<String> {
        let file = artifact_file("model", name, ".json")?;
        self.files.change(|change| {
            change.write(&file, json.into());
            Ok(())
        })?;
        Ok(file)
    }

    /// The JSON text of a model, unless something it learned from was withdrawn.
    pub fn read_model(&self, name: &str) -> Result<String> {
        let file = artifact_file("model", name, ".json")?;
        self.files.read(|snapshot| {
            ledger(snapshot)?.ensure_permitted(&format!("model/{name}"))?;
            snapshot.text(&file)
        })
    }

    /// Stores a report, given as JSON text, with the trials and models it was made from.
    pub fn write_report(&self, name: &str, json: &str, sources: &BTreeSet<String>) -> Result<()> {
        let file = artifact_file("report", name, "")?;
        self.files.change(|change| {
            change.write(&file, json.into());
            register(change, &file, "report", sources)
        })
    }

    /// The JSON text of a report, unless something it was made from was withdrawn.
    pub fn read_report(&self, name: &str) -> Result<String> {
        let file = artifact_file("report", name, "")?;
        self.files.read(|snapshot| {
            ledger(snapshot)?.ensure_permitted(&file)?;
            snapshot.text(&file)
        })
    }

    pub fn has_report(&self, name: &str) -> Result<bool> {
        let manifest = self.manifest()?;
        Ok(manifest
            .artifact_checksums
            .contains_key(&format!("report/{name}")))
    }

    /// Logs one look at the test set, and counts the looks taken for other models.
    pub fn record_test_opening(&self, model_names: &BTreeSet<String>) -> Result<TestUse> {
        self.files.change(|change| {
            let mut models = BTreeMap::new();
            for name in model_names {
                let file = format!("model/{name}.json");
                let sha = change.manifest.artifact_checksums.get(&file);
                let sha = sha.ok_or_else(|| BundleError::NotWritten(file.clone()))?;
                models.insert(name.clone(), sha.clone());
            }
            let openings = &mut change.manifest.test_set_openings;
            let mut others: BTreeSet<&String> =
                openings.iter().flat_map(|o| o.models.values()).collect();
            for sha in models.values() {
                others.remove(sha);
            }
            let other_models_tested_before = others.len();
            openings.push(TestOpening {
                opened_at: now(),
                models,
                other: BTreeMap::new(),
            });
            Ok(TestUse {
                times_opened: openings.len(),
                other_models_tested_before,
            })
        })
    }

    pub fn write_assignments(&self, records: &[AssignmentRecord]) -> Result<()> {
        self.write(records)
    }

    pub fn write_observations(&self, records: &[ObservationRecord]) -> Result<()> {
        let table = to_table(records)?;
        self.files.change(|change| {
            study::check_new_clocks(records, &accepted_study(change.before())?)?;
            write_table::<ObservationRecord>(change, &table)
        })
    }

    pub fn write_context(&self, records: &[ContextRecord]) -> Result<()> {
        self.write(records)
    }

    /// Stores which agent made each trial. Labels that nobody verified need an explicit opt-in.
    pub fn write_labels(&self, records: &[LabelRecord], trust: Trust) -> Result<()> {
        check_each(records, |label| {
            validate_label_trust(label, trust.inferred, trust.self_declared)
        })?;
        self.write(records)
    }

    /// Stores the splits. `made_with` holds the settings that produced them, if any did.
    pub fn write_splits(&self, records: &[TrialSplitRow], made_with: Option<Json>) -> Result<()> {
        let table = to_table(records)?;
        self.files.change(|change| {
            change.manifest.splits_made_with = made_with;
            write_table::<TrialSplitRow>(change, &table)
        })
    }

    pub fn write_outcomes(&self, records: &[OutcomeRecord]) -> Result<()> {
        self.write(records)
    }

    fn write<R: Record>(&self, records: &[R]) -> Result<()> {
        let table = to_table(records)?;
        self.files.change(|change| write_table::<R>(change, &table))
    }

    /// A table as it is stored. It is empty if it was never written.
    pub fn table<R: Record>(&self) -> Result<Table> {
        self.files.read(read_table::<R>)
    }

    /// The records of a table, or none if it was never written.
    pub fn records<R: Record>(&self) -> Result<Vec<R>> {
        self.files.read(read_records)
    }

    /// Reads all tables at one moment, and checks that they are about the same trials.
    pub fn tables(&self) -> Result<Tables> {
        self.files.read(|snapshot| {
            check_trials(snapshot)?;
            Ok(Tables {
                assignments: read_records(snapshot)?,
                observations: Observations::new(read_table::<ObservationRecord>(snapshot)?),
                context: read_records(snapshot)?,
                labels: read_records(snapshot)?,
                splits: read_records(snapshot)?,
                outcomes: read_records(snapshot)?,
            })
        })
    }

    /// Fails if a table has rows of trials that nobody assigned. Returns the completed trials whose
    /// events look incomplete. Withdrawn trials do not count.
    pub fn check_trials(&self) -> Result<IncompleteTrials> {
        self.files.read(|snapshot| {
            let events = check_trials(snapshot)?;
            let table = read_table::<AssignmentRecord>(snapshot)?;
            let withdrawn = withdrawn_trials(&ledger(snapshot)?, &table)?;
            let assignments = records_of(&table)?;
            Ok(IncompleteTrials::find(&assignments, &events, &withdrawn))
        })
    }
}

impl Accepted {
    fn of(manifest: &RunManifest) -> Self {
        Self {
            study_sha256: manifest.study_sha256.clone(),
            seed: manifest.seed,
            retention_days: manifest.retention_days,
        }
    }

    fn put_into(self, manifest: &mut RunManifest) {
        manifest.study_sha256 = self.study_sha256;
        manifest.seed = self.seed;
        manifest.retention_days = self.retention_days;
    }
}

fn accepted_study(snapshot: &Snapshot) -> Result<StudyConfig> {
    let text = snapshot.study_toml()?;
    if study::checksum(&text) != snapshot.manifest.study_sha256 {
        return Err(BundleError::StudyChanged);
    }
    study::parse_study(&text)
}

fn ledger(snapshot: &Snapshot) -> Result<WithdrawalLedger> {
    let text = snapshot.text(LEDGER)?;
    serde_json::from_str(&text).map_err(|e| BundleError::unreadable(LEDGER, e))
}

fn write_ledger(change: &mut Change, ledger: &WithdrawalLedger) -> Result<()> {
    let text = json::file(ledger).map_err(|e| BundleError::unreadable(LEDGER, e))?;
    change.write(LEDGER, text.into());
    Ok(())
}

fn register(change: &mut Change, id: &str, kind: &str, parents: &BTreeSet<String>) -> Result<()> {
    let mut ledger = ledger(change.before())?;
    ledger.register(id, kind, parents.iter().cloned().collect());
    write_ledger(change, &ledger)
}

/// The path of a model or report inside the bundle.
fn artifact_file(folder: &str, name: &str, ending: &str) -> Result<String> {
    let doubtful = |part: &str| part.is_empty() || part == ".";
    if !is_inside(name) || name.contains('\\') || name.split('/').any(doubtful) {
        return Err(BundleError::BadName(name.to_owned()));
    }
    Ok(format!("{folder}/{name}{ending}"))
}

fn read_some<R: Record>(snapshot: &Snapshot, wanted: Option<&[&str]>) -> Result<Table> {
    let columns = columns_of::<R>();
    match snapshot.read(R::FILE)? {
        Some(bytes) => Table::from_parquet(R::FILE, bytes, &columns, wanted),
        None => Ok(Table::new(0, R::columns(&[]))),
    }
}

fn read_table<R: Record>(snapshot: &Snapshot) -> Result<Table> {
    read_some::<R>(snapshot, None)
}

/// Reads some of the columns of a table, and leaves the others empty.
fn read_columns<R: Record>(snapshot: &Snapshot, wanted: &[&str]) -> Result<Table> {
    read_some::<R>(snapshot, Some(wanted))
}

fn records_of<R: Record>(table: &Table) -> Result<Vec<R>> {
    (0..table.len()).map(|row| from_table(table, row)).collect()
}

fn read_records<R: Record>(snapshot: &Snapshot) -> Result<Vec<R>> {
    records_of(&read_table::<R>(snapshot)?)
}

fn write_table<R: Record>(change: &mut Change, table: &Table) -> Result<()> {
    change.write(R::FILE, table.to_parquet(R::FILE)?);
    Ok(())
}

fn withdrawn_trials(ledger: &WithdrawalLedger, assignments: &Table) -> Result<BTreeSet<String>> {
    let trials = records_of::<AssignmentRecord>(assignments)?.into_iter();
    let gone = trials.filter(|t| {
        let participant = t.participant_id.as_deref();
        ledger.is_withdrawn(&t.trial_id) || participant.is_some_and(|p| ledger.is_withdrawn(p))
    });
    Ok(gone.map(|t| t.trial_id).collect())
}

/// Which rows of a table are about one of these trials.
fn rows_of(table: &Table, trials: &BTreeSet<String>) -> Vec<bool> {
    texts_in(table, "trial_id")
        .map(|id| id.is_some_and(|id| trials.contains(id)))
        .collect()
}

/// Removes everything from the assignments that says whose trials these were.
fn redact(assignments: &mut Table, gone: &BTreeSet<String>) {
    let gone = rows_of(assignments, gone);
    for (name, instead) in [
        ("participant_id", None),
        ("terminal_status", Some("interrupted")),
        ("reason", Some("withdrawn")),
    ] {
        if let Some(Column::Text(texts)) = assignments.column_mut(name) {
            let rows = texts.iter().zip(&gone);
            *texts = rows
                .map(|(text, gone)| if *gone { instead } else { text })
                .collect();
        }
    }
}

fn delete_rows<R: Record>(change: &mut Change, trials: &BTreeSet<String>) -> Result<()> {
    if change.before().records(R::FILE) {
        let mut table = read_table::<R>(change.before())?;
        let kept: Vec<bool> = rows_of(&table, trials)
            .into_iter()
            .map(|gone| !gone)
            .collect();
        table.keep(&kept);
        write_table::<R>(change, &table)?;
    }
    Ok(())
}

/// Fails if a table has rows of trials that nobody assigned, or rows of one trial that contradict
/// each other, which older versions stored. Returns what identifies the events.
fn check_trials(snapshot: &Snapshot) -> Result<Table> {
    let assigned = read_columns::<AssignmentRecord>(snapshot, &[])?;
    let assigned: HashSet<&str> = texts_in(&assigned, "trial_id").flatten().collect();
    one_row_per_trial::<ContextRecord>(snapshot, &assigned)?;
    one_row_per_trial::<TrialSplitRow>(snapshot, &assigned)?;
    one_row_per_trial::<OutcomeRecord>(snapshot, &assigned)?;

    let labels = read_of_trials::<LabelRecord>(snapshot, &["target"], &assigned)?;
    let targets = texts_in(&labels, "trial_id").zip(texts_in(&labels, "target"));
    validate_one_target_per_trial(targets.filter_map(|(trial, target)| Some((trial?, target?))))
        .map_err(in_table::<LabelRecord>)?;

    read_of_trials::<ObservationRecord>(snapshot, &["stream_id", "seq"], &assigned)
}

fn one_row_per_trial<R: Record>(snapshot: &Snapshot, assigned: &HashSet<&str>) -> Result<()> {
    let table = read_of_trials::<R>(snapshot, &[], assigned)?;
    validate_one_row_per_trial(texts_in(&table, "trial_id").flatten()).map_err(in_table::<R>)
}

/// Reads some of the columns of a table, and fails if it has rows of trials that nobody assigned.
fn read_of_trials<R: Record>(
    snapshot: &Snapshot,
    wanted: &[&str],
    assigned: &HashSet<&str>,
) -> Result<Table> {
    let table = read_columns::<R>(snapshot, wanted)?;
    let trials = table.texts("trial_id").map(Texts::distinct);
    let trials = trials.unwrap_or_default();
    let unknown = trials.iter().filter(|id| !assigned.contains(id.as_str()));
    let unknown: Vec<&String> = unknown.collect();
    if unknown.is_empty() {
        return Ok(table);
    }
    let shown = |id: &&&String| validate_identifier("trial_id", id, 64).is_ok();
    Err(BundleError::UnknownTrials {
        file: R::FILE,
        trials: unknown.len(),
        example: unknown.iter().find(shown).map(|id| (*id).clone()),
    })
}

fn in_table<R: Record>(problem: AnorError) -> BundleError {
    BundleError::Records {
        file: R::FILE,
        problem: problem.to_string(),
    }
}
