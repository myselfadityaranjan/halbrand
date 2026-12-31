//! `gil`: turns a replayed trial into numbers that describe behaviour, never content.

#![warn(missing_docs, unnameable_types)]

//!
//! Each view is a pure function of the replay. The same code runs in Python and in the browser, and
//! it uses only arithmetic that every platform rounds the same way, so both get the same numbers to
//! the last digit. What each number means is written in `docs/features.md`.

mod batch;
mod error;
mod extractors;
mod options;
mod view;

pub use batch::{ExtractRequest, Extraction, FeatureRow, FeatureTable, ReplayedView, TrialEvents};
pub use error::{GilError, GilResult};
pub use extractors::{extract_view, Extractor};
pub use options::ExtractOptions;
pub use view::{descriptor_for_view, ViewKind};

/// Goes up whenever a value or a key can differ from what an earlier version returned.
pub const GIL_EXTRACTOR_REVISION: &str = "gil-1.2.0";
