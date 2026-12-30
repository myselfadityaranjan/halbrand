//! A table as typed columns, and its Parquet form.

use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use parquet::basic::{Compression, Type as Physical};
use parquet::column::reader::{ColumnReader, ColumnReaderImpl};
use parquet::column::writer::{ColumnWriter, ColumnWriterImpl};
use parquet::data_type::{ByteArray, DataType};
use parquet::errors::{ParquetError, Result as ParquetResult};
use parquet::file::properties::WriterProperties;
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::file::writer::SerializedFileWriter;
use parquet::schema::parser::parse_message_type;

use crate::error::{BundleError, Result};
use crate::record::Value;

/// Rows that are stored together. A reader needs memory for this many at a time.
const ROW_GROUP: usize = 1 << 20;
/// Rows that are converted at a time.
const BATCH: usize = 1 << 13;

/// What a column holds. Every column can have missing values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Int64,
    UInt64,
    UInt32,
    Float,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnSpec {
    pub name: &'static str,
    pub kind: Kind,
}

/// The values of one column, one for each row.
#[derive(Debug, Clone, PartialEq)]
pub enum Column {
    Text(Texts),
    Int64(Vec<Option<i64>>),
    UInt64(Vec<Option<u64>>),
    UInt32(Vec<Option<u32>>),
    Float(Vec<Option<f64>>),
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

    fn keep(&mut self, wanted: &[bool]) {
        fn only<T>(values: &mut Vec<T>, wanted: &[bool]) {
            let mut wanted = wanted.iter();
            values.retain(|_| wanted.next().copied().unwrap_or(false));
        }
        match self {
            Self::Text(texts) => only(&mut texts.rows, wanted),
            Self::Int64(values) => only(values, wanted),
            Self::UInt64(values) => only(values, wanted),
            Self::UInt32(values) => only(values, wanted),
            Self::Float(values) => only(values, wanted),
            Self::Bool(values) => only(values, wanted),
        }
    }
}

const MISSING: u32 = u32::MAX;

/// A column of text that keeps every distinct text once, because most texts repeat.
#[derive(Debug, Clone, Default)]
pub struct Texts {
    distinct: Vec<String>,
    index: HashMap<String, u32>,
    rows: Vec<u32>,
}

impl PartialEq for Texts {
    fn eq(&self, other: &Self) -> bool {
        self.rows.len() == other.rows.len() && self.iter().eq(other.iter())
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
            Some(text) => self.place(text),
        };
        self.rows.push(place);
    }

    fn place(&mut self, text: &str) -> u32 {
        // Rows of one trial follow each other, so the last text is often the next one too.
        if let Some(&last) = self.rows.last() {
            if self.distinct.get(last as usize).is_some_and(|t| t == text) {
                return last;
            }
        }
        if let Some(&place) = self.index.get(text) {
            return place;
        }
        let place = u32::try_from(self.distinct.len()).unwrap_or(MISSING);
        self.distinct.push(text.to_owned());
        self.index.insert(text.to_owned(), place);
        place
    }

    #[must_use]
    pub fn get(&self, row: usize) -> Option<&str> {
        self.distinct.get(self.place_of(row)?).map(String::as_str)
    }

    /// The place of a row's text in [`Texts::distinct`].
    #[must_use]
    pub fn place_of(&self, row: usize) -> Option<usize> {
        let place = *self.rows.get(row)?;
        (place != MISSING).then_some(place as usize)
    }

    /// Every text that occurs, in the order in which it first does. After rows were removed, it can
    /// hold texts that no longer occur.
    #[must_use]
    pub fn distinct(&self) -> &[String] {
        &self.distinct
    }

    pub fn iter(&self) -> impl Iterator<Item = Option<&str>> {
        (0..self.rows.len()).map(|row| self.get(row))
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

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows == 0
    }

    pub fn columns(&self) -> impl Iterator<Item = (&'static str, &Column)> {
        self.columns
            .iter()
            .map(|(spec, column)| (spec.name, column))
    }

    #[must_use]
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns()
            .find_map(|(column, values)| (column == name).then_some(values))
    }

    pub(crate) fn column_mut(&mut self, name: &str) -> Option<&mut Column> {
        self.columns
            .iter_mut()
            .find_map(|(spec, column)| (spec.name == name).then_some(column))
    }

    /// Keeps the rows whose place in `wanted` is true.
    pub(crate) fn keep(&mut self, wanted: &[bool]) {
        for (_, column) in &mut self.columns {
            column.keep(wanted);
        }
        self.rows = wanted.iter().filter(|wanted| **wanted).count();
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
    /// versions stored fewer. `wanted` limits which columns are read; the others stay missing.
    pub(crate) fn from_parquet(
        file: &str,
        bytes: Vec<u8>,
        specs: &[ColumnSpec],
        wanted: Option<&[&str]>,
    ) -> Result<Self> {
        let unreadable = |e: ParquetError| BundleError::unreadable(file, e);
        let reader = SerializedFileReader::new(Bytes::from(bytes)).map_err(unreadable)?;
        let schema = reader.metadata().file_metadata().schema_descr();
        let mut places = Vec::new();
        for found in schema.columns() {
            let name = found.path().string();
            let place = specs.iter().position(|spec| spec.name == name);
            let place = place.ok_or_else(|| {
                let problem = format!(
                    "this version of Halbrand does not know its column '{name}'; use the version \
                     that wrote it"
                );
                BundleError::unreadable(file, problem)
            })?;
            if found.physical_type() != specs[place].kind.physical() || found.max_rep_level() > 0 {
                let problem = format!("column '{name}' does not hold {:?}", specs[place].kind);
                return Err(BundleError::unreadable(file, problem));
            }
            places.push(place);
        }
        let mut table = Self {
            columns: specs.iter().map(|s| (*s, Column::empty(s.kind))).collect(),
            rows: 0,
        };
        for group in 0..reader.num_row_groups() {
            let group = reader.get_row_group(group).map_err(unreadable)?;
            let rows = usize::try_from(group.metadata().num_rows())
                .map_err(|e| BundleError::unreadable(file, e))?;
            for (i, &place) in places.iter().enumerate() {
                let (spec, column) = &mut table.columns[place];
                if wanted.is_some_and(|wanted| !wanted.contains(&spec.name)) {
                    continue;
                }
                let optional = group.metadata().column(i).column_descr().max_def_level() > 0;
                let source = group.get_column_reader(i).map_err(unreadable)?;
                read_column(source, rows, optional, column).map_err(unreadable)?;
            }
            table.rows += rows;
        }
        for (_, column) in &mut table.columns {
            column.fill(table.rows);
        }
        Ok(table)
    }
}

fn other_kind() -> ParquetError {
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
                .map(|text| ByteArray::from(text.as_str()))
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
) -> ParquetResult<()> {
    match (source, column) {
        (ColumnReader::ByteArrayColumnReader(source), Column::Text(texts)) => {
            read_values(source, rows, optional, |value| {
                texts.push(value.map(ByteArray::as_utf8).transpose()?);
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
        _ => Err(other_kind()),
    }
}

fn read_numbers<T: DataType<T: Copy>, V>(
    source: ColumnReaderImpl<T>,
    rows: usize,
    optional: bool,
    out: &mut Vec<Option<V>>,
    convert: impl Fn(T::T) -> V,
) -> ParquetResult<()> {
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
    mut push: impl FnMut(Option<&T::T>) -> ParquetResult<()>,
) -> ParquetResult<()> {
    let (mut values, mut levels) = (Vec::new(), Vec::new());
    let mut left = rows;
    while left > 0 {
        values.clear();
        levels.clear();
        let wanted = left.min(BATCH);
        let (found, _, _) =
            source.read_records(wanted, optional.then_some(&mut levels), None, &mut values)?;
        if found == 0 {
            return Err(ParquetError::EOF(format!("{left} rows are missing")));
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
