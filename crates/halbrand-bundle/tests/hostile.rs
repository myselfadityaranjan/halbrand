//! Studies that someone made to do harm, or that a program damaged and gave a new checksum.

mod common;

use std::fs;
use std::sync::Arc;

use common::{empty_study, full_study, label, observation, record_checksum, small_study};
use halbrand_anor::{
    AssignmentRecord, ContextRecord, LabelRecord, ObservationRecord, OutcomeRecord, CONTEXT_COLUMNS,
};
use halbrand_bundle::for_tests::table_file;
use halbrand_bundle::{columns_of, Bundle, BundleError, Column, ColumnSpec, Kind, Record, Trust};
use halbrand_westfold::TrialSplitRow;
use parquet::basic::{Compression, Encoding};
use parquet::data_type::{ByteArray, ByteArrayType};
use parquet::file::properties::{EnabledStatistics, WriterProperties};
use parquet::file::writer::SerializedFileWriter;
use parquet::schema::parser::parse_message_type;

const HOSTILE: &str = "SECRET\u{1b}[2J";

/// Stores a file by hand, together with its checksum.
fn put(bundle: &Bundle, name: &str, bytes: &[u8]) {
    fs::write(bundle.root().join(name), bytes).unwrap();
    record_checksum(bundle, name, bytes);
}

fn columns<R: Record>(bundle: &Bundle) -> (usize, Vec<(ColumnSpec, Column)>) {
    let table = bundle.table::<R>().unwrap();
    let values = table.columns().map(|(_, column)| column.clone());
    (
        table.len(),
        columns_of::<R>().into_iter().zip(values).collect(),
    )
}

/// Puts a value into the last row of a table.
fn put_value<R: Record>(bundle: &Bundle, name: &str, value: Column) {
    let (rows, mut columns) = columns::<R>(bundle);
    let (_, column) = columns
        .iter_mut()
        .find(|(spec, _)| spec.name == name)
        .unwrap();
    match (column, value) {
        (Column::Text(old), Column::Text(new)) => {
            let kept = old.iter().take(rows - 1);
            *old = kept.chain(new.iter()).collect();
        }
        (Column::Int64(old), Column::Int64(new)) => old[rows - 1] = new[0],
        (Column::Float(old), Column::Float(new)) => old[rows - 1] = new[0],
        (Column::UInt32(old), Column::UInt32(new)) => old[rows - 1] = new[0],
        (Column::UInt64(old), Column::UInt64(new)) => old[rows - 1] = new[0],
        (column, value) => panic!("{column:?} does not fit {value:?}"),
    }
    put(bundle, R::FILE, &table_file(rows, columns).unwrap());
}

fn text(text: &str) -> Column {
    Column::Text([Some(text)].into_iter().collect())
}

/// Every step reads the tables together, and the events of each trial when it needs them.
fn refused(bundle: &Bundle) -> String {
    let read = || {
        let tables = bundle.tables()?;
        for trial in tables.observations.trials() {
            tables.observations.of_trial(trial)?;
        }
        Ok::<_, BundleError>(())
    };
    let error = read().unwrap_err().to_string();
    assert!(!repeats_a_value(&error), "{error:?}");
    error
}

/// A number that no error can have for another reason.
const PRIVATE: i64 = 70_314_159;

fn repeats_a_value(error: &str) -> bool {
    let digits: String = error.chars().filter(char::is_ascii_digit).collect();
    error.contains("SECRET") || error.contains('\u{1b}') || digits.contains("70314159")
}

#[test]
fn an_error_names_the_file_the_row_and_the_field_and_not_the_value() {
    let long = "x".repeat(257);
    let one_line = "must be one line of at most 256 characters";
    let not_named = |name: &str, longest: usize| {
        format!("{name} must be 1 to {longest} ASCII letters, digits, '-', '_', '/' or '.'")
    };
    type Put = fn(&Bundle, &str, Column);
    let cases: [(Put, &str, &str, Column, String); 24] = [
        (
            put_value::<ObservationRecord>,
            "observations",
            "occurred_ms",
            Column::Int64(vec![Some(-PRIVATE)]),
            "occurred_ms cannot be negative".into(),
        ),
        (
            put_value::<ObservationRecord>,
            "observations",
            "occurred_ms",
            Column::Int64(vec![Some(PRIVATE)]),
            "available_ms cannot be before occurred_ms".into(),
        ),
        (
            put_value::<ObservationRecord>,
            "observations",
            "dx",
            Column::Float(vec![Some(PRIVATE as f64 * 1e300)]),
            "dx must be from -9007199254740991 to 9007199254740991".into(),
        ),
        (
            put_value::<AssignmentRecord>,
            "assignments",
            "reason",
            text(HOSTILE),
            format!("reason {one_line}"),
        ),
        (
            put_value::<AssignmentRecord>,
            "assignments",
            "source_revision",
            text(&long),
            format!("source_revision {one_line}"),
        ),
        (
            put_value::<AssignmentRecord>,
            "assignments",
            "participant_id",
            text(HOSTILE),
            not_named("participant_id", 64),
        ),
        (
            put_value::<AssignmentRecord>,
            "assignments",
            "block_id",
            text(""),
            not_named("block_id", 64),
        ),
        (
            put_value::<AssignmentRecord>,
            "assignments",
            "terminal_status",
            text(HOSTILE),
            "terminal_status must be one of ".into(),
        ),
        (
            put_value::<AssignmentRecord>,
            "assignments",
            "started_ms",
            Column::Int64(vec![Some(-1)]),
            "started_ms cannot be negative".into(),
        ),
        (
            put_value::<AssignmentRecord>,
            "assignments",
            "dropped_events",
            Column::Int64(vec![Some(-1)]),
            "dropped_events cannot be negative".into(),
        ),
        (
            put_value::<ContextRecord>,
            "context",
            "runner",
            text(HOSTILE),
            format!("runner {one_line}"),
        ),
        (
            put_value::<ContextRecord>,
            "context",
            "runner",
            text(""),
            "runner cannot be empty".into(),
        ),
        (
            put_value::<ContextRecord>,
            "context",
            "factors_json",
            text(HOSTILE),
            "factors_json must hold fields by their name".into(),
        ),
        (
            put_value::<ContextRecord>,
            "context",
            "factors_json",
            text("{\"a\": [\"SECRET\"]}"),
            "a must be a short text, number or true/false".into(),
        ),
        (
            put_value::<ContextRecord>,
            "context",
            "factors_json",
            text("{\"SECRET\\n\": 1}"),
            format!("the name of a field {one_line}"),
        ),
        (
            put_value::<LabelRecord>,
            "labels",
            "source",
            text(HOSTILE),
            "source must be one of ".into(),
        ),
        (
            put_value::<LabelRecord>,
            "labels",
            "target",
            text(HOSTILE),
            format!("target {one_line}"),
        ),
        (
            put_value::<LabelRecord>,
            "labels",
            "confidence",
            Column::Float(vec![Some(f64::NAN)]),
            "confidence must be a finite number".into(),
        ),
        (
            put_value::<LabelRecord>,
            "labels",
            "interval_start_ms",
            Column::Int64(vec![Some(-1)]),
            "interval_start_ms cannot be negative".into(),
        ),
        (
            put_value::<ObservationRecord>,
            "observations",
            "clock_domain",
            text(HOSTILE),
            "clock_domain must be one of ".into(),
        ),
        (
            put_value::<ObservationRecord>,
            "observations",
            "event_kind",
            text(HOSTILE),
            not_named("event_kind", 48),
        ),
        (
            put_value::<ObservationRecord>,
            "observations",
            "quality_flags_json",
            text(HOSTILE),
            "quality_flags_json must be a list of names".into(),
        ),
        (
            put_value::<ObservationRecord>,
            "observations",
            "quality_flags_json",
            text("[\"SECRET\"]"),
            "quality_flags must be a list of ".into(),
        ),
        (
            put_value::<ObservationRecord>,
            "observations",
            "revision",
            Column::UInt32(vec![Some(0)]),
            "revision must be at least 1".into(),
        ),
    ];
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let whole = common::files(bundle.root());
    for (put_value, file, field, value, problem) in cases {
        common::lay_out(bundle.root(), &whole);
        put_value(&bundle, field, value);
        let row = if file == "observations" { 3 } else { 2 };
        let expected = format!("{file}.parquet, row {row}: {problem}");
        let error = refused(&bundle);
        assert!(error.starts_with(&expected), "{error}\n{expected}");
        assert!(error.ends_with(" (trial 't2')"), "{error}");
    }
}

/// Whatever is in a field, no error of any step repeats it.
#[test]
fn no_error_repeats_the_value_of_any_field() {
    fn check<R: Record>(bundle: &Bundle) {
        let whole = common::files(bundle.root());
        let number = PRIVATE as f64;
        for spec in columns_of::<R>() {
            let values = match spec.kind {
                Kind::Text => vec![
                    text(HOSTILE),
                    text(&"SECRET".repeat(100)),
                    text("[\"SECRET\"]"),
                    text("{\"a\": [70314159]}"),
                    text("{\"a\": \"SECRET\\n\"}"),
                ],
                Kind::Int64 => [-PRIVATE, PRIVATE, i64::MIN]
                    .map(|n| Column::Int64(vec![Some(n)]))
                    .to_vec(),
                Kind::Float => [number, -number, number * 1e300, number * 1e9]
                    .map(|n| Column::Float(vec![Some(n)]))
                    .to_vec(),
                Kind::UInt32 => vec![Column::UInt32(vec![Some(70_314_159)])],
                Kind::UInt64 => vec![Column::UInt64(vec![Some(70_314_159)])],
                Kind::Bool => Vec::new(),
            };
            for value in values {
                put_value::<R>(bundle, spec.name, value);
                let read = bundle.tables().and_then(|tables| {
                    let mut trials = tables.observations.trials();
                    trials.try_for_each(|t| tables.observations.of_trial(t).map(|_| ()))
                });
                let errors = [
                    read.err(),
                    bundle.check_trials().err(),
                    bundle.records::<R>().err(),
                ];
                for error in errors.into_iter().flatten() {
                    let error = error.to_string();
                    assert!(!repeats_a_value(&error), "{}: {error:?}", spec.name);
                    assert!(error.contains(R::FILE), "{}: {error}", spec.name);
                }
                common::lay_out(bundle.root(), &whole);
            }
        }
    }
    let (_folder, bundle) = empty_study();
    full_study(&bundle);
    check::<AssignmentRecord>(&bundle);
    check::<ContextRecord>(&bundle);
    check::<LabelRecord>(&bundle);
    check::<ObservationRecord>(&bundle);
    check::<TrialSplitRow>(&bundle);
    check::<OutcomeRecord>(&bundle);
}

/// Other tables are compared with the assignments, so nothing in them can be trusted before.
#[test]
fn a_study_with_odd_assignments_is_refused_by_every_step() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let both = || {
        let read = refused(&bundle);
        assert_eq!(bundle.check_trials().unwrap_err().to_string(), read);
        read
    };
    let whole = common::files(bundle.root());
    let id = "trial_id must be 1 to 64 ASCII letters, digits, '-', '_', '/' or '.'";
    let odd = format!("assignments.parquet, row 2: {id}");
    put_value::<AssignmentRecord>(&bundle, "trial_id", text(HOSTILE));
    assert_eq!(both(), odd);
    // Both tables name this trial, so nothing else would stop an error from doing so.
    let labels = [label("t1", "A"), label("t2", "A")];
    bundle.write_labels(&labels, Trust::default()).unwrap();
    put_value::<LabelRecord>(&bundle, "trial_id", text(HOSTILE));
    assert_eq!(both(), odd);

    common::lay_out(bundle.root(), &whole);
    put_value::<AssignmentRecord>(&bundle, "trial_id", text("t1"));
    assert_eq!(
        both(),
        "assignments.parquet: duplicate trial_id 't1': there must be one row for each trial"
    );
    // It belongs to either person, so either can withdraw it.
    for person in ["person-1", "person-2"] {
        let withdrawn = bundle.revoke(person, "asked").unwrap().impact;
        assert!(withdrawn.tainted_artifacts.contains(&"model/m".to_owned()));
        common::lay_out(bundle.root(), &whole);
        put_value::<AssignmentRecord>(&bundle, "trial_id", text("t1"));
    }
}

/// Every step goes by the trials, so it would pass over such a row without a word.
#[test]
fn a_row_that_names_no_trial_is_an_error_in_every_table() {
    fn check<R: Record>(bundle: &Bundle) {
        let whole = common::files(bundle.root());
        let none = Column::Text([None::<&str>].into_iter().collect());
        put_value::<R>(bundle, "trial_id", none);
        let row = bundle.table::<R>().unwrap().len();
        let expected = format!("{}, row {row}: trial_id is missing", R::FILE);
        assert_eq!(refused(bundle), expected);
        assert_eq!(bundle.check_trials().unwrap_err().to_string(), expected);
        // Nobody can say whether the row belongs to someone who withdrew.
        let withdrawn = bundle.revoke("t1", "asked").unwrap();
        assert_eq!(withdrawn.not_searched, [R::FILE]);
        assert!(bundle.read_model("m").is_err(), "{}", R::FILE);
        assert_eq!(bundle.delete_withdrawn().unwrap_err().to_string(), expected);
        common::lay_out(bundle.root(), &whole);
    }
    let (_folder, bundle) = empty_study();
    full_study(&bundle);
    check::<AssignmentRecord>(&bundle);
    check::<ContextRecord>(&bundle);
    check::<LabelRecord>(&bundle);
    check::<ObservationRecord>(&bundle);
    check::<TrialSplitRow>(&bundle);
    check::<OutcomeRecord>(&bundle);
}

#[test]
fn a_record_that_lacks_a_field_is_an_error() {
    fn check<R: Record>(bundle: &Bundle, fields: &[&str]) {
        let whole = common::files(bundle.root());
        for field in fields {
            let kind = columns_of::<R>().into_iter().find(|c| c.name == *field);
            let none = match kind.unwrap().kind {
                Kind::Text => Column::Text([None::<&str>].into_iter().collect()),
                Kind::Int64 => Column::Int64(vec![None]),
                Kind::UInt64 => Column::UInt64(vec![None]),
                kind => panic!("{kind:?}"),
            };
            put_value::<R>(bundle, field, none);
            let row = bundle.table::<R>().unwrap().len();
            let expected = format!("{}, row {row}: {field} is missing", R::FILE);
            let error = refused(bundle);
            assert!(error.starts_with(&expected), "{error}\n{expected}");
            common::lay_out(bundle.root(), &whole);
        }
    }
    let (_folder, bundle) = empty_study();
    full_study(&bundle);
    check::<AssignmentRecord>(&bundle, &["block_id", "planned_role"]);
    check::<ContextRecord>(&bundle, &["task_lineage", "runner"]);
    check::<LabelRecord>(&bundle, &["target"]);
    let of_events = [
        "seq",
        "event_kind",
        "occurred_ms",
        "available_ms",
        "clock_domain",
    ];
    check::<ObservationRecord>(&bundle, &of_events);
    check::<TrialSplitRow>(&bundle, &["group_id", "role"]);
}

/// It could replace the runner, and with it the answer of the harness check.
#[test]
fn a_field_that_a_study_adds_cannot_have_the_name_of_a_column() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let whole = common::files(bundle.root());
    let columns = columns_of::<ContextRecord>();
    let columns: Vec<_> = columns.iter().map(|spec| spec.name).collect();
    assert_eq!(columns, CONTEXT_COLUMNS);
    for name in columns {
        let problem = format!(
            "{name} is a column already, so a field of your own needs another name (trial 't2')"
        );
        for value in ["\"SECRET\"", "null"] {
            let own = format!("{{\"a\": 1, \"{name}\": {value}}}");
            put_value::<ContextRecord>(&bundle, "factors_json", text(&own));
            let expected = format!("context.parquet, row 2: {problem}");
            assert_eq!(refused(&bundle), expected);
            let error = bundle.records::<ContextRecord>().unwrap_err().to_string();
            assert_eq!(error, expected);
            common::lay_out(bundle.root(), &whole);
        }
        let mut record = common::context("t2");
        record.factors.insert(name.to_owned(), None);
        let error = bundle.write_context(&[record]).unwrap_err().to_string();
        assert_eq!(error, format!("context record 1: {problem}"));
    }
}

/// Someone who has such a row can read the table, correct it and write it again.
#[test]
fn a_row_that_no_step_accepts_can_be_corrected() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    put_value::<AssignmentRecord>(&bundle, "reason", text("two\nlines"));
    refused(&bundle);
    let mut rows = bundle.records::<AssignmentRecord>().unwrap();
    assert_eq!(rows[1].reason.as_deref(), Some("two\nlines"));
    rows[1].reason = None;
    bundle.write_assignments(&rows).unwrap();
    bundle.tables().unwrap();
}

/// An earlier version stored names of actions with a slash.
#[test]
fn an_event_whose_name_has_a_slash_can_still_be_read() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    put_value::<ObservationRecord>(&bundle, "event_kind", text("read/file"));
    let events = bundle.tables().unwrap().observations;
    assert_eq!(events.of_trial("t2").unwrap()[0].event_kind, "read/file");
}

#[test]
fn texts_and_tables_that_would_fill_the_memory_are_refused() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let whole = common::files(bundle.root());

    put_value::<LabelRecord>(&bundle, "target", text(&"x".repeat(65_537)));
    let too_long = "labels.parquet, row 2: target is longer than 65536 bytes, the most that \
                    Halbrand reads";
    assert_eq!(refused(&bundle), too_long);
    assert_eq!(
        bundle.records::<LabelRecord>().unwrap_err().to_string(),
        too_long
    );
    common::lay_out(bundle.root(), &whole);
    put_value::<LabelRecord>(&bundle, "target", text(&"x".repeat(65_536)));
    assert_eq!(
        bundle.records::<LabelRecord>().unwrap()[1].target.len(),
        65_536
    );
    common::lay_out(bundle.root(), &whole);

    // A few bytes for each million rows.
    let many = |rows: usize| {
        let of = |spec: ColumnSpec| match spec.kind {
            Kind::Text => (
                spec,
                Column::Text(vec![Some("t1"); rows].into_iter().collect()),
            ),
            _ => panic!("{spec:?}"),
        };
        let columns = columns_of::<LabelRecord>();
        let trials = columns.into_iter().filter(|spec| spec.name == "trial_id");
        table_file(rows, trials.map(of).collect()).unwrap()
    };
    let bytes = many(1_000_001);
    assert!(bytes.len() < 10_000, "{}", bytes.len());
    put(&bundle, "labels.parquet", &bytes);
    assert_eq!(
        refused(&bundle),
        "labels.parquet cannot be read: it has more than 1000000 rows, the most that Halbrand reads"
    );
    put(&bundle, "labels.parquet", &many(1_000_000));
    assert_eq!(bundle.table::<LabelRecord>().unwrap().len(), 1_000_000);
    put(&bundle, "observations.parquet", &many(1_000_001));
    assert_eq!(
        bundle.table::<ObservationRecord>().unwrap().len(),
        1_000_001
    );
}

/// Assignments of `trial` in which one column holds more text than Halbrand reads.
fn too_much_text(trial: &str, column: &str) -> Vec<u8> {
    let long = "x".repeat(65_536);
    let columns = columns_of::<AssignmentRecord>().into_iter();
    let columns = columns.filter(|spec| ["trial_id", column].contains(&spec.name));
    let columns = columns.map(|spec| {
        let value = if spec.name == column { &long } else { trial };
        let texts = vec![Some(value); 9_000];
        (spec, Column::Text(texts.into_iter().collect()))
    });
    table_file(9_000, columns.collect()).unwrap()
}

/// Each row can take as much memory as its longest text, however little the file does.
#[test]
fn a_small_file_with_much_text_is_refused() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let bytes = too_much_text("t1", "reason");
    assert!(bytes.len() < 50_000, "{}", bytes.len());
    put(&bundle, "assignments.parquet", &bytes);
    let too_much = "assignments.parquet cannot be read: the texts of all its rows have more than \
                    512 MiB, the most that Halbrand reads";
    assert_eq!(refused(&bundle), too_much);
    // Only the columns that a step needs count.
    let withdrawn = bundle.revoke("t1", "asked").unwrap();
    assert_eq!(withdrawn.not_searched, [] as [&str; 0]);
    assert_eq!(bundle.delete_withdrawn().unwrap().trials, 1);

    // Here each text says how much of the one before it to repeat.
    let bytes = delta_encoded(20_000, &"x".repeat(65_536));
    assert!(bytes.len() < 1_000_000, "{}", bytes.len());
    put(&bundle, "assignments.parquet", &bytes);
    assert_eq!(
        refused(&bundle),
        "assignments.parquet cannot be read: Parquet error: it uses the encoding \
         DELTA_BYTE_ARRAY, which Halbrand never writes"
    );
}

/// The person can have more trials than the ledger knows of.
#[test]
fn a_withdrawal_says_so_if_it_cannot_read_whose_the_trials_are() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.revoke("t2", "asked").unwrap();
    let bytes = too_much_text("t9", "participant_id");
    put(&bundle, "assignments.parquet", &bytes);
    // The ledger knows the person, and the table can still name the trial.
    for id in ["person-1", "t9"] {
        let withdrawn = bundle.revoke(id, "asked").unwrap();
        assert_eq!(withdrawn.not_searched, ["assignments.parquet"], "{id}");
    }
}

/// Each field takes far more memory than the few bytes that it has in the file.
#[test]
fn many_short_fields_that_a_study_adds_are_refused() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let fields = (0..4000).map(|i| (format!("f{i}"), None)).collect();
    let row = ContextRecord {
        factors: fields,
        ..common::context("t1")
    };
    let own = halbrand_bundle::json_line(&row.factors).unwrap();
    let (_, columns) = columns::<ContextRecord>(&bundle);
    let columns = columns.into_iter().map(|(spec, column)| {
        let Column::Text(texts) = column else {
            panic!("{spec:?}")
        };
        let is_own = spec.name == "factors_json";
        let text = if is_own { Some(&*own) } else { texts.get(0) };
        (spec, Column::Text(vec![text; 501].into_iter().collect()))
    });
    let bytes = table_file(501, columns.collect()).unwrap();
    let too_many = "its rows have more than 2000000 fields of your own, the most that Halbrand \
                    reads";
    assert!(bytes.len() < 50_000, "{}", bytes.len());
    put(&bundle, "context.parquet", &bytes);
    let error = bundle.records::<ContextRecord>().unwrap_err().to_string();
    assert_eq!(error, format!("context.parquet cannot be read: {too_many}"));

    let trials = (0..501).map(|i| ContextRecord {
        trial_id: format!("t{i}"),
        ..row.clone()
    });
    let trials: Vec<_> = trials.collect();
    let error = bundle.write_context(&trials).unwrap_err().to_string();
    assert_eq!(
        error,
        format!("context.parquet cannot be stored: {too_many}")
    );
}

/// So does each value of a JSON file, even one that Halbrand does not know.
#[test]
fn a_json_file_with_very_many_values_is_refused() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let whole = common::files(bundle.root());
    let list = |item: &str, count: usize| {
        let items = vec![item; count].join(",");
        format!("\"extra\": [{items}]}}")
    };
    let manifest = String::from_utf8(whole["manifest.json"].clone()).unwrap();
    let manifest = manifest.trim_end().strip_suffix('}').unwrap().to_owned() + ",";
    let read = |extra: String| {
        fs::write(
            bundle.root().join("manifest.json"),
            manifest.clone() + &extra,
        )
        .unwrap();
        bundle.manifest().map(|_| ()).map_err(|e| e.to_string())
    };
    let refused = |what: &str| {
        Err(format!(
            "manifest.json cannot be read: it has more than {what}, the most that Halbrand reads"
        ))
    };
    read(list("0", 999_900)).unwrap();
    assert_eq!(read(list("0", 1_000_001)), refused("1000000 values"));
    read(list("{}", 9_900)).unwrap();
    assert_eq!(read(list("[]", 10_001)), refused("10000 lists and objects"));
    common::lay_out(bundle.root(), &whole);

    let model = |count| format!("{{{}\n", list("[]", count));
    let sources = common::names(&["t1"]);
    let error = bundle.write_model("m", &model(2_000_000), &sources);
    assert_eq!(
        error.unwrap_err().to_string(),
        "model/m.json cannot be stored: it has more than 2000000 lists and objects, the most that \
         Halbrand reads"
    );
    assert_eq!(bundle.read_model("m").unwrap(), "{}\n");
    bundle
        .write_model("m", &model(1_999_998), &sources)
        .unwrap();
    assert_eq!(bundle.read_model("m").unwrap(), model(1_999_998));
}

/// The IDs of some trials, all with the same long start.
fn delta_encoded(rows: usize, start: &str) -> Vec<u8> {
    let schema = parse_message_type("message schema { optional binary trial_id (UTF8); }");
    let properties = WriterProperties::builder()
        .set_dictionary_enabled(false)
        .set_encoding(Encoding::DELTA_BYTE_ARRAY)
        .set_statistics_enabled(EnabledStatistics::None)
        .set_compression(Compression::SNAPPY);
    let schema = Arc::new(schema.unwrap());
    let properties = Arc::new(properties.build());
    let mut writer = SerializedFileWriter::new(Vec::new(), schema, properties).unwrap();
    let mut group = writer.next_row_group().unwrap();
    let mut column = group.next_column().unwrap().unwrap();
    for first in (0..rows).step_by(100) {
        let texts =
            (first..first + 100).map(|row| ByteArray::from(format!("{start}{row}").into_bytes()));
        let texts: Vec<ByteArray> = texts.collect();
        let column = column.typed::<ByteArrayType>();
        column.write_batch(&texts, Some(&[1; 100]), None).unwrap();
    }
    column.close().unwrap();
    group.close().unwrap();
    writer.into_inner().unwrap()
}

/// Otherwise a study could be written that nobody can open.
#[test]
fn a_table_that_nobody_could_read_is_not_stored() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let before = common::files(bundle.root());
    let labels = vec![label("t1", "A"); 1_000_001];
    let labels = labels.into_iter().enumerate();
    let mut labels: Vec<_> = labels
        .map(|(i, label)| LabelRecord {
            segment_id: Some(u32::try_from(i).unwrap()),
            ..label
        })
        .collect();
    let error = bundle.write_labels(&labels, Trust::default()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "labels.parquet cannot be stored: it has more than 1000000 rows, the most that Halbrand \
         reads"
    );
    let mut record = common::context("t1");
    for i in 0..2000 {
        let text = halbrand_anor::Factor::Text("x".repeat(100));
        record.factors.insert(format!("field_{i}"), Some(text));
    }
    let error = bundle
        .write_context(&[common::context("t2"), record])
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "context.parquet cannot be stored: in row 2, factors_json is longer than 65536 bytes, the \
         most that Halbrand reads"
    );
    assert_eq!(common::files(bundle.root()), before);

    labels.pop();
    bundle.write_labels(&labels, Trust::default()).unwrap();
    assert_eq!(bundle.table::<LabelRecord>().unwrap().len(), 1_000_000);
}

/// A damaged text must not turn into a missing one.
#[test]
fn text_that_is_not_utf_8_is_an_error() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let place = bundle.root().join("labels.parquet");
    let mut labels = [label("t1", "A"), label("t2", "SECRET")];
    labels[1].confidence = 0.5;
    bundle.write_labels(&labels, Trust::default()).unwrap();
    let mut bytes = fs::read(&place).unwrap();
    let places: Vec<usize> = (0..bytes.len() - 6)
        .filter(|at| bytes[*at..].starts_with(b"SECRET"))
        .collect();
    assert!(!places.is_empty());
    for at in places {
        bytes[at] = 0xff;
    }
    put(&bundle, "labels.parquet", &bytes);
    let expected = "labels.parquet, row 2: target is not UTF-8 text";
    assert_eq!(refused(&bundle), expected);
}

#[test]
fn an_odd_column_is_not_shown_as_it_is() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let (rows, mut columns) = columns::<LabelRecord>(&bundle);
    columns[1].0.name = "SECRET\u{1b}c";
    put(
        &bundle,
        "labels.parquet",
        &table_file(rows, columns).unwrap(),
    );
    assert_eq!(
        refused(&bundle),
        "labels.parquet cannot be read: this version of Halbrand does not know its column 'a \
         field with an odd name'; use the version that wrote it"
    );
}

/// Reading a pipe or a device could wait for ever.
#[cfg(unix)]
#[test]
fn only_files_are_read() {
    use std::os::unix::fs::symlink;
    for name in [
        "labels.parquet",
        "study.toml",
        "manifest.json",
        "model/m.json",
    ] {
        let (folder, bundle) = empty_study();
        small_study(&bundle);
        let place = bundle.root().join(name);
        let read = || match name {
            "study.toml" => bundle.study().map(|_| ()),
            "manifest.json" => bundle.manifest().map(|_| ()),
            "model/m.json" => bundle.read_model("m").map(|_| ()),
            _ => bundle.tables().map(|_| ()),
        };
        // A file may be somewhere else, for example in a store for large files.
        let elsewhere = folder.path().join("elsewhere");
        fs::rename(&place, &elsewhere).unwrap();
        symlink(&elsewhere, &place).unwrap();
        read().unwrap();
        for special in ["/dev/zero", folder.path().to_str().unwrap()] {
            fs::remove_file(&place).unwrap();
            symlink(special, &place).unwrap();
            let expected = format!("{name} cannot be read: it is not a file");
            assert_eq!(read().unwrap_err().to_string(), expected);
        }
    }
}

#[test]
fn a_file_that_is_too_large_is_not_read() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    for (name, most) in [
        ("labels.parquet", 2048),
        ("model/m.json", 256),
        ("study.toml", 1),
    ] {
        let before = fs::read(bundle.root().join(name)).unwrap();
        let file = fs::File::create(bundle.root().join(name)).unwrap();
        // A file with a hole takes no space on the disk.
        file.set_len((most << 20) + 1).unwrap();
        let error = match name {
            "labels.parquet" => bundle.tables().map(|_| ()),
            "study.toml" => bundle.study().map(|_| ()),
            _ => bundle.read_model("m").map(|_| ()),
        };
        assert_eq!(
            error.unwrap_err().to_string(),
            format!(
                "{name} cannot be read: it is larger than {most} MiB, the most that Halbrand reads"
            )
        );
        fs::write(bundle.root().join(name), before).unwrap();
    }
    // The last size that fits is read, and then it is not the study that was planned.
    let study = fs::read_to_string(bundle.root().join("study.toml")).unwrap();
    let comment = "#".repeat((1 << 20) - study.len());
    fs::write(bundle.root().join("study.toml"), study + &comment).unwrap();
    assert!(matches!(bundle.study(), Err(BundleError::StudyChanged)));
    let long = format!("\"{}\"\n", "x".repeat(256 << 20));
    let error = bundle
        .write_model("m", &long, &common::names(&["t1"]))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "model/m.json cannot be stored: it is larger than 256 MiB, the most that Halbrand reads"
    );
    assert_eq!(bundle.read_model("m").unwrap(), "{}\n");
}

#[test]
fn errors_about_json_files_do_not_repeat_them() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let manifest = bundle.root().join("manifest.json");
    let whole = fs::read_to_string(&manifest).unwrap();
    let problem = |old: &str, new: &str| {
        assert!(whole.contains(old), "{old}");
        fs::write(&manifest, whole.replace(old, new)).unwrap();
        bundle.tables().unwrap_err().to_string()
    };
    let error = problem("\"seed\": ", "\"seed\": \"SECRET\", \"x\": ");
    let wrong = "at seed: this is not what Halbrand stores there";
    assert!(
        error.starts_with("manifest.json cannot be read: line "),
        "{error}"
    );
    assert!(error.ends_with(wrong), "{error}");
    let error = problem("\"labels.parquet\"", "\"SECRET\\u001b[2J/x\"");
    assert_eq!(
        error,
        "labels.parquet is not recorded in manifest.json; write it with Halbrand"
    );
    let error = problem("\"model/m.json\"", "\"../SECRET\"");
    assert!(
        error.ends_with("it lists a file that is not in the folder of the study"),
        "{error}"
    );
    fs::write(&manifest, &whole).unwrap();

    put(
        &bundle,
        "withdrawal_ledger.json",
        b"{\"graph\": \"SECRET\"}",
    );
    let error = bundle.withdrawn_trials().unwrap_err().to_string();
    assert_eq!(
        error,
        "withdrawal_ledger.json cannot be read: line 1, at graph: this is not what Halbrand \
         stores there"
    );
    put(&bundle, "withdrawal_ledger.json", &[b'"', 0xff, b'"']);
    let error = bundle.withdrawn_trials().unwrap_err().to_string();
    assert_eq!(
        error,
        "withdrawal_ledger.json cannot be read: it is not UTF-8 text"
    );
}

#[test]
fn a_nested_study_toml_does_not_end_the_program() {
    let deep = format!("a = {}1{}", "[".repeat(100_000), "]".repeat(100_000));
    let error = halbrand_bundle::parse_study(&deep).unwrap_err().to_string();
    assert_eq!(error, "study.toml, line 1: recursion limit exceeded");
    let (_folder, bundle) = empty_study();
    bundle.write_observations(&[observation("t1", 0)]).unwrap();
    put(
        &bundle,
        "withdrawal_ledger.json",
        format!("{{\"graph\": {}", "[".repeat(100_000)).as_bytes(),
    );
    assert!(bundle.withdrawn_trials().is_err());
}
