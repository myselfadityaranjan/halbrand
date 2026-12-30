//! Reading a study at one moment, and storing what was made of it.

mod common;

use std::fs;

use common::{assignment, context, empty_study, files, names, small_study, split, STUDY};
use halbrand_anor::{sha256_hex, Factor, RunManifest};
use halbrand_bundle::{context_as_text, Bundle, BundleError, Contents, StoredReport};
use halbrand_westfold::SplitRole;
use serde_json::{json, Value};

fn store_report(bundle: &Bundle, contents: &mut Contents) -> halbrand_bundle::Result<()> {
    bundle.store(contents, |update| {
        update.report("new.json", &json!({}), &names(&[]))
    })
}

fn read_json(bundle: &Bundle, file: &str) -> Value {
    serde_json::from_slice(&fs::read(bundle.root().join(file)).unwrap()).unwrap()
}

#[test]
fn a_study_is_read_whole() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.revoke("person-1", "asked").unwrap();
    let contents = bundle.load().unwrap();
    let tables = bundle.tables().unwrap();
    assert_eq!(contents.tables.assignments, tables.assignments);
    assert_eq!(contents.tables.labels, tables.labels);
    assert_eq!(contents.tables.observations.len(), 3);
    assert_eq!(contents.manifest, bundle.manifest().unwrap());
    assert_eq!(contents.ledger, bundle.ledger().unwrap());
    assert_eq!(contents.withdrawn, names(&["t1"]));
    assert_eq!(contents.incomplete, bundle.check_trials().unwrap());
    assert_eq!(contents.study, bundle.study().unwrap());
    let age = contents.age_s().unwrap().unwrap();
    assert!((0.0..60.0).contains(&age), "{age}");
}

#[test]
fn everything_that_is_stored_together_counts_as_one_change() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let mut contents = bundle.load().unwrap();
    let before = contents.manifest.changes;
    let rows = vec![
        split("t1", "g1", SplitRole::Fit),
        split("t2", "g2", SplitRole::Test),
    ];
    let sha256 = bundle.store(&mut contents, |update| {
        update.saw_all_tasks();
        update.splits(rows.clone(), Some(json!({"seed": 7})))?;
        let sha256 = update.model("new", &json!({"b": 1, "a": 2.0}), &names(&["t1"]))?;
        update.report("new.json", &json!({}), &names(&["t2", "model/new"]))?;
        Ok::<_, BundleError>(sha256)
    });

    let manifest = bundle.manifest().unwrap();
    assert_eq!(manifest.changes, before + 1);
    assert!(manifest.checked_before_split);
    assert_eq!(manifest.splits_made_with, Some(json!({"seed": 7})));
    assert_eq!(contents.manifest, manifest);
    assert_eq!(contents.tables.splits, rows);
    assert_eq!(bundle.tables().unwrap().splits, rows);
    let model = bundle.read_model("new").unwrap();
    assert_eq!(model, "{\n  \"a\": 2.0,\n  \"b\": 1\n}\n");
    assert_eq!(sha256.unwrap(), sha256_hex(model.as_bytes()));

    // Both know what they were made from.
    bundle.revoke("t1", "asked").unwrap();
    let ledger = bundle.ledger().unwrap();
    assert!(ledger.is_withdrawn("model/new") && ledger.is_withdrawn("report/new.json"));
}

#[test]
fn a_step_that_fails_while_it_stores_leaves_the_study_as_it_was() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let mut contents = bundle.load().unwrap();
    let before = files(bundle.root());
    let failed = bundle.store(&mut contents, |update| {
        update.model("new", &json!({}), &names(&["t1"]))?;
        update.report("../new.json", &json!({}), &names(&["t1"]))
    });
    assert!(matches!(failed, Err(BundleError::BadName(_))));
    assert_eq!(files(bundle.root()), before);
}

/// A step can fail for reasons that the bundle knows nothing about.
#[test]
fn a_step_that_fails_with_its_own_error_stores_nothing_either() {
    #[derive(Debug, PartialEq)]
    enum Failed {
        Itself,
        Stored,
    }
    impl From<BundleError> for Failed {
        fn from(_: BundleError) -> Self {
            Self::Stored
        }
    }
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let mut contents = bundle.load().unwrap();
    let before = files(bundle.root());
    let mut fail = |in_storage: bool| {
        bundle.store(&mut contents, |update| {
            update.open_test(&names(&["m"]), names(&["t2"]))?;
            if in_storage {
                update.report("../new.json", &json!({}), &names(&[]))?;
            }
            Err::<(), _>(Failed::Itself)
        })
    };
    assert_eq!(fail(false), Err(Failed::Itself));
    assert_eq!(fail(true), Err(Failed::Stored));
    assert_eq!(files(bundle.root()), before);
}

#[test]
fn results_of_records_that_changed_meanwhile_are_not_stored() {
    let changes: [fn(&Bundle); 3] = [
        |bundle| bundle.write_context(&[context("t1")]).unwrap(),
        |bundle| {
            bundle.revoke("person-2", "asked").unwrap();
        },
        |bundle| {
            let toml = STUDY.replace("[\"A\", \"B\"]", "[\"A\", \"C\"]");
            fs::write(bundle.root().join("study.toml"), toml).unwrap();
            let mut newest = bundle.load_newest().unwrap();
            bundle
                .store(&mut newest, |_| Ok::<_, BundleError>(()))
                .unwrap();
        },
    ];
    for change in changes {
        let (_folder, bundle) = empty_study();
        small_study(&bundle);
        let mut contents = bundle.load().unwrap();
        change(&bundle);
        let before = files(bundle.root());
        let stored = store_report(&bundle, &mut contents);
        assert!(matches!(stored, Err(BundleError::ChangedMeanwhile)));
        assert_eq!(files(bundle.root()), before);
    }
}

#[test]
fn a_result_of_a_file_that_changed_meanwhile_is_not_stored() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let model = |text: &str| bundle.write_model("m", text, &names(&["t1"])).unwrap();
    let mut contents = bundle.load().unwrap();
    let sha256 = contents.uses("model/m.json", "{}\n").unwrap();
    assert_eq!(sha256, sha256_hex(b"{}\n"));
    contents.uses("report/r.json", "{}\n").unwrap();
    // The same bytes are the same file.
    model("{}\n");
    store_report(&bundle, &mut contents).unwrap();

    model("{ }\n");
    let before = files(bundle.root());
    let stored = store_report(&bundle, &mut contents);
    assert!(matches!(stored, Err(BundleError::ChangedMeanwhile)));
    assert_eq!(files(bundle.root()), before);

    // What was read after the contents can be newer than they are.
    let read = contents.uses("model/m.json", "{ }\n");
    assert!(matches!(read, Err(BundleError::ChangedMeanwhile)));
    let read = contents.uses("model/other.json", "{}\n");
    assert!(matches!(read, Err(BundleError::ChangedMeanwhile)));
}

#[test]
fn reports_that_someone_else_stores_meanwhile_do_no_harm() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let mut contents = bundle.load().unwrap();
    bundle
        .write_report("other.json", "{}\n", &names(&["t1"]))
        .unwrap();
    store_report(&bundle, &mut contents).unwrap();
    assert!(bundle.has_report("other.json").unwrap());
    assert!(bundle.has_report("new.json").unwrap());
    assert!(bundle.ledger().unwrap().graph.mentions("t1"));
}

#[test]
fn a_new_study_toml_counts_once_a_step_stored_its_result() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let first = bundle.manifest().unwrap();
    let toml = format!("{STUDY}seed = 5\n[privacy]\nretention_days = 7\n");
    fs::write(bundle.root().join("study.toml"), &toml).unwrap();
    assert!(matches!(bundle.load(), Err(BundleError::StudyChanged)));

    let mut contents = bundle.load_newest().unwrap();
    assert_eq!(contents.study.seed, 5);
    assert!(matches!(bundle.load(), Err(BundleError::StudyChanged)));
    let failed = bundle.store(&mut contents, |update| {
        update.report("../new.json", &json!({}), &names(&[]))
    });
    assert!(matches!(failed, Err(BundleError::BadName(_))));
    assert_eq!(bundle.manifest().unwrap(), first);

    store_report(&bundle, &mut contents).unwrap();
    assert_eq!(bundle.load().unwrap().study.seed, 5);
    let manifest = bundle.manifest().unwrap();
    assert_eq!((manifest.seed, manifest.retention_days), (5, 7));
}

#[test]
fn reports_say_whether_they_may_be_read() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle
        .write_report("mine.json", "[1]\n", &names(&["t1"]))
        .unwrap();
    bundle.revoke("t1", "asked").unwrap();
    let found = bundle.reports(&["r.json", "mine.json", "plan.json"]);
    let found = found.unwrap();
    assert_eq!(found.manifest, bundle.manifest().unwrap());
    assert_eq!(
        found.reports["r.json"],
        StoredReport::Text("{}\n".to_owned())
    );
    assert_eq!(found.reports["mine.json"], StoredReport::Withdrawn);
    assert_eq!(found.reports["plan.json"], StoredReport::NotWritten);
}

#[test]
fn context_reads_as_python_shows_it() {
    let mut record = context("t1");
    for (name, value) in [
        ("empty", None),
        ("yes", Some(Factor::Flag(true))),
        ("no", Some(Factor::Flag(false))),
        ("whole", Some(Factor::Whole(-3))),
        ("round", Some(Factor::Number(1.0))),
        ("small", Some(Factor::Number(1e-7))),
        ("large", Some(Factor::Number(1e16))),
        ("halfway", Some(Factor::Number(0.586_158_752_441_406_3))),
        ("text", Some(Factor::Text("v1.0".into()))),
    ] {
        record.factors.insert(name.into(), value);
    }
    let text = context_as_text(&record);
    let expected = [
        ("empty", None),
        ("yes", Some("True")),
        ("no", Some("False")),
        ("whole", Some("-3")),
        ("round", Some("1.0")),
        ("small", Some("1e-07")),
        ("large", Some("1e+16")),
        ("halfway", Some("0.5861587524414062")),
        ("text", Some("v1.0")),
        ("trial_id", Some("t1")),
        ("input_mode", Some("programmatic")),
        ("source_granularity", Some("event_stream")),
        ("platform", Some("")),
    ];
    for (name, value) in expected {
        assert_eq!(text[name].as_deref(), value, "{name}");
    }
    assert_eq!(text.len(), 18);
}

#[test]
fn a_study_of_another_format_says_what_to_do() {
    let (_folder, bundle) = empty_study();
    let path = bundle.root().join("manifest.json");
    let manifest = read_json(&bundle, "manifest.json");
    for (format, advice) in [
        (1, "create the study again from your own records"),
        (3, "install a newer version of Halbrand to open it"),
    ] {
        let mut other = manifest.clone();
        other["schema_version"] = format.into();
        fs::write(&path, other.to_string()).unwrap();
        let error = bundle.manifest().unwrap_err().to_string();
        assert!(error.ends_with(advice), "{error}");
    }
}

#[test]
fn a_study_that_does_not_know_its_age_is_not_an_error() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let set = |created_at: Option<&str>| {
        let manifest = RunManifest {
            created_at: created_at.map(Into::into),
            ..bundle.manifest().unwrap()
        };
        bundle.write_manifest(manifest).unwrap();
        bundle.load().unwrap().age_s()
    };
    assert_eq!(set(None).unwrap(), None);
    let old = set(Some("2020-01-01T00:00:00+00:00")).unwrap().unwrap();
    assert!(old > 2000.0 * 86_400.0);
    let error = set(Some("long ago")).unwrap_err().to_string();
    assert!(error.contains("created_at"), "{error}");
}

#[test]
fn rows_of_unknown_trials_are_refused() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.write_assignments(&[assignment("t1", None)]).unwrap();
    let error = bundle.load().unwrap_err();
    assert!(matches!(
        error,
        BundleError::UnknownTrials {
            file: "observations.parquet",
            trials: 1,
            ..
        }
    ));
}
