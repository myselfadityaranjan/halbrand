//! The files of a bundle, and how several of them change at once.
//!
//! `manifest.json` lists the checksum of every other file, so replacing it is the one step that
//! makes a change real. Before that step, new files wait in `.pending` and the bundle reads as it
//! did. After it, a file that is still in `.pending` is read from there. So a program that stops
//! at any moment leaves either the old bundle or the new one. The next change tidies up.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind};
use std::panic::{RefUnwindSafe, UnwindSafe};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use halbrand_anor::{sha256_hex, AnorError, RunManifest};

use crate::bundle::LEDGER;
use crate::disk;
use crate::error::{At, BundleError, Result};
use crate::json;
use crate::tables::TABLE_FILES;

pub(crate) const MANIFEST: &str = "manifest.json";
pub(crate) const STUDY: &str = "study.toml";
const PENDING: &str = ".pending";
const LOCK: &str = ".lock";

/// The most that a file of its kind may hold. Without a limit, a small archive that someone sends
/// could hold a file that fills the memory.
struct Most {
    mib: u64,
    json: Option<MostJson>,
}

/// A value of JSON takes far more memory than space on the disk, and a list or an object takes
/// many times that.
struct MostJson {
    values: usize,
    groups: usize,
}

impl Most {
    fn of(name: &str) -> Self {
        let json = |values, groups| Some(MostJson { values, groups });
        let (mib, json) = match name {
            STUDY => (1, None),
            // Every step holds several copies of it.
            MANIFEST => (64, json(1_000_000, 10_000)),
            // It has several for each trial, and there can be a million trials.
            LEDGER => (256, json(10_000_000, 4_000_000)),
            name if name.ends_with(".parquet") => (2048, None),
            _ => (256, json(10_000_000, 2_000_000)),
        };
        Self { mib, json }
    }

    /// Says what is wrong with a file of this size.
    fn check_size(&self, bytes: u64) -> std::result::Result<(), String> {
        if bytes > self.mib << 20 {
            return Err(beyond(&format!("is larger than {} MiB", self.mib)));
        }
        Ok(())
    }

    /// Says what is wrong with the content. This only counts what separates the values, before
    /// anything is made of them, so it also counts a comma that is part of a text.
    fn check_content(&self, bytes: &[u8]) -> std::result::Result<(), String> {
        let Some(MostJson { values, groups }) = self.json else {
            return Ok(());
        };
        if count(bytes, |byte| byte == b',') > values {
            return Err(beyond(&format!("has more than {values} values")));
        }
        if count(bytes, |byte| matches!(byte, b'[' | b'{')) > groups {
            return Err(beyond(&format!("has more than {groups} lists and objects")));
        }
        Ok(())
    }
}

fn count(bytes: &[u8], is_wanted: impl Fn(u8) -> bool) -> usize {
    bytes.iter().filter(|byte| is_wanted(**byte)).count()
}

/// How often a change looks whether another program is done with the bundle.
const LOOK_AGAIN: Duration = Duration::from_millis(10);
/// How long it waits before it says so.
const QUIET: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub(crate) struct Files {
    root: PathBuf,
    /// No change begins once this is true.
    pub(crate) stop: Arc<AtomicBool>,
    /// Hears about a change that has to wait.
    pub(crate) on_wait: Listener,
}

#[derive(Clone)]
pub(crate) struct Listener(Arc<dyn Fn(&str) + Send + Sync>);

impl Listener {
    pub(crate) fn new(tell: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Self(Arc::new(tell))
    }
}

// It only gets a message, so a panic in it cannot leave the bundle in disorder.
impl UnwindSafe for Listener {}
impl RefUnwindSafe for Listener {}

impl fmt::Debug for Listener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Listener")
    }
}

/// The files that one version of the manifest records.
pub(crate) struct Snapshot<'a> {
    files: &'a Files,
    pub(crate) manifest: RunManifest,
}

/// A change that has not happened yet. Whoever holds it is the only one who changes the bundle.
pub(crate) struct Change<'a> {
    before: Snapshot<'a>,
    pub(crate) manifest: RunManifest,
    written: BTreeMap<String, Vec<u8>>,
    deleted: BTreeSet<String>,
    _lock: Lock,
}

/// Held until it is dropped or the program ends. It is `None` on a drive that has no locks.
struct Lock {
    file: Option<File>,
}

impl Drop for Lock {
    /// If the program was forked meanwhile, the new process has the file open too, so closing it
    /// here is not enough.
    fn drop(&mut self) {
        if let Some(file) = &self.file {
            // If this fails, closing the file is all that is left.
            let _ = file.unlock();
        }
    }
}

impl Files {
    pub(crate) fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            stop: Arc::default(),
            on_wait: Listener::new(|_| ()),
        }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn pending(&self, name: &str) -> PathBuf {
        self.root.join(PENDING).join(name)
    }

    pub(crate) fn manifest(&self) -> Result<RunManifest> {
        match read(&self.path(MANIFEST), MANIFEST)? {
            Some(bytes) => self.parse_manifest(&as_text(MANIFEST, bytes)?),
            None => Err(BundleError::NotAStudy(self.root.clone())),
        }
    }

    fn parse_manifest(&self, text: &str) -> Result<RunManifest> {
        let manifest = RunManifest::from_json(text).map_err(|error| match error {
            AnorError::UnsupportedBundleFormat { found, .. } => BundleError::OtherFormat {
                root: self.root.clone(),
                found,
            },
            other => BundleError::unreadable(MANIFEST, other),
        })?;
        match manifest.artifact_checksums.keys().find(|n| !is_inside(n)) {
            Some(_) => Err(BundleError::unreadable(
                MANIFEST,
                "it lists a file that is not in the folder of the study",
            )),
            None => Ok(manifest),
        }
    }

    /// Reads what belongs together. If someone changes the bundle meanwhile, it starts again.
    pub(crate) fn read<T>(&self, work: impl Fn(&Snapshot) -> Result<T>) -> Result<T> {
        let mut manifest = self.manifest()?;
        loop {
            let files = self;
            let snapshot = Snapshot { files, manifest };
            let result = work(&snapshot);
            if result.is_ok() {
                return result;
            }
            let now = self.manifest()?;
            if now == snapshot.manifest {
                return result;
            }
            manifest = now;
        }
    }

    /// Creates the first version of a bundle in an empty folder.
    pub(crate) fn create(
        &self,
        manifest: RunManifest,
        study_toml: &str,
        work: impl FnOnce(&mut Change) -> Result<()>,
    ) -> Result<()> {
        disk::make_folder(&self.root).at(&self.root)?;
        // Whoever has the lock of a new folder is creating a study in it.
        let lock = self.try_lock()?;
        let lock = lock.filter(|_| !self.path(MANIFEST).exists());
        let lock = lock.ok_or_else(|| BundleError::AlreadyAStudy(self.root.clone()))?;
        for folder in ["model", "report"] {
            let path = self.path(folder);
            disk::make_folder(&path).at(&path)?;
        }
        write(&self.path(STUDY), STUDY, study_toml.as_bytes())?;
        let mut change = self.start(manifest, lock);
        work(&mut change)?;
        change.commit().map(|_| ())
    }

    /// Does all of `work`, or none of it if it fails.
    pub(crate) fn change<T>(&self, work: impl FnOnce(&mut Change) -> Result<T>) -> Result<T> {
        self.change_and_show(work).map(|(result, _)| result)
    }

    /// Like [`change`](Self::change), but also returns the new manifest.
    pub(crate) fn change_and_show<T, E: From<BundleError>>(
        &self,
        work: impl FnOnce(&mut Change) -> Result<T, E>,
    ) -> Result<(T, RunManifest), E> {
        // Checked first, so that a wrong path does not get a lock file.
        self.manifest()?;
        let lock = self.lock()?;
        let manifest = self.manifest()?;
        self.recover(&manifest)
            .map_err(BundleError::old_file_left("an earlier"))?;
        let mut change = self.start(manifest, lock);
        let result = work(&mut change)?;
        Ok((result, change.commit()?))
    }

    fn start(&self, manifest: RunManifest, lock: Lock) -> Change<'_> {
        Change {
            before: Snapshot {
                files: self,
                manifest: manifest.clone(),
            },
            manifest,
            written: BTreeMap::new(),
            deleted: BTreeSet::new(),
            _lock: lock,
        }
    }

    /// Waits until nobody else changes the bundle.
    fn lock(&self) -> Result<Lock> {
        let start = Instant::now();
        let mut said = false;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(BundleError::Stopped);
            }
            if let Some(lock) = self.try_lock()? {
                return Ok(lock);
            }
            if !said && start.elapsed() >= QUIET {
                let root = self.root.display();
                (self.on_wait.0)(&format!(
                    "another program is changing {root}; waiting until it is done"
                ));
                said = true;
            }
            thread::sleep(LOOK_AGAIN);
        }
    }

    /// The lock of the bundle, or `None` if another program has it.
    fn try_lock(&self) -> Result<Option<Lock>> {
        let path = self.path(LOCK);
        if fs::symlink_metadata(&path).is_ok_and(|found| !found.is_file()) {
            return Err(BundleError::NotReal(LOCK.to_owned()));
        }
        let file = disk::open_lock(&path).at(&path)?;
        lock_of(file.try_lock().map(|()| file), &path)
    }

    /// Finishes a change whose manifest is in place, or removes the traces of one that stopped
    /// before.
    fn recover(&self, manifest: &RunManifest) -> Result<()> {
        let pending = self.root.join(PENDING);
        // A link could lead to files that have nothing to do with the study.
        if pending.is_symlink() || pending.is_file() {
            return disk::remove_file(&pending).at(&pending);
        }
        let mut result = Ok(());
        let mut folders = BTreeSet::new();
        for name in files_below(&pending).at(&pending)? {
            folders.extend(self.folders_above(&name));
            // A file that cannot be moved does not hold up the others.
            result = result.and(self.put_in_place_or_remove(&name, manifest));
        }
        // From here on, a power cut must not undo a move.
        folders.retain(|folder| folder.is_dir());
        result = result.and(sync(&folders));
        if result.is_ok() && pending.exists() {
            // Only empty folders are left, and they do no harm.
            let _ = disk::remove_folder(&pending);
        }
        result
    }

    /// The folders that lead to a file, up to that of the study.
    fn folders_above(&self, name: &str) -> Vec<PathBuf> {
        let above = Path::new(name).ancestors().skip(1);
        above.map(|folder| self.root.join(folder)).collect()
    }

    fn put_in_place_or_remove(&self, name: &str, manifest: &RunManifest) -> Result<()> {
        let (waiting, place) = (self.pending(name), self.path(name));
        let is_wanted = || -> Result<bool> {
            let Some(recorded) = manifest.artifact_checksums.get(name) else {
                return Ok(false);
            };
            let bytes = if waiting.is_symlink() {
                None
            } else {
                read(&waiting, name)?
            };
            Ok(bytes.is_some_and(|bytes| sha256_hex(&bytes) == *recorded))
        };
        if !is_wanted()? {
            return disk::remove_file(&waiting).at(&waiting);
        }
        self.check_place(name)?;
        make_folder_of(&place)?;
        disk::rename(&waiting, &place).at(&place)
    }

    /// Fails if a file cannot go to its place: a folder is there, a file is in the way, or a link
    /// leads out of the study.
    fn check_place(&self, name: &str) -> Result<()> {
        let path = self.path(name);
        let inside = path.ancestors().take_while(|p| *p != self.root);
        if let Some(link) = inside.clone().find(|p| p.is_symlink()) {
            let link = link.strip_prefix(&self.root).unwrap_or(link);
            return Err(BundleError::NotReal(link.display().to_string()));
        }
        if path.is_dir() || inside.skip(1).any(Path::is_file) {
            return Err(BundleError::BadName(name.to_owned()));
        }
        Ok(())
    }
}

impl Snapshot<'_> {
    pub(crate) fn records(&self, name: &str) -> bool {
        self.manifest.artifact_checksums.contains_key(name)
    }

    /// The bytes of a file after checking them, or `None` if it was never written.
    pub(crate) fn read(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let path = self.files.path(name);
        let Some(recorded) = self.manifest.artifact_checksums.get(name) else {
            if path.exists() {
                return Err(BundleError::NotRecorded(name.to_owned()));
            }
            return Ok(None);
        };
        // While another program puts files in place, one can move between two looks.
        let mut found = false;
        for place in [path.clone(), self.files.pending(name), path] {
            match read(&place, name)? {
                Some(bytes) if sha256_hex(&bytes) == *recorded => return Ok(Some(bytes)),
                Some(_) => found = true,
                None => {}
            }
        }
        let name = name.to_owned();
        Err(if found {
            BundleError::Changed(name)
        } else {
            BundleError::Missing(name)
        })
    }

    pub(crate) fn text(&self, name: &str) -> Result<String> {
        let bytes = self.read(name)?;
        as_text(
            name,
            bytes.ok_or_else(|| BundleError::NotWritten(name.to_owned()))?,
        )
    }

    /// `study.toml` as it is now, which can be newer than the accepted one.
    pub(crate) fn study_toml(&self) -> Result<String> {
        let bytes = read(&self.files.path(STUDY), STUDY)?;
        as_text(
            STUDY,
            bytes.ok_or_else(|| BundleError::Missing(STUDY.to_owned()))?,
        )
    }
}

impl Change<'_> {
    /// The bundle as it was before this change.
    pub(crate) fn before(&self) -> &Snapshot<'_> {
        &self.before
    }

    pub(crate) fn write(&mut self, name: &str, bytes: Vec<u8>) {
        let sha = sha256_hex(&bytes);
        self.manifest
            .artifact_checksums
            .insert(name.to_owned(), sha);
        if name.starts_with("report/") || name.starts_with("model/") {
            let version = env!("CARGO_PKG_VERSION").to_owned();
            self.manifest.written_by.insert(name.to_owned(), version);
        }
        self.deleted.remove(name);
        self.written.insert(name.to_owned(), bytes);
    }

    /// The new content of a file, if this change has one for it.
    pub(crate) fn written(&self, name: &str) -> Option<&[u8]> {
        self.written.get(name).map(Vec::as_slice)
    }

    pub(crate) fn delete(&mut self, name: &str) {
        self.manifest.artifact_checksums.remove(name);
        self.manifest.written_by.remove(name);
        self.written.remove(name);
        self.deleted.insert(name.to_owned());
    }

    /// Returns the manifest that now holds.
    fn commit(mut self) -> Result<RunManifest> {
        let files = self.before.files;
        self.manifest.input_snapshot_sha256 = checksum_of_tables(&self.manifest);
        let unchanged = self.manifest == self.before.manifest && files.path(MANIFEST).exists();
        if unchanged && self.written.is_empty() && self.deleted.is_empty() {
            return Ok(self.manifest);
        }
        // Whoever edits the manifest can set it to the largest number there is.
        self.manifest.changes = self.manifest.changes.wrapping_add(1);
        let manifest =
            json::file(&self.manifest).map_err(|e| BundleError::unreadable(MANIFEST, e))?;
        // Nobody could open a study whose manifest breaks a rule.
        files.parse_manifest(&manifest)?;

        if let Err(error) = self.prepare(&manifest) {
            // The manifest that is there decides which of the waiting files are wanted.
            let stored = files.manifest().unwrap_or(self.before.manifest);
            // If this fails too, the next change tries again, and the first error says more.
            let _ = files.recover(&stored);
            return Err(error);
        }
        // The change is real now. A file that cannot be moved, for example because another program
        // has the old one open, is read from where it is until the next change moves it.
        files
            .recover(&self.manifest)
            .map_err(BundleError::old_file_left("this"))?;
        Ok(self.manifest)
    }

    /// Everything up to the step that makes the change real, and that step.
    fn prepare(&self, manifest: &str) -> Result<()> {
        let files = self.before.files;
        let mut changed = self.written.keys().chain(&self.deleted);
        changed.try_for_each(|name| files.check_place(name))?;
        let new_manifest = files.pending(MANIFEST);
        make_folder_of(&new_manifest)?;
        let mut folders = BTreeSet::new();
        for (name, bytes) in &self.written {
            let path = files.pending(name);
            write(&path, name, bytes)?;
            folders.extend(path.parent().map(Path::to_owned));
        }
        for name in &self.deleted {
            let (from, to) = (files.path(name), files.pending(name));
            make_folder_of(&to)?;
            match disk::rename(&from, &to) {
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                moved => moved.at(&from)?,
            }
            let both = [&from, &to].into_iter();
            folders.extend(both.filter_map(|path| path.parent()).map(Path::to_owned));
        }
        sync(&folders)?;
        write(&new_manifest, MANIFEST, manifest.as_bytes())?;
        match files.manifest() {
            Ok(now) if now != self.before.manifest => {
                return Err(BundleError::Conflict);
            }
            Err(BundleError::NotAStudy(_)) | Ok(_) => {}
            Err(other) => return Err(other),
        }
        let path = files.path(MANIFEST);
        disk::rename(&new_manifest, &path).at(&path)?;
        disk::sync_folder(files.root()).at(files.root())
    }
}

/// The lock that the drive gave, or `None` if another program has it.
fn lock_of(tried: Result<File, TryLockError>, path: &Path) -> Result<Option<Lock>> {
    match tried {
        Ok(file) => Ok(Some(Lock { file: Some(file) })),
        Err(TryLockError::WouldBlock) => Ok(None),
        // Without a lock, `prepare` still notices most other writers.
        Err(TryLockError::Error(e)) if has_no_locks(&e) => Ok(Some(Lock { file: None })),
        Err(TryLockError::Error(e)) => Err(e).at(path),
    }
}

/// Whether an error says that the drive has no locks, as on some network drives.
fn has_no_locks(error: &io::Error) -> bool {
    #[cfg(unix)]
    if error.raw_os_error() == Some(libc::ENOLCK) {
        return true;
    }
    error.kind() == ErrorKind::Unsupported
}

/// Whether a name is that of a file in the bundle, and not a way out of it.
pub(crate) fn is_inside(name: &str) -> bool {
    let parts = Path::new(name).components();
    !name.is_empty()
        && parts
            .into_iter()
            .all(|part| matches!(part, Component::Normal(_)))
}

/// The checksum over all tables, which changes when any of them does.
fn checksum_of_tables(manifest: &RunManifest) -> String {
    let tables: Vec<String> = manifest
        .artifact_checksums
        .iter()
        .filter(|(name, _)| TABLE_FILES.contains(&name.as_str()))
        .map(|(name, sha)| format!("{name}:{sha}"))
        .collect();
    sha256_hex(tables.join("|").as_bytes())
}

/// Reads a file, or returns `None` if there is none. `name` is its name in the study.
fn read(path: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    let found = match fs::metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        found => found.at(path)?,
    };
    // Reading a pipe or a device might never end.
    if !found.is_file() {
        return Err(BundleError::unreadable(name, "it is not a file"));
    }
    let most = Most::of(name);
    let unreadable = |problem| BundleError::unreadable(name, problem);
    most.check_size(found.len()).map_err(unreadable)?;
    let bytes = match fs::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        bytes => bytes.at(path)?,
    };
    most.check_content(&bytes).map_err(unreadable)?;
    Ok(Some(bytes))
}

fn write(path: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let most = Most::of(name);
    let is_fit = most.check_size(bytes.len() as u64);
    // Nobody could read it again.
    is_fit
        .and_then(|()| most.check_content(bytes))
        .map_err(|problem| BundleError::TooLarge {
            file: name.to_owned(),
            problem,
        })?;
    make_folder_of(path)?;
    disk::write(path, bytes).at(path)
}

fn beyond(limit: &str) -> String {
    format!("it {limit}, the most that Halbrand reads")
}

fn as_text(name: &str, bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes).map_err(|_| BundleError::unreadable(name, "it is not UTF-8 text"))
}

fn make_folder_of(path: &Path) -> Result<()> {
    match path.parent() {
        Some(folder) => disk::make_folder(folder).at(folder),
        None => Ok(()),
    }
}

fn sync(folders: &BTreeSet<PathBuf>) -> Result<()> {
    let mut folders = folders.iter();
    folders.try_for_each(|folder| disk::sync_folder(folder).at(folder))
}

/// The names of all files in a folder and its subfolders, or none if there is no such folder.
fn files_below(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    let entries = match fs::read_dir(folder) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(names),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_dir() {
            let below = files_below(&entry.path())?;
            names.extend(below.into_iter().map(|file| format!("{name}/{file}")));
        } else {
            names.push(name);
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::fs;

    use tempfile::TempDir;

    use halbrand_anor::{ContextRecord, ObservationRecord};

    use super::{sha256_hex, Files, Most, MostJson, Ordering, LEDGER, MANIFEST};
    use crate::record::MOST_OWN_FIELDS;
    use crate::{Bundle, BundleError, NewStudy, Record};

    const STUDY: &str = "version = 1\nrecipe = \"agent\"\nclaim = \"model_family\"\n\
                         candidates = [\"A\", \"B\"]\nviews = [\"order_v1\"]\n\
                         cutoffs_ms = [800]\nprimary = \"order_v1@800\"\n";

    fn study() -> (TempDir, Bundle, Files) {
        let folder = tempfile::tempdir().unwrap();
        let new = NewStudy {
            revision: "r",
            owner: "o",
            scope: "s",
        };
        let bundle = Bundle::create(folder.path().join("s.hb"), STUDY, new).unwrap();
        let files = Files::new(bundle.root());
        (folder, bundle, files)
    }

    #[test]
    fn each_kind_of_file_has_its_own_limits() {
        let beyond = |limit: &str| Err(format!("it {limit}, the most that Halbrand reads"));
        for (name, mib) in [
            ("study.toml", 1),
            ("manifest.json", 64),
            ("withdrawal_ledger.json", 256),
            ("report/notes", 256),
            ("labels.parquet", 2048),
        ] {
            let most = Most::of(name);
            assert_eq!(most.check_size(mib << 20), Ok(()));
            let too_large = beyond(&format!("is larger than {mib} MiB"));
            assert_eq!(most.check_size((mib << 20) + 1), too_large);
        }
        let check = |name, mark: u8, count| Most::of(name).check_content(&vec![mark; count]);
        for (name, mark, most, what) in [
            ("manifest.json", b',', 1_000_000, "values"),
            ("manifest.json", b'[', 10_000, "lists and objects"),
            ("manifest.json", b'{', 10_000, "lists and objects"),
            ("model/m.json", b',', 10_000_000, "values"),
            ("model/m.json", b'{', 2_000_000, "lists and objects"),
            (
                "withdrawal_ledger.json",
                b'[',
                4_000_000,
                "lists and objects",
            ),
        ] {
            assert_eq!(check(name, mark, most), Ok(()));
            let too_many = beyond(&format!("has more than {most} {what}"));
            assert_eq!(check(name, mark, most + 1), too_many);
        }
        // The bytes of a table mean something else.
        assert_eq!(check("labels.parquet", b',', 10_000_001), Ok(()));
    }

    #[test]
    fn the_documentation_names_the_limits() {
        let page = include_str!("../../../docs/data-contract.md");
        let many = |n: usize| match n / 1_000_000 {
            0 => format!("{},000", n / 1000),
            millions => format!("{millions} million"),
        };
        let size = |mib| match mib / 1024 {
            0 => format!("{mib} MiB"),
            gib => format!("{gib} GiB"),
        };
        let file = |name| size(Most::of(name).mib);
        let json = |name| {
            let MostJson { values, groups } = Most::of(name).json.unwrap();
            let (values, groups) = (many(values), many(groups));
            format!("{values} values in {groups} lists and objects")
        };
        let (events, others) = (ObservationRecord::MOST, ContextRecord::MOST);
        let text = |most: crate::Limits| size(most.text_mib as u64);
        let (table, report, study) = (file("a.parquet"), file("a.json"), file("study.toml"));
        for said in [
            format!(
                "{} observations, {} rows in any",
                many(events.rows),
                many(others.rows)
            ),
            format!("{table} for a table, {report} for a JSON file and {study} for `study.toml`"),
            format!(
                "| All texts of `observations.parquet` together | {}.",
                text(events)
            ),
            format!(
                "| All texts of any other table together | {},",
                text(others)
            ),
            format!("`context.parquet` together | {} |", many(MOST_OWN_FIELDS)),
            format!("| A JSON file | {} |", json("a.json")),
            format!("| `{LEDGER}` | {} |", json(LEDGER)),
            format!(
                "| `{MANIFEST}` | {}, and {} |",
                file(MANIFEST),
                json(MANIFEST)
            ),
        ] {
            assert!(page.contains(&said), "{said}");
        }
    }

    #[test]
    fn reading_starts_again_if_the_study_changed_meanwhile() {
        let (_folder, bundle, files) = study();
        let attempts = Cell::new(0);
        let read = files.read(|snapshot| {
            attempts.set(attempts.get() + 1);
            if attempts.get() == 1 {
                bundle.write_model("m", "{}", &BTreeSet::new()).unwrap();
                return Err(BundleError::Changed("a file".to_owned()));
            }
            snapshot.text("model/m.json")
        });
        assert_eq!((read.unwrap().as_str(), attempts.get()), ("{}", 2));

        // An error that has another reason comes back at once.
        attempts.set(0);
        let read = files.read(|_| -> super::Result<()> {
            attempts.set(attempts.get() + 1);
            Err(BundleError::Changed("a file".to_owned()))
        });
        assert!(matches!(read, Err(BundleError::Changed(_))));
        assert_eq!(attempts.get(), 1);
    }

    /// Drives without locks let two programs in at once.
    #[test]
    fn a_change_notices_another_one_without_the_help_of_locks() {
        let (_folder, bundle, files) = study();
        bundle.write_model("m", "{}", &BTreeSet::new()).unwrap();
        let mut other = files.manifest().unwrap();
        other.owner = "someone else".to_owned();
        let other = crate::json::file(&other).unwrap();
        let result = files.change(|change| {
            change.write("model/m.json", b"[]".to_vec());
            fs::write(files.path(MANIFEST), &other).unwrap();
            Ok(())
        });
        assert!(matches!(result, Err(BundleError::Conflict)));
        assert_eq!(fs::read_to_string(files.path(MANIFEST)).unwrap(), other);
        assert_eq!(bundle.read_model("m").unwrap(), "{}");
        assert!(!files.pending("model").exists());
    }

    /// A process that was forked during a change has the file of the lock open for as long as it runs.
    #[test]
    fn a_change_that_is_over_holds_no_lock_even_if_its_file_is_still_open() {
        let (_folder, _bundle, files) = study();
        let lock = files.try_lock().unwrap().unwrap();
        let still_open = lock.file.as_ref().unwrap().try_clone().unwrap();
        assert!(files.try_lock().unwrap().is_none());
        drop(lock);
        assert!(files.try_lock().unwrap().is_some());
        drop(still_open);
    }

    /// Such a drive could not hold a study otherwise.
    #[cfg(unix)]
    #[test]
    fn a_drive_without_locks_is_told_from_one_that_fails() {
        use std::fs::TryLockError;
        use std::io::Error;
        use std::path::Path;
        let tried = |error| super::lock_of(Err(error), Path::new("x"));
        let failed = |code| tried(TryLockError::Error(Error::from_raw_os_error(code)));
        for code in [libc::ENOLCK, libc::EOPNOTSUPP, libc::ENOSYS] {
            let lock = failed(code).unwrap();
            assert!(lock.is_some_and(|lock| lock.file.is_none()), "{code}");
        }
        for code in [libc::EIO, libc::EACCES] {
            assert!(
                matches!(failed(code), Err(BundleError::Io { .. })),
                "{code}"
            );
        }
        assert!(tried(TryLockError::WouldBlock).unwrap().is_none());
    }

    #[test]
    fn a_study_is_created_once() {
        let (_folder, _bundle, files) = study();
        let manifest = files.manifest().unwrap();
        let again = files.create(manifest.clone(), "version = 1", |_| Ok(()));
        assert!(matches!(again, Err(BundleError::AlreadyAStudy(_))));
        assert_eq!(files.manifest().unwrap(), manifest);
        assert_eq!(fs::read_to_string(files.path("study.toml")).unwrap(), STUDY);
    }

    #[test]
    fn nobody_waits_to_create_a_study_where_another_one_appears() {
        let (folder, _bundle, files) = study();
        let manifest = files.manifest().unwrap();
        let new = Files::new(folder.path().join("new.hb"));
        fs::create_dir(new.root()).unwrap();
        let lock = new.try_lock().unwrap();
        assert!(lock.is_some());
        // If it waited, this would stop it.
        new.stop.store(true, Ordering::Relaxed);
        let created = new.create(manifest, STUDY, |_| Ok(()));
        assert!(matches!(created, Err(BundleError::AlreadyAStudy(_))));
        assert!(!new.path("study.toml").exists());
    }

    #[test]
    fn one_checksum_covers_all_tables_and_nothing_else() {
        let (_folder, _bundle, files) = study();
        let change = |names: &[&str]| {
            let work = |change: &mut super::Change| {
                names
                    .iter()
                    .for_each(|n| change.write(n, n.as_bytes().to_vec()));
                Ok(())
            };
            files.change(work).unwrap();
            files.manifest().unwrap().input_snapshot_sha256
        };
        let line = |name: &str| format!("{name}:{}", sha256_hex(name.as_bytes()));
        let (labels, splits) = ("labels.parquet", "splits.parquet");
        assert_eq!(change(&["model/m.json"]), sha256_hex(b""));
        assert_eq!(change(&[splits]), sha256_hex(line(splits).as_bytes()));
        let both = format!("{}|{}", line(labels), line(splits));
        assert_eq!(
            change(&[labels, "report/r.json"]),
            sha256_hex(both.as_bytes())
        );
    }

    /// Found before the change, because a study with a file that has no place cannot change again.
    #[test]
    fn a_file_needs_a_place_of_its_own() {
        let (_folder, bundle, files) = study();
        bundle.write_model("m", "{}", &BTreeSet::new()).unwrap();
        fs::create_dir(files.path("model/taken.json")).unwrap();
        for name in ["m.json/below", "taken"] {
            let error = bundle
                .write_model(name, "{}", &BTreeSet::new())
                .unwrap_err();
            assert!(matches!(error, BundleError::BadName(_)), "{error}");
        }
        bundle.write_model("a/b", "[]", &BTreeSet::new()).unwrap();
        assert_eq!(bundle.read_model("a/b").unwrap(), "[]");
        assert_eq!(bundle.read_model("m").unwrap(), "{}");
    }
}
