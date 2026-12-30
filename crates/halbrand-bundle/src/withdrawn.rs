//! Takes withdrawn trials out of a stored table. It copies the file column by column, so columns
//! that only newer versions of Halbrand know are kept.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use bytes::Bytes;
use parquet::basic::Compression;
use parquet::column::reader::{get_column_reader, ColumnReader, ColumnReaderImpl};
use parquet::column::writer::{ColumnWriter, ColumnWriterImpl};
use parquet::data_type::{ByteArray, DataType};
use parquet::errors::{ParquetError, Result as ParquetResult};
use parquet::file::properties::WriterProperties;
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::file::writer::SerializedFileWriter;

use crate::error::Result;
use crate::pages::CheckedPages;
use crate::table::{other_kind, rows_are_missing, unreadable, without_panic, BATCH};

/// What becomes of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowFate {
    Kept,
    Deleted,
    /// It stays, but [`Instead`] replaces its values.
    Redacted,
}

/// What takes the place of the values of a column in a redacted row.
#[derive(Debug, Clone, Copy)]
pub enum Instead {
    TheSame,
    Nothing,
    Text(&'static str),
    /// The text, but only where there was one.
    TextIfAny(&'static str),
    Zero,
}

/// Copies a table. `rows` says what becomes of each row, and `instead` what a column holds in the
/// redacted ones.
pub fn rewrite(
    file: &'static str,
    bytes: Vec<u8>,
    rows: &[RowFate],
    instead: impl Fn(&str) -> Instead,
) -> Result<Vec<u8>> {
    let copy = || copy_table(bytes, rows, instead).map_err(|e| unreadable(file, &e));
    without_panic(file, AssertUnwindSafe(copy))
}

fn copy_table(
    bytes: Vec<u8>,
    rows: &[RowFate],
    instead: impl Fn(&str) -> Instead,
) -> ParquetResult<Vec<u8>> {
    let bytes = Bytes::from(bytes);
    let reader = SerializedFileReader::new(bytes.clone())?;
    let schema = reader.metadata().file_metadata().schema_descr();
    let properties = WriterProperties::builder()
        .set_compression(Compression::SNAPPY)
        .build();
    let mut writer =
        SerializedFileWriter::new(Vec::new(), schema.root_schema_ptr(), Arc::new(properties))?;
    let mut rows = rows.iter().copied();
    for group in reader.metadata().row_groups() {
        let count = usize::try_from(group.num_rows())?;
        let rows: Vec<RowFate> = rows.by_ref().take(count).collect();
        let mut out = writer.next_row_group()?;
        for (i, column) in schema.columns().iter().enumerate() {
            let mut to = out.next_column()?.ok_or_else(other_kind)?;
            let instead = instead(&column.path().string());
            let pages = CheckedPages::new(&bytes, group.column(i), count)?;
            let from = get_column_reader(column.clone(), Box::new(pages));
            copy_column(from, to.untyped(), &rows, instead)?;
            to.close()?;
        }
        out.close()?;
    }
    writer.into_inner()
}

fn copy_column(
    from: ColumnReader,
    to: &mut ColumnWriter,
    rows: &[RowFate],
    instead: Instead,
) -> ParquetResult<()> {
    use {ColumnReader as From, ColumnWriter as To};
    let is_zero = matches!(instead, Instead::Zero);
    match (from, to) {
        (From::ByteArrayColumnReader(from), To::ByteArrayColumnWriter(to)) => {
            let text = match instead {
                Instead::Text(text) | Instead::TextIfAny(text) => Some(ByteArray::from(text)),
                Instead::TheSame | Instead::Nothing | Instead::Zero => None,
            };
            copy(from, to, rows, instead, text)
        }
        (From::Int32ColumnReader(from), To::Int32ColumnWriter(to)) => {
            copy(from, to, rows, instead, is_zero.then_some(0))
        }
        (From::Int64ColumnReader(from), To::Int64ColumnWriter(to)) => {
            copy(from, to, rows, instead, is_zero.then_some(0))
        }
        (From::Int96ColumnReader(from), To::Int96ColumnWriter(to)) => {
            copy(from, to, rows, instead, None)
        }
        (From::BoolColumnReader(from), To::BoolColumnWriter(to)) => {
            copy(from, to, rows, instead, None)
        }
        (From::FloatColumnReader(from), To::FloatColumnWriter(to)) => {
            copy(from, to, rows, instead, None)
        }
        (From::DoubleColumnReader(from), To::DoubleColumnWriter(to)) => {
            copy(from, to, rows, instead, None)
        }
        (From::FixedLenByteArrayColumnReader(from), To::FixedLenByteArrayColumnWriter(to)) => {
            copy(from, to, rows, instead, None)
        }
        _ => Err(other_kind()),
    }
}

/// `value` is what `instead` stands for in a column of this kind.
fn copy<T: DataType>(
    mut from: ColumnReaderImpl<T>,
    to: &mut ColumnWriterImpl<'_, T>,
    rows: &[RowFate],
    instead: Instead,
    value: Option<T::T>,
) -> ParquetResult<()> {
    let column = to.get_descriptor();
    let (deepest, longest) = (column.max_def_level(), column.max_rep_level());
    let (optional, repeated) = (deepest > 0, longest > 0);
    for run in rows.chunk_by(|a, b| a == b) {
        let instead = match run[0] {
            RowFate::Kept => Some(Instead::TheSame),
            RowFate::Redacted => Some(instead),
            RowFate::Deleted => None,
        };
        let mut left = run.len();
        while left > 0 {
            let (mut values, mut present, mut repeats) = (Vec::new(), Vec::new(), Vec::new());
            let (found, _, _) = from.read_records(
                left.min(BATCH),
                optional.then_some(&mut present),
                repeated.then_some(&mut repeats),
                &mut values,
            )?;
            if found == 0 {
                return Err(rows_are_missing(left));
            }
            left -= found;
            // A damaged file can hold levels that its schema has not. Writing those would panic.
            let damaged = present.iter().any(|level| !(0..=deepest).contains(level))
                || repeats.iter().any(|level| !(0..=longest).contains(level));
            if damaged {
                return Err(other_kind());
            }
            match (instead, &value) {
                (Some(Instead::TheSame), _) => {}
                (Some(Instead::TextIfAny(_)), Some(value)) => values.fill(value.clone()),
                _ => continue,
            }
            let present = optional.then_some(present.as_slice());
            to.write_batch(&values, present, repeated.then_some(&repeats))?;
        }
        if let Some(Instead::Nothing | Instead::Text(_) | Instead::Zero) = instead {
            fill(to, run.len(), value.as_ref())?;
        }
    }
    Ok(())
}

/// Writes the same value into some rows, or none.
fn fill<T: DataType>(
    to: &mut ColumnWriterImpl<'_, T>,
    rows: usize,
    value: Option<&T::T>,
) -> ParquetResult<()> {
    let column = to.get_descriptor();
    let (optional, repeated) = (column.max_def_level() > 0, column.max_rep_level() > 0);
    if value.is_none() && !optional {
        return Err(ParquetError::General(format!(
            "column '{}' cannot be emptied; use the version of Halbrand that wrote it",
            column.name()
        )));
    }
    let present = vec![value.map_or(0, |_| column.max_def_level()); rows];
    let repeats = vec![0; rows];
    let values = value.map_or_else(Vec::new, |value| vec![value.clone(); rows]);
    to.write_batch(
        &values,
        optional.then_some(&present),
        repeated.then_some(&repeats),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use parquet::basic::Encoding;
    use parquet::column::writer::ColumnWriter;
    use parquet::file::properties::WriterProperties;
    use parquet::file::reader::{FileReader, SerializedFileReader};
    use parquet::file::writer::SerializedFileWriter;
    use parquet::record::RowAccessor;
    use parquet::schema::parser::parse_message_type;

    use super::Instead::{Nothing, Text, TextIfAny, TheSame, Zero};
    use super::RowFate::{Deleted, Kept, Redacted};
    use super::{Instead, RowFate};
    use crate::table::BATCH;

    fn rewrite(bytes: Vec<u8>, rows: &[RowFate], instead: Instead) -> Result<Vec<u8>, String> {
        super::rewrite("t.parquet", bytes, rows, |_| instead).map_err(|e| e.to_string())
    }

    /// A table with one column of whole numbers, 0, 1, 2 and so on.
    fn numbers(kind: &str, rows: usize) -> Vec<u8> {
        numbers_with(WriterProperties::default(), kind, rows)
    }

    fn numbers_with(properties: WriterProperties, kind: &str, rows: usize) -> Vec<u8> {
        let schema = parse_message_type(&format!("message schema {{ {kind} int64 n; }}")).unwrap();
        let mut writer =
            SerializedFileWriter::new(Vec::new(), schema.into(), properties.into()).unwrap();
        let mut group = writer.next_row_group().unwrap();
        let mut column = group.next_column().unwrap().unwrap();
        let ColumnWriter::Int64ColumnWriter(out) = column.untyped() else {
            panic!("another kind")
        };
        let values: Vec<i64> = (0..rows as i64).collect();
        let present = (kind == "optional").then(|| vec![1; rows]);
        out.write_batch(&values, present.as_deref(), None).unwrap();
        column.close().unwrap();
        group.close().unwrap();
        writer.into_inner().unwrap()
    }

    fn read(bytes: Vec<u8>) -> Vec<Option<i64>> {
        let reader = SerializedFileReader::new(bytes::Bytes::from(bytes)).unwrap();
        let rows = reader.get_row_iter(None).unwrap();
        rows.map(|row| row.unwrap().get_long(0).ok()).collect()
    }

    #[test]
    fn long_and_short_runs_of_rows_are_deleted_and_redacted() {
        let count = 5 * BATCH;
        let fate = |row: usize| match row {
            _ if (BATCH / 2..2 * BATCH).contains(&row) || row % 7 == 3 => Deleted,
            _ if (2 * BATCH..4 * BATCH).contains(&row) || row % 7 == 4 => Redacted,
            _ => Kept,
        };
        let rows: Vec<RowFate> = (0..count).map(fate).collect();
        let expected = |redacted: fn(i64) -> Option<i64>| -> Vec<Option<i64>> {
            let all = (0..).zip(&rows);
            all.filter(|(_, fate)| **fate != Deleted)
                .map(|(n, fate)| match fate {
                    Redacted => redacted(n),
                    _ => Some(n),
                })
                .collect()
        };
        for kind in ["optional", "required"] {
            let after = |instead| read(rewrite(numbers(kind, count), &rows, instead).unwrap());
            assert!(after(TheSame) == expected(Some), "{kind}");
            assert!(after(Zero) == expected(|_| Some(0)), "{kind}");
        }
        let after = |instead| read(rewrite(numbers("optional", count), &rows, instead).unwrap());
        assert!(after(Nothing) == expected(|_| None));
    }

    #[test]
    fn a_text_is_replaced_also_where_there_was_none_unless_it_is_only_if_any() {
        let schema = parse_message_type("message schema { optional binary t (UTF8); }").unwrap();
        let mut writer =
            SerializedFileWriter::new(Vec::new(), schema.into(), Default::default()).unwrap();
        let mut group = writer.next_row_group().unwrap();
        let mut column = group.next_column().unwrap().unwrap();
        let ColumnWriter::ByteArrayColumnWriter(out) = column.untyped() else {
            panic!("another kind")
        };
        let present = [1, 1, 0, 1, 0];
        out.write_batch(&["a", "b", "c"].map(Into::into), Some(&present), None)
            .unwrap();
        column.close().unwrap();
        group.close().unwrap();
        let bytes = writer.into_inner().unwrap();

        let rows = [Kept, Redacted, Redacted, Deleted, Kept];
        let after = |instead| {
            let bytes = rewrite(bytes.clone(), &rows, instead).unwrap();
            let reader = SerializedFileReader::new(bytes::Bytes::from(bytes)).unwrap();
            let rows = reader.get_row_iter(None).unwrap();
            rows.map(|row| row.unwrap().get_string(0).ok().cloned())
                .collect::<Vec<_>>()
        };
        let texts = |texts: [Option<&str>; 4]| texts.map(|text| text.map(str::to_owned));
        assert_eq!(
            after(Text("x")),
            texts([Some("a"), Some("x"), Some("x"), None])
        );
        assert_eq!(
            after(TextIfAny("x")),
            texts([Some("a"), Some("x"), None, None])
        );
        assert_eq!(after(Nothing), texts([Some("a"), None, None, None]));
    }

    /// Someone else's study can hold any bytes, with a checksum that fits them.
    #[test]
    fn damaged_tables_are_an_error_and_never_a_crash() {
        let good = include_bytes!(
            "../../../tests/fixtures/bundles/with-newer-columns/assignments.parquet"
        );
        let rows = [Kept, Redacted, Deleted, Kept];
        let mut refused = 0;
        for at in 0..good.len() {
            let mut bytes = good.to_vec();
            bytes[at] ^= 1;
            refused += usize::from(rewrite(bytes, &rows, TheSame).is_err());
        }
        assert!(refused > good.len() / 3, "{refused}");
    }

    /// In other encodings, a few bytes can stand for any number of values.
    #[test]
    fn an_encoding_that_halbrand_never_writes_is_refused() {
        let properties = WriterProperties::builder()
            .set_dictionary_enabled(false)
            .set_encoding(Encoding::DELTA_BINARY_PACKED);
        let bytes = numbers_with(properties.build(), "required", 2);
        let error = rewrite(bytes, &[Kept, Deleted], TheSame).unwrap_err();
        assert!(
            error.contains("encoding DELTA_BINARY_PACKED, which Halbrand never writes"),
            "{error}"
        );
    }

    #[test]
    fn a_column_that_has_to_hold_something_cannot_be_emptied() {
        let erase = |rows: &[RowFate]| rewrite(numbers("required", 2), rows, Nothing);
        assert_eq!(read(erase(&[Kept, Kept]).unwrap()), [Some(0), Some(1)]);
        let error = erase(&[Kept, Redacted]).unwrap_err();
        assert!(
            error.contains("column 'n' cannot be emptied; use the version"),
            "{error}"
        );
    }
}
