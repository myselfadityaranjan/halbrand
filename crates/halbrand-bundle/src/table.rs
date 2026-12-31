//! A table as typed columns, and its Parquet form.

use std::collections::HashMap;
use std::panic::{catch_unwind, UnwindSafe};
use std::sync::Arc;

use bytes::Bytes;
use parquet::basic::{Compression, Type as Physical};
use parquet::column::reader::{get_column_reader, ColumnReader, ColumnReaderImpl};
use parquet::column::writer::{ColumnWriter, ColumnWriterImpl};
use parquet::data_type::{ByteArray, DataType};
use parquet::errors::{ParquetError, Result as ParquetResult};
use parquet::file::properties::WriterProperties;
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::file::writer::SerializedFileWriter;
use parquet::schema::parser::parse_message_type;

use halbrand_anor::{shortened, shown_field};

use crate::error::{BundleError, Result};
use crate::pages::CheckedPages;
use crate::record::Value;

/// The column that every table has.
const KEY: &str = "trial_id";
/// Rows that are stored together. A reader needs memory for this many at a time.
const ROW_GROUP: usize = 1 << 20;
/// Rows that are converted at a time.
pub(crate) const BATCH: usize = 1 << 13;
/// The most bytes that one text can have. No field comes near it, but a small file could hold many
/// texts of any length.
const LONGEST: usize = 1 << 16;
const TOO_LONG: &str = "is longer than 65536 bytes, the most that Halbrand reads";
/// The most characters of an error of the Parquet library that are worth showing.
const LONGEST_ERROR: usize = 200;

/// Why the Parquet library cannot read a file.
pub(crate) fn unreadable(file: &str, error: &ParquetError) -> BundleError {
    BundleError::unreadable(file, shortened(&error.to_string(), LONGEST_ERROR))
}

/// Does something with a file. The Parquet library panics on some damaged ones.
pub(crate) fn without_panic<T>(
    file: &str,
    work: impl FnOnce() -> Result<T> + UnwindSafe,
) -> Result<T> {
    catch_unwind(work).unwrap_or_else(|_| Err(BundleError::unreadable(file, "it is damaged")))
}

/// The most that one table may hold. A small file can claim any number of rows, and all of them
/// can have the same long text.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The most rows.
    pub rows: usize,
    /// Of all texts together, where one that several rows have counts for each of them.
    pub text_mib: usize,
}

impl Limits {
    fn text(self) -> usize {
        self.text_mib << 20
    }

    fn too_many_rows(self) -> String {
        let most = self.rows;
        format!("it has more than {most} rows, the most that Halbrand reads")
    }

    fn too_much_text(self) -> String {
        let most = self.text_mib;
        format!("the texts of all its rows have more than {most} MiB, the most that Halbrand reads")
    }
}

/// Why a column cannot be read.
enum Trouble {
    WithTheFile(ParquetError),
    InRow { row: usize, problem: &'static str },
    TooMuchText,
}

impl From<ParquetError> for Trouble {
    fn from(error: ParquetError) -> Self {
        Self::WithTheFile(error)
    }
}

/// What a column holds. Every column can have missing values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Text.
    Text,
    /// Whole numbers, which can be negative.
    Int64,
    /// Whole numbers from 0.
    UInt64,
    /// Whole numbers from 0 to 4,294,967,295.
    UInt32,
    /// Any numbers.
    Float,
    /// True or false.
    Bool,
}

impl Kind {
    /// How a Parquet schema declares it.
    fn declaration(self, name: &str) -> String {
        match self {
            Self::Text => format!("optional binary {name} (STRING);"),
            Self::Int64 => format!("optional int64 {name};"),
            Self::UInt64 => format!("optional int64 {name} (INTEGER(64,false));"),
            Self::UInt32 => format!("optional int32 {name} (INTEGER(32,false));"),
            Self::Float => format!("optional double {name};"),
            Self::Bool => format!("optional boolean {name};"),
        }
    }

    fn physical(self) -> Physical {
        match self {
            Self::Text => Physical::BYTE_ARRAY,
            Self::Int64 | Self::UInt64 => Physical::INT64,
            Self::UInt32 => Physical::INT32,
            Self::Float => Physical::DOUBLE,
            Self::Bool => Physical::BOOLEAN,
        }
    }
}

/// The name of a column, and what it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnSpec {
    /// The name.
    pub name: &'static str,
    /// What it holds.
    pub kind: Kind,
}

/// The values of one column, one for each row.
#[derive(Debug, Clone, PartialEq)]
pub enum Column {
    /// Values of [`Kind::Text`].
    Text(Texts),
    /// Values of [`Kind::Int64`].
    Int64(Vec<Option<i64>>),
    /// Values of [`Kind::UInt64`].
    UInt64(Vec<Option<u64>>),
    /// Values of [`Kind::UInt32`].
    UInt32(Vec<Option<u32>>),
    /// Values of [`Kind::Float`].
    Float(Vec<Option<f64>>),
    /// Values of [`Kind::Bool`].
    Bool(Vec<Option<bool>>),
}

impl Column {
    fn empty(kind: Kind) -> Self {
        match kind {
            Kind::Text => Self::Text(Texts::default()),
            Kind::Int64 => Self::Int64(Vec::new()),
            Kind::UInt64 => Self::UInt64(Vec::new()),
            Kind::UInt32 => Self::UInt32(Vec::new()),
            Kind::Float => Self::Float(Vec::new()),
            Kind::Bool => Self::Bool(Vec::new()),
        }
    }

    /// Adds missing values until there are `rows` rows.
    fn fill(&mut self, rows: usize) {
        match self {
            Self::Text(texts) => texts.rows.resize(rows, MISSING),
            Self::Int64(values) => values.resize(rows, None),
            Self::UInt64(values) => values.resize(rows, None),
            Self::UInt32(values) => values.resize(rows, None),
            Self::Float(values) => values.resize(rows, None),
            Self::Bool(values) => values.resize(rows, None),
        }
    }

    pub(crate) fn value(&self, row: usize) -> Value<'_> {
        fn at<'a, T: Copy>(
            values: &[Option<T>],
            row: usize,
            wrap: impl Fn(T) -> Value<'a>,
        ) -> Value<'a> {
            values
                .get(row)
                .copied()
                .flatten()
                .map_or(Value::Missing, wrap)
        }
        match self {
            Self::Text(texts) => {
                let text = texts.get(row);
                text.map_or(Value::Missing, |text| Value::Text(text.into()))
            }
            Self::Int64(values) => at(values, row, |v| Value::Whole(v.into())),
            Self::UInt64(values) => at(values, row, |v| Value::Whole(v.into())),
            Self::UInt32(values) => at(values, row, |v| Value::Whole(v.into())),
            Self::Float(values) => at(values, row, Value::Number),
            Self::Bool(values) => at(values, row, Value::Flag),
        }
    }
}

const MISSING: u32 = u32::MAX;

/// A column of text that keeps every distinct text once, because most texts repeat.
#[derive(Debug, Clone, Default)]
pub struct Texts {
    distinct: Vec<Arc<str>>,
    index: HashMap<Arc<str>, u32>,
    rows: Vec<u32>,
}

impl PartialEq for Texts {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl<T: AsRef<str>> FromIterator<Option<T>> for Texts {
    fn from_iter<I: IntoIterator<Item = Option<T>>>(texts: I) -> Self {
        let mut out = Self::default();
        for text in texts {
            out.push(text.as_ref().map(AsRef::as_ref));
        }
        out
    }
}

impl Texts {
    fn push(&mut self, text: Option<&str>) {
        let place = match text {
            None => MISSING,
            Some(text) if self.repeats(text.as_bytes()) => return,
            Some(text) => self.place(text),
        };
        self.rows.push(place);
    }

    /// Adds a row if it has the text of the last one, as rows of one trial often do. Then nobody
    /// has to check the text again.
    fn repeats(&mut self, text: &[u8]) -> bool {
        let last = self.rows.last().copied().unwrap_or(MISSING);
        let same = self.distinct.get(last as usize);
        let same = same.is_some_and(|last| last.as_bytes() == text);
        if same {
            self.rows.push(last);
        }
        same
    }

    fn place(&mut self, text: &str) -> u32 {
        if let Some(&place) = self.index.get(text) {
            return place;
        }
        let place = u32::try_from(self.distinct.len()).unwrap_or(MISSING);
        let text: Arc<str> = text.into();
        self.distinct.push(text.clone());
        self.index.insert(text, place);
        place
    }

    /// The text of a row, if it has one.
    #[must_use]
    pub fn get(&self, row: usize) -> Option<&str> {
        self.distinct.get(self.place_of(row)?).map(AsRef::as_ref)
    }

    /// The place of a row's text in [`Texts::distinct`].
    #[must_use]
    pub fn place_of(&self, row: usize) -> Option<usize> {
        let place = *self.rows.get(row)?;
        (place != MISSING).then_some(place as usize)
    }

    /// The first row that has no text.
    pub(crate) fn first_missing(&self) -> Option<usize> {
        self.rows.iter().position(|place| *place == MISSING)
    }

    /// Every text that occurs, in the order in which it first does.
    #[must_use]
    pub fn distinct(&self) -> &[Arc<str>] {
        &self.distinct
    }

    /// The text of every row.
    pub fn iter(&self) -> impl Iterator<Item = Option<&str>> {
        (0..self.rows.len()).map(|row| self.get(row))
    }

    /// The bytes of the texts of all rows.
    fn size(&self) -> usize {
        self.iter().flatten().map(str::len).sum()
    }
}

/// Some rows with named columns, as one Parquet file holds them.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    columns: Vec<(ColumnSpec, Column)>,
    rows: usize,
}

impl Table {
    /// Puts columns together. Each must have `rows` rows.
    pub(crate) fn new(rows: usize, columns: Vec<(ColumnSpec, Column)>) -> Self {
        Self { columns, rows }
    }

    /// How many rows there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows
    }

    /// Whether there is no row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows == 0
    }

    /// Every column with its name.
    pub fn columns(&self) -> impl Iterator<Item = (&'static str, &Column)> {
        self.columns
            .iter()
            .map(|(spec, column)| (spec.name, column))
    }

    /// The column with this name, if there is one.
    #[must_use]
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns()
            .find_map(|(column, values)| (column == name).then_some(values))
    }

    /// A column of text, or nothing if the table has no such column.
    #[must_use]
    pub fn texts(&self, name: &str) -> Option<&Texts> {
        match self.column(name) {
            Some(Column::Text(texts)) => Some(texts),
            _ => None,
        }
    }

    /// Says why nobody could read this table again, if that is so.
    pub(crate) fn exceeds(&self, most: Limits) -> Option<String> {
        if self.rows > most.rows {
            return Some(most.too_many_rows());
        }
        if let Some((row, name)) = self.long_text() {
            return Some(format!("in row {}, {name} {TOO_LONG}", row + 1));
        }
        let columns = self.columns.iter().filter_map(|(_, column)| match column {
            Column::Text(texts) => Some(texts.size()),
            _ => None,
        });
        (columns.sum::<usize>() > most.text()).then(|| most.too_much_text())
    }

    /// The row and the column of the first text that is too long.
    fn long_text(&self) -> Option<(usize, &'static str)> {
        self.columns().find_map(|(name, column)| match column {
            Column::Text(texts) if texts.distinct.iter().any(|t| t.len() > LONGEST) => {
                let is_long = |text: Option<&str>| text.is_some_and(|text| text.len() > LONGEST);
                texts.iter().position(is_long).map(|row| (row, name))
            }
            _ => None,
        })
    }

    /// The table as a Parquet file.
    pub(crate) fn to_parquet(&self, file: &str) -> Result<Vec<u8>> {
        self.write().map_err(|e| BundleError::unreadable(file, e))
    }

    fn write(&self) -> ParquetResult<Vec<u8>> {
        let declared = self.columns.iter().map(|(s, _)| s.kind.declaration(s.name));
        let schema = parse_message_type(&format!(
            "message schema {{ {} }}",
            declared.collect::<String>()
        ))?;
        let properties = WriterProperties::builder()
            .set_compression(Compression::SNAPPY)
            .build();
        let mut writer =
            SerializedFileWriter::new(Vec::new(), Arc::new(schema), Arc::new(properties))?;
        for start in (0..self.rows).step_by(ROW_GROUP) {
            let rows = start..self.rows.min(start + ROW_GROUP);
            let mut group = writer.next_row_group()?;
            for (_, column) in &self.columns {
                let mut out = group.next_column()?.ok_or_else(other_kind)?;
                write_column(column, rows.clone(), out.untyped())?;
                out.close()?;
            }
            group.close()?;
        }
        writer.into_inner()
    }

    /// Reads a Parquet file. Columns that it lacks are filled with missing values, because older
    /// versions stored fewer. `wanted` limits which columns are read; the others stay missing, and
    /// can be ones that only newer versions know. The trials are always read, because a file can
    /// claim any number of rows without having them.
    pub(crate) fn from_parquet(
        file: &'static str,
        bytes: Vec<u8>,
        specs: &[ColumnSpec],
        wanted: Option<&[&str]>,
        most: Limits,
    ) -> Result<Self> {
        without_panic(file, || Self::read(file, bytes, specs, wanted, most))
    }

    fn read(
        file: &'static str,
        bytes: Vec<u8>,
        specs: &[ColumnSpec],
        wanted: Option<&[&str]>,
        most: Limits,
    ) -> Result<Self> {
        let unreadable = |e: ParquetError| unreadable(file, &e);
        let bytes = Bytes::from(bytes);
        let reader = SerializedFileReader::new(bytes.clone()).map_err(unreadable)?;
        let schema = reader.metadata().file_metadata().schema_descr();
        let mut places = Vec::new();
        for (i, found) in schema.columns().iter().enumerate() {
            let name = found.path().string();
            let Some(place) = specs.iter().position(|spec| spec.name == name) else {
                if wanted.is_some() {
                    continue;
                }
                let problem = format!(
                    "this version of Halbrand does not know its column '{}'; use the version that \
                     wrote it",
                    shown_field(&name)
                );
                return Err(BundleError::unreadable(file, problem));
            };
            if found.physical_type() != specs[place].kind.physical() || found.max_rep_level() > 0 {
                let problem = format!("column '{name}' does not hold {:?}", specs[place].kind);
                return Err(BundleError::unreadable(file, problem));
            }
            places.push((i, place));
        }
        if !places.iter().any(|&(_, place)| specs[place].name == KEY) {
            let problem = format!("it has no column '{KEY}'");
            return Err(BundleError::unreadable(file, problem));
        }
        let mut table = Self {
            columns: specs.iter().map(|s| (*s, Column::empty(s.kind))).collect(),
            rows: 0,
        };
        // The file says how many rows it has, so this takes no memory.
        let groups = reader.metadata().row_groups().iter();
        let claimed = groups.map(|group| u64::try_from(group.num_rows()).unwrap_or(u64::MAX));
        if claimed.fold(0, u64::saturating_add) > most.rows as u64 {
            return Err(BundleError::unreadable(file, most.too_many_rows()));
        }
        let mut text_left = most.text();
        for group in reader.metadata().row_groups() {
            let rows = usize::try_from(group.num_rows()).unwrap_or(usize::MAX);
            for &(i, place) in &places {
                let (spec, column) = &mut table.columns[place];
                let skip = |wanted: &[&str]| spec.name != KEY && !wanted.contains(&spec.name);
                if wanted.is_some_and(skip) {
                    continue;
                }
                let found = schema.column(i);
                let optional = found.max_def_level() > 0;
                let pages = CheckedPages::new(&bytes, group.column(i), rows);
                let source = get_column_reader(found, Box::new(pages.map_err(unreadable)?));
                let read = read_column(source, rows, optional, column, &mut text_left);
                read.map_err(|trouble| match trouble {
                    Trouble::WithTheFile(error) => unreadable(error),
                    Trouble::InRow { row, problem } => BundleError::Row {
                        file,
                        row: row + 1,
                        problem: crate::record::problem(spec.name, problem),
                    },
                    Trouble::TooMuchText => BundleError::unreadable(file, most.too_much_text()),
                })?;
            }
            table.rows += rows;
        }
        for (_, column) in &mut table.columns {
            column.fill(table.rows);
        }
        Ok(table)
    }
}

pub(crate) fn rows_are_missing(rows: usize) -> ParquetError {
    ParquetError::EOF(format!("{rows} rows are missing"))
}

pub(crate) fn other_kind() -> ParquetError {
    ParquetError::General("a column does not have the kind its schema says".to_owned())
}

fn write_column(
    column: &Column,
    rows: std::ops::Range<usize>,
    out: &mut ColumnWriter,
) -> ParquetResult<()> {
    match (column, out) {
        (Column::Text(texts), ColumnWriter::ByteArrayColumnWriter(out)) => {
            let distinct: Vec<ByteArray> = texts
                .distinct
                .iter()
                .map(|text| ByteArray::from(&**text))
                .collect();
            write_values(&texts.rows[rows], out, |&place| {
                distinct.get(place as usize).cloned()
            })
        }
        (Column::Int64(values), ColumnWriter::Int64ColumnWriter(out)) => {
            write_values(&values[rows], out, |value| *value)
        }
        (Column::UInt64(values), ColumnWriter::Int64ColumnWriter(out)) => {
            write_values(&values[rows], out, |value| value.map(u64::cast_signed))
        }
        (Column::UInt32(values), ColumnWriter::Int32ColumnWriter(out)) => {
            write_values(&values[rows], out, |value| value.map(u32::cast_signed))
        }
        (Column::Float(values), ColumnWriter::DoubleColumnWriter(out)) => {
            write_values(&values[rows], out, |value| *value)
        }
        (Column::Bool(values), ColumnWriter::BoolColumnWriter(out)) => {
            write_values(&values[rows], out, |value| *value)
        }
        _ => Err(other_kind()),
    }
}

fn write_values<S, T: DataType>(
    rows: &[S],
    out: &mut ColumnWriterImpl<'_, T>,
    value: impl Fn(&S) -> Option<T::T>,
) -> ParquetResult<()> {
    for batch in rows.chunks(BATCH) {
        let values: Vec<Option<T::T>> = batch.iter().map(&value).collect();
        let levels: Vec<i16> = values.iter().map(|v| i16::from(v.is_some())).collect();
        let present: Vec<T::T> = values.into_iter().flatten().collect();
        out.write_batch(&present, Some(&levels), None)?;
    }
    Ok(())
}

fn read_column(
    source: ColumnReader,
    rows: usize,
    optional: bool,
    column: &mut Column,
    text_left: &mut usize,
) -> std::result::Result<(), Trouble> {
    match (source, column) {
        (ColumnReader::ByteArrayColumnReader(source), Column::Text(texts)) => {
            read_values(source, rows, optional, |value| {
                let Some(value) = value else {
                    texts.push(None);
                    return Ok(());
                };
                if !texts.repeats(value.data()) {
                    let row = texts.rows.len();
                    let trouble = |problem| Trouble::InRow { row, problem };
                    let text = value.as_utf8().map_err(|_| trouble("is not UTF-8 text"))?;
                    if text.len() > LONGEST {
                        return Err(trouble(TOO_LONG));
                    }
                    texts.push(Some(text));
                }
                let left = text_left.checked_sub(value.len());
                *text_left = left.ok_or(Trouble::TooMuchText)?;
                Ok(())
            })
        }
        (ColumnReader::Int64ColumnReader(source), Column::Int64(values)) => {
            read_numbers(source, rows, optional, values, |v| v)
        }
        (ColumnReader::Int64ColumnReader(source), Column::UInt64(values)) => {
            read_numbers(source, rows, optional, values, i64::cast_unsigned)
        }
        (ColumnReader::Int32ColumnReader(source), Column::UInt32(values)) => {
            read_numbers(source, rows, optional, values, i32::cast_unsigned)
        }
        (ColumnReader::DoubleColumnReader(source), Column::Float(values)) => {
            read_numbers(source, rows, optional, values, |v| v)
        }
        (ColumnReader::BoolColumnReader(source), Column::Bool(values)) => {
            read_numbers(source, rows, optional, values, |v| v)
        }
        _ => Err(other_kind().into()),
    }
}

fn read_numbers<T: DataType<T: Copy>, V>(
    source: ColumnReaderImpl<T>,
    rows: usize,
    optional: bool,
    out: &mut Vec<Option<V>>,
    convert: impl Fn(T::T) -> V,
) -> std::result::Result<(), Trouble> {
    read_values(source, rows, optional, |value| {
        out.push(value.copied().map(&convert));
        Ok(())
    })
}

/// Hands every value of a column to `push`, or `None` where it is missing.
fn read_values<T: DataType>(
    mut source: ColumnReaderImpl<T>,
    rows: usize,
    optional: bool,
    mut push: impl FnMut(Option<&T::T>) -> std::result::Result<(), Trouble>,
) -> std::result::Result<(), Trouble> {
    let (mut values, mut levels) = (Vec::new(), Vec::new());
    let mut left = rows;
    while left > 0 {
        values.clear();
        levels.clear();
        let wanted = left.min(BATCH);
        let (found, _, _) =
            source.read_records(wanted, optional.then_some(&mut levels), None, &mut values)?;
        if found == 0 {
            return Err(rows_are_missing(left).into());
        }
        left -= found;
        if optional {
            let mut values = values.iter();
            for level in &levels {
                push(if *level > 0 { values.next() } else { None })?;
            }
        } else {
            values.iter().try_for_each(|value| push(Some(value)))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use parquet::column::writer::ColumnWriter;
    use parquet::file::writer::SerializedFileWriter;
    use parquet::schema::parser::parse_message_type;

    use super::{Column, ColumnSpec, Kind, Limits, Table, BATCH, LONGEST, ROW_GROUP};

    const MOST: Limits = Limits {
        rows: 10_000_000,
        text_mib: 1,
    };

    fn column(name: &'static str, kind: Kind, column: Column) -> (ColumnSpec, Column) {
        (ColumnSpec { name, kind }, column)
    }

    fn texts(texts: [Option<&str>; 3]) -> Column {
        Column::Text(texts.into_iter().collect())
    }

    fn table() -> Table {
        let columns = vec![
            column("trial_id", Kind::Text, texts([Some("a"), None, Some("")])),
            column(
                "whole",
                Kind::Int64,
                Column::Int64(vec![Some(i64::MIN), None, Some(1)]),
            ),
            column(
                "large",
                Kind::UInt64,
                Column::UInt64(vec![Some(u64::MAX), Some(0), None]),
            ),
            column(
                "small",
                Kind::UInt32,
                Column::UInt32(vec![None, Some(u32::MAX), Some(7)]),
            ),
            column(
                "number",
                Kind::Float,
                Column::Float(vec![Some(-0.5), None, Some(1e300)]),
            ),
            column(
                "flag",
                Kind::Bool,
                Column::Bool(vec![Some(true), Some(false), None]),
            ),
        ];
        Table::new(3, columns)
    }

    fn specs(table: &Table) -> Vec<ColumnSpec> {
        table.columns.iter().map(|(spec, _)| *spec).collect()
    }

    fn read(bytes: Vec<u8>, specs: &[ColumnSpec]) -> Result<Table, String> {
        Table::from_parquet("t.parquet", bytes, specs, None, MOST).map_err(|e| e.to_string())
    }

    #[test]
    fn every_kind_of_value_comes_back() {
        let table = table();
        let bytes = table.to_parquet("t.parquet").unwrap();
        assert_eq!(read(bytes.clone(), &specs(&table)).unwrap(), table);

        let some = Table::from_parquet("t.parquet", bytes, &specs(&table), Some(&["flag"]), MOST);
        let some = some.unwrap();
        for name in ["trial_id", "flag"] {
            assert_eq!(some.column(name), table.column(name));
        }
        assert_eq!(some.column("whole"), Some(&Column::Int64(vec![None; 3])));
        assert_eq!(some.column("small"), Some(&Column::UInt32(vec![None; 3])));
    }

    #[test]
    fn a_table_can_be_longer_than_one_group_of_rows() {
        let rows = ROW_GROUP + BATCH + 1;
        let trials = (0..rows).map(|row| (row % 7 != 0).then(|| ["a", "b", "c"][row / 3 % 3]));
        let numbers = (0..rows as u64).map(|row| (row % 5 != 0).then_some(row * row));
        let columns = vec![
            column("trial_id", Kind::Text, Column::Text(trials.collect())),
            column("large", Kind::UInt64, Column::UInt64(numbers.collect())),
        ];
        let table = Table::new(rows, columns);
        let bytes = table.to_parquet("t.parquet").unwrap();
        assert!(read(bytes, &specs(&table)).unwrap() == table);
    }

    #[test]
    fn a_table_without_rows_keeps_its_columns() {
        let specs = specs(&table());
        let columns = specs.iter().map(|s| (*s, Column::empty(s.kind)));
        let table = Table::new(0, columns.collect());
        let bytes = table.to_parquet("t.parquet").unwrap();
        assert_eq!(read(bytes, &specs).unwrap(), table);
    }

    /// The names of three trials, as another program could store them.
    fn trials(kind: &str, definitions: Option<&[i16]>, repetitions: Option<&[i16]>) -> Vec<u8> {
        let schema = format!("message schema {{ {kind} binary trial_id (UTF8); }}");
        let schema = Arc::new(parse_message_type(&schema).unwrap());
        let mut file = SerializedFileWriter::new(Vec::new(), schema, Arc::default()).unwrap();
        let mut group = file.next_row_group().unwrap();
        let mut column = group.next_column().unwrap().unwrap();
        let ColumnWriter::ByteArrayColumnWriter(out) = column.untyped() else {
            panic!("text is stored as bytes");
        };
        let names = ["a", "b", "c"].map(Into::into);
        out.write_batch(&names, definitions, repetitions).unwrap();
        column.close().unwrap();
        group.close().unwrap();
        file.into_inner().unwrap()
    }

    #[test]
    fn a_column_whose_values_cannot_be_missing_is_read_and_one_of_lists_is_not() {
        let spec = ColumnSpec {
            name: "trial_id",
            kind: Kind::Text,
        };
        let found = read(trials("required", None, None), &[spec]).unwrap();
        let expected = texts([Some("a"), Some("b"), Some("c")]);
        assert_eq!(found.column("trial_id"), Some(&expected));
        let lists = trials("repeated", Some(&[1, 1, 1]), Some(&[0, 0, 0]));
        assert_eq!(
            read(lists, &[spec]).unwrap_err(),
            "t.parquet cannot be read: column 'trial_id' does not hold Text"
        );
    }

    #[test]
    fn the_first_text_that_is_too_long_is_found() {
        let found = |sizes: [usize; 3]| {
            let rows = sizes.map(|size| Some("x".repeat(size)));
            let column = column(
                "trial_id",
                Kind::Text,
                Column::Text(rows.into_iter().collect()),
            );
            Table::new(3, vec![column]).long_text()
        };
        assert_eq!(found([1, LONGEST, 0]), None);
        assert_eq!(
            found([LONGEST, LONGEST + 1, LONGEST + 2]),
            Some((1, "trial_id"))
        );
    }

    #[test]
    fn the_texts_of_all_rows_together_have_a_limit() {
        const KIB_64: usize = 1 << 16;
        // Two columns share the 1 MiB, and a text counts for each row that has it.
        let table = |trials: usize, last: usize| {
            let long = "x".repeat(KIB_64);
            let trials = (0..16).map(|row| (row < trials).then_some(long.as_str()));
            let other = (0..16).map(|row| (row == 3).then_some(&long[..last]));
            let columns = vec![
                column("trial_id", Kind::Text, Column::Text(trials.collect())),
                column("other", Kind::Text, Column::Text(other.collect())),
            ];
            Table::new(16, columns)
        };
        let too_much = "the texts of all its rows have more than 1 MiB, the most that Halbrand \
                        reads";
        for (trials, last) in [(16, 0), (15, KIB_64), (15, KIB_64 - 1)] {
            let table = table(trials, last);
            assert_eq!(table.exceeds(MOST), None);
            let bytes = table.to_parquet("t.parquet").unwrap();
            assert!(read(bytes, &specs(&table)).unwrap() == table);
        }
        let table = table(16, 1);
        assert_eq!(table.exceeds(MOST).as_deref(), Some(too_much));
        let bytes = table.to_parquet("t.parquet").unwrap();
        let error = read(bytes.clone(), &specs(&table)).unwrap_err();
        assert_eq!(error, format!("t.parquet cannot be read: {too_much}"));
        // A column that nobody asked for does not count.
        Table::from_parquet("t.parquet", bytes, &specs(&table), Some(&[]), MOST).unwrap();
    }

    #[test]
    fn files_with_other_columns() {
        let table = table();
        let bytes = table.to_parquet("t.parquet").unwrap();
        let mut newer = specs(&table);
        newer.push(ColumnSpec {
            name: "later",
            kind: Kind::Float,
        });
        let filled = read(bytes.clone(), &newer).unwrap();
        assert_eq!(filled.column("later"), Some(&Column::Float(vec![None; 3])));
        assert_eq!(filled.column("large"), table.column("large"));

        let older = &specs(&table)[..5];
        let error = read(bytes.clone(), older).unwrap_err();
        assert!(error.contains("does not know its column 'flag'"), "{error}");
        let some = Table::from_parquet("t.parquet", bytes.clone(), older, Some(&["large"]), MOST);
        assert_eq!(some.unwrap().column("large"), table.column("large"));

        let mut other = specs(&table);
        other[2].kind = Kind::Text;
        let error = read(bytes, &other).unwrap_err();
        assert!(
            error.contains("column 'large' does not hold Text"),
            "{error}"
        );

        let without = Table::new(3, table.columns[1..].to_vec());
        let bytes = without.to_parquet("t.parquet").unwrap();
        let error = read(bytes, &specs(&table)).unwrap_err();
        assert!(error.contains("it has no column 'trial_id'"), "{error}");

        let error = read(b"not a table".to_vec(), &specs(&table)).unwrap_err();
        assert!(error.starts_with("t.parquet"), "{error}");
    }
}
