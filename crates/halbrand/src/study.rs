//! A study on disk, and every step that can be taken with it.

use std::path::PathBuf;

use halbrand_bundle::Bundle;

/// A study in a `.hb` folder.
#[derive(Debug)]
pub struct Study {
    bundle: Bundle,
}

impl Study {
    /// The study in a folder. Its files are read when a step needs them.
    pub fn open(folder: impl Into<PathBuf>) -> Self {
        Self {
            bundle: Bundle::at(folder),
        }
    }

    /// The files of the study.
    pub fn bundle(&self) -> &Bundle {
        &self.bundle
    }
}
