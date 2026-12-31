//! Records as they come from outside, with fields that nobody checked yet.

use std::borrow::Cow;

use halbrand_anor::{shown_field, validate_identifier, AnorError, AnorResult};

use crate::error::{BundleError, Result};
use crate::names::Named;
use crate::table::{Column, ColumnSpec, Limits, Table};

/// The value of a field before anyone checked it.
#[derive(Debug, Clone, PartialEq)]
pub enum Value<'a> {
    /// Not given, which is the same as leaving the field out.
    Missing,
    /// True or false.
    Flag(bool),
    /// A whole number.
    Whole(i128),
    /// Any other number.
    Number(f64),
    /// One text.
    Text(Cow<'a, str>),
    /// A list of texts.
    Texts(Vec<String>),
    /// Something that no field can hold.
    Other,
}

/// The fields of one record, by name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Row<'a> {
    fields: Vec<(Cow<'a, str>, Value<'a>)>,
}

impl<'a> FromIterator<(Cow<'a, str>, Value<'a>)> for Row<'a> {
    fn from_iter<I: IntoIterator<Item = (Cow<'a, str>, Value<'a>)>>(fields: I) -> Self {
        let fields = fields.into_iter().collect();
        Self { fields }
    }
}

/// A problem with a field. It never repeats the value, which could be private.
pub(crate) fn problem(field: &str, problem: impl Into<String>) -> AnorError {
    AnorError::InvalidField {
        field: field.to_owned(),
        problem: problem.into(),
        trial_id: None,
    }
}

impl<'a> Row<'a> {
    pub(crate) fn take(&mut self, name: &str) -> Value<'a> {
        let place = self.fields.iter().position(|(field, _)| field == name);
        place.map_or(Value::Missing, |i| self.fields.swap_remove(i).1)
    }

    /// Adds a field. Every name may occur once.
    pub fn set(&mut self, name: impl Into<Cow<'a, str>>, value: Value<'a>) {
        self.fields.push((name.into(), value));
    }

    /// Gives a field a value if it has none.
    pub fn set_default(&mut self, name: &'static str, value: &'static str) {
        let value = match self.take(name) {
            Value::Missing => Value::Text(value.into()),
            given => given,
        };
        self.set(name, value);
    }

    /// Every field that nobody took yet.
    pub(crate) fn take_rest(&mut self) -> Vec<(Cow<'a, str>, Value<'a>)> {
        std::mem::take(&mut self.fields)
    }

    /// The trial that the record is about, if the name is fit to be shown.
    fn trial(&self) -> Option<String> {
        self.fields.iter().find_map(|(name, value)| match value {
            Value::Text(id) if name == "trial_id" => {
                let fit = validate_identifier("trial_id", id, 64).is_ok();
                fit.then(|| id.clone().into_owned())
            }
            _ => None,
        })
    }

    pub(crate) fn text(&mut self, name: &str) -> AnorResult<Option<String>> {
        match self.take(name) {
            Value::Missing => Ok(None),
            Value::Text(text) => Ok(Some(text.into_owned())),
            _ => Err(problem(name, "must be text")),
        }
    }

    pub(crate) fn whole<T: TryFrom<i128>>(&mut self, name: &str) -> AnorResult<Option<T>> {
        let whole = match self.take(name) {
            Value::Missing => return Ok(None),
            Value::Whole(whole) => whole,
            // Every float below 2^63 that has no fraction converts exactly.
            Value::Number(n) if n.fract() == 0.0 && n.abs() < 2f64.powi(63) => n as i128,
            _ => return Err(problem(name, "must be a whole number")),
        };
        let converted = T::try_from(whole).ok();
        converted.map(Some).ok_or_else(|| {
            let negative = whole < 0;
            problem(
                name,
                if negative {
                    "cannot be negative"
                } else {
                    "is too large"
                },
            )
        })
    }

    pub(crate) fn number(&mut self, name: &str) -> AnorResult<Option<f64>> {
        match self.take(name) {
            Value::Missing => Ok(None),
            Value::Number(number) if number.is_finite() => Ok(Some(number)),
            Value::Whole(whole) if fits_a_float(whole) => Ok(Some(whole as f64)),
            Value::Whole(_) => {
                let advice = "has more digits than a number can keep; round it first";
                Err(problem(name, advice))
            }
            _ => Err(problem(name, "must be a finite number")),
        }
    }

    pub(crate) fn flag(&mut self, name: &str) -> AnorResult<Option<bool>> {
        match self.take(name) {
            Value::Missing => Ok(None),
            Value::Flag(flag) => Ok(Some(flag)),
            _ => Err(problem(name, "must be true or false")),
        }
    }

    pub(crate) fn one_of<T: Named>(&mut self, name: &str) -> AnorResult<Option<T>> {
        let found = match self.take(name) {
            Value::Missing => return Ok(None),
            Value::Text(text) => T::from_name(&text),
            _ => None,
        };
        found.map(Some).ok_or_else(|| {
            let names: Vec<_> = T::ALL.iter().map(|one| one.name()).collect();
            problem(name, format!("must be one of {}", names.join(", ")))
        })
    }

    pub(crate) fn all_of<T: Named>(&mut self, name: &str) -> AnorResult<Vec<T>> {
        let found = match self.take(name) {
            Value::Missing => Some(Vec::new()),
            Value::Texts(texts) => texts.iter().map(|text| T::from_name(text)).collect(),
            _ => None,
        };
        found.ok_or_else(|| {
            let names: Vec<_> = T::ALL.iter().map(|one| one.name()).collect();
            problem(name, format!("must be a list of {}", names.join(", ")))
        })
    }
}

/// Whether a float can hold a whole number without rounding it.
fn fits_a_float(whole: i128) -> bool {
    let size = whole.unsigned_abs();
    size.leading_zeros() + size.trailing_zeros() + f64::MANTISSA_DIGITS >= u128::BITS
}

/// Fails if a field that has no default was left out.
pub(crate) fn required<T>(name: &str, value: AnorResult<Option<T>>) -> AnorResult<T> {
    value?.ok_or_else(|| missing(name))
}

pub(crate) fn missing(name: &str) -> AnorError {
    problem(name, "is missing")
}

/// A kind of record that has a table of its own. All of them are in Halbrand; no other type can have
/// one.
pub trait Record: Sized {
    /// The file that holds the table.
    const FILE: &'static str;
    /// What one of these records is called.
    const NAME: &'static str;

    /// Takes the fields out of a row, and fills in those that have a default.
    #[doc(hidden)]
    fn from_row(row: &mut Row) -> AnorResult<Self>;

    /// The most that a table may hold, because all of it has to fit into the memory.
    #[doc(hidden)]
    const MOST: Limits = Limits {
        rows: 1_000_000,
        text_mib: 512,
    };

    /// Finds the fields that are stored as JSON, and puts what they hold into the row.
    #[doc(hidden)]
    fn unpack(_row: &mut Row) -> AnorResult<()> {
        Ok(())
    }

    /// Checks what the types cannot say.
    #[doc(hidden)]
    fn check(&self) -> AnorResult<()>;

    /// Checks a record of a stored table before a step uses it.
    #[doc(hidden)]
    fn check_stored(&self) -> AnorResult<()> {
        self.check()
    }

    /// How many fields of its own the study gave this record.
    #[doc(hidden)]
    fn own_fields(&self) -> usize {
        0
    }

    /// Checks the records against each other.
    #[doc(hidden)]
    fn check_together(records: &[Self]) -> std::result::Result<(), String>;

    #[doc(hidden)]
    fn columns(records: &[Self]) -> Vec<(ColumnSpec, Column)>;
}

/// The most fields that a study can add to one table. Each takes far more memory than space on the
/// disk, and a small file can have the same ones in every row.
pub(crate) const MOST_OWN_FIELDS: usize = 2_000_000;

/// Counts the fields that a study added, for one table.
pub(crate) struct OwnFields(usize);

impl OwnFields {
    pub(crate) fn none() -> Self {
        Self(0)
    }

    /// Says what is wrong if this record has one too many.
    pub(crate) fn add(&mut self, record: &impl Record) -> std::result::Result<(), String> {
        self.0 += record.own_fields();
        if self.0 > MOST_OWN_FIELDS {
            return Err(format!(
                "its rows have more than {MOST_OWN_FIELDS} fields of your own, the most that \
                 Halbrand reads"
            ));
        }
        Ok(())
    }
}

/// The columns of a table.
#[must_use]
pub fn columns_of<R: Record>() -> Vec<ColumnSpec> {
    let columns = R::columns(&[]);
    columns.into_iter().map(|(spec, _)| spec).collect()
}

/// Turns loose rows into records. The error says which row is wrong, and why.
pub fn records<'a, R: Record>(rows: impl IntoIterator<Item = Row<'a>>) -> Result<Vec<R>> {
    let numbered = rows.into_iter().enumerate();
    numbered.map(|(i, row)| record(i + 1, row)).collect()
}

/// Turns one loose row into a record. `number` is its place among the others, from 1.
pub fn record<R: Record>(number: usize, row: Row) -> Result<R> {
    converted(row, |_| Ok(())).map_err(|problem| BundleError::Record {
        record: R::NAME,
        number,
        problem,
    })
}

fn converted<R: Record>(
    mut row: Row,
    prepare: impl FnOnce(&mut Row) -> AnorResult<()>,
) -> AnorResult<R> {
    let trial = row.trial();
    let converted = prepare(&mut row).and_then(|()| {
        let record = R::from_row(&mut row)?;
        no_unknown_fields::<R>(&row)?;
        Ok(record)
    });
    converted.map_err(|error| match trial {
        Some(trial) => error.in_trial(&trial),
        None => error,
    })
}

fn no_unknown_fields<R: Record>(row: &Row) -> AnorResult<()> {
    if row.fields.is_empty() {
        return Ok(());
    }
    let mut unknown: Vec<&str> = row.fields.iter().map(|(n, _)| shown_field(n)).collect();
    unknown.sort_unstable();
    unknown.dedup();
    let columns = columns_of::<R>();
    let known = columns
        .iter()
        .map(|spec| spec.name.trim_end_matches("_json"));
    let known: Vec<&str> = known.collect();
    Err(problem(
        &unknown.join(", "),
        format!(
            "is not a field of this table, which has {}",
            known.join(", ")
        ),
    ))
}

/// Checks records one by one. The error says which one is wrong.
pub(crate) fn check_each<R: Record>(
    records: &[R],
    check: impl Fn(&R) -> AnorResult<()>,
) -> Result<()> {
    for (i, record) in records.iter().enumerate() {
        check(record).map_err(|problem| BundleError::Record {
            record: R::NAME,
            number: i + 1,
            problem,
        })?;
    }
    Ok(())
}

/// Checks records before they are stored, and lays them out as a table.
pub fn to_table<R: Record>(records: &[R]) -> Result<Table> {
    check_each(records, R::check)?;
    R::check_together(records).map_err(|problem| BundleError::Records {
        file: R::FILE,
        problem,
    })?;
    let mut own_fields = OwnFields::none();
    let is_fit = records.iter().try_for_each(|r| own_fields.add(r));
    is_fit.map_err(|problem| BundleError::TooLarge {
        file: R::FILE.to_owned(),
        problem,
    })?;
    Ok(Table::new(records.len(), R::columns(records)))
}

/// Builds a record from a row of a stored table. `check` looks at it before anyone uses it.
pub(crate) fn from_table<R: Record>(
    table: &Table,
    row: usize,
    check: impl FnOnce(&R) -> AnorResult<()>,
) -> Result<R> {
    let fields = table.columns();
    let fields = fields.map(|(name, column)| (name.into(), column.value(row)));
    let record = converted(fields.collect(), R::unpack).and_then(|record| {
        check(&record)?;
        Ok(record)
    });
    record.map_err(|problem| BundleError::Row {
        file: R::FILE,
        row: row + 1,
        problem,
    })
}

#[cfg(test)]
mod tests {
    use halbrand_anor::{ContextRecord, OutcomeRecord};

    use super::{record, OwnFields, Row, Value, MOST_OWN_FIELDS};

    #[test]
    fn the_fields_that_a_study_adds_count_for_every_row() {
        let own = (0..1000).map(|i| (format!("own {i}").into(), Value::Flag(true)));
        let mut row: Row = own.collect();
        for name in ["trial_id", "task_lineage", "runner"] {
            row.set(name, Value::Text("x".into()));
        }
        let context: ContextRecord = record(1, row).unwrap();
        let mut found = OwnFields::none();
        for _ in 0..MOST_OWN_FIELDS / 1000 {
            found.add(&context).unwrap();
        }
        let fixed: Row = [("trial_id".into(), Value::Text("x".into()))]
            .into_iter()
            .collect();
        let outcome: OutcomeRecord = record(1, fixed).unwrap();
        found.add(&outcome).unwrap();
        assert!(found.add(&context).is_err());
    }
}
