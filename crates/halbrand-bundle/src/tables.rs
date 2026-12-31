//! Which columns each table has, and which values they may hold.

use std::collections::BTreeMap;

use halbrand_anor::{
    shown_field, validate_assignment, validate_context, validate_identifier,
    validate_label_targets, validate_label_trust, validate_new_observation, validate_observation,
    validate_one_row_per_trial, validate_outcome, validate_own_field, validate_text, AnorResult,
    AssignmentRecord, ContextRecord, Factor, InputMode, LabelRecord, LabelSource,
    ObservationRecord, OutcomeRecord, PhysicalUnit, SourceGranularity, TerminalStatus,
    LONGEST_TEXT,
};
use halbrand_westfold::{verify_disjoint_splits, TrialSplitRow};
use serde_json::{Map, Value as Json};

use crate::json;
use crate::names::Named;
use crate::record::{problem, required, Record, Row, Value};
use crate::table::{Column, ColumnSpec, Kind, Limits};

/// The files that hold tables.
pub const TABLE_FILES: [&str; 6] = [
    AssignmentRecord::FILE,
    ContextRecord::FILE,
    LabelRecord::FILE,
    ObservationRecord::FILE,
    OutcomeRecord::FILE,
    TrialSplitRow::FILE,
];

/// Lays records out as columns, one after the other.
struct Columns<'a, R> {
    records: &'a [R],
    columns: Vec<(ColumnSpec, Column)>,
}

impl<'a, R> Columns<'a, R> {
    fn of(records: &'a [R]) -> Self {
        let columns = Vec::new();
        Self { records, columns }
    }

    fn add<C: FromIterator<Option<T>>, T>(
        mut self,
        (name, kind): (&'static str, Kind),
        wrap: impl FnOnce(C) -> Column,
        get: impl FnMut(&'a R) -> Option<T>,
    ) -> Self {
        let values = self.records.iter().map(get).collect();
        self.columns.push((ColumnSpec { name, kind }, wrap(values)));
        self
    }

    fn text<T: AsRef<str>>(self, name: &'static str, get: impl FnMut(&'a R) -> Option<T>) -> Self {
        self.add((name, Kind::Text), Column::Text, get)
    }

    fn int64(self, name: &'static str, get: impl FnMut(&'a R) -> Option<i64>) -> Self {
        self.add((name, Kind::Int64), Column::Int64, get)
    }

    fn uint64(self, name: &'static str, get: impl FnMut(&'a R) -> Option<u64>) -> Self {
        self.add((name, Kind::UInt64), Column::UInt64, get)
    }

    fn uint32(self, name: &'static str, get: impl FnMut(&'a R) -> Option<u32>) -> Self {
        self.add((name, Kind::UInt32), Column::UInt32, get)
    }

    fn float(self, name: &'static str, get: impl FnMut(&'a R) -> Option<f64>) -> Self {
        self.add((name, Kind::Float), Column::Float, get)
    }

    fn bool(self, name: &'static str, get: impl FnMut(&'a R) -> Option<bool>) -> Self {
        self.add((name, Kind::Bool), Column::Bool, get)
    }
}

fn one_row_per_trial<'a>(ids: impl Iterator<Item = &'a String>) -> std::result::Result<(), String> {
    validate_one_row_per_trial(ids.map(String::as_str)).map_err(|e| e.to_string())
}

impl Record for AssignmentRecord {
    const FILE: &'static str = "assignments.parquet";
    const NAME: &'static str = "assignment";

    fn from_row(row: &mut Row) -> AnorResult<Self> {
        Ok(Self {
            trial_id: required("trial_id", row.text("trial_id"))?,
            block_id: required("block_id", row.text("block_id"))?,
            planned_role: required("planned_role", row.one_of("planned_role"))?,
            source_revision: row
                .text("source_revision")?
                .unwrap_or_else(|| "v1".to_owned()),
            started_ms: row.whole("started_ms")?.unwrap_or(0),
            terminal_status: row
                .one_of("terminal_status")?
                .unwrap_or(TerminalStatus::Completed),
            reason: row.text("reason")?,
            participant_id: row.text("participant_id")?,
            dropped_events: row.whole("dropped_events")?.unwrap_or(0),
        })
    }

    fn check(&self) -> AnorResult<()> {
        validate_assignment(self)
    }

    fn check_together(records: &[Self]) -> std::result::Result<(), String> {
        if records.is_empty() {
            return Err("a study needs at least one assignment".to_owned());
        }
        one_row_per_trial(records.iter().map(|r| &r.trial_id))
    }

    fn columns(records: &[Self]) -> Vec<(ColumnSpec, Column)> {
        Columns::of(records)
            .text("trial_id", |r| Some(&r.trial_id))
            .text("block_id", |r| Some(&r.block_id))
            .text("planned_role", |r| Some(r.planned_role.name()))
            .text("source_revision", |r| Some(&r.source_revision))
            .int64("started_ms", |r| Some(r.started_ms))
            .text("terminal_status", |r| Some(r.terminal_status.name()))
            .text("reason", |r| r.reason.as_ref())
            .text("participant_id", |r| r.participant_id.as_ref())
            .int64("dropped_events", |r| i64::try_from(r.dropped_events).ok())
            .columns
    }
}

const FLAGS: &str = "quality_flags_json";

impl Record for ObservationRecord {
    const FILE: &'static str = "observations.parquet";
    const NAME: &'static str = "observation";

    fn from_row(row: &mut Row) -> AnorResult<Self> {
        Ok(Self {
            trial_id: required("trial_id", row.text("trial_id"))?,
            stream_id: row.text("stream_id")?.unwrap_or_else(|| "main".to_owned()),
            seq: required("seq", row.whole("seq"))?,
            event_kind: required("event_kind", row.text("event_kind"))?,
            occurred_ms: required("occurred_ms", row.whole("occurred_ms"))?,
            available_ms: required("available_ms", row.whole("available_ms"))?,
            device_ms: row.whole("device_ms")?,
            clock_domain: required("clock_domain", row.one_of("clock_domain"))?,
            unit: row.one_of("unit")?.unwrap_or(PhysicalUnit::Count),
            value: row.number("value")?,
            dx: row.number("dx")?,
            dy: row.number("dy")?,
            segment_id: row.whole("segment_id")?.unwrap_or(0),
            input_mode: row.one_of("input_mode")?.unwrap_or(InputMode::Programmatic),
            quality_flags: row.all_of("quality_flags")?,
            revision: row.whole("revision")?.unwrap_or(1),
        })
    }

    const MOST: Limits = Limits {
        rows: 10_000_000,
        text_mib: 2048,
    };

    fn unpack(row: &mut Row) -> AnorResult<()> {
        if let Value::Text(flags) = row.take(FLAGS) {
            let flags = if flags == "[]" {
                Vec::new()
            } else {
                // The error of the JSON parser would repeat the text.
                serde_json::from_str(&flags)
                    .map_err(|_| problem(FLAGS, "must be a list of names"))?
            };
            row.set("quality_flags", Value::Texts(flags));
        }
        Ok(())
    }

    fn check(&self) -> AnorResult<()> {
        validate_new_observation(self)
    }

    /// Earlier versions stored names with a slash.
    fn check_stored(&self) -> AnorResult<()> {
        validate_observation(self)
    }

    /// An event may be there twice, because recorders send some again. Replay sorts that out.
    fn check_together(_: &[Self]) -> std::result::Result<(), String> {
        Ok(())
    }

    fn columns(records: &[Self]) -> Vec<(ColumnSpec, Column)> {
        Columns::of(records)
            .text("trial_id", |r| Some(&r.trial_id))
            .text("stream_id", |r| Some(&r.stream_id))
            .uint64("seq", |r| Some(r.seq))
            .text("event_kind", |r| Some(&r.event_kind))
            .int64("occurred_ms", |r| Some(r.occurred_ms))
            .int64("available_ms", |r| Some(r.available_ms))
            .int64("device_ms", |r| r.device_ms)
            .text("clock_domain", |r| Some(r.clock_domain.name()))
            .text("unit", |r| Some(r.unit.name()))
            .float("value", |r| r.value)
            .float("dx", |r| r.dx)
            .float("dy", |r| r.dy)
            .uint32("segment_id", |r| Some(r.segment_id))
            .text("input_mode", |r| Some(r.input_mode.name()))
            .text(FLAGS, |r| json::line(&r.quality_flags).ok())
            .uint32("revision", |r| Some(r.revision))
            .columns
    }
}

const FACTORS: &str = "factors_json";

/// The fields that a study added itself, as they are stored.
fn stored_factors(text: &str) -> Option<Map<String, Json>> {
    serde_json::from_str(text).ok()
}

fn factor(name: &str, value: Value) -> AnorResult<Option<Factor>> {
    Ok(Some(match value {
        Value::Missing => return Ok(None),
        Value::Flag(flag) => Factor::Flag(flag),
        Value::Whole(whole) => Factor::Whole(
            i64::try_from(whole)
                .map_err(|_| problem(shown_field(name), "is too large; store it as text"))?,
        ),
        Value::Number(number) => Factor::Number(number),
        Value::Text(text) => Factor::Text(text.into_owned()),
        Value::Texts(_) | Value::Other => {
            return Err(problem(
                shown_field(name),
                "must be a short text, number or true/false",
            ));
        }
    }))
}

impl Record for ContextRecord {
    const FILE: &'static str = "context.parquet";
    const NAME: &'static str = "context record";

    fn from_row(row: &mut Row) -> AnorResult<Self> {
        let text_or = |row: &mut Row, name, default: &str| {
            Ok(row.text(name)?.unwrap_or_else(|| default.to_owned()))
        };
        let mut record = Self {
            trial_id: required("trial_id", row.text("trial_id"))?,
            task_lineage: required("task_lineage", row.text("task_lineage"))?,
            application_family: text_or(row, "application_family", "default")?,
            runner: required("runner", row.text("runner"))?,
            input_mode: row.one_of("input_mode")?.unwrap_or(InputMode::Programmatic),
            condition: text_or(row, "condition", "default")?,
            platform: text_or(row, "platform", "")?,
            protocol: text_or(row, "protocol", "")?,
            source_granularity: row
                .one_of("source_granularity")?
                .unwrap_or(SourceGranularity::EventStream),
            factors: Default::default(),
        };
        let repeated = row.text(FACTORS)?;
        for (name, value) in row.take_rest() {
            let value = factor(&name, value)?;
            record.factors.insert(name.into_owned(), value);
        }
        // Earlier versions returned this column too, and it says the same as the other fields.
        let repeated = repeated.map(|text| stored_factors(&text).unwrap_or_default());
        let lost = |name: &String| !record.factors.contains_key(name);
        if repeated.is_some_and(|fields| fields.keys().any(lost)) {
            let advice =
                "holds a field that the record lacks; give every field by its own name, or \
                          leave factors_json out to drop it";
            return Err(problem(FACTORS, advice));
        }
        Ok(record)
    }

    fn unpack(row: &mut Row) -> AnorResult<()> {
        if let Value::Text(text) = row.take(FACTORS) {
            let fields = stored_factors(&text)
                .ok_or_else(|| problem(FACTORS, "must hold fields by their name"))?;
            for (name, value) in fields {
                validate_own_field(&name)?;
                let value = match value {
                    Json::Null => Value::Missing,
                    Json::Bool(flag) => Value::Flag(flag),
                    Json::String(text) => Value::Text(text.into()),
                    Json::Number(number) => match (number.as_i64(), number.as_f64()) {
                        (Some(whole), _) => Value::Whole(whole.into()),
                        (None, Some(number)) => Value::Number(number),
                        (None, None) => Value::Other,
                    },
                    Json::Array(_) | Json::Object(_) => Value::Other,
                };
                row.set(name, value);
            }
        }
        Ok(())
    }

    fn check(&self) -> AnorResult<()> {
        validate_context(self)
    }

    fn own_fields(&self) -> usize {
        self.factors.len()
    }

    fn check_together(records: &[Self]) -> std::result::Result<(), String> {
        one_row_per_trial(records.iter().map(|r| &r.trial_id))
    }

    fn columns(records: &[Self]) -> Vec<(ColumnSpec, Column)> {
        Columns::of(records)
            .text("trial_id", |r| Some(&r.trial_id))
            .text("task_lineage", |r| Some(&r.task_lineage))
            .text("application_family", |r| Some(&r.application_family))
            .text("runner", |r| Some(&r.runner))
            .text("input_mode", |r| Some(r.input_mode.name()))
            .text("condition", |r| Some(&r.condition))
            .text("platform", |r| Some(&r.platform))
            .text("protocol", |r| Some(&r.protocol))
            .text("source_granularity", |r| Some(r.source_granularity.name()))
            .text(FACTORS, |r| json::line(&r.factors).ok())
            .columns
    }
}

/// Every field of a context record as text, by name. A field without a value is `None`.
///
/// Numbers and flags look as Python shows them, because stored splits and models hold such texts.
#[must_use]
pub fn context_as_text(record: &ContextRecord) -> BTreeMap<String, Option<String>> {
    let text = |factor: &Factor| match factor {
        Factor::Flag(true) => "True".to_owned(),
        Factor::Flag(false) => "False".to_owned(),
        Factor::Whole(whole) => whole.to_string(),
        Factor::Number(number) => json::float(*number),
        Factor::Text(text) => text.clone(),
    };
    let fixed = [
        ("trial_id", record.trial_id.as_str()),
        ("task_lineage", &record.task_lineage),
        ("application_family", &record.application_family),
        ("runner", &record.runner),
        ("input_mode", record.input_mode.name()),
        ("condition", &record.condition),
        ("platform", &record.platform),
        ("protocol", &record.protocol),
        ("source_granularity", record.source_granularity.name()),
    ];
    let fixed = fixed.map(|(name, value)| (name.to_owned(), Some(value.to_owned())));
    let factors = record.factors.iter();
    let factors = factors.map(|(name, value)| (name.clone(), value.as_ref().map(text)));
    fixed.into_iter().chain(factors).collect()
}

impl Record for LabelRecord {
    const FILE: &'static str = "labels.parquet";
    const NAME: &'static str = "label";

    fn from_row(row: &mut Row) -> AnorResult<Self> {
        Ok(Self {
            trial_id: required("trial_id", row.text("trial_id"))?,
            interval_start_ms: row.whole("interval_start_ms")?.unwrap_or(0),
            interval_end_ms: row.whole("interval_end_ms")?.unwrap_or(0),
            target: required("target", row.text("target"))?,
            source: row.one_of("source")?.unwrap_or(LabelSource::VerifiedLab),
            confidence: row.number("confidence")?.unwrap_or(1.0),
            segment_id: row.whole("segment_id")?,
        })
    }

    /// Whether the study accepts the source of a label is up to the one who writes it.
    fn check(&self) -> AnorResult<()> {
        validate_label_trust(self, true, true)
    }

    fn check_together(records: &[Self]) -> std::result::Result<(), String> {
        validate_label_targets(records).map_err(|e| e.to_string())
    }

    fn columns(records: &[Self]) -> Vec<(ColumnSpec, Column)> {
        Columns::of(records)
            .text("trial_id", |r| Some(&r.trial_id))
            .int64("interval_start_ms", |r| Some(r.interval_start_ms))
            .int64("interval_end_ms", |r| Some(r.interval_end_ms))
            .text("target", |r| Some(&r.target))
            .text("source", |r| Some(r.source.name()))
            .float("confidence", |r| Some(r.confidence))
            .uint32("segment_id", |r| r.segment_id)
            .columns
    }
}

impl Record for TrialSplitRow {
    const FILE: &'static str = "splits.parquet";
    const NAME: &'static str = "split";

    fn from_row(row: &mut Row) -> AnorResult<Self> {
        Ok(Self {
            trial_id: required("trial_id", row.text("trial_id"))?,
            group_id: required("group_id", row.text("group_id"))?,
            role: required("role", row.one_of("role"))?,
            excluded_reason: row.text("excluded_reason")?,
        })
    }

    fn check(&self) -> AnorResult<()> {
        validate_identifier("trial_id", &self.trial_id, 64)?;
        if self.group_id.is_empty() {
            return Err(problem("group_id", "cannot be empty").in_trial(&self.trial_id));
        }
        match &self.excluded_reason {
            Some(why) => validate_text("excluded_reason", why, LONGEST_TEXT, &self.trial_id),
            None => Ok(()),
        }
    }

    fn check_together(records: &[Self]) -> std::result::Result<(), String> {
        verify_disjoint_splits(records).map_err(|e| e.to_string())
    }

    fn columns(records: &[Self]) -> Vec<(ColumnSpec, Column)> {
        Columns::of(records)
            .text("trial_id", |r| Some(&r.trial_id))
            .text("group_id", |r| Some(&r.group_id))
            .text("role", |r| Some(r.role.name()))
            .text("excluded_reason", |r| r.excluded_reason.as_ref())
            .columns
    }
}

impl Record for OutcomeRecord {
    const FILE: &'static str = "outcomes.parquet";
    const NAME: &'static str = "outcome";

    fn from_row(row: &mut Row) -> AnorResult<Self> {
        Ok(Self {
            trial_id: required("trial_id", row.text("trial_id"))?,
            score: row.number("score")?,
            solved: row.flag("solved")?,
            cost_usd: row.number("cost_usd")?,
        })
    }

    fn check(&self) -> AnorResult<()> {
        validate_outcome(self)
    }

    fn check_together(records: &[Self]) -> std::result::Result<(), String> {
        one_row_per_trial(records.iter().map(|r| &r.trial_id))
    }

    fn columns(records: &[Self]) -> Vec<(ColumnSpec, Column)> {
        Columns::of(records)
            .text("trial_id", |r| Some(&r.trial_id))
            .float("score", |r| r.score)
            .bool("solved", |r| r.solved)
            .float("cost_usd", |r| r.cost_usd)
            .columns
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{columns_of, from_table};
    use crate::table::Table;

    /// Puts wrong bytes into every place of a table that pyarrow wrote, and of the same table as
    /// written here. A panic would end the test.
    fn check_damage<R: Record>(written_by_pyarrow: &[u8]) {
        let columns = columns_of::<R>();
        let read = |bytes: Vec<u8>| Table::from_parquet(R::FILE, bytes, &columns, None, R::MOST);
        let table = read(written_by_pyarrow.to_vec()).unwrap();
        let written_here = table.to_parquet(R::FILE).unwrap();
        for good in [written_by_pyarrow, &written_here] {
            let mut refused = 0;
            for at in 0..good.len() {
                let byte = good[at];
                for wrong in [byte.wrapping_add(2), 0, 0xff] {
                    let mut bytes = good.to_vec();
                    bytes[at] = wrong;
                    match read(bytes) {
                        Ok(table) => (0..table.len()).for_each(|row| {
                            let _ = from_table(&table, row, R::check_stored);
                        }),
                        Err(error) => {
                            assert!(error.to_string().starts_with(R::FILE), "{error}");
                            refused += 1;
                        }
                    }
                }
            }
            assert!(refused > good.len(), "{refused}");
        }
    }

    macro_rules! damaged {
        ($($test:ident: $record:ty = $file:literal,)+) => {$(
            #[test]
            fn $test() {
                check_damage::<$record>(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/bundles/written-by-pyarrow/",
                    $file
                )));
            }
        )+};
    }

    // Someone else's study can hold any bytes, with checksums that fit them.
    damaged! {
        damaged_assignments_are_an_error: AssignmentRecord = "assignments.parquet",
        damaged_observations_are_an_error: ObservationRecord = "observations.parquet",
        damaged_context_is_an_error: ContextRecord = "context.parquet",
        damaged_labels_are_an_error: LabelRecord = "labels.parquet",
        damaged_splits_are_an_error: TrialSplitRow = "splits.parquet",
    }
}
