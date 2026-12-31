//! A study on disk.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use halbrand_bundle::{Bundle, BundleError, Contents, Deleted, NewStudy, Withdrawal};
use serde::Serialize;

use crate::error::Result;
use crate::stop::StopSignal;

/// How the warning starts that a report is not in the study.
pub(crate) const NOT_STORED: &str = "This report was not stored";

/// A study in a `.hb` folder, with every step that can be taken with it.
///
/// Each step reads the study at one moment, stores its report in the folder and returns it. If the
/// step fails or is stopped, the folder stays as it was.
#[derive(Debug, Clone)]
pub struct Study {
    pub(crate) bundle: Bundle,
    pub(crate) stop: StopSignal,
}

impl Study {
    /// The study in a folder. Its files are read when a step needs them.
    pub fn open(folder: impl Into<PathBuf>) -> Self {
        Self::new(Bundle::at(folder), StopSignal::default())
    }

    pub(crate) fn new(bundle: Bundle, stop: StopSignal) -> Self {
        let bundle = bundle.stopped_by(stop.flag().clone());
        Self { bundle, stop }
    }

    /// Like [`open`](Self::open), but a signal that is there already stops the steps.
    #[cfg(feature = "cli")]
    pub(crate) fn open_until(folder: &Path, stop: &StopSignal) -> Self {
        Self::new(Bundle::at(folder), stop.clone())
    }

    /// Creates a study without records from the text of a `study.toml`. The folder must be empty
    /// or not exist. Write the records with the methods of [`bundle`](Self::bundle).
    pub fn create(folder: impl Into<PathBuf>, study_toml: &str, new: NewStudy) -> Result<Self> {
        let bundle = Bundle::create(folder, study_toml, new)?;
        Ok(Self::new(bundle, StopSignal::default()))
    }

    /// The files of the study.
    pub fn bundle(&self) -> &Bundle {
        &self.bundle
    }

    /// Stops the steps of this study and of its clones from another thread, and nothing else.
    pub fn stop_signal(&self) -> StopSignal {
        self.stop.clone()
    }

    /// Calls `tell` with a sentence for the user when a step has waited for a second, because
    /// another program is changing the study. Without it, the step waits in silence.
    #[must_use]
    pub fn on_wait(self, tell: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Self {
            bundle: self.bundle.on_wait(tell),
            ..self
        }
    }

    /// Stops any use of a trial or participant, and of the models and reports made from it. The
    /// data stays on disk until [`delete_withdrawn`](Self::delete_withdrawn). A damaged table does
    /// not stop this; the result names it.
    pub fn withdraw(&self, record_id: &str, reason: &str) -> Result<Withdrawal> {
        Ok(self.bundle.revoke(record_id, reason)?)
    }

    /// Permanently deletes the data of withdrawn trials and everything that was made from it.
    pub fn delete_withdrawn(&self) -> Result<Deleted> {
        Ok(self.bundle.delete_withdrawn()?)
    }

    /// Stores the report of a step that only looks at the study. Nobody can store one in a folder
    /// that is read-only, such as an archive, so this returns a warning then.
    pub(crate) fn store_if_possible(
        &self,
        contents: &mut Contents,
        work: impl FnOnce(&mut halbrand_bundle::Update) -> halbrand_bundle::Result<()>,
    ) -> Result<Option<String>> {
        match self.bundle.store(contents, work) {
            Ok(()) => Ok(None),
            Err(BundleError::Io { error, .. })
                if matches!(
                    error.kind(),
                    ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
                ) =>
            {
                Ok(Some(format!(
                    "{NOT_STORED}, because the study cannot be changed: {} is read-only.",
                    self.bundle.root().display()
                )))
            }
            Err(error) => Err(error.into()),
        }
    }
}

/// Whether a path is meant as a study and not as traces, by its name or by its files. Other
/// programs write a `manifest.json` too.
pub(crate) fn is_study(path: &Path) -> bool {
    let has_files = ["manifest.json", "study.toml"].map(|file| path.join(file).exists());
    path.extension().is_some_and(|name| name == "hb") || has_files == [true, true]
}

/// The ids of some trials.
pub(crate) fn ids<'a>(trials: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    trials.into_iter().map(str::to_owned).collect()
}

/// A value of a setting as `study.toml` and the reports write it.
pub(crate) fn as_json(value: &impl Serialize) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::io::{Error as IoError, ErrorKind};

    use halbrand_bundle::BundleError;

    use super::Study;
    use crate::NewStudy;

    #[test]
    fn a_report_that_is_not_stored_is_a_warning_only_if_nobody_could_store_it() {
        let folder = tempfile::tempdir().unwrap();
        let toml = "version = 1\nrecipe = \"agent\"\nclaim = \"model_family\"\n\
                    candidates = [\"A\", \"B\"]\nviews = [\"path_v1\"]\n\
                    cutoffs_ms = [800]\nprimary = \"path_v1@800\"";
        let study = Study::create(folder.path(), toml, NewStudy::default()).unwrap();
        let store = |kind: ErrorKind| {
            let mut contents = study.bundle().load().unwrap();
            study.store_if_possible(&mut contents, |_| {
                let error = IoError::from(kind);
                Err(BundleError::Io {
                    path: folder.path().to_owned(),
                    error,
                })
            })
        };
        for kind in [ErrorKind::PermissionDenied, ErrorKind::ReadOnlyFilesystem] {
            let warning = store(kind).unwrap().unwrap();
            assert!(warning.ends_with("is read-only."), "{warning}");
        }
        assert!(store(ErrorKind::StorageFull).is_err());
    }
}
