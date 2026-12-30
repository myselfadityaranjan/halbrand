//! A study in its folder.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use halbrand_anor::{
    read_stored_json, validate_identifier, validate_label_trust, validate_one_row_per_trial,
    validate_one_target_per_trial, AnorError, AssignmentRecord, ClockDomain, ContextRecord,
    LabelRecord, ObservationRecord, OutcomeRecord, RunManifest, StudyConfig, TestOpening,
    WithdrawalAuditEntry, WithdrawalImpact, WithdrawalLedger, BUNDLE_FORMAT,
};
use halbrand_gil::GIL_EXTRACTOR_REVISION;
use halbrand_westfold::{SplitRole, TrialSplitRow};
use serde_json::Value as Json;

use crate::error::{At, BundleError, Result};
use crate::files::{is_inside, Change, Files, Snapshot};
use crate::json;
use crate::record::{check_each, columns_of, from_table, to_table, Record};
use crate::study;
use crate::table::{too_many_rows, Column, Table, Texts, TOO_LONG};
use crate::time::now;
use crate::trials::IncompleteTrials;

pub(crate) const LEDGER: &str = "withdrawal_ledger.json";

/// A study in its folder, usually called something like `run-01.hb`.
///
/// Every file is recorded with its checksum in `manifest.json` and checked when it is read. That
/// catches accidents and stale files. It does not stop someone who also edits the manifest.
/// Each method that writes does all of its work or none of it, one program at a time.
#[derive(Debug, Clone)]
pub struct Bundle {
    pub(crate) files: Files,
}

/// What `manifest.json` says about a new study.
#[derive(Debug, Clone, Copy)]
pub struct NewStudy<'a> {
    pub revision: &'a str,
    pub owner: &'a str,
    pub scope: &'a str,
}

impl Default for NewStudy<'_> {
    fn default() -> Self {
        Self {
            revision: "rev-01",
            owner: "local-researcher",
            scope: "research_only",
        }
    }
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
    /// What the study still says about these trials, one sentence for each file.
    pub kept: Vec<String>,
}

/// How the test set was used before, and what is different since the first time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestUse {
    /// How often it was opened, this time included.
    pub times_opened: usize,
    /// How many other models were tested on it.
    pub other_models_tested_before: usize,
    /// Trials that were in it the first time, and are not any more.
    pub left_out: Vec<String>,
    /// Trials that joined it after the first time.
    pub added: Vec<String>,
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
    pub(crate) fn new(table: Table) -> Self {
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

    pub(crate) const fn table(&self) -> &Table {
        &self.table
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
        rows.map(|row| from_table(&self.table, *row as usize, Record::check_stored))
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
            written_by: BTreeMap::new(),
            splits_made_with: None,
            test_set_openings: Vec::new(),
            checked_before_split: false,
            imported_with: None,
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
            let (study, study_sha256) = newest_study(change.before())?;
            let before = Accepted::of(&change.manifest);
            accept(change, &study, study_sha256);
            let after = Accepted::of(&change.manifest);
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
            let assignments = read_records::<AssignmentRecord>(change.before())?;
            link_to_participants(&mut ledger, &assignments);
            for trial in trials_in_any_table(change.before())? {
                if ledger.graph.get(&trial).is_none() {
                    ledger.register(&trial, "trial", Vec::new());
                }
            }
            let is_participant =
                |t: &AssignmentRecord| t.participant_id.as_deref() == Some(record_id);
            let is_known = ledger.graph.mentions(record_id) || ledger.is_withdrawn(record_id);
            if !is_known && !assignments.iter().any(is_participant) {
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

    /// Trials that were withdrawn themselves or belong to a withdrawn participant. This includes
    /// trials that only have rows in other tables, because they are not assigned any more.
    pub fn withdrawn_trials(&self) -> Result<BTreeSet<String>> {
        self.files.read(|snapshot| {
            let ledger = ledger(snapshot)?;
            let mut gone = withdrawn_trials(&ledger, &read_records(snapshot)?);
            let others = trials_in_any_table(snapshot)?;
            gone.extend(others.into_iter().filter(|id| ledger.is_withdrawn(id)));
            Ok(gone)
        })
    }

    /// Deletes withdrawn trials' data, and the models and reports made from them.
    ///
    /// The assignment and split tables keep a row for each trial, so that its block still counts
    /// as incomplete, and the ledger keeps every withdrawn ID, so that nobody adds the data again.
    /// Nothing says any more whose trial it was, unless only one person withdrew. This cannot be
    /// undone.
    pub fn delete_withdrawn(&self) -> Result<Deleted> {
        self.files.change(|change| {
            let mut ledger = ledger(change.before())?;
            let mut assignments = read_table::<AssignmentRecord>(change.before())?;
            let mut gone = withdrawn_trials(&ledger, &records_of(&assignments)?);
            let others = trials_in_any_table(change.before())?;
            gone.extend(others.into_iter().filter(|id| ledger.is_withdrawn(id)));

            let assigned = trials_in(&assignments);
            let (assigned, unassigned): (BTreeSet<_>, BTreeSet<_>) = gone
                .iter()
                .cloned()
                .partition(|id| assigned.contains(id.as_str()));
            if change.before().records(AssignmentRecord::FILE) {
                redact(&mut assignments, &assigned, &WITHDRAWN_ASSIGNMENT);
                write_table::<AssignmentRecord>(change, &assignments)?;
            }
            let has_splits = change.before().records(TrialSplitRow::FILE);
            if has_splits {
                let mut splits = read_table::<TrialSplitRow>(change.before())?;
                delete_from(&mut splits, &unassigned);
                redact(&mut splits, &assigned, &WITHDRAWN_SPLIT);
                write_table::<TrialSplitRow>(change, &splits)?;
            }
            delete_rows::<ObservationRecord>(change, &gone)?;
            delete_rows::<ContextRecord>(change, &gone)?;
            delete_rows::<LabelRecord>(change, &gone)?;
            delete_rows::<OutcomeRecord>(change, &gone)?;

            let mut artifacts = Vec::new();
            for node in ledger.graph.revoked() {
                let id = &node.artifact_id;
                let names = [id.clone(), format!("{id}.json")];
                // The name of a trial can be that of a table.
                let is_artifact =
                    |name: &str| name.starts_with("model/") || name.starts_with("report/");
                let stored: Vec<_> = names
                    .iter()
                    .filter(|name| is_artifact(name) && change.before().records(name))
                    .collect();
                if !stored.is_empty() {
                    artifacts.push(id.clone());
                }
                for name in stored {
                    change.delete(name);
                }
            }
            let mut openings = change.manifest.test_set_openings.iter();
            let was_tested =
                openings.any(|o| o.trials.as_ref().is_some_and(|t| !t.is_disjoint(&gone)));
            let anyone = ledger.revoked_reasons.len();
            ledger.forget(&gone);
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
                kept: what_is_kept(assigned.len(), has_splits, was_tested, anyone > 0),
            })
        })
    }

    /// Stores a model, given as JSON text, with the trials it was made from. A later withdrawal
    /// of one of them blocks the model. Returns its path inside the bundle.
    pub fn write_model(
        &self,
        name: &str,
        json: &str,
        made_from: &BTreeSet<String>,
    ) -> Result<String> {
        let file = artifact_file("model", name, ".json")?;
        self.files.change(|change| {
            change.write(&file, json.into());
            register(change, &format!("model/{name}"), "model", made_from)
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

    /// Logs one look at the test set, and compares it with the looks before.
    pub fn record_test_opening(&self, model_names: &BTreeSet<String>) -> Result<TestUse> {
        self.files.change(|change| {
            let splits = read_records::<TrialSplitRow>(change.before())?.into_iter();
            let sealed = splits.filter(|row| {
                let is_test = matches!(row.role, SplitRole::Test | SplitRole::OutsiderTest);
                is_test && row.excluded_reason.is_none()
            });
            let sealed = sealed.map(|row| row.trial_id).collect();
            open_test(change, model_names, sealed)
        })
    }

    /// Stores one row for each planned trial. If a trial of a participant is left out that was
    /// there before, a withdrawal of the participant still reaches what is left of it. A trial of
    /// someone who withdrew stays withdrawn, whoever the new row names.
    pub fn write_assignments(&self, records: &[AssignmentRecord]) -> Result<()> {
        let table = to_table(records)?;
        self.files.change(|change| {
            let assigned = trials_in(&table);
            // Writing a damaged table again repairs the study.
            let before = read_records::<AssignmentRecord>(change.before());
            let mut lost = before.unwrap_or_default();
            let mut ledger = ledger(change.before())?;
            lost.retain(|t| {
                let is_dropped = !assigned.contains(t.trial_id.as_str());
                let participant = t.participant_id.as_deref();
                participant.is_some_and(|p| is_dropped || ledger.is_withdrawn(p))
            });
            if !lost.is_empty() {
                link_to_participants(&mut ledger, &lost);
                write_ledger(change, &ledger)?;
            }
            write_table::<AssignmentRecord>(change, &table)
        })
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
        self.files.read(read_tables)
    }

    /// Fails if a table has rows of trials that nobody assigned. Returns the completed trials whose
    /// events look incomplete. Withdrawn trials do not count.
    pub fn check_trials(&self) -> Result<IncompleteTrials> {
        self.files.read(|snapshot| {
            let events = check_trials(snapshot)?;
            let assignments = read_records(snapshot)?;
            let withdrawn = withdrawn_trials(&ledger(snapshot)?, &assignments);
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

/// The current `study.toml` with its checksum, whether or not a plan accepted it.
pub(crate) fn newest_study(snapshot: &Snapshot) -> Result<(StudyConfig, String)> {
    let text = snapshot.study_toml()?;
    let study = study::parse_supported(&text)?;
    let stored = read_columns::<ObservationRecord>(snapshot, &["clock_domain"])?;
    if let Some(Column::Text(clocks)) = stored.column("clock_domain") {
        study::check_clocks(clocks.iter(), &study)?;
    }
    Ok((study, study::checksum(&text)))
}

/// Makes later steps go by this `study.toml`.
pub(crate) fn accept(change: &mut Change, study: &StudyConfig, study_sha256: String) {
    let accepted = Accepted {
        study_sha256,
        seed: study.seed,
        retention_days: study.privacy.retention_days,
    };
    accepted.put_into(&mut change.manifest);
}

pub(crate) fn accepted_study(snapshot: &Snapshot) -> Result<StudyConfig> {
    let text = snapshot.study_toml()?;
    if study::checksum(&text) != snapshot.manifest.study_sha256 {
        return Err(BundleError::StudyChanged);
    }
    study::parse_study(&text)
}

pub(crate) fn ledger(snapshot: &Snapshot) -> Result<WithdrawalLedger> {
    let text = snapshot.text(LEDGER)?;
    read_stored_json(&text).map_err(|e| BundleError::unreadable(LEDGER, e))
}

fn write_ledger(change: &mut Change, ledger: &WithdrawalLedger) -> Result<()> {
    let text = json::file(ledger).map_err(|e| BundleError::unreadable(LEDGER, e))?;
    change.write(LEDGER, text.into());
    Ok(())
}

pub(crate) fn register(
    change: &mut Change,
    id: &str,
    kind: &str,
    parents: &BTreeSet<String>,
) -> Result<()> {
    // One change can register several artifacts.
    let mut ledger = match change.written(LEDGER) {
        Some(bytes) => {
            serde_json::from_slice(bytes).map_err(|e| BundleError::unreadable(LEDGER, e))?
        }
        None => ledger(change.before())?,
    };
    ledger.register(id, kind, parents.iter().cloned().collect());
    write_ledger(change, &ledger)
}

/// Logs one look at the test set, which has the trials in `sealed`.
pub(crate) fn open_test(
    change: &mut Change,
    model_names: &BTreeSet<String>,
    sealed: BTreeSet<String>,
) -> Result<TestUse> {
    let mut models = BTreeMap::new();
    for name in model_names {
        let file = format!("model/{name}.json");
        let sha = change.manifest.artifact_checksums.get(&file);
        let sha = sha.ok_or_else(|| BundleError::NotWritten(file.clone()))?;
        models.insert(name.clone(), sha.clone());
    }
    let openings = &mut change.manifest.test_set_openings;
    let mut others: BTreeSet<&String> = openings.iter().flat_map(|o| o.models.values()).collect();
    for sha in models.values() {
        others.remove(sha);
    }
    let other_models_tested_before = others.len();
    let first = openings.iter().find_map(|opening| opening.trials.as_ref());
    let is_first = first.is_none();
    let first = first.unwrap_or(&sealed);
    let left_out = first.difference(&sealed).cloned().collect();
    let added = sealed.difference(first).cloned().collect();
    openings.push(TestOpening {
        opened_at: now(),
        models,
        trials: is_first.then_some(sealed),
        other: BTreeMap::new(),
    });
    Ok(TestUse {
        times_opened: openings.len(),
        other_models_tested_before,
        left_out,
        added,
    })
}

/// The path of a model or report inside the bundle.
pub(crate) fn artifact_file(folder: &str, name: &str, ending: &str) -> Result<String> {
    let doubtful = |part: &str| part.is_empty() || part == ".";
    if !is_inside(name) || name.contains('\\') || name.split('/').any(doubtful) {
        return Err(BundleError::BadName(name.to_owned()));
    }
    Ok(format!("{folder}/{name}{ending}"))
}

fn read_some<R: Record>(snapshot: &Snapshot, wanted: Option<&[&str]>) -> Result<Table> {
    let columns = columns_of::<R>();
    match snapshot.read(R::FILE)? {
        Some(bytes) => Table::from_parquet(R::FILE, bytes, &columns, wanted, R::MOST_ROWS),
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

/// The records of a table, without a check, so that someone can read them to correct them.
fn records_of<R: Record>(table: &Table) -> Result<Vec<R>> {
    let rows = 0..table.len();
    rows.map(|row| from_table(table, row, |_| Ok(()))).collect()
}

fn checked_records_of<R: Record>(table: &Table) -> Result<Vec<R>> {
    let rows = 0..table.len();
    rows.map(|row| from_table(table, row, R::check_stored))
        .collect()
}

fn read_records<R: Record>(snapshot: &Snapshot) -> Result<Vec<R>> {
    records_of(&read_table::<R>(snapshot)?)
}

pub(crate) fn write_table<R: Record>(change: &mut Change, table: &Table) -> Result<()> {
    let too_large = |problem: String| BundleError::TooLarge {
        file: R::FILE.to_owned(),
        problem,
    };
    if table.len() > R::MOST_ROWS {
        return Err(too_large(too_many_rows(R::MOST_ROWS)));
    }
    if let Some((row, name)) = table.long_text() {
        let problem = format!("in row {}, {name} {TOO_LONG}", row + 1);
        return Err(too_large(problem));
    }
    change.write(R::FILE, table.to_parquet(R::FILE)?);
    Ok(())
}

pub(crate) fn withdrawn_trials(
    ledger: &WithdrawalLedger,
    assignments: &[AssignmentRecord],
) -> BTreeSet<String> {
    let gone = assignments.iter().filter(|t| {
        let participant = t.participant_id.as_deref();
        ledger.is_withdrawn(&t.trial_id) || participant.is_some_and(|p| ledger.is_withdrawn(p))
    });
    gone.map(|t| t.trial_id.clone()).collect()
}

/// Notes in the ledger whose trials these are.
fn link_to_participants(ledger: &mut WithdrawalLedger, trials: &[AssignmentRecord]) {
    for trial in trials {
        let parents: Vec<String> = trial.participant_id.iter().cloned().collect();
        let known = ledger.graph.get(&trial.trial_id);
        // One that was withdrawn stays withdrawn, whoever it is said to be from later.
        if known.is_none_or(|node| !node.revoked && node.parents != parents) {
            ledger.register(&trial.trial_id, "trial", parents);
        }
    }
}

/// Every trial that a table names, whether or not it is assigned.
fn trials_in_any_table(snapshot: &Snapshot) -> Result<BTreeSet<String>> {
    fn add<R: Record>(snapshot: &Snapshot, found: &mut BTreeSet<String>) -> Result<()> {
        let table = read_columns::<R>(snapshot, &[])?;
        found.extend(trials_in(&table).into_iter().map(str::to_owned));
        Ok(())
    }
    let mut found = BTreeSet::new();
    add::<AssignmentRecord>(snapshot, &mut found)?;
    add::<ObservationRecord>(snapshot, &mut found)?;
    add::<ContextRecord>(snapshot, &mut found)?;
    add::<LabelRecord>(snapshot, &mut found)?;
    add::<TrialSplitRow>(snapshot, &mut found)?;
    add::<OutcomeRecord>(snapshot, &mut found)?;
    Ok(found)
}

/// What the study still says after a deletion.
fn what_is_kept(assigned: usize, has_splits: bool, was_tested: bool, anyone: bool) -> Vec<String> {
    let trials = match assigned {
        1 => "the deleted trial".to_owned(),
        many => format!("each of the {many} deleted trials"),
    };
    let design = format!(
        "assignments.parquet keeps the ID, block, role and source revision of {trials}, so that \
         the block still counts as incomplete"
    );
    let splits = format!("splits.parquet keeps the group and the role of {trials}");
    let tested = "manifest.json keeps the IDs of the trials that were in the first test";
    let ledger = "withdrawal_ledger.json keeps every withdrawn ID, but no reason and not whose \
                  trial it was, so that nobody adds the data again";
    [
        (assigned > 0).then_some(design),
        (assigned > 0 && has_splits).then_some(splits),
        was_tested.then(|| tested.to_owned()),
        anyone.then(|| ledger.to_owned()),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Which rows of a table are about one of these trials.
fn rows_of(table: &Table, trials: &BTreeSet<String>) -> Vec<bool> {
    texts_in(table, "trial_id")
        .map(|id| id.is_some_and(|id| trials.contains(id)))
        .collect()
}

/// What takes the place of a value in the row of a deleted trial.
#[derive(Debug, Clone, Copy)]
enum Instead {
    Nothing,
    Text(&'static str),
    /// The text, but only where there was one.
    TextIfAny(&'static str),
    Zero,
}

/// Everything in an assignment that says whose trial it was, or how it went.
const WITHDRAWN_ASSIGNMENT: [(&str, Instead); 5] = [
    ("participant_id", Instead::Nothing),
    ("terminal_status", Instead::Text("interrupted")),
    ("reason", Instead::Text("withdrawn")),
    ("started_ms", Instead::Zero),
    ("dropped_events", Instead::Zero),
];

/// Someone can have written the reason, and an excluded trial has to stay excluded.
const WITHDRAWN_SPLIT: [(&str, Instead); 1] =
    [("excluded_reason", Instead::TextIfAny("withdrawn"))];

/// Replaces values in the rows of these trials.
fn redact(table: &mut Table, trials: &BTreeSet<String>, columns: &[(&str, Instead)]) {
    let gone = rows_of(table, trials);
    for (name, instead) in columns {
        match table.column_mut(name) {
            Some(Column::Text(texts)) => {
                let rows = texts.iter().zip(&gone);
                let redacted = rows.map(|(text, gone)| match instead {
                    _ if !gone => text,
                    Instead::Text(instead) => Some(*instead),
                    Instead::TextIfAny(instead) => text.and(Some(*instead)),
                    Instead::Nothing | Instead::Zero => None,
                });
                *texts = redacted.collect();
            }
            Some(Column::Int64(numbers)) => {
                for (number, _) in numbers.iter_mut().zip(&gone).filter(|(_, gone)| **gone) {
                    *number = Some(0);
                }
            }
            _ => {}
        }
    }
}

fn delete_from(table: &mut Table, trials: &BTreeSet<String>) {
    let gone = rows_of(table, trials);
    table.keep(&gone.into_iter().map(|gone| !gone).collect::<Vec<_>>());
}

fn delete_rows<R: Record>(change: &mut Change, trials: &BTreeSet<String>) -> Result<()> {
    if change.before().records(R::FILE) {
        let mut table = read_table::<R>(change.before())?;
        delete_from(&mut table, trials);
        write_table::<R>(change, &table)?;
    }
    Ok(())
}

/// Reads all tables, and checks that their rows fit together.
pub(crate) fn read_tables(snapshot: &Snapshot) -> Result<Tables> {
    let assignments = read_table::<AssignmentRecord>(snapshot)?;
    let observations = read_table::<ObservationRecord>(snapshot)?;
    let context = read_table::<ContextRecord>(snapshot)?;
    let labels = read_table::<LabelRecord>(snapshot)?;
    let splits = read_table::<TrialSplitRow>(snapshot)?;
    let outcomes = read_table::<OutcomeRecord>(snapshot)?;

    let assigned = trials_in(&assignments);
    only_assigned::<ObservationRecord>(&observations, &assigned)?;
    one_row_per_trial::<ContextRecord>(&context, &assigned)?;
    one_target_per_trial(&labels, &assigned)?;
    one_row_per_trial::<TrialSplitRow>(&splits, &assigned)?;
    one_row_per_trial::<OutcomeRecord>(&outcomes, &assigned)?;
    Ok(Tables {
        assignments: checked_records_of(&assignments)?,
        observations: Observations::new(observations),
        context: checked_records_of(&context)?,
        labels: checked_records_of(&labels)?,
        splits: checked_records_of(&splits)?,
        outcomes: checked_records_of(&outcomes)?,
    })
}

/// Checks the same as [`read_tables`], but reads only the columns that this takes. Returns what
/// identifies the events.
fn check_trials(snapshot: &Snapshot) -> Result<Table> {
    let assignments = read_columns::<AssignmentRecord>(snapshot, &[])?;
    let assigned = trials_in(&assignments);
    one_row_per_trial::<ContextRecord>(&read_columns::<ContextRecord>(snapshot, &[])?, &assigned)?;
    one_target_per_trial(
        &read_columns::<LabelRecord>(snapshot, &["target"])?,
        &assigned,
    )?;
    one_row_per_trial::<TrialSplitRow>(&read_columns::<TrialSplitRow>(snapshot, &[])?, &assigned)?;
    one_row_per_trial::<OutcomeRecord>(&read_columns::<OutcomeRecord>(snapshot, &[])?, &assigned)?;
    let events = read_columns::<ObservationRecord>(snapshot, &["stream_id", "seq"])?;
    only_assigned::<ObservationRecord>(&events, &assigned)?;
    Ok(events)
}

fn trials_in(table: &Table) -> HashSet<&str> {
    texts_in(table, "trial_id").flatten().collect()
}

/// Fails if a table has rows of trials that nobody assigned.
fn only_assigned<R: Record>(table: &Table, assigned: &HashSet<&str>) -> Result<()> {
    let trials = table.texts("trial_id").map(Texts::distinct);
    let trials = trials.unwrap_or_default();
    let unknown = trials.iter().filter(|id| !assigned.contains(id.as_str()));
    let unknown: Vec<&String> = unknown.collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let shown = |id: &&&String| validate_identifier("trial_id", id, 64).is_ok();
    Err(BundleError::UnknownTrials {
        file: R::FILE,
        trials: unknown.len(),
        example: unknown.iter().find(shown).map(|id| (*id).clone()),
    })
}

/// Older versions stored a second row of a trial.
fn one_row_per_trial<R: Record>(table: &Table, assigned: &HashSet<&str>) -> Result<()> {
    only_assigned::<R>(table, assigned)?;
    validate_one_row_per_trial(texts_in(table, "trial_id").flatten()).map_err(in_table::<R>)
}

/// Older versions stored labels that contradict each other.
fn one_target_per_trial(labels: &Table, assigned: &HashSet<&str>) -> Result<()> {
    only_assigned::<LabelRecord>(labels, assigned)?;
    let targets = texts_in(labels, "trial_id").zip(texts_in(labels, "target"));
    validate_one_target_per_trial(targets.filter_map(|(trial, target)| Some((trial?, target?))))
        .map_err(in_table::<LabelRecord>)
}

fn in_table<R: Record>(problem: AnorError) -> BundleError {
    BundleError::Records {
        file: R::FILE,
        problem: problem.to_string(),
    }
}
