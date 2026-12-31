//! What a step reads of a study, and how it stores what it made of that.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::{sha256_hex, ImportedWith, RunManifest, StudyConfig, WithdrawalLedger};
use halbrand_westfold::TrialSplitRow;
use serde::Serialize;
use serde_json::Value as Json;

use crate::bundle::{
    accept, accepted_study, artifact_file, first_manifest, ledger, newest_study, open_test,
    people_of, read_tables, register, withdrawn_trials, write_table, Bundle, NewStudy, Packed,
    Records, Tables, TestUse,
};
use crate::error::{BundleError, Result};
use crate::files::{Change, Snapshot};
use crate::json;
use crate::record::to_table;
use crate::study;
use crate::tables::TABLE_FILES;
use crate::time;
use crate::trials::IncompleteTrials;

/// Everything in a study that a step can depend on, as it was at one moment.
#[derive(Debug, Clone)]
pub struct Contents {
    /// The settings, as the last plan accepted them.
    pub study: StudyConfig,
    /// What `manifest.json` says about the study.
    pub manifest: RunManifest,
    /// What was made from what, and what was withdrawn.
    pub ledger: WithdrawalLedger,
    /// The records.
    pub tables: Tables,
    /// Trials that were withdrawn themselves or belong to a withdrawn participant.
    pub withdrawn: BTreeSet<String>,
    /// Completed trials whose events look incomplete.
    pub incomplete: IncompleteTrials,
    study_sha256: String,
    /// Other files that a step depends on.
    used: BTreeSet<String>,
}

impl Contents {
    /// A new study with these records that has no folder, so nothing can be stored in it.
    pub fn in_memory(study_toml: &str, records: &Records) -> Result<Self> {
        let study = study::parse_supported(study_toml)?;
        let tables = Packed::new(records)?.checked()?;
        let events = tables.observations.table();
        let withdrawn = BTreeSet::new();
        Ok(Self {
            incomplete: IncompleteTrials::find(&tables.assignments, events, &withdrawn),
            manifest: first_manifest(&study, study_toml, NewStudy::default()),
            study,
            ledger: WithdrawalLedger::new(),
            tables,
            withdrawn,
            study_sha256: study::checksum(study_toml),
            used: BTreeSet::new(),
        })
    }

    fn read(snapshot: &Snapshot, study: StudyConfig, study_sha256: String) -> Result<Self> {
        let tables = read_tables(snapshot)?;
        let ledger = ledger(snapshot)?;
        let withdrawn = withdrawn_trials(&ledger, people_of(&tables.assignments));
        let events = tables.observations.table();
        Ok(Self {
            incomplete: IncompleteTrials::find(&tables.assignments, events, &withdrawn),
            manifest: snapshot.manifest.clone(),
            study,
            ledger,
            tables,
            withdrawn,
            study_sha256,
            used: BTreeSet::new(),
        })
    }

    /// Notes that a step also goes by a model or a report, such as `report/fit.json`, which it read
    /// after these contents. Returns the checksum of the file. Fails if it is newer than they are.
    pub fn uses(&mut self, file: &str, text: &str) -> Result<String> {
        let sha256 = sha256_hex(text.as_bytes());
        if self.manifest.artifact_checksums.get(file) != Some(&sha256) {
            return Err(BundleError::ChangedMeanwhile);
        }
        self.used.insert(file.to_owned());
        Ok(sha256)
    }

    /// How many seconds ago the study was created, if it says so.
    pub fn age_s(&self) -> Result<Option<f64>> {
        let created_at = self.manifest.created_at.as_deref();
        created_at.map(time::age_s).transpose()
    }

    /// Whether everything that results depend on is still as it was read.
    fn is_current(&self, change: &Change) -> Result<bool> {
        let (read, now) = (&self.manifest, &change.manifest);
        let same =
            |file: &str| read.artifact_checksums.get(file) == now.artifact_checksums.get(file);
        Ok(TABLE_FILES.into_iter().all(same)
            && self.used.iter().all(|file| same(file))
            && read.study_sha256 == now.study_sha256
            && self.ledger.revoked_reasons == ledger(change.before())?.revoked_reasons)
    }
}

/// Files of a study that change together.
pub struct Update<'u, 'f> {
    change: &'u mut Change<'f>,
    splits: Option<Vec<TrialSplitRow>>,
}

impl Update<'_, '_> {
    /// Notes in the manifest that the agents were compared on all tasks.
    pub fn saw_all_tasks(&mut self) {
        self.change.manifest.checked_before_split = true;
    }

    /// Notes in the manifest how the traces were read.
    pub fn imported_with(&mut self, settings: ImportedWith) {
        self.change.manifest.imported_with = Some(settings);
    }

    /// Stores the splits, with the settings that produced them.
    pub fn splits(&mut self, rows: Vec<TrialSplitRow>, made_with: Option<Json>) -> Result<()> {
        write_table::<TrialSplitRow>(self.change, &to_table(&rows)?)?;
        self.change.manifest.splits_made_with = made_with;
        self.splits = Some(rows);
        Ok(())
    }

    /// Stores a model with the trials it was made from, and returns the checksum of its file.
    pub fn model(
        &mut self,
        name: &str,
        model: &impl Serialize,
        made_from: &BTreeSet<String>,
    ) -> Result<String> {
        let file = artifact_file("model", name, ".json")?;
        self.write(&file, model)?;
        register(self.change, &format!("model/{name}"), "model", made_from)?;
        let checksums = &self.change.manifest.artifact_checksums;
        checksums
            .get(&file)
            .cloned()
            .ok_or(BundleError::NotWritten(file))
    }

    /// Logs one look at the test set, which has the trials in `sealed` that nobody withdrew.
    pub fn open_test(
        &mut self,
        models: &BTreeSet<String>,
        sealed: BTreeSet<String>,
    ) -> Result<TestUse> {
        open_test(self.change, models, sealed)
    }

    /// Stores a report with the trials and models it was made from.
    pub fn report(
        &mut self,
        name: &str,
        report: &impl Serialize,
        made_from: &BTreeSet<String>,
    ) -> Result<()> {
        let file = artifact_file("report", name, "")?;
        self.write(&file, report)?;
        register(self.change, &file, "report", made_from)
    }

    fn write(&mut self, file: &str, content: &impl Serialize) -> Result<()> {
        let text = json::file(content).map_err(|e| BundleError::unreadable(file, e))?;
        self.change.write(file, text.into());
        Ok(())
    }
}

/// A report as a study holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredReport {
    /// Nobody has stored it yet.
    NotWritten,
    /// Something it was made from was withdrawn, so nobody may read it.
    Withdrawn,
    /// The text of the file.
    Text(String),
}

/// Some reports of a study with the manifest of the same moment.
#[derive(Debug, Clone)]
pub struct Reports {
    /// What `manifest.json` says about the study.
    pub manifest: RunManifest,
    /// By name, such as `plan.json`.
    pub reports: BTreeMap<String, StoredReport>,
}

impl Bundle {
    /// Reads a study at one moment, and checks that its tables are about the same trials.
    #[doc(hidden)]
    pub fn load(&self) -> Result<Contents> {
        self.files.read(|snapshot| {
            let study = accepted_study(snapshot)?;
            Contents::read(snapshot, study, snapshot.manifest.study_sha256.clone())
        })
    }

    /// Like [`load`](Self::load), but goes by `study.toml` as it is now. Other steps go by it once
    /// something is stored with [`store`](Self::store).
    #[doc(hidden)]
    pub fn load_newest(&self) -> Result<Contents> {
        self.files.read(|snapshot| {
            let (study, study_sha256) = newest_study(snapshot)?;
            Contents::read(snapshot, study, study_sha256)
        })
    }

    /// Reads a study as [`load_newest`](Self::load_newest) does, and some of its reports, all at
    /// one moment.
    #[doc(hidden)]
    pub fn load_newest_with_reports(&self, names: &[&str]) -> Result<(Contents, Reports)> {
        self.files.read(|snapshot| {
            let (study, study_sha256) = newest_study(snapshot)?;
            let contents = Contents::read(snapshot, study, study_sha256)?;
            Ok((contents, reports(snapshot, names)?))
        })
    }

    /// Stores what a step made of `contents`: everything, or nothing if it fails. It refuses to if
    /// the tables, the withdrawals, the settings or a file it [`uses`](Contents::uses) have changed
    /// since they were read. Afterwards `contents` holds the new splits and the new manifest.
    #[doc(hidden)]
    pub fn store<T, E: From<BundleError>>(
        &self,
        contents: &mut Contents,
        work: impl FnOnce(&mut Update) -> Result<T, E>,
    ) -> Result<T, E> {
        let ((result, splits), manifest) = self.files.change_and_show(|change| {
            if !contents.is_current(change)? {
                return Err(BundleError::ChangedMeanwhile.into());
            }
            accept(change, &contents.study, contents.study_sha256.clone());
            let mut update = Update {
                change,
                splits: None,
            };
            let result = work(&mut update)?;
            Ok::<_, E>((result, update.splits))
        })?;
        contents.manifest = manifest;
        if let Some(splits) = splits {
            contents.tables.splits = splits;
        }
        Ok(result)
    }

    /// Reads some reports at one moment.
    #[doc(hidden)]
    pub fn reports(&self, names: &[&str]) -> Result<Reports> {
        self.files.read(|snapshot| reports(snapshot, names))
    }
}

fn reports(snapshot: &Snapshot, names: &[&str]) -> Result<Reports> {
    let ledger = ledger(snapshot)?;
    let read = |name: &&str| {
        let file = artifact_file("report", name, "")?;
        let report = if !snapshot.records(&file) {
            StoredReport::NotWritten
        } else if ledger.is_withdrawn(&file) {
            StoredReport::Withdrawn
        } else {
            StoredReport::Text(snapshot.text(&file)?)
        };
        Ok(((*name).to_owned(), report))
    };
    Ok(Reports {
        manifest: snapshot.manifest.clone(),
        reports: names.iter().map(read).collect::<Result<_>>()?,
    })
}
