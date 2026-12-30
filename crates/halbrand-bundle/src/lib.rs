//! `halbrand-bundle`: creates, reads, checks and updates `.hb` studies.
//!
//! A study is a folder with Parquet tables, JSON files and a manifest that lists their checksums.
//! [`Bundle`] is the only way in and out of it.

mod bundle;
mod error;
mod files;
mod json;
mod names;
mod record;
mod study;
mod table;
mod tables;
mod time;
mod trials;

pub use bundle::{AcceptedStudy, Bundle, Deleted, NewStudy, Observations, Tables, TestUse, Trust};
pub use error::{BundleError, Result};
pub use names::Named;
pub use record::{columns_of, record, records, to_table, Record, Row, Value};
pub use study::parse_study;
pub use table::{Column, ColumnSpec, Kind, Table, Texts};
pub use tables::TABLE_FILES;
pub use trials::IncompleteTrials;
