use std::io;
use std::path::{Path, PathBuf};

use halbrand_anor::text::count;
use halbrand_anor::{printable, shortened, AnorError, BUNDLE_FORMAT};
use thiserror::Error;

/// A result of this crate.
pub type Result<T, E = BundleError> = std::result::Result<T, E>;

/// Why a bundle could not be created, read or changed. Private content of records is never repeated.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum BundleError {
    /// The folder for a new study holds one already.
    #[error("{} already holds a study; choose another path", .0.display())]
    AlreadyAStudy(PathBuf),

    /// The place for a new study holds something else.
    #[error("{} already exists and is not an empty folder", .0.display())]
    NotEmpty(PathBuf),

    /// The folder has no `manifest.json`.
    #[error("{} is not a Halbrand study: it has no manifest.json", .0.display())]
    NotAStudy(PathBuf),

    /// Another version of Halbrand wrote the study, in another file format.
    #[error(
        "{} uses bundle format {found}, but this version of Halbrand reads format {BUNDLE_FORMAT}; {}",
        .root.display(),
        if *.found > BUNDLE_FORMAT {
            "install a newer version of Halbrand to open it"
        } else {
            "create the study again from your own records"
        }
    )]
    OtherFormat {
        /// The folder of the study.
        root: PathBuf,
        /// The format of the study.
        found: u32,
    },

    /// A file is in the study, but `manifest.json` does not know it.
    #[error("{} is not recorded in manifest.json; write it with Halbrand", printable(.0))]
    NotRecorded(String),

    /// A file that `manifest.json` lists is not there.
    #[error("{} is recorded in manifest.json but the file is missing", printable(.0))]
    Missing(String),

    /// A file has another content than Halbrand wrote.
    #[error(
        "{} does not match its checksum in manifest.json: it was changed or damaged after \
         Halbrand wrote it",
        printable(.0)
    )]
    Changed(String),

    /// The study has no such file yet.
    #[error("{} has not been written yet", printable(.0))]
    NotWritten(String),

    /// A file is damaged, or is not what its name says.
    #[error("{} cannot be read: {problem}", printable(.file))]
    Unreadable {
        /// The file.
        file: String,
        /// What is wrong with it.
        problem: String,
    },

    /// The name of a model or report cannot be the name of a file.
    #[error("'{}' cannot be the name of a file in a study", printable(.0))]
    BadName(String),

    /// Changing it would change something outside the study, or leave a copy there.
    #[error(
        "{} in the folder of the study is a link or a device, so nothing was changed; put the \
         real file or folder in its place",
        printable(.0)
    )]
    NotReal(String),

    /// A table or a file would be larger than Halbrand reads.
    #[error("{file} cannot be stored: {problem}")]
    TooLarge {
        /// The file.
        file: String,
        /// Which limit it exceeds.
        problem: String,
    },

    /// Someone else stored another manifest since you read it.
    #[error("manifest.json has changed since you read it; read it again and repeat your change")]
    Conflict,

    /// Someone else changed the study while a step ran.
    #[error(
        "the study was changed while this step ran, so nothing was stored; run the step again"
    )]
    ChangedMeanwhile,

    /// The program asked the change to stop before it began.
    #[error("the change was stopped before it began, so nothing was stored")]
    Stopped,

    /// A new manifest has fewer entries about the use of the test set than the stored one.
    #[error("the new manifest.json leaves out looks at the test set; that log can only grow")]
    LostOpenings,

    /// A new manifest has other checksums than the stored one.
    #[error(
        "the new manifest.json has other artifact_checksums; leave them as they are, because they \
         change by themselves when Halbrand writes a file"
    )]
    OtherChecksums,

    /// A new ledger has fewer entries than the stored one, or other ones.
    #[error(
        "the new withdrawal_ledger.json lacks or changes entries of the stored one; read it again \
         and only add to it"
    )]
    LostEntries,

    /// Another program keeps a file from being replaced or deleted. Reading gives the new one.
    #[error(
        "{change} change is stored, but an old file is still on the disk ({error}); close the \
         program that uses it and do this again"
    )]
    OldFileLeft {
        /// Which change it is: `this` or `an earlier`.
        change: &'static str,
        /// Why the file could not be replaced or deleted.
        error: Box<BundleError>,
    },

    /// `study.toml` is not the one that the last plan accepted.
    #[error("study.toml has changed since the last plan; run plan again to use it")]
    StudyChanged,

    /// `study.toml` asks for something that a study cannot do. The text says what.
    #[error("{}", shortened(.0, 1000))]
    UnsupportedStudy(String),

    /// A record that should be stored is not valid.
    #[error("{record} {number}: {problem}")]
    Record {
        /// What the record is, such as `observation`.
        record: &'static str,
        /// Which one it is, counted from 1.
        number: usize,
        /// What is wrong with it.
        problem: AnorError,
    },

    /// A stored row that nobody can use. The value is not repeated, because it can be private.
    #[error("{file}, row {row}: {problem}")]
    Row {
        /// The table.
        file: &'static str,
        /// Which one it is, counted from 1.
        row: usize,
        /// What is wrong with it.
        problem: AnorError,
    },

    /// Records of one table do not fit together.
    #[error("{file}: {problem}")]
    Records {
        /// The table.
        file: &'static str,
        /// What is wrong with them.
        problem: String,
    },

    /// A table has rows of trials that nobody assigned.
    #[error(
        "{file} has rows of {} not in assignments.parquet{}; write the assignments of all trials, \
         or leave these rows out",
        count(*.trials, "trial"),
        .example.as_ref().map(|id| format!(", such as '{id}'")).unwrap_or_default()
    )]
    UnknownTrials {
        /// The table.
        file: &'static str,
        /// How many trials these are.
        trials: usize,
        /// One of them, unless none has a valid name.
        example: Option<String>,
    },

    /// The study knows nothing with this name.
    #[error("no trial, participant or artifact called '{id}'{}", elsewhere(.not_searched))]
    NothingToWithdraw {
        /// The name.
        id: String,
        /// The tables that could not be read, and may name it.
        not_searched: Vec<&'static str>,
    },

    /// The study breaks a rule, or something in it was withdrawn.
    #[error(transparent)]
    Rule(#[from] AnorError),

    /// The system could not read or write a file.
    #[error("{}: {error}", .path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// What the system says.
        error: io::Error,
    },
}

fn elsewhere(not_searched: &[&str]) -> String {
    match not_searched {
        [] => String::new(),
        files => format!(
            ", but Halbrand could not read {}; repair that and withdraw it again",
            files.join(", ")
        ),
    }
}

impl BundleError {
    pub(crate) fn old_file_left(change: &'static str) -> impl FnOnce(Self) -> Self {
        move |error| match error {
            Self::Io { .. } => Self::OldFileLeft {
                change,
                error: Box::new(error),
            },
            other => other,
        }
    }

    pub(crate) fn unreadable(file: &str, problem: impl ToString) -> Self {
        Self::Unreadable {
            file: file.to_owned(),
            problem: problem.to_string(),
        }
    }
}

/// Adds the path to an error of the file system.
pub(crate) trait At<T> {
    fn at(self, path: &Path) -> Result<T>;
}

impl<T> At<T> for io::Result<T> {
    fn at(self, path: &Path) -> Result<T> {
        self.map_err(|error| BundleError::Io {
            path: path.to_owned(),
            error,
        })
    }
}
