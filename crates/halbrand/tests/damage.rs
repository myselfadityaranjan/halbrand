//! What happens to a study that someone damaged, by accident or on purpose.

mod common;

use std::fmt::Display;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use common::{easy, files, study, Files, STUDY};
use halbrand::records::{
    AssignmentRecord, ContextRecord, LabelRecord, ObservationRecord, OutcomeRecord,
};
use halbrand::{compare, AuditOptions, EstimatorName, FitOptions, Study, TestOptions};
use halbrand_anor::sha256_hex;
use halbrand_bundle::for_tests::table_file;
use halbrand_bundle::{columns_of, Bundle, Column, Record};
use halbrand_westfold::TrialSplitRow;
use proptest::prelude::*;
use serde::Serialize;
use serde_json::{json, Value};

const TREE: FitOptions = FitOptions {
    estimator: EstimatorName::WhiteTree,
    challenger: None,
    allow_negative_control: false,
};

/// Clears the screen of whoever prints it.
const HOSTILE: &str = "SECRET\u{1b}[2J";

/// A small study after all its steps, and what each step says about it.
struct Whole {
    files: Files,
    answers: Vec<Answer>,
}

fn whole() -> &'static Whole {
    static WHOLE: OnceLock<Whole> = OnceLock::new();
    WHOLE.get_or_init(|| {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("s.hb");
        let mut runs = easy(12);
        for (i, run) in runs.iter_mut().enumerate() {
            run.score = Some(i as f64);
        }
        let study = study(&root, STUDY, &runs);
        study.check().unwrap();
        study.fit(&TREE).unwrap();
        study.audit(&AuditOptions::default()).unwrap();
        study.test(&TestOptions::default()).unwrap();
        let files = files(&root);
        Whole {
            answers: answers(&root),
            files,
        }
    })
}

/// What a step returned: its report as JSON and as text, or an error.
#[derive(Debug, Clone, PartialEq)]
struct Answer {
    step: &'static str,
    said: Result<(Value, String), String>,
    took: Duration,
}

/// Takes every step of a study.
fn answers(root: &Path) -> Vec<Answer> {
    fn answer<T: Serialize + Display>(
        root: &Path,
        step: &'static str,
        work: impl FnOnce() -> halbrand::Result<T>,
    ) -> Answer {
        let start = Instant::now();
        let said = work().map(|report| {
            // A comparison names the folders, and each case has its own.
            let json = serde_json::to_string(&report).unwrap();
            let json = json.replace(root.to_str().unwrap(), "s.hb");
            let mut json: Value = serde_json::from_str(&json).unwrap();
            // Tests that failed do not count.
            for place in ["", "/evaluation"] {
                if let Some(Value::Object(report)) = json.pointer_mut(place) {
                    report.remove("test_set");
                }
            }
            (json, report.to_string())
        });
        Answer {
            step,
            said: said.map_err(|error| error.to_string()),
            took: start.elapsed(),
        }
    }
    let study = Study::open(root);
    let test = || study.test(&TestOptions::default());
    let audit = AuditOptions::default();
    let mut answers = vec![
        answer(root, "report", || study.report()),
        answer(root, "compare", || compare(root, root)),
        answer(root, "test", test),
        answer(root, "check", || study.check()),
        answer(root, "audit", || study.audit(&audit)),
        answer(root, "plan", || study.plan()),
        answer(root, "fit", || study.fit(&TREE)),
        answer(root, "test again", test),
    ];
    answers.push(answer(root, "withdraw", || {
        let impact = study.withdraw("t0/A/X", "asked")?;
        let deleted = study.delete_withdrawn()?;
        Ok(Shown(format!("{impact:?} {deleted:?}")))
    }));
    answers
}

#[derive(Serialize)]
struct Shown(String);

impl Display for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone)]
enum Damage {
    /// Changes one byte.
    Byte(u8),
    /// The file ends early.
    Cut,
    /// Something else is in the middle.
    Insert(Vec<u8>),
    /// Some of its bytes are there twice.
    Repeat,
    /// The file holds what another one should.
    Exchange(prop::sample::Index),
    Remove,
    /// The file, or the whole folder that it is in, is somewhere else, and a link leads there.
    Link(bool),
    /// One value of a table, of a JSON file or of `study.toml` is another one.
    Value(Odd),
}

/// A value that a file should not have there.
#[derive(Debug, Clone, Copy)]
enum Odd {
    Nothing,
    Empty,
    Hostile,
    Long,
    Huge,
    Negative,
    NotANumber,
    Another,
}

fn damage() -> impl Strategy<Value = Damage> {
    let odd = prop::sample::select(vec![
        Odd::Nothing,
        Odd::Empty,
        Odd::Hostile,
        Odd::Long,
        Odd::Huge,
        Odd::Negative,
        Odd::NotANumber,
        Odd::Another,
    ]);
    prop_oneof![
        2 => (1..=255_u8).prop_map(Damage::Byte),
        1 => Just(Damage::Cut),
        1 => prop::collection::vec(any::<u8>(), 1..20).prop_map(Damage::Insert),
        1 => Just(Damage::Repeat),
        1 => any::<prop::sample::Index>().prop_map(Damage::Exchange),
        1 => Just(Damage::Remove),
        // Other systems do not let everyone make links.
        u32::from(cfg!(unix)) => any::<bool>().prop_map(Damage::Link),
        10 => odd.prop_map(Damage::Value),
    ]
}

/// Puts an odd value into one cell of a table. Returns the name of the column.
fn change_cell<R: Record>(root: &Path, place: usize, odd: Odd) -> (String, Vec<u8>) {
    let table = Bundle::at(root).table::<R>().unwrap();
    let mut columns: Vec<_> = columns_of::<R>()
        .into_iter()
        .zip(table.columns().map(|(_, column)| column.clone()))
        .collect();
    let (count, row) = (columns.len(), place % table.len());
    let (spec, column) = &mut columns[place / 7 % count];
    let other = (row + 1) % table.len();
    let long = "x".repeat(70_000);
    match column {
        Column::Text(texts) => {
            let new = match odd {
                Odd::Nothing => None,
                Odd::Empty => Some(""),
                Odd::Hostile | Odd::NotANumber => Some(HOSTILE),
                Odd::Long | Odd::Huge => Some(long.as_str()),
                Odd::Negative => Some("{\"a\": [\"SECRET\"]}"),
                Odd::Another => texts.get(other),
            };
            let changed = texts.iter().enumerate();
            *texts = changed
                .map(|(i, text)| if i == row { new } else { text })
                .collect();
        }
        Column::Int64(numbers) => {
            numbers[row] = match odd {
                Odd::Nothing => None,
                Odd::Huge | Odd::Long => Some(i64::MAX),
                Odd::Negative => Some(-1),
                Odd::Another => numbers[other],
                _ => Some(i64::MIN),
            }
        }
        Column::UInt64(numbers) => {
            numbers[row] = match odd {
                Odd::Nothing => None,
                Odd::Another => numbers[other],
                _ => Some(u64::MAX),
            }
        }
        Column::UInt32(numbers) => {
            numbers[row] = match odd {
                Odd::Nothing => None,
                Odd::Another => numbers[other],
                Odd::Empty => Some(0),
                _ => Some(u32::MAX),
            }
        }
        Column::Float(numbers) => {
            numbers[row] = match odd {
                Odd::Nothing => None,
                Odd::Another => numbers[other],
                Odd::Negative => Some(-1.0),
                Odd::Huge | Odd::Long => Some(f64::MAX),
                Odd::Empty => Some(f64::NEG_INFINITY),
                _ => Some(f64::NAN),
            }
        }
        Column::Bool(flags) => flags[row] = flags[other].map(|flag| !flag),
    }
    let name = spec.name.to_owned();
    (name, table_file(table.len(), columns).unwrap())
}

/// Every value inside a JSON value, by its path.
fn places(value: &Value, path: &str, found: &mut Vec<String>) {
    let mut add = |name: &str, inner: &Value| {
        let name = name.replace('~', "~0").replace('/', "~1");
        let path = format!("{path}/{name}");
        found.push(path.clone());
        places(inner, &path, found);
    };
    match value {
        Value::Object(fields) => fields.iter().for_each(|(name, inner)| add(name, inner)),
        Value::Array(items) => {
            for (i, inner) in items.iter().enumerate() {
                add(&i.to_string(), inner);
            }
        }
        _ => {}
    }
}

fn change_json(text: &[u8], place: usize, odd: Odd) -> (String, Vec<u8>) {
    let mut json: Value = serde_json::from_slice(text).unwrap();
    let mut found = Vec::new();
    places(&json, "", &mut found);
    let path = found[place % found.len()].clone();
    let other = json.pointer(&found[place / 3 % found.len()]).cloned();
    *json.pointer_mut(&path).unwrap() = match odd {
        Odd::Nothing => Value::Null,
        Odd::Empty => json!([]),
        Odd::Hostile => json!(HOSTILE),
        Odd::Long => json!("x".repeat(70_000)),
        Odd::Huge => json!(u64::MAX),
        Odd::Negative => json!(-1),
        Odd::NotANumber => json!({HOSTILE: 1e300}),
        Odd::Another => other.unwrap(),
    };
    (path, json.to_string().into_bytes())
}

fn change_toml(text: &[u8], place: usize, odd: Odd) -> (String, Vec<u8>) {
    let text = String::from_utf8(text.to_vec()).unwrap();
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let set: Vec<usize> = (0..lines.len())
        .filter(|i| lines[*i].contains('='))
        .collect();
    let line = &mut lines[set[place % set.len()]];
    let name = line.split('=').next().unwrap().trim().to_owned();
    *line = match odd {
        Odd::Nothing => String::new(),
        Odd::Empty => format!("{name} = []"),
        Odd::Hostile => format!("{name} = \"SECRET\\u001b[2J\""),
        Odd::Long => format!("{name} = [\"{}\"]", "x".repeat(70_000)),
        Odd::Huge => format!("{name} = 9223372036854775807"),
        Odd::Negative => format!("{name} = -1"),
        Odd::NotANumber => format!("{name} = {}1{}", "[".repeat(5000), "]".repeat(5000)),
        Odd::Another => format!("{name} = [\"SECRET\\u001b[2J\", \"B\"]"),
    };
    (name, lines.join("\n").into_bytes())
}

/// The new content of a file, or nothing if it is gone, and what was changed about it.
fn damaged(root: &Path, name: &str, place: usize, damage: &Damage) -> (String, Option<Vec<u8>>) {
    let files = &whole().files;
    let mut bytes = files[name].clone();
    let at = place % bytes.len();
    let what = match damage {
        Damage::Byte(change) => {
            bytes[at] ^= change;
            format!("byte {at}")
        }
        Damage::Cut => {
            bytes.truncate(at);
            format!("the end from {at}")
        }
        Damage::Insert(more) => {
            bytes.splice(at..at, more.iter().copied());
            format!("something at {at}")
        }
        Damage::Repeat => {
            let end = bytes.len().min(at + 1 + place / 7 % 200);
            let again = bytes[at..end].to_vec();
            bytes.splice(at..at, again);
            format!("bytes {at} to {end} again")
        }
        Damage::Link(_) => "a link".to_owned(),
        Damage::Exchange(other) => {
            let other = other.get(&Vec::from_iter(files.keys())).to_string();
            bytes = files[&other].clone();
            format!("all, which is now {other}")
        }
        Damage::Remove => return ("everything".to_owned(), None),
        Damage::Value(odd) => {
            let (place, changed) = match name {
                "assignments.parquet" => change_cell::<AssignmentRecord>(root, place, *odd),
                "context.parquet" => change_cell::<ContextRecord>(root, place, *odd),
                "labels.parquet" => change_cell::<LabelRecord>(root, place, *odd),
                "observations.parquet" => change_cell::<ObservationRecord>(root, place, *odd),
                "outcomes.parquet" => change_cell::<OutcomeRecord>(root, place, *odd),
                "splits.parquet" => change_cell::<TrialSplitRow>(root, place, *odd),
                "study.toml" => change_toml(&bytes, place, *odd),
                _ => change_json(&bytes, place, *odd),
            };
            bytes = changed;
            place
        }
    };
    (what, Some(bytes))
}

/// Puts a file, or the folder that it is in, somewhere else and a link in its place. Returns where
/// the file is now.
fn link(root: &Path, name: &str, whole_folder: bool) -> PathBuf {
    let elsewhere = root.with_file_name("elsewhere");
    let (linked, now) = match name.split_once(['/', '\\']) {
        Some((folder, file)) if whole_folder => (folder, elsewhere.join(file)),
        _ => (name, elsewhere.clone()),
    };
    fs::rename(root.join(linked), &elsewhere).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&elsewhere, root.join(linked)).unwrap();
    now
}

/// Whether a step has to stop because a record of this file lacks this field.
fn needs(step: &str, file: &str, field: &str) -> bool {
    let fields: &[&str] = match file {
        "assignments.parquet" => &["trial_id", "block_id", "planned_role"],
        "context.parquet" => &["trial_id", "task_lineage", "runner"],
        "labels.parquet" => &["trial_id", "target"],
        "splits.parquet" => &["trial_id", "group_id", "role"],
        // A step looks into the events of a trial only if it uses the trial.
        "observations.parquet" | "outcomes.parquet" => &["trial_id"],
        _ => &[],
    };
    match step {
        "report" | "compare" => false,
        // Only the trial says whose data it is.
        "withdraw" => field == "trial_id" && fields.contains(&field),
        _ => fields.contains(&field),
    }
}

/// Names that every screen shows.
const NAMES: [&str; 12] = [
    "trial_id",
    "block_id",
    "target",
    "runner",
    "task_lineage",
    "group_id",
    "application_family",
    "condition",
    "platform",
    "protocol",
    "event_kind",
    "candidates",
];

fn check_damage(file: usize, place: usize, damage: &Damage, is_recorded: bool) {
    let whole = whole();
    let name = whole.files.keys().nth(file % whole.files.len()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("s.hb");
    for (name, bytes) in &whole.files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let (what, bytes) = damaged(&root, name, place, damage);
    let is_the_same = bytes.as_ref() == Some(&whole.files[name]);
    match &bytes {
        Some(bytes) => fs::write(root.join(name), bytes).unwrap(),
        None => fs::remove_file(root.join(name)).unwrap(),
    }
    if let Some(bytes) = bytes.filter(|_| is_recorded && name != "manifest.json") {
        let path = root.join("manifest.json");
        let mut manifest: Value = serde_json::from_slice(&whole.files["manifest.json"]).unwrap();
        manifest["artifact_checksums"][name] = sha256_hex(&bytes).into();
        fs::write(path, manifest.to_string()).unwrap();
    }

    let linked = match damage {
        Damage::Link(whole_folder) => Some(link(&root, name, *whole_folder)),
        _ => None,
    };

    let place = format!("{name}, {what}");
    let is_recorded_gap = is_recorded && matches!(damage, Damage::Value(Odd::Nothing));
    // Every edit of `study.toml` counts after the next plan, and nothing guards the manifest.
    let must_notice = !is_recorded && !["manifest.json", "study.toml"].contains(&name.as_str());
    for (found, good) in answers(&root).iter().zip(&whole.answers) {
        let step = found.step;
        assert!(
            found.took < Duration::from_secs(60),
            "{place}: {step} took {:?}",
            found.took
        );
        let text = match &found.said {
            Ok((_, text)) => text,
            Err(error) => {
                assert!(error.len() < 3000, "{place}: {step}: {} bytes", error.len());
                error
            }
        };
        if is_recorded_gap && needs(step, name, &what) {
            let problem = format!(": {what} is missing");
            let is_named = text.starts_with(name.as_str()) && text.contains(&problem);
            assert!(found.said.is_err() && is_named, "{place}: {step}: {text}");
        }
        let is_plain = |c: char| c == '\n' || !c.is_control();
        assert!(text.chars().all(is_plain), "{place}: {step}: {text:?}");
        let is_a_name = NAMES.iter().any(|name| what.contains(name)) || !name.ends_with(".parquet");
        // They name a trial, a setting and a view, because nobody could act on them otherwise.
        let is_on_purpose = text.contains(") of the first test;")
            || text.contains(" changed since training, from ")
            || text.starts_with("unrecognized view name: ");
        let may_show = is_on_purpose || (is_a_name && found.said.is_ok());
        assert!(
            may_show || !text.contains("SECRET"),
            "{place}: {step}: {text}"
        );
        if is_the_same || must_notice {
            let good = &good.said.as_ref().unwrap().0;
            match &found.said {
                Ok((said, _)) if step == "report" => {
                    let parts = ["plan", "check", "audit", "fit", "evaluation"];
                    let is_right = |part| said[part] == good[part] || said[part].is_null();
                    assert!(parts.into_iter().all(is_right), "{place}: {step}");
                }
                Ok((said, _)) => assert_eq!(said, good, "{place}: {step}"),
                Err(error) => assert!(!is_the_same || linked.is_some(), "{place}: {step}: {error}"),
            }
        }
    }
    if let Some(file) = linked {
        let is_untouched = fs::read(file).unwrap() == whole.files[name];
        assert!(
            is_untouched,
            "{place}: a step changed a file outside the study"
        );
    }
}

/// Chance would take long to find this one, and every step would answer without the event.
#[test]
fn an_event_that_names_no_trial_stops_every_step() {
    let mut files = whole().files.keys();
    let file = files.position(|file| file == "observations.parquet");
    check_damage(file.unwrap(), 0, &Damage::Value(Odd::Nothing), true);
}

/// Chance seldom finds these two, whose names an error repeats.
#[test]
fn an_error_that_names_a_value_of_a_training_shows_it_in_print() {
    let files = &whole().files;
    let file = files.keys().position(|name| name == "report/fit.json");
    let report = serde_json::from_slice(&files["report/fit.json"]).unwrap();
    let mut paths = Vec::new();
    places(&report, "", &mut paths);
    for (path, odd) in [
        ("/settings/extract", Odd::NotANumber),
        ("/view", Odd::Hostile),
    ] {
        let place = paths.iter().position(|found| found == path);
        check_damage(file.unwrap(), place.unwrap(), &Damage::Value(odd), true);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 60, max_shrink_iters: 0, failure_persistence: None, ..Default::default() })]

    /// A checksum that no longer fits, as after an accident.
    #[test]
    fn no_step_answers_from_a_damaged_file(
        file in any::<usize>(), place in any::<usize>(), damage in damage(),
    ) {
        check_damage(file, place, &damage, false);
    }

    /// A checksum that fits, as someone would send it who means harm.
    #[test]
    fn no_step_fails_badly_on_a_hostile_file(
        file in any::<usize>(), place in any::<usize>(), damage in damage(),
    ) {
        check_damage(file, place, &damage, true);
    }
}
