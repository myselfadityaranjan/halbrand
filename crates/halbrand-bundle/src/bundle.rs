//! A study in its folder.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use halbrand_anor::{
    read_stored_json, validate_identifier, validate_label_trust, validate_one_row_per_trial,
    validate_one_target_per_trial, AnorError, AssignmentRecord, ClockDomain, ContextRecord,
    LabelRecord, ObservationRecord, OutcomeRecord, RunManifest, StudyConfig, TestOpening,
    WithdrawalAuditEntry, WithdrawalImpact, WithdrawalLedger, BUNDLE_FORMAT, TRIAL,
};
use halbrand_gil::GIL_EXTRACTOR_REVISION;
use halbrand_westfold::{SplitRole, TrialSplitRow};
use serde::Serialize;
use serde_json::Value as Json;

use crate::error::{At, BundleError, Result};
use crate::files::{is_inside, Change, Files, Listener, Snapshot};
use crate::json;
use crate::record::{
    check_each, columns_of, from_table, missing, required, to_table, OwnFields, Record,
};
use crate::study;
use crate::table::{Column, Table, Texts};
use crate::time::now;
use crate::trials::IncompleteTrials;
use crate::withdrawn::{rewrite, Instead, RowFate};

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
    /// A name that you can give to this version of the study.
    pub revision: &'a str,
    /// Who is responsible for it.
    pub owner: &'a str,
    /// What it may be used for, in your own words.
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
    /// Labels that someone inferred, for example from the behaviour itself.
    pub inferred: bool,
    /// Labels that only the trace or the agent states.
    pub self_declared: bool,
}

/// What [`Bundle::revoke`] withdrew.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Withdrawal {
    /// What may no longer be used.
    #[serde(flatten)]
    pub impact: WithdrawalImpact,
    /// The tables that could not be read. Without `assignments.parquet`, trials of a participant
    /// can be missing from the impact. Repair it and withdraw the participant again.
    pub not_searched: Vec<&'static str>,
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
    /// Trials that were in it the first time and are not any more, although nobody withdrew them.
    pub left_out: Vec<String>,
    /// Trials that joined it after the first time.
    pub added: Vec<String>,
}

/// The records of a new study.
#[derive(Debug, Clone, Default)]
pub struct Records {
    /// Every trial that was planned, whether or not it finished.
    pub assignments: Vec<AssignmentRecord>,
    /// What happened in the trials.
    pub observations: Vec<ObservationRecord>,
    /// The circumstances of each trial, such as its task and its harness.
    pub context: Vec<ContextRecord>,
    /// Which agent made each trial.
    pub labels: Vec<LabelRecord>,
    /// How well each trial went.
    pub outcomes: Vec<OutcomeRecord>,
}

/// Every table of a study.
#[derive(Debug, Clone)]
pub struct Tables {
    /// Every trial that was planned, whether or not it finished.
    pub assignments: Vec<AssignmentRecord>,
    /// What happened in the trials.
    pub observations: Observations,
    /// The circumstances of each trial, such as its task and its harness.
    pub context: Vec<ContextRecord>,
    /// Which agent made each trial.
    pub labels: Vec<LabelRecord>,
    /// Which part of the study each trial belongs to.
    pub splits: Vec<TrialSplitRow>,
    /// How well each trial went.
    pub outcomes: Vec<OutcomeRecord>,
}

/// The events of a study. They stay packed until someone asks for those of a trial.
#[derive(Debug, Clone)]
pub struct Observations {
    table: Table,
    rows: BTreeMap<Arc<str>, Vec<u32>>,
}

impl Observations {
    pub(crate) fn new(table: Table) -> Self {
        let mut rows: BTreeMap<Arc<str>, Vec<u32>> = BTreeMap::new();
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

    /// Whether there is no event.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    /// Every trial that has events, in order of its name.
    pub fn trials(&self) -> impl Iterator<Item = &str> {
        self.rows.keys().map(AsRef::as_ref)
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

    /// Makes changes fail with [`BundleError::Stopped`] once `stop` is true, also while they wait
    /// for another program. One that has begun is still finished.
    #[doc(hidden)]
    #[must_use]
    pub fn stopped_by(mut self, stop: Arc<AtomicBool>) -> Self {
        self.files.stop = stop;
        self
    }

    /// Calls `tell` with a sentence for the user when a change has waited for another program for
    /// a second.
    #[must_use]
    pub fn on_wait(mut self, tell: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.files.on_wait = Listener::new(tell);
        self
    }

    /// The folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.files.root()
    }

    /// Refuses a place that holds anything, so that a new study never replaces a file.
    #[doc(hidden)]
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
        let manifest = first_manifest(&study, study_toml, new);
        bundle.files.create(manifest, study_toml, |change| {
            write_ledger(change, &WithdrawalLedger::new())
        })?;
        Ok(bundle)
    }

    /// What `manifest.json` says about the study.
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

    /// What was made from what, and what was withdrawn.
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

    /// Withdraws a trial or participant, along with everything made from it. A table that cannot be
    /// read does not stop this, unless nothing else knows the ID.
    pub fn revoke(&self, record_id: &str, reason: &str) -> Result<Withdrawal> {
        self.files.change(|change| {
            let mut ledger = ledger(change.before())?;
            let mut not_searched = Vec::new();
            match read_people(change.before()) {
                Ok(people) => link_to_participants(&mut ledger, people_in(&people)),
                // It may still name its trials, but not whose they are.
                Err(_) => not_searched.push(AssignmentRecord::FILE),
            }
            let mut is_known = ledger.graph.mentions(record_id) || ledger.is_withdrawn(record_id);
            for (file, table) in trials_of_each_table(change.before()) {
                match table {
                    Ok(table) => is_known |= trials_in(&table).contains(record_id),
                    Err(_) => not_searched.push(file),
                }
            }
            not_searched.dedup();
            if !is_known {
                return Err(BundleError::NothingToWithdraw {
                    id: record_id.to_owned(),
                    not_searched,
                });
            }
            let impact = ledger.revoke(record_id, reason);
            write_ledger(change, &ledger)?;
            Ok(Withdrawal {
                impact,
                not_searched,
            })
        })
    }

    /// Fails if a record or artifact was withdrawn.
    pub fn ensure_permitted(&self, id: &str) -> Result<()> {
        Ok(self.ledger()?.ensure_permitted(id)?)
    }

    /// Trials that were withdrawn themselves or belong to a withdrawn participant. This includes
    /// trials that only have rows in other tables, because they are not assigned any more.
    pub fn withdrawn_trials(&self) -> Result<BTreeSet<String>> {
        self.files
            .read(|snapshot| withdrawn_anywhere(snapshot, &ledger(snapshot)?))
    }

    /// Deletes withdrawn trials' data, and the models and reports made from them.
    ///
    /// The assignment and split tables keep a row for each trial, so that its block still counts
    /// as incomplete, and the ledger keeps every withdrawn ID, so that nobody adds the data again.
    /// Nothing says any more whose trial it was, unless only one person withdrew. This cannot be
    /// undone. It also works if a newer version of Halbrand added columns to the study.
    pub fn delete_withdrawn(&self) -> Result<Deleted> {
        self.files.change(|change| {
            let mut ledger = ledger(change.before())?;
            link_to_participants(&mut ledger, people_in(&read_people(change.before())?));
            let gone = withdrawn_anywhere(change.before(), &ledger)?;
            let assignments = read_columns::<AssignmentRecord>(change.before(), &[])?;
            let assigned = trials_in(&assignments);
            let (assigned, unassigned): (BTreeSet<_>, BTreeSet<_>) = gone
                .iter()
                .cloned()
                .partition(|id| assigned.contains(id.as_str()));
            let nobody = BTreeSet::new();
            edit_rows::<AssignmentRecord>(change, &nobody, &assigned, &WITHDRAWN_ASSIGNMENT)?;
            edit_rows::<TrialSplitRow>(change, &unassigned, &assigned, &WITHDRAWN_SPLIT)?;
            edit_rows::<ObservationRecord>(change, &gone, &nobody, &[])?;
            edit_rows::<ContextRecord>(change, &gone, &nobody, &[])?;
            edit_rows::<LabelRecord>(change, &gone, &nobody, &[])?;
            edit_rows::<OutcomeRecord>(change, &gone, &nobody, &[])?;
            let has_splits = change.before().records(TrialSplitRow::FILE);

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
            let anyone = ledger.revoked_reasons.len();
            ledger.forget(&gone);
            let mut first_test = change.manifest.first_test_trials().into_iter().flatten();
            let was_tested = first_test.any(|trial| ledger.is_withdrawn(trial));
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

    /// Whether a report with this name was stored.
    pub fn has_report(&self, name: &str) -> Result<bool> {
        let manifest = self.manifest()?;
        Ok(manifest
            .artifact_checksums
            .contains_key(&format!("report/{name}")))
    }

    /// Logs one look at the test set, and compares it with the looks before.
    pub fn record_test_opening(&self, model_names: &BTreeSet<String>) -> Result<TestUse> {
        self.files.change(|change| {
            let splits = read_table::<TrialSplitRow>(change.before())?;
            let mut sealed = BTreeSet::new();
            for row in records_in::<TrialSplitRow>(&splits) {
                let row = row?;
                let is_test = matches!(row.role, SplitRole::Test | SplitRole::OutsiderTest);
                if is_test && row.excluded_reason.is_none() {
                    sealed.insert(row.trial_id);
                }
            }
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
            let mut ledger = ledger(change.before())?;
            let is_from_withdrawn = |(_, participant): &(&str, Option<&str>)| {
                participant.is_some_and(|p| ledger.is_withdrawn(p))
            };
            // Writing a damaged table again repairs the study.
            let before = read_people(change.before()).ok();
            let lost = before.iter().flat_map(people_in).filter(|person| {
                let is_dropped = person.1.is_some() && !assigned.contains(person.0);
                is_dropped || is_from_withdrawn(person)
            });
            let new = people_in(&table).filter(is_from_withdrawn);
            let linked: Vec<_> = lost.chain(new).collect();
            if !linked.is_empty() {
                link_to_participants(&mut ledger, linked);
                write_ledger(change, &ledger)?;
            }
            write_table::<AssignmentRecord>(change, &table)
        })
    }

    /// Stores the events of all trials, in place of those that were there.
    pub fn write_observations(&self, records: &[ObservationRecord]) -> Result<()> {
        let table = to_table(records)?;
        self.files.change(|change| {
            study::check_new_clocks(records, &accepted_study(change.before())?)?;
            write_table::<ObservationRecord>(change, &table)
        })
    }

    /// Stores the circumstances of all trials, in place of those that were there.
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

    /// Stores how well the trials went, in place of what was there.
    pub fn write_outcomes(&self, records: &[OutcomeRecord]) -> Result<()> {
        self.write(records)
    }

    fn write<R: Record>(&self, records: &[R]) -> Result<()> {
        let table = to_table(records)?;
        self.files.change(|change| write_table::<R>(change, &table))
    }

    /// A table as it is stored. It is empty if it was never written.
    #[doc(hidden)]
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
            let withdrawn = withdrawn_trials(&ledger(snapshot)?, people_of(&assignments));
            Ok(IncompleteTrials::find(&assignments, &events, &withdrawn))
        })
    }
}

/// The manifest of a study without records.
pub(crate) fn first_manifest(study: &StudyConfig, study_toml: &str, new: NewStudy) -> RunManifest {
    let versions = [
        ("halbrand_core", env!("CARGO_PKG_VERSION")),
        ("gil", GIL_EXTRACTOR_REVISION),
    ];
    RunManifest {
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
    change.manifest.study_sha256 = study_sha256;
    change.manifest.seed = study.seed;
    change.manifest.retention_days = study.privacy.retention_days;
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

/// Logs one look at the test set, which has the trials in `sealed` that nobody withdrew.
pub(crate) fn open_test(
    change: &mut Change,
    model_names: &BTreeSet<String>,
    mut sealed: BTreeSet<String>,
) -> Result<TestUse> {
    let ledger = ledger(change.before())?;
    let withdrawn = withdrawn_trials(&ledger, people_in(&read_people(change.before())?));
    // One that has no row any more is only in the ledger.
    let is_withdrawn = |trial: &String| withdrawn.contains(trial) || ledger.is_withdrawn(trial);
    sealed.retain(|trial| !is_withdrawn(trial));
    let mut models = BTreeMap::new();
    for name in model_names {
        let file = format!("model/{name}.json");
        let sha = change.manifest.artifact_checksums.get(&file);
        let sha = sha.ok_or_else(|| BundleError::NotWritten(file.clone()))?;
        models.insert(name.clone(), sha.clone());
    }
    let first = change.manifest.first_test_trials();
    let is_first = first.is_none();
    let first = first.unwrap_or(&sealed);
    let left_out = first
        .difference(&sealed)
        .filter(|trial| !is_withdrawn(trial));
    let left_out = left_out.cloned().collect();
    let added = sealed.difference(first).cloned().collect();
    let openings = &mut change.manifest.test_set_openings;
    let mut others: BTreeSet<&String> = openings.iter().flat_map(|o| o.models.values()).collect();
    for sha in models.values() {
        others.remove(sha);
    }
    let other_models_tested_before = others.len();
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
        Some(bytes) => Table::from_parquet(R::FILE, bytes, &columns, wanted, R::MOST),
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

/// The records of a table one by one, without a check, so that someone can read them to correct
/// them.
fn records_in<R: Record>(table: &Table) -> impl Iterator<Item = Result<R>> + '_ {
    (0..table.len()).map(|row| from_table(table, row, |_| Ok(())))
}

fn checked_records_of<R: Record>(table: &Table) -> Result<Vec<R>> {
    let rows = 0..table.len();
    all_of(rows.map(|row| from_table(table, row, R::check_stored)))
}

fn read_records<R: Record>(snapshot: &Snapshot) -> Result<Vec<R>> {
    all_of(records_in(&read_table::<R>(snapshot)?))
}

/// Puts the records of a table together, and stops as soon as they would take too much memory.
fn all_of<R: Record>(records: impl Iterator<Item = Result<R>>) -> Result<Vec<R>> {
    let mut own_fields = OwnFields::none();
    let counted = records.map(|record| {
        let record = record?;
        let is_fit = own_fields.add(&record);
        is_fit.map_err(|problem| BundleError::unreadable(R::FILE, problem))?;
        Ok(record)
    });
    counted.collect()
}

pub(crate) fn write_table<R: Record>(change: &mut Change, table: &Table) -> Result<()> {
    if let Some(problem) = table.exceeds(R::MOST) {
        let file = R::FILE.to_owned();
        return Err(BundleError::TooLarge { file, problem });
    }
    change.write(R::FILE, table.to_parquet(R::FILE)?);
    Ok(())
}

/// Reads whose trials the assigned ones are, for [`people_in`].
fn read_people(snapshot: &Snapshot) -> Result<Table> {
    read_columns::<AssignmentRecord>(snapshot, &["participant_id"])
}

/// The trial and the participant in each row.
fn people_in(assignments: &Table) -> impl Iterator<Item = (&str, Option<&str>)> {
    let people = texts_in(assignments, "participant_id");
    let trials = texts_in(assignments, "trial_id").zip(people);
    trials.filter_map(|(trial, participant)| Some((trial?, participant)))
}

pub(crate) fn people_of(
    assignments: &[AssignmentRecord],
) -> impl Iterator<Item = (&str, Option<&str>)> {
    let trials = assignments.iter();
    trials.map(|t| (t.trial_id.as_str(), t.participant_id.as_deref()))
}

/// The assigned trials that were withdrawn themselves or belong to a withdrawn participant.
pub(crate) fn withdrawn_trials<'a>(
    ledger: &WithdrawalLedger,
    people: impl Iterator<Item = (&'a str, Option<&'a str>)>,
) -> BTreeSet<String> {
    let gone = people.filter(|(trial, participant)| {
        ledger.is_withdrawn(trial) || participant.is_some_and(|p| ledger.is_withdrawn(p))
    });
    gone.map(|(trial, _)| trial.to_owned()).collect()
}

/// The same, with the trials that only have rows in other tables.
fn withdrawn_anywhere(snapshot: &Snapshot, ledger: &WithdrawalLedger) -> Result<BTreeSet<String>> {
    let mut gone = withdrawn_trials(ledger, people_in(&read_people(snapshot)?));
    for (_, table) in trials_of_each_table(snapshot) {
        let table = table?;
        let trials = trials_in(&table).into_iter();
        let withdrawn = trials.filter(|id| ledger.is_withdrawn(id));
        gone.extend(withdrawn.map(str::to_owned));
    }
    Ok(gone)
}

/// Notes in the ledger whose trials these are.
fn link_to_participants<'a>(
    ledger: &mut WithdrawalLedger,
    people: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) {
    // A damaged table can name two participants for one trial, and either may withdraw.
    let mut parents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (trial, participant) in people {
        parents.entry(trial).or_default().extend(participant);
    }
    for (trial, parents) in parents {
        let parents: Vec<String> = parents.into_iter().map(str::to_owned).collect();
        let known = ledger.graph.get(trial);
        // One that was withdrawn stays withdrawn, whoever it is said to be from later.
        if known.is_none_or(|node| !node.revoked && node.parents != parents) {
            ledger.register(trial, TRIAL, parents);
        }
    }
}

/// Reads one table after the other, but only which trials it is about.
fn trials_of_each_table<'a>(
    snapshot: &'a Snapshot,
) -> impl Iterator<Item = (&'static str, Result<Table>)> + 'a {
    type Read = fn(&Snapshot) -> Result<Table>;
    fn one<R: Record>() -> (&'static str, Read) {
        (R::FILE, |snapshot| {
            let table = read_columns::<R>(snapshot, &[])?;
            each_names_a_trial::<R>(&table)?;
            Ok(table)
        })
    }
    let tables = [
        one::<AssignmentRecord>(),
        one::<ObservationRecord>(),
        one::<ContextRecord>(),
        one::<LabelRecord>(),
        one::<TrialSplitRow>(),
        one::<OutcomeRecord>(),
    ];
    tables
        .into_iter()
        .map(|(file, read)| (file, read(snapshot)))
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

/// Changes the rows of withdrawn trials in a stored table. Some go away. In the others, `instead`
/// says what replaces the values of some columns. A column that this version does not know could say
/// whose trial it was, so it is emptied there.
fn edit_rows<R: Record>(
    change: &mut Change,
    deleted: &BTreeSet<String>,
    redacted: &BTreeSet<String>,
    instead: &[(&str, Instead)],
) -> Result<()> {
    let Some(bytes) = change.before().read(R::FILE)? else {
        return Ok(());
    };
    let table = read_columns::<R>(change.before(), &[])?;
    let fates: Vec<RowFate> = texts_in(&table, "trial_id")
        .map(|id| match id {
            Some(id) if deleted.contains(id) => RowFate::Deleted,
            Some(id) if redacted.contains(id) => RowFate::Redacted,
            _ => RowFate::Kept,
        })
        .collect();
    if fates.iter().all(|fate| *fate == RowFate::Kept) {
        return Ok(());
    }
    let known = columns_of::<R>();
    let edited = rewrite(R::FILE, bytes, &fates, |column| {
        let listed = instead.iter().find(|(name, _)| *name == column);
        match listed {
            Some((_, instead)) => *instead,
            None if known.iter().any(|spec| spec.name == column) => Instead::TheSame,
            None => Instead::Nothing,
        }
    })?;
    change.write(R::FILE, edited);
    Ok(())
}

/// Reads all tables, and checks that their rows fit together.
pub(crate) fn read_tables(snapshot: &Snapshot) -> Result<Tables> {
    let packed = Packed {
        assignments: read_table::<AssignmentRecord>(snapshot)?,
        observations: read_table::<ObservationRecord>(snapshot)?,
        context: read_table::<ContextRecord>(snapshot)?,
        labels: read_table::<LabelRecord>(snapshot)?,
        splits: read_table::<TrialSplitRow>(snapshot)?,
        outcomes: read_table::<OutcomeRecord>(snapshot)?,
    };
    packed.checked()
}

/// The tables as they are stored, before anyone looked at their rows.
pub(crate) struct Packed {
    assignments: Table,
    observations: Table,
    context: Table,
    labels: Table,
    splits: Table,
    outcomes: Table,
}

impl Packed {
    /// The tables that a new study with these records would store.
    pub fn new(records: &Records) -> Result<Self> {
        Ok(Self {
            assignments: to_table(&records.assignments)?,
            observations: to_table(&records.observations)?,
            context: to_table(&records.context)?,
            labels: to_table(&records.labels)?,
            splits: to_table::<TrialSplitRow>(&[])?,
            outcomes: to_table(&records.outcomes)?,
        })
    }

    /// Checks that the rows of the tables fit together.
    pub fn checked(self) -> Result<Tables> {
        let assigned = assigned_trials(&self.assignments)?;
        only_assigned::<ObservationRecord>(&self.observations, &assigned)?;
        one_row_per_trial::<ContextRecord>(&self.context, &assigned)?;
        one_target_per_trial(&self.labels, &assigned)?;
        one_row_per_trial::<TrialSplitRow>(&self.splits, &assigned)?;
        one_row_per_trial::<OutcomeRecord>(&self.outcomes, &assigned)?;
        Ok(Tables {
            assignments: checked_records_of(&self.assignments)?,
            observations: Observations::new(self.observations),
            context: checked_records_of(&self.context)?,
            labels: checked_records_of(&self.labels)?,
            splits: checked_records_of(&self.splits)?,
            outcomes: checked_records_of(&self.outcomes)?,
        })
    }
}

/// Checks the same as [`read_tables`], but reads only the columns that this takes. Returns what
/// identifies the events.
fn check_trials(snapshot: &Snapshot) -> Result<Table> {
    let assignments = read_columns::<AssignmentRecord>(snapshot, &[])?;
    let assigned = assigned_trials(&assignments)?;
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

/// The trials that the other tables are compared with, which errors name. So this comes first.
fn assigned_trials(assignments: &Table) -> Result<HashSet<&str>> {
    for (row, id) in texts_in(assignments, "trial_id").enumerate() {
        let id = required("trial_id", Ok(id));
        id.and_then(|id| validate_identifier("trial_id", id, 64))
            .map_err(|problem| BundleError::Row {
                file: AssignmentRecord::FILE,
                row: row + 1,
                problem,
            })?;
    }
    one_row::<AssignmentRecord>(assignments)?;
    Ok(trials_in(assignments))
}

fn trials_in(table: &Table) -> HashSet<&str> {
    texts_in(table, "trial_id").flatten().collect()
}

/// Fails if a row does not say which trial it is about, because every step would pass over it.
fn each_names_a_trial<R: Record>(table: &Table) -> Result<()> {
    match table.texts("trial_id").and_then(Texts::first_missing) {
        None => Ok(()),
        Some(row) => Err(BundleError::Row {
            file: R::FILE,
            row: row + 1,
            problem: missing("trial_id"),
        }),
    }
}

/// Fails if a table has rows of trials that nobody assigned.
fn only_assigned<R: Record>(table: &Table, assigned: &HashSet<&str>) -> Result<()> {
    each_names_a_trial::<R>(table)?;
    let trials = table.texts("trial_id").map(Texts::distinct);
    let trials = trials.unwrap_or_default();
    let unknown = trials.iter().map(AsRef::as_ref);
    let unknown: Vec<&str> = unknown.filter(|id| !assigned.contains(id)).collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let shown = |id: &&&str| validate_identifier("trial_id", id, 64).is_ok();
    Err(BundleError::UnknownTrials {
        file: R::FILE,
        trials: unknown.len(),
        example: unknown.iter().find(shown).map(|id| (*id).to_owned()),
    })
}

/// Older versions stored a second row of a trial.
fn one_row_per_trial<R: Record>(table: &Table, assigned: &HashSet<&str>) -> Result<()> {
    only_assigned::<R>(table, assigned)?;
    one_row::<R>(table)
}

fn one_row<R: Record>(table: &Table) -> Result<()> {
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
