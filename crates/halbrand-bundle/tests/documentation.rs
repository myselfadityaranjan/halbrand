//! `docs/data-contract.md` must list the columns that exist, with the types they have.

use std::collections::BTreeMap;

use halbrand_anor::{
    AssignmentRecord, ClockDomain, ContextRecord, ImportedWith, InputMode, LabelRecord,
    LabelSource, ObservationRecord, OutcomeRecord, PhysicalUnit, PlannedRole, QualityFlag,
    SourceGranularity, TerminalStatus,
};
use halbrand_bundle::{columns_of, Column, Kind, Named, Record, Value, TABLE_FILES};
use halbrand_westfold::{SplitRole, TrialSplitRow};

const PAGE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/data-contract.md"
));

/// The rows of the table under the heading of a file, without the two at its top.
fn documented(file: &str) -> Vec<Vec<&'static str>> {
    let heading = format!("### `{file}`");
    let section = PAGE.lines().skip_while(|line| *line != heading);
    let table = section.skip_while(|line| !line.starts_with('|'));
    let table = table.take_while(|line| line.starts_with('|')).skip(2);
    let cells = |line: &'static str| {
        let line = line.trim_matches('|');
        line.split(" | ").map(str::trim).collect()
    };
    table.map(cells).collect()
}

/// The words in backquotes.
fn names(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

fn all<T: Named>() -> Option<Vec<&'static str>> {
    Some(T::ALL.iter().map(|value| value.name()).collect())
}

fn allowed(column: &str) -> Option<Vec<&'static str>> {
    match column {
        "planned_role" => all::<PlannedRole>(),
        "terminal_status" => all::<TerminalStatus>(),
        "clock_domain" => all::<ClockDomain>(),
        "unit" => all::<PhysicalUnit>(),
        "input_mode" => all::<InputMode>(),
        "quality_flags" => all::<QualityFlag>(),
        "source_granularity" => all::<SourceGranularity>(),
        "source" => all::<LabelSource>(),
        "role" => all::<SplitRole>(),
        _ => None,
    }
}

fn check<R: Record>() {
    let rows = documented(R::FILE);
    // The fields that a study adds itself have no row, because they can have any name.
    let columns: Vec<_> = columns_of::<R>()
        .into_iter()
        .filter(|column| column.name != "factors_json")
        .collect();
    let found: Vec<&str> = rows.iter().flat_map(|row| names(row[0])).collect();
    let expected = columns.iter().map(|c| c.name.trim_end_matches("_json"));
    assert_eq!(found, expected.collect::<Vec<_>>(), "{}", R::FILE);

    for (row, column) in rows.iter().zip(&columns) {
        let [name, kind, _, meaning] = row[..] else {
            panic!("{row:?} has another number of cells");
        };
        let name = names(name)[0];
        assert!(!meaning.is_empty(), "{name}");
        let kinds: &[&str] = match (column.kind, allowed(name)) {
            (_, Some(values)) => {
                assert_eq!(names(kind), values, "{name}");
                &["one of", "list of"]
            }
            (Kind::Text, None) => &["id", "text"],
            (Kind::Int64 | Kind::UInt64 | Kind::UInt32, None) => &["whole number"],
            (Kind::Float, None) => &["number"],
            (Kind::Bool, None) => &["true/false"],
        };
        assert!(kinds.iter().any(|k| kind.starts_with(k)), "{name}: {kind}");
    }
    check_required::<R>(&rows);
}

/// A row with the required fields only is enough, and none of them can be left out. The others then
/// have the value in the third column.
fn check_required<R: Record>(rows: &[Vec<&'static str>]) {
    let required: Vec<&str> = rows
        .iter()
        .filter(|row| row[2] == "required")
        .map(|row| names(row[0])[0])
        .collect();
    let row = |left_out: Option<&str>| {
        let given = required.iter().filter(|name| Some(**name) != left_out);
        let mut row: halbrand_bundle::Row = given
            .map(|name| {
                let value = match allowed(name) {
                    Some(values) => Value::Text(values[0].into()),
                    None if name.ends_with("_ms") || *name == "seq" => Value::Whole(0),
                    None => Value::Text("a".into()),
                };
                ((*name).into(), value)
            })
            .collect();
        if R::FILE == ObservationRecord::FILE {
            // The study supplies this one.
            row.set_default("clock_domain", ClockDomain::ServiceAvailability.name());
        }
        row
    };
    let record = |left_out| halbrand_bundle::record::<R>(1, row(left_out));
    for name in &required {
        let error = record(Some(name)).err().unwrap().to_string();
        assert!(error.contains(&format!("{name} is missing")), "{error}");
    }
    let columns = R::columns(&[record(None).unwrap()]);
    for (row, (column, values)) in rows.iter().zip(&columns) {
        let expected = match row[2] {
            "required" | "what `study.toml` needs" => continue,
            "empty" => None,
            "no text" => Some(""),
            "empty list" => Some("[]"),
            value => Some(value.trim_matches('`')),
        };
        assert_eq!(first(values).as_deref(), expected, "{}", column.name);
    }
}

/// The value in the first row, as the page would show it.
fn first(column: &Column) -> Option<String> {
    match column {
        Column::Text(texts) => texts.get(0).map(str::to_owned),
        Column::Int64(values) => values[0].map(|value| value.to_string()),
        Column::UInt64(values) => values[0].map(|value| value.to_string()),
        Column::UInt32(values) => values[0].map(|value| value.to_string()),
        Column::Float(values) => values[0].map(|value| value.to_string()),
        Column::Bool(values) => values[0].map(|value| value.to_string()),
    }
}

#[test]
fn every_column_is_documented() {
    check::<AssignmentRecord>();
    check::<ObservationRecord>();
    check::<ContextRecord>();
    check::<LabelRecord>();
    check::<TrialSplitRow>();
    check::<OutcomeRecord>();
    for file in TABLE_FILES {
        assert!(!documented(file).is_empty(), "{file}");
    }
    assert!(PAGE.contains("`quality_flags_json`") && PAGE.contains("`factors_json`"));
}

#[test]
fn every_field_of_the_manifest_is_documented() {
    let folder = tempfile::tempdir().unwrap();
    let new = halbrand_bundle::NewStudy {
        revision: "r",
        owner: "o",
        scope: "s",
    };
    let study = "version = 1\nrecipe = \"agent\"\nclaim = \"model_family\"\n\
                 candidates = [\"A\", \"B\"]\nviews = [\"order_v1\"]\ncutoffs_ms = [800]\n\
                 primary = \"order_v1@800\"\n";
    let root = folder.path().join("s.hb");
    let bundle = halbrand_bundle::Bundle::create(root, study, new).unwrap();
    let mut manifest = bundle.manifest().unwrap();
    // These are only there once they say something.
    manifest.checked_before_split = true;
    manifest.written_by = BTreeMap::from([("report/plan.json".to_owned(), "1.0.0".to_owned())]);
    manifest.imported_with = Some(ImportedWith {
        halbrand: "1.0.0".to_owned(),
        layout: "harbor".to_owned(),
        tools: BTreeMap::new(),
        warnings: 0,
    });
    let manifest = serde_json::to_value(manifest).unwrap();
    let mut expected: Vec<&str> = manifest
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let rows = documented("manifest.json");
    let mut found: Vec<&str> = rows.iter().flat_map(|row| names(row[0])).collect();
    found.sort_unstable();
    expected.sort_unstable();
    assert_eq!(found, expected);
}
