//! Small studies for the tests.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::rc::Rc;

use halbrand_anor::{
    sha256_hex, AssignmentRecord, ClockDomain, ContextRecord, InputMode, LabelRecord, LabelSource,
    ObservationRecord, OutcomeRecord, PhysicalUnit, PlannedRole, SourceGranularity, TerminalStatus,
};
use halbrand_bundle::for_tests::before_each_change;
use halbrand_bundle::{Bundle, NewStudy, Trust};
use halbrand_westfold::{SplitRole, TrialSplitRow};
use serde_json::Value;
use tempfile::TempDir;

pub const STUDY: &str = r#"version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
views = ["order_v1"]
cutoffs_ms = [800]
primary = "order_v1@800"
"#;

pub fn new_study(root: &Path) -> Bundle {
    let new = NewStudy {
        revision: "rev-01",
        owner: "someone",
        scope: "research_only",
    };
    Bundle::create(root, STUDY, new).unwrap()
}

pub fn empty_study() -> (TempDir, Bundle) {
    let folder = tempfile::tempdir().unwrap();
    let bundle = new_study(&folder.path().join("s.hb"));
    (folder, bundle)
}

pub fn assignment(trial: &str, participant: Option<&str>) -> AssignmentRecord {
    AssignmentRecord {
        trial_id: trial.into(),
        block_id: "b0".into(),
        planned_role: PlannedRole::Known,
        source_revision: "v1".into(),
        started_ms: 0,
        terminal_status: TerminalStatus::Completed,
        reason: None,
        participant_id: participant.map(Into::into),
        dropped_events: 0,
    }
}

pub fn observation(trial: &str, seq: u64) -> ObservationRecord {
    let time = 100 * i64::try_from(seq).unwrap();
    ObservationRecord {
        trial_id: trial.into(),
        stream_id: "main".into(),
        seq,
        event_kind: "read".into(),
        occurred_ms: time,
        available_ms: time + 10,
        device_ms: None,
        clock_domain: ClockDomain::ServiceAvailability,
        unit: PhysicalUnit::Count,
        value: None,
        dx: None,
        dy: None,
        segment_id: 0,
        input_mode: InputMode::Programmatic,
        quality_flags: vec![],
        revision: 1,
    }
}

pub fn context(trial: &str) -> ContextRecord {
    ContextRecord {
        trial_id: trial.into(),
        task_lineage: "task".into(),
        application_family: "default".into(),
        runner: "X".into(),
        input_mode: InputMode::Programmatic,
        condition: "default".into(),
        platform: String::new(),
        protocol: String::new(),
        source_granularity: SourceGranularity::EventStream,
        factors: BTreeMap::new(),
    }
}

pub fn label(trial: &str, target: &str) -> LabelRecord {
    LabelRecord {
        trial_id: trial.into(),
        interval_start_ms: 0,
        interval_end_ms: 0,
        target: target.into(),
        source: LabelSource::VerifiedLab,
        confidence: 1.0,
        segment_id: None,
    }
}

pub fn split(trial: &str, group: &str, role: SplitRole) -> TrialSplitRow {
    TrialSplitRow {
        trial_id: trial.into(),
        group_id: group.into(),
        role,
        excluded_reason: None,
    }
}

pub fn outcome(trial: &str) -> OutcomeRecord {
    OutcomeRecord {
        trial_id: trial.into(),
        score: Some(0.5),
        solved: None,
        cost_usd: None,
    }
}

/// Two trials of two people, with a model of the first and a report of the second.
pub fn small_study(bundle: &Bundle) {
    let trials = [
        assignment("t1", Some("person-1")),
        assignment("t2", Some("person-2")),
    ];
    bundle.write_assignments(&trials).unwrap();
    let events = [
        observation("t1", 0),
        observation("t1", 1),
        observation("t2", 0),
    ];
    bundle.write_observations(&events).unwrap();
    bundle
        .write_context(&[context("t1"), context("t2")])
        .unwrap();
    let labels = [label("t1", "A"), label("t2", "B")];
    bundle.write_labels(&labels, Trust::default()).unwrap();
    bundle.write_model("m", "{}\n", &names(&["t1"])).unwrap();
    bundle
        .write_report("r.json", "{}\n", &names(&["t2"]))
        .unwrap();
}

/// The small study with splits and outcomes.
pub fn full_study(bundle: &Bundle) {
    small_study(bundle);
    let outcomes = [outcome("t1"), outcome("t2")];
    bundle.write_outcomes(&outcomes).unwrap();
    let splits = [
        split("t1", "g", SplitRole::Fit),
        split("t2", "g", SplitRole::Fit),
    ];
    bundle.write_splits(&splits, None).unwrap();
}

pub fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// Every file of a folder with its bytes, except the lock. A missing folder has none.
pub fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = Vec::from_iter(folder.exists().then(|| folder.to_owned()));
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(folder).unwrap().to_string_lossy();
                found.insert(name.replace('\\', "/"), fs::read(&path).unwrap());
            }
        }
    }
    found.remove(".lock");
    found
}

/// What a program leaves in a folder if it is killed at any moment of `work`, in order. The last
/// one is what it leaves when it is done.
pub fn states_during<T>(
    folder: &Path,
    work: impl FnOnce() -> T,
) -> (T, Vec<BTreeMap<String, Vec<u8>>>) {
    let states = Rc::new(RefCell::new(Vec::new()));
    let (seen, place) = (Rc::clone(&states), folder.to_owned());
    let done = before_each_change(move || seen.borrow_mut().push(files(&place)), work);
    let mut states = states.take();
    states.push(files(folder));
    states.dedup();
    (done, states)
}

/// Writes a folder that holds exactly these files.
pub fn lay_out(folder: &Path, files: &BTreeMap<String, Vec<u8>>) {
    if folder.exists() {
        fs::remove_dir_all(folder).unwrap();
    }
    for (name, bytes) in files {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

/// Makes the manifest say that a file is supposed to be as it is.
pub fn record_checksum(bundle: &Bundle, name: &str, bytes: &[u8]) {
    let path = bundle.root().join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["artifact_checksums"][name] = sha256_hex(bytes).into();
    fs::write(&path, manifest.to_string()).unwrap();
}
