//! `halbrand-bundle`: creates, reads, checks and updates `.hb` studies.

#![warn(missing_docs, unnameable_types)]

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
mod pages;
mod record;
mod study;
mod table;
mod tables;
mod time;
mod trials;
mod withdrawn;

pub use bundle::{
    Bundle, Deleted, NewStudy, Observations, Records, Tables, TestUse, Trust, Withdrawal,
};
pub use contents::{Contents, Reports, StoredReport, Update};
pub use error::{BundleError, Result};
pub use json::{file as json_file, line as json_line};
pub use names::Named;
pub use record::{columns_of, record, records, to_table, Record, Row, Value};
pub use study::parse_study;
pub use table::{Column, ColumnSpec, Kind, Limits, Table, Texts};
pub use tables::context_as_text;
// Only the tests of this crate use it.
#[doc(hidden)]
pub use tables::TABLE_FILES;
pub use trials::IncompleteTrials;

/// For tests only: what a killed program or someone else could leave in a study.
#[cfg(feature = "for-tests")]
pub mod for_tests {
    pub use crate::disk::watch::before_each_change;
    use crate::{Column, ColumnSpec, Result, Table};

    /// The file of a table that holds these columns, whatever is in them.
    pub fn table_file(rows: usize, columns: Vec<(ColumnSpec, Column)>) -> Result<Vec<u8>> {
        Table::new(rows, columns).to_parquet("a table")
    }
}
