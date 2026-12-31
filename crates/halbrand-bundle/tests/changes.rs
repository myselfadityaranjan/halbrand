//! What a study looks like while and after someone changes it.

mod common;

use std::fmt::Debug;
use std::fs::{self, File};
use std::panic::{RefUnwindSafe, UnwindSafe};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use common::{
    assignment, empty_study, files, label, lay_out, names, new_study, observation, record_checksum,
    small_study, states_during, STUDY,
};
use halbrand_anor::{LabelRecord, ObservationRecord, RunManifest, WithdrawalLedger};
use halbrand_bundle::{Bundle, BundleError, NewStudy, Trust};
use halbrand_westfold::SplitRole;
use parquet::file::reader::{FileReader, SerializedFileReader};
use serde_json::{json, Value};

/// Reads everything there is to read.
fn everything(root: &Path) -> Vec<String> {
    let bundle = Bundle::at(root);
    let tables = bundle.tables().unwrap();
    let events = tables
        .observations
        .trials()
        .map(|t| tables.observations.of_trial(t).unwrap());
    let events: Vec<_> = events.collect();
    let mut out = vec![
        format!("{:?}", tables.assignments),
        format!("{events:?}"),
        format!("{:?} {:?}", tables.context, tables.labels),
        format!("{:?} {:?}", tables.splits, tables.outcomes),
        format!("{:?}", bundle.manifest().unwrap()),
        format!("{:?}", bundle.ledger().unwrap()),
    ];
    for name in bundle.manifest().unwrap().artifact_checksums.keys() {
        if let Some(report) = name.strip_prefix("report/") {
            out.push(format!(
                "{:?}",
                bundle.read_report(report).map_err(|e| e.to_string())
            ));
        }
        if let Some(model) = name
            .strip_prefix("model/")
            .and_then(|m| m.strip_suffix(".json"))
        {
            out.push(format!(
                "{:?}",
                bundle.read_model(model).map_err(|e| e.to_string())
            ));
        }
    }
    out
}

/// Stops a change after each of its steps, and checks what is left.
fn stop_everywhere(change: impl Fn(&Bundle)) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("s.hb");
    small_study(&new_study(&root));
    Bundle::at(&root).revoke("person-1", "asked").unwrap();
    let old = files(&root);
    let read_old = everything(&root);
    let ((), states) = states_during(&root, || change(&Bundle::at(&root)));
    let new = files(&root);
    let read_new = everything(&root);
    assert_ne!(read_old, read_new);

    let mut is_done = false;
    let mut unfinished = 0;
    for (step, state) in states.iter().enumerate() {
        lay_out(&root, state);
        let read = everything(&root);
        // There is one moment at which the change becomes real.
        is_done |= read == read_new;
        let (expected, left) = if is_done {
            (&read_new, &new)
        } else {
            (&read_old, &old)
        };
        assert_eq!(&read, expected, "stopped at step {step}");
        unfinished += usize::from(state != left);

        // The next change tidies up, and does not lose anything.
        let bundle = Bundle::at(&root);
        bundle
            .write_report("next.json", "{}\n", &names(&[]))
            .unwrap();
        let mut after = files(&root);
        for name in [
            "report/next.json",
            "manifest.json",
            "withdrawal_ledger.json",
        ] {
            assert!(after.remove(name).is_some());
        }
        let mut left = left.clone();
        left.remove("manifest.json");
        left.remove("withdrawal_ledger.json");
        assert_eq!(after, left, "tidied up after step {step}");
    }
    // Two states of each new file, two of the manifest, and the moves into place.
    assert!(
        is_done && unfinished >= 5,
        "{unfinished} of {}",
        states.len()
    );
}

#[test]
fn a_stopped_write_leaves_the_old_table_or_the_new_one() {
    stop_everywhere(|bundle| {
        let events = [observation("t2", 0), observation("t2", 5)];
        bundle.write_observations(&events).unwrap();
    });
}

#[test]
fn a_stopped_model_never_loses_what_it_was_made_from() {
    stop_everywhere(|bundle| {
        bundle
            .write_model("m", "{\"a\": 1}\n", &names(&["t2"]))
            .unwrap();
        let ledger = bundle.ledger().unwrap();
        assert_eq!(ledger.graph.get("model/m").unwrap().parents, ["t2"]);
    });
}

#[test]
fn a_stopped_report_never_loses_what_it_was_made_from() {
    stop_everywhere(|bundle| {
        bundle
            .write_report("new.json", "{\"a\": 1}\n", &names(&["t2"]))
            .unwrap();
    });
}

#[test]
fn a_stopped_deletion_deletes_everything_or_nothing() {
    stop_everywhere(|bundle| {
        let deleted = bundle.delete_withdrawn().unwrap();
        assert_eq!(
            (deleted.trials, deleted.artifacts),
            (1, vec!["model/m".to_owned()])
        );
    });
}

#[test]
fn a_stopped_withdrawal_blocks_everything_or_nothing() {
    stop_everywhere(|bundle| {
        bundle.revoke("person-2", "asked").unwrap();
    });
}

/// Until the manifest is there, the folder holds no study.
#[test]
fn a_study_whose_creation_was_stopped_is_whole_or_not_there() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("s.hb");
    let (_, states) = states_during(&root, || new_study(&root));
    let whole = files(&root);
    let mut there = 0;
    for state in &states {
        lay_out(&root, state);
        match Bundle::at(&root).ledger() {
            Ok(ledger) => {
                assert_eq!(ledger, WithdrawalLedger::new());
                Bundle::at(&root)
                    .write_model("m", "{}\n", &names(&[]))
                    .unwrap();
                there += 1;
            }
            Err(error) => {
                assert!(matches!(error, BundleError::NotAStudy(_)), "{error}");
                assert!(!state.contains_key("manifest.json"));
            }
        }
    }
    assert_eq!(states.last(), Some(&whole));
    assert!(there >= 2 && states.len() >= there + 5, "{there}");
}

#[test]
fn a_failed_change_changes_nothing() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let before = files(bundle.root());
    // The model of a test opening has to exist, and that is only noticed halfway.
    let error = bundle
        .record_test_opening(&names(&["m", "unknown"]))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "model/unknown.json has not been written yet"
    );
    assert!(bundle.revoke("nobody", "typo").is_err());
    assert_eq!(files(bundle.root()), before);
}

#[cfg(unix)]
#[test]
fn a_write_that_the_disk_refuses_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.revoke("person-1", "asked").unwrap();
    let before = files(bundle.root());
    let refuse = |folder: &str, change: &dyn Fn() -> Option<BundleError>| {
        let folder = bundle.root().join(folder);
        let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o500);
        // The administrator may write everywhere, so there is nothing to see.
        let refused = fs::write(folder.join("probe"), "").is_err();
        let error = if refused { change() } else { None };
        allow(0o700);
        if refused {
            assert!(matches!(error, Some(BundleError::Io { .. })), "{error:?}");
            assert_eq!(files(bundle.root()), before);
        }
    };
    refuse("", &|| {
        bundle.write_model("m", "{\"new\": 1}\n", &names(&[])).err()
    });
    // The tables are written before it turns out that the model cannot be deleted.
    refuse("model", &|| bundle.delete_withdrawn().err());
}

/// Whoever reads that a file is missing would make a new one.
#[cfg(unix)]
#[test]
fn a_file_that_may_not_be_read_is_not_called_missing() {
    use std::os::unix::fs::PermissionsExt;
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let file = bundle.root().join("model/m.json");
    for closed in [file.parent().unwrap(), &file] {
        let allow = |mode| fs::set_permissions(closed, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o000);
        let is_refused = fs::read(&file).is_err();
        let read = bundle.read_model("m");
        allow(0o700);
        // The administrator may read everything.
        if !is_refused {
            return;
        }
        assert!(matches!(read, Err(BundleError::Io { .. })), "{read:?}");
    }

    // Files that wait there could be what a stopped deletion took away.
    let pending = bundle.root().join(".pending");
    fs::create_dir(&pending).unwrap();
    let allow = |mode| fs::set_permissions(&pending, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o300);
    let written = bundle.write_model("m", "[1]\n", &names(&[]));
    allow(0o700);
    assert!(
        matches!(written, Err(BundleError::OldFileLeft { .. })),
        "{written:?}"
    );
    assert_eq!(bundle.read_model("m").unwrap(), "{}\n");
}

/// Another program can keep an old file where it is. The change counts, but whoever made it must
/// know that the old file is still there.
#[cfg(unix)]
#[test]
fn a_change_names_the_old_file_that_it_could_not_replace() {
    use std::os::unix::fs::PermissionsExt;
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let folder = bundle.root().join("report");
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    if fs::write(folder.join("probe"), "").is_ok() {
        return; // The administrator may write everywhere.
    }
    let write = || bundle.write_report("r.json", "[1]\n", &names(&["t1"]));
    let error = write().unwrap_err().to_string();
    assert!(error.starts_with("this change is stored, but"), "{error}");
    assert!(error.contains("report/r.json"), "{error}");
    assert_eq!(fs::read(folder.join("r.json")).unwrap(), b"{}\n");
    assert_eq!(bundle.read_report("r.json").unwrap(), "[1]\n");
    // Everything else is in its place.
    let pending = bundle.root().join(".pending");
    let waiting = || files(&pending).into_keys().collect::<Vec<_>>();
    assert_eq!(waiting(), ["report/r.json"]);

    // What a stopped deletion took away is not kept because of the other file.
    fs::write(pending.join("m.json"), "private").unwrap();
    let error = bundle
        .write_model("later", "{}\n", &names(&[]))
        .unwrap_err();
    assert_eq!(waiting(), ["report/r.json"]);
    assert!(matches!(error, BundleError::OldFileLeft { .. }));
    let error = error.to_string();
    assert!(error.starts_with("an earlier change is stored"), "{error}");
    assert!(bundle.read_model("later").is_err());

    allow(0o700);
    write().unwrap();
    assert_eq!(fs::read(folder.join("r.json")).unwrap(), b"[1]\n");
    assert!(!pending.exists());
}

#[test]
fn programs_that_write_at_the_same_time_wait_for_each_other() {
    const WRITERS: usize = 6;
    const TIMES: usize = 8;
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let started = Barrier::new(WRITERS);
    thread::scope(|scope| {
        for writer in 0..WRITERS {
            let (bundle, started) = (&bundle, &started);
            scope.spawn(move || {
                started.wait();
                for i in 0..TIMES {
                    let source = names(&[&format!("source-{writer}-{i}")]);
                    let name = format!("r-{writer}-{i}.json");
                    bundle.write_report(&name, "{}\n", &source).unwrap();
                    bundle.record_test_opening(&names(&["m"])).unwrap();
                }
            });
        }
    });
    let manifest = bundle.manifest().unwrap();
    assert_eq!(manifest.test_set_openings.len(), WRITERS * TIMES);
    let ledger = bundle.ledger().unwrap();
    for writer in 0..WRITERS {
        for i in 0..TIMES {
            let name = format!("r-{writer}-{i}.json");
            assert_eq!(bundle.read_report(&name).unwrap(), "{}\n");
            let node = ledger.graph.get(&format!("report/{name}")).unwrap();
            assert_eq!(node.parents, [format!("source-{writer}-{i}")]);
        }
    }
}

/// What another program does that keeps the study for itself.
fn hold(bundle: &Bundle) -> File {
    let lock = File::create(bundle.root().join(".lock")).unwrap();
    lock.lock().unwrap();
    lock
}

#[test]
fn a_change_that_waits_for_another_program_can_be_stopped() {
    let (_folder, bundle) = empty_study();
    let held = hold(&bundle);
    let before = files(bundle.root());
    let stop = Arc::new(AtomicBool::new(false));
    let waiting = bundle.clone().stopped_by(stop.clone());
    let result = thread::scope(|scope| {
        let writer = scope.spawn(|| waiting.write_report("r.json", "{}", &names(&[])));
        thread::sleep(Duration::from_millis(100));
        assert!(!writer.is_finished());
        stop.store(true, Ordering::Relaxed);
        let clock = Instant::now();
        while !writer.is_finished() && clock.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(10));
        }
        drop(held);
        writer.join().unwrap()
    });
    assert!(matches!(result, Err(BundleError::Stopped)), "{result:?}");
    assert_eq!(files(bundle.root()), before);
}

#[test]
fn a_bundle_can_go_to_other_threads_and_through_a_panic() {
    fn works_anywhere<T: Send + Sync + Clone + Debug + UnwindSafe + RefUnwindSafe>(_: &T) {}
    let (sender, _receiver) = channel::<String>();
    let bundle = Bundle::at("s.hb").on_wait(move |text| {
        let _ = sender.send(text.to_owned());
    });
    works_anywhere(&bundle);
}

#[test]
fn a_change_says_once_that_it_has_to_wait() {
    let (_folder, bundle) = empty_study();
    let said = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&said);
    let bundle = bundle.on_wait(move |text| hears.lock().unwrap().push(text.to_owned()));
    let write = |text| bundle.write_report("r.json", text, &names(&[]));
    write("{}").unwrap();
    assert!(said.lock().unwrap().is_empty());

    let held = hold(&bundle);
    thread::scope(|scope| {
        let start = Instant::now();
        let writer = scope.spawn(|| write("[]"));
        while said.lock().unwrap().is_empty() {
            assert!(start.elapsed() < Duration::from_secs(60));
            thread::sleep(Duration::from_millis(10));
        }
        assert!(start.elapsed() >= Duration::from_secs(1));
        // Long enough to say it again.
        thread::sleep(Duration::from_millis(1200));
        drop(held);
        writer.join().unwrap().unwrap();
    });
    let root = bundle.root().display();
    let expected = format!("another program is changing {root}; waiting until it is done");
    assert_eq!(*said.lock().unwrap(), [expected]);
    assert_eq!(bundle.read_report("r.json").unwrap(), "[]");
}

/// Only a whole process shows what reaches its error output, so the test starts itself again.
#[test]
fn a_change_without_a_listener_waits_in_silence() {
    const AGAIN: &str = "HALBRAND_TEST_WAITS_IN_SILENCE";
    if std::env::var_os(AGAIN).is_some() {
        return wait_without_and_with_a_listener();
    }
    let mut again = Command::new(std::env::current_exe().unwrap());
    again.args(["--exact", "a_change_without_a_listener_waits_in_silence"]);
    let done = again.arg("--nocapture").env(AGAIN, "1").output().unwrap();
    let said = String::from_utf8(done.stdout).unwrap();
    assert!(said.contains("1 passed"), "{said}");
    assert!(!said.contains("another program"), "{said}");
    assert_eq!(String::from_utf8(done.stderr).unwrap(), "");
}

fn wait_without_and_with_a_listener() {
    let (_folder, bundle) = empty_study();
    let held = hold(&bundle);
    let (sender, heard) = channel();
    let listening = bundle
        .clone()
        .on_wait(move |text| sender.send(text.to_owned()).unwrap());
    let write = |bundle: &Bundle| bundle.write_report("r.json", "{}", &names(&[])).unwrap();
    thread::scope(|scope| {
        scope.spawn(|| write(&bundle));
        scope.spawn(|| write(&listening));
        heard.recv_timeout(Duration::from_secs(60)).unwrap();
        // The other one would say it by now too.
        thread::sleep(Duration::from_millis(500));
        drop(held);
    });
}

#[test]
fn a_reader_never_sees_half_a_change() {
    let (_folder, bundle) = empty_study();
    let trials = [assignment("t1", None)];
    bundle.write_assignments(&trials).unwrap();
    let version = |n: u64| -> Vec<ObservationRecord> {
        (0..200 + n).map(|seq| observation("t1", seq)).collect()
    };
    bundle.write_observations(&version(0)).unwrap();
    thread::scope(|scope| {
        let writer = scope.spawn(|| {
            for n in 1..40 {
                bundle.write_observations(&version(n)).unwrap();
            }
        });
        let mut reads = 0;
        while !writer.is_finished() || reads == 0 {
            let events = bundle.records::<ObservationRecord>().unwrap();
            let n = u64::try_from(events.len()).unwrap() - 200;
            assert_eq!(events, version(n));
            reads += 1;
        }
    });
}

#[test]
fn a_study_that_claims_the_most_changes_can_still_be_changed() {
    let (_folder, bundle) = empty_study();
    let mut manifest = bundle.manifest().unwrap();
    manifest.changes = u64::MAX;
    let text = serde_json::to_string(&manifest).unwrap();
    fs::write(bundle.root().join("manifest.json"), text).unwrap();
    small_study(&bundle);
    let now = bundle.manifest().unwrap();
    let old = bundle.write_manifest(manifest).unwrap_err();
    assert!(matches!(old, BundleError::Conflict));
    bundle.write_manifest(now).unwrap();
}

#[test]
fn an_old_copy_of_the_manifest_cannot_undo_a_change() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let mut old = bundle.manifest().unwrap();
    bundle.record_test_opening(&names(&["m"])).unwrap();
    old.owner = "someone else".into();
    let error = bundle.write_manifest(old).unwrap_err().to_string();
    assert_eq!(
        error,
        "manifest.json has changed since you read it; read it again and repeat your change"
    );

    let mut now = bundle.manifest().unwrap();
    now.owner = "someone else".into();
    bundle.write_manifest(now.clone()).unwrap();
    assert_eq!(bundle.manifest().unwrap().owner, "someone else");

    let mut without = bundle.manifest().unwrap();
    without.test_set_openings.clear();
    let error = bundle.write_manifest(without).unwrap_err();
    assert!(matches!(error, BundleError::LostOpenings));
    assert_eq!(
        bundle.manifest().unwrap().test_set_openings,
        now.test_set_openings
    );
}

#[test]
fn a_manifest_that_nobody_could_open_is_refused() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let before = files(bundle.root());
    let edits: [fn(&mut RunManifest); 4] = [
        |m| m.artifact_checksums.clear(),
        |m| _ = m.artifact_checksums.insert("../x".into(), "0".into()),
        |m| _ = m.artifact_checksums.remove("labels.parquet"),
        |m| m.schema_version = 9,
    ];
    for edit in edits {
        let mut manifest = bundle.manifest().unwrap();
        edit(&mut manifest);
        let error = bundle.write_manifest(manifest).unwrap_err();
        assert!(
            matches!(
                error,
                BundleError::OtherChecksums | BundleError::OtherFormat { .. }
            ),
            "{error}"
        );
        assert_eq!(files(bundle.root()), before);
    }
}

fn edited(ledger: &WithdrawalLedger, edit: impl Fn(&mut Value)) -> WithdrawalLedger {
    let mut json = serde_json::to_value(ledger).unwrap();
    edit(&mut json);
    serde_json::from_value(json).unwrap()
}

#[test]
fn nothing_gets_lost_from_a_ledger() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let before_withdrawal = bundle.ledger().unwrap();
    bundle.revoke("person-1", "asked").unwrap();
    let before_report = bundle.ledger().unwrap();
    bundle
        .write_report("new.json", "{}\n", &names(&["t2"]))
        .unwrap();

    let now = bundle.ledger().unwrap();
    let edits: [fn(&mut Value); 8] = [
        |l| _ = l["graph"]["nodes"].as_object_mut().unwrap().remove("t1"),
        |l| l["graph"]["nodes"]["report/new.json"]["parents"] = json!([]),
        |l| l["graph"]["nodes"]["report/new.json"]["kind"] = json!("trial"),
        |l| l["graph"]["nodes"]["report/new.json"]["artifact_id"] = json!("x"),
        |l| l["graph"]["nodes"]["model/m"]["revoked"] = json!(false),
        |l| l["revoked_reasons"] = json!({}),
        |l| l["revoked_reasons"]["person-1"] = json!("changed my mind"),
        |l| l["audit_log"] = json!([]),
    ];
    let stored = files(bundle.root());
    let edited = edits.map(|edit| edited(&now, edit));
    let old = [before_withdrawal, before_report, WithdrawalLedger::new()];
    for forgetful in old.into_iter().chain(edited) {
        let error = bundle.write_ledger(&forgetful).unwrap_err();
        assert!(matches!(error, BundleError::LostEntries), "{error}");
        assert_eq!(files(bundle.root()), stored);
    }

    let mut more = now;
    more.register("model/x", "model", vec!["t1".into()]);
    more.revoke("report/new.json", "a mistake");
    bundle.write_ledger(&more).unwrap();
    assert_eq!(bundle.ledger().unwrap(), more);
    assert!(bundle.ensure_permitted("model/x").is_err());
    assert!(bundle.read_report("new.json").is_err());
}

/// Someone who writes an entry by hand can forget the links and marks that go with it.
#[test]
fn a_withdrawal_reaches_entries_that_were_written_by_hand() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.revoke("person-1", "asked").unwrap();
    let node = |parent: &str| json!({"artifact_id": "a typo", "kind": "model", "parents": [parent], "revoked": false});
    // Older versions stored a model without saying what it was made from.
    for name in ["model/late.json", "model/n.json"] {
        fs::write(bundle.root().join(name), "{}\n").unwrap();
        record_checksum(&bundle, name, b"{}\n");
    }
    let by_hand = edited(&bundle.ledger().unwrap(), |ledger| {
        ledger["graph"]["children"] = json!({});
        ledger["graph"]["nodes"]["model/late"] = node("t1");
        ledger["graph"]["nodes"]["model/n"] = node("t2");
    });
    bundle.write_ledger(&by_hand).unwrap();
    assert!(bundle.ensure_permitted("model/late").is_err());
    bundle.ensure_permitted("model/n").unwrap();
    let impact = bundle.revoke("person-2", "asked").unwrap().impact;
    assert_eq!(impact.tainted_artifacts, ["model/n", "report/r.json", "t2"]);
    let deleted = bundle.delete_withdrawn().unwrap().artifacts;
    assert_eq!(
        deleted,
        ["model/late", "model/m", "model/n", "report/r.json"]
    );
}

#[test]
fn a_manifest_keeps_fields_that_this_version_does_not_know() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.record_test_opening(&names(&["m"])).unwrap();
    let path = bundle.root().join("manifest.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    stored["from_the_future"] = json!({"a": [1, 2.5, null], "b": "é"});
    stored["test_set_openings"][0]["reason"] = json!("curiosity");
    fs::write(&path, stored.to_string()).unwrap();

    bundle.write_model("n", "{}\n", &names(&[])).unwrap();
    let mut after: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(after["changes"], stored["changes"].as_u64().unwrap() + 1);
    assert!(after["artifact_checksums"]["model/n.json"].is_string());
    after["changes"] = stored["changes"].clone();
    after["artifact_checksums"] = stored["artifact_checksums"].clone();
    let written_by = &mut after["written_by"];
    assert_eq!(written_by["model/n.json"], env!("CARGO_PKG_VERSION"));
    *written_by = stored["written_by"].clone();
    assert_eq!(after, stored);
}

#[test]
fn a_new_study_never_replaces_anything() {
    let folder = tempfile::tempdir().unwrap();
    let new = NewStudy {
        revision: "r",
        owner: "o",
        scope: "s",
    };
    let root = folder.path().join("deep/down/s.hb");
    Bundle::create(&root, STUDY, new).unwrap();
    let before = files(&root);
    let error = Bundle::create(&root, STUDY, new).unwrap_err();
    assert!(matches!(error, BundleError::AlreadyAStudy(_)));
    assert_eq!(files(&root), before);

    let taken = folder.path().join("taken");
    fs::create_dir(&taken).unwrap();
    fs::write(taken.join("notes.txt"), "mine").unwrap();
    for place in [&taken, &taken.join("notes.txt")] {
        let error = Bundle::create(place, STUDY, new).unwrap_err();
        assert!(matches!(error, BundleError::NotEmpty(_)), "{error}");
    }
    assert_eq!(files(&taken).len(), 1);

    let error = Bundle::create(folder.path().join("bad"), "version = 2", new).unwrap_err();
    assert!(matches!(error, BundleError::Rule(_)));
    assert!(!folder.path().join("bad").exists());
}

#[test]
fn only_one_of_two_programs_creates_a_study() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("s.hb");
    let started = Barrier::new(4);
    let created: usize = thread::scope(|scope| {
        let programs: Vec<_> = (0..4)
            .map(|i| {
                let (root, started) = (&root, &started);
                scope.spawn(move || {
                    let owner = format!("owner-{i}");
                    let new = NewStudy {
                        revision: "r",
                        owner: &owner,
                        scope: "s",
                    };
                    started.wait();
                    usize::from(Bundle::create(root, STUDY, new).is_ok())
                })
            })
            .collect();
        programs.into_iter().map(|p| p.join().unwrap()).sum()
    });
    assert_eq!(created, 1);
    Bundle::at(&root).ledger().unwrap();
}

#[test]
fn a_folder_that_is_no_study_stays_as_it_is() {
    let folder = tempfile::tempdir().unwrap();
    let bundle = Bundle::at(folder.path());
    let error = bundle
        .write_labels(&[label("t", "A")], Trust::default())
        .unwrap_err();
    assert!(matches!(error, BundleError::NotAStudy(_)));
    assert!(files(folder.path()).is_empty());
    assert!(!folder.path().join(".lock").exists());
}

#[test]
fn a_study_cannot_name_files_outside_its_folder() {
    let (folder, bundle) = empty_study();
    small_study(&bundle);
    let outside = folder.path().join("precious.json");
    fs::write(&outside, "{}").unwrap();
    for name in [
        "../precious",
        "/etc/hosts",
        "",
        "a\\..\\b",
        "a//b",
        "a/./b",
        "a/",
    ] {
        let error = bundle.write_model(name, "{}", &names(&[])).unwrap_err();
        assert!(matches!(error, BundleError::BadName(_)), "{name}: {error}");
    }

    let path = bundle.root().join("manifest.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    stored["artifact_checksums"]["../precious.json"] = json!("0");
    fs::write(&path, stored.to_string()).unwrap();
    let error = bundle.delete_withdrawn().unwrap_err().to_string();
    assert!(error.contains("not in the folder of the study"), "{error}");
    assert_eq!(fs::read(&outside).unwrap(), b"{}");
}

#[cfg(unix)]
#[test]
fn a_link_among_the_waiting_files_is_not_followed() {
    let (folder, bundle) = empty_study();
    let outside = folder.path().join("mine");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("notes.txt"), "mine").unwrap();
    std::os::unix::fs::symlink(&outside, bundle.root().join(".pending")).unwrap();
    let mine = files(&outside);
    bundle.write_model("m", "{}\n", &names(&[])).unwrap();
    assert_eq!(files(&outside), mine);
    assert_eq!(
        fs::read(bundle.root().join("model/m.json")).unwrap(),
        b"{}\n"
    );
    assert!(!bundle.root().join(".pending").is_symlink());
}

/// A study that someone sends can hold links to files of whoever opens it.
#[cfg(unix)]
#[test]
fn a_change_never_follows_a_link_out_of_the_study() {
    use std::os::unix::fs::symlink;
    type Change = fn(&Bundle) -> Result<(), BundleError>;
    let outside = |folder: &Path| {
        let outside = folder.join("mine");
        fs::create_dir(&outside).unwrap();
        for name in ["r.json", "thesis.docx", "table"] {
            fs::write(outside.join(name), "mine").unwrap();
        }
        outside
    };
    let changes: [(&str, Change); 5] = [
        ("report", |b| {
            b.write_report("r.json", "[]\n", &names(&["t1"]))
        }),
        ("report", |b| b.delete_withdrawn().map(|_| ())),
        ("model", |b| {
            b.write_model("m", "[]\n", &names(&[])).map(|_| ())
        }),
        ("labels.parquet", |b| b.delete_withdrawn().map(|_| ())),
        (".lock", |b| b.revoke("t1", "asked").map(|_| ())),
    ];
    for (name, change) in changes {
        let (folder, bundle) = empty_study();
        small_study(&bundle);
        bundle.revoke("person-2", "asked").unwrap();
        let outside = outside(folder.path());
        let place = bundle.root().join(name);
        let target = if place.is_dir() {
            fs::remove_dir_all(&place).unwrap();
            // The manifest lists what is outside, as in a study that someone made to do harm.
            fs::write(outside.join("r.json"), "{}\n").unwrap();
            outside.clone()
        } else {
            let target = outside.join("table");
            fs::copy(&place, &target).unwrap();
            fs::remove_file(&place).unwrap();
            target
        };
        symlink(target, &place).unwrap();
        let (mine, stored) = (files(&outside), files(bundle.root()));
        let error = change(&bundle).unwrap_err();
        assert!(matches!(error, BundleError::NotReal(_)), "{name}: {error}");
        let expected = format!("{name} in the folder of the study is a link or a device");
        assert!(error.to_string().starts_with(&expected), "{error}");
        assert_eq!(files(&outside), mine, "{name}");
        assert_eq!(files(bundle.root()), stored, "{name}");
    }
}

/// The same for a change that another program did not finish.
#[cfg(unix)]
#[test]
fn finishing_a_change_never_follows_a_link_out_of_the_study() {
    use std::os::unix::fs::symlink;
    let (folder, bundle) = empty_study();
    small_study(&bundle);
    let outside = folder.path().join("mine");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("r.json"), "mine").unwrap();
    let (report, waiting) = (
        bundle.root().join("report"),
        bundle.root().join(".pending/report"),
    );
    fs::create_dir_all(waiting.parent().unwrap()).unwrap();
    fs::rename(&report, &waiting).unwrap();
    symlink(&outside, &report).unwrap();
    symlink(outside.join("r.json"), waiting.join("link.json")).unwrap();
    let error = bundle.write_model("n", "{}\n", &names(&[])).unwrap_err();
    assert!(matches!(error, BundleError::NotReal(_)), "{error}");
    assert_eq!(files(&outside).len(), 1);
    assert_eq!(fs::read(outside.join("r.json")).unwrap(), b"mine");

    fs::remove_file(&report).unwrap();
    bundle.write_model("n", "{}\n", &names(&[])).unwrap();
    assert_eq!(fs::read(report.join("r.json")).unwrap(), b"{}\n");
    assert!(!report.join("link.json").exists());
    assert_eq!(fs::read(outside.join("r.json")).unwrap(), b"mine");
}

/// The names of trials are free, so one can be that of a file.
#[test]
fn a_deletion_removes_no_file_but_models_and_reports() {
    let (_folder, bundle) = empty_study();
    let odd = [
        "labels.parquet",
        "assignments.parquet",
        "manifest.json",
        "withdrawal_ledger",
    ];
    let trials = odd.iter().chain(&["t2"]);
    let trials: Vec<_> = trials.map(|trial| assignment(trial, None)).collect();
    bundle.write_assignments(&trials).unwrap();
    let labels = [label("labels.parquet", "A"), label("t2", "B")];
    bundle.write_labels(&labels, Trust::default()).unwrap();
    for trial in odd {
        bundle.revoke(trial, "asked").unwrap();
    }
    let deleted = bundle.delete_withdrawn().unwrap();
    assert_eq!((deleted.trials, deleted.artifacts), (4, vec![]));
    let tables = bundle.tables().unwrap();
    assert_eq!(tables.assignments.len(), 5);
    assert_eq!(tables.labels, [label("t2", "B")]);
}

#[test]
fn line_ends_do_not_change_a_study_toml() {
    let (_folder, bundle) = empty_study();
    let path = bundle.root().join("study.toml");
    for ends in ["\r\n", "\n"] {
        fs::write(&path, STUDY.replace('\n', ends)).unwrap();
        assert_eq!(bundle.study().unwrap().primary, "order_v1@800");
    }
}

#[test]
fn a_study_cannot_switch_between_steps_and_times() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let in_steps = STUDY.replace("cutoffs_ms", "cutoffs_steps");
    fs::write(bundle.root().join("study.toml"), &in_steps).unwrap();
    let error = bundle.load_newest().unwrap_err().to_string();
    assert!(error.contains("step_order"), "{error}");
}

#[test]
fn splits_keep_the_settings_that_made_them() {
    let (_folder, bundle) = empty_study();
    let rows = [common::split("t1", "g", SplitRole::Fit)];
    for made_with in [Some(json!({"seed": 7, "group_by": ["platform"]})), None] {
        bundle.write_splits(&rows, made_with.clone()).unwrap();
        assert_eq!(bundle.manifest().unwrap().splits_made_with, made_with);
    }
}

#[test]
fn a_study_that_cannot_run_is_refused_with_a_reason() {
    for (old, new, reason) in [
        (
            "order_v1",
            "nonsense_v9",
            "study.toml: views[0] must be one of counts_v1, ",
        ),
        (
            "\"model_family\"",
            "\"runner\"",
            "claim = 'runner' is not supported",
        ),
        (
            "\"agent\"\nclaim = \"model_family\"",
            "\"enrolled_continuity\"\nclaim = \"enrolled_continuity\"",
            "cannot run as a study yet; in Python, halbrand.hollin.RobustContinuityComparator \
             compares enrolled profiles directly",
        ),
        (
            "order_v1",
            "timing_v1",
            "timing_v1 measures time, so it needs cutoffs_ms",
        ),
    ] {
        let mut study = STUDY.replace(old, new);
        if new == "timing_v1" {
            study = study.replace("cutoffs_ms", "cutoffs_steps");
        }
        let folder = tempfile::tempdir().unwrap();
        let new = NewStudy {
            revision: "r",
            owner: "o",
            scope: "s",
        };
        let error = Bundle::create(folder.path(), &study, new).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }
}

#[test]
fn a_study_toml_that_nobody_could_read_makes_no_study() {
    let create = |size: usize| {
        let folder = tempfile::tempdir().unwrap();
        let study = STUDY.to_owned() + &"#".repeat(size - STUDY.len());
        let new = NewStudy {
            revision: "r",
            owner: "o",
            scope: "s",
        };
        Bundle::create(folder.path(), &study, new).map(|bundle| bundle.study().unwrap())
    };
    let most = 1 << 20;
    create(most).unwrap();
    assert_eq!(
        create(most + 1).unwrap_err().to_string(),
        "study.toml cannot be stored: it is larger than 1 MiB, the most that Halbrand reads"
    );
}

/// The rows of a table as text, with every column that is stored.
fn rows(root: &Path, table: &str) -> Vec<String> {
    let file = fs::File::open(root.join(table)).unwrap();
    let reader = SerializedFileReader::new(file).unwrap();
    let rows = reader.get_row_iter(None).unwrap();
    rows.map(|row| row.unwrap().to_string()).collect()
}

#[test]
fn withdrawn_trials_can_be_deleted_from_a_study_with_columns_of_a_newer_version() {
    let newer = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/bundles/with-newer-columns"
    );
    let folder = tempfile::tempdir().unwrap();
    lay_out(folder.path(), &files(Path::new(newer)));
    let bundle = Bundle::at(folder.path());
    let of = |trials: &[&str], rows: &[String]| -> Vec<String> {
        let starts: Vec<_> = trials
            .iter()
            .map(|t| format!("{{trial_id: \"{t}\""))
            .collect();
        let ours = |row: &&String| starts.iter().any(|start| row.starts_with(start));
        rows.iter().filter(ours).cloned().collect()
    };
    let tables = ["observations", "context", "labels", "outcomes"].map(|t| format!("{t}.parquet"));
    let before = tables.each_ref().map(|table| rows(folder.path(), table));
    let [assigned, splits] =
        ["assignments", "splits"].map(|t| rows(folder.path(), &format!("{t}.parquet")));
    assert!(assigned[2].contains("later_text: \"said by person-1\", later_small: -1"));

    bundle.revoke("person-1", "asked").unwrap();
    assert_eq!(bundle.withdrawn_trials().unwrap(), names(&["t1", "t3"]));
    assert_eq!(bundle.delete_withdrawn().unwrap().trials, 2);

    for (table, before) in tables.iter().zip(&before) {
        let (left, kept) = (rows(folder.path(), table), of(&["t2", "t4"], before));
        assert!(!kept.is_empty() && kept.len() < before.len());
        assert_eq!(left, kept, "{table}");
    }
    let left = rows(folder.path(), "assignments.parquet");
    assert_eq!(of(&["t2", "t4"], &left), of(&["t2", "t4"], &assigned));
    let redacted = |trial, block| {
        format!(
            "{{trial_id: \"{trial}\", block_id: \"{block}\", planned_role: \"known\", \
             source_revision: \"v1\", started_ms: 0, terminal_status: \"interrupted\", \
             reason: \"withdrawn\", participant_id: null, dropped_events: 0, later_text: null, \
             later_small: null, later_float: null, later_flag: null, later_time: null, \
             later_code: null, later_list: null, later_pair: null}}"
        )
    };
    assert_eq!(
        of(&["t1", "t3"], &left),
        [redacted("t1", "b0"), redacted("t3", "b1")]
    );
    let left = rows(folder.path(), "splits.parquet");
    let emptied = splits
        .iter()
        .map(|row| row.replace("\"said by person-1\"", "null"));
    assert_eq!(left, emptied.collect::<Vec<_>>());
    assert_ne!(left, splits);
    for (name, bytes) in files(folder.path()) {
        let mentions = bytes.windows(8).any(|w| w == b"person-1");
        assert_eq!(mentions, name == "withdrawal_ledger.json", "{name}");
    }

    // Nothing else reads such a study, because the columns could matter.
    let error = bundle.tables().unwrap_err().to_string();
    assert!(
        error.contains("does not know its column 'later_text'"),
        "{error}"
    );
}

#[test]
fn a_label_table_that_was_never_written_is_empty() {
    let (_folder, bundle) = empty_study();
    assert_eq!(bundle.records::<LabelRecord>().unwrap(), []);
    // A file that Halbrand did not write is not a table.
    fs::write(bundle.root().join("labels.parquet"), "x").unwrap();
    let error = bundle.records::<LabelRecord>().unwrap_err().to_string();
    assert_eq!(
        error,
        "labels.parquet is not recorded in manifest.json; write it with Halbrand"
    );
}
