//! `halbrand-bundle`: creates, reads, checks and updates `.hb` studies.
//!
//! A study is a folder with Parquet tables, JSON files and a manifest that lists their checksums.
//! [`Bundle`] is the only way in and out of it.

mod bundle;
mod contents;
mod disk;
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
pub use contents::{Contents, Reports, StoredReport, Update};
#[cfg(feature = "watch-changes")]
pub use disk::watch::before_each_change;
pub use error::{BundleError, Result};
pub use json::{file as json_file, line as json_line};
pub use names::Named;
pub use record::{columns_of, record, records, to_table, Record, Row, Value};
pub use study::parse_study;
pub use table::{Column, ColumnSpec, Kind, Table, Texts};
pub use tables::{context_as_text, TABLE_FILES};
pub use trials::IncompleteTrials;
