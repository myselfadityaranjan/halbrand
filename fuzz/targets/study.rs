//! A study in which one file was replaced by something else, with a checksum that fits. The first
//! byte says which file.

#![no_main]

use std::path::PathBuf;
use std::sync::LazyLock;
use std::{fs, panic};

use halbrand::Study;
use halbrand_anor::sha256_hex;
use libfuzzer_sys::{fuzz_target, Corpus};
use serde_json::Value;
use tempfile::TempDir;

const FILES: [&str; 8] = [
    "assignments.parquet",
    "observations.parquet",
    "context.parquet",
    "labels.parquet",
    "splits.parquet",
    "withdrawal_ledger.json",
    "study.toml",
    "manifest.json",
];

struct Folder {
    root: TempDir,
    originals: Vec<Vec<u8>>,
    manifest: Value,
}

static FOLDER: LazyLock<Folder> = LazyLock::new(|| {
    // The parquet crate and those it uses panic on some damaged files, and Halbrand catches that.
    // The usual hook would end the fuzzing nevertheless. A panic that nobody catches still ends it.
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let dependency = |at: &panic::Location| at.file().contains("/registry/src/");
        if !info.location().is_some_and(dependency) {
            usual(info);
        }
    }));
    let study = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/bundles/written-by-pyarrow");
    let originals: Vec<Vec<u8>> = FILES
        .iter()
        .map(|name| fs::read(study.join(name)).unwrap())
        .collect();
    let root = tempfile::tempdir().unwrap();
    for (name, bytes) in FILES.iter().zip(&originals) {
        fs::write(root.path().join(name), bytes).unwrap();
    }
    let mut manifest: Value = serde_json::from_slice(&originals[7]).unwrap();
    let sums = manifest["artifact_checksums"].as_object_mut().unwrap();
    sums.retain(|name, _| FILES.contains(&name.as_str()));
    Folder {
        root,
        originals,
        manifest,
    }
});

fuzz_target!(|input: &[u8]| -> Corpus {
    let Some((&which, bytes)) = input.split_first() else {
        return Corpus::Reject;
    };
    let which = usize::from(which) % FILES.len();
    let folder = &*FOLDER;
    let root = folder.root.path();
    let mut manifest = folder.manifest.clone();
    fs::write(root.join(FILES[which]), bytes).unwrap();
    if FILES[which] != "manifest.json" {
        manifest["artifact_checksums"][FILES[which]] = sha256_hex(bytes).into();
        if FILES[which] == "study.toml" {
            manifest["study_sha256"] = sha256_hex(bytes).into();
        }
        fs::write(root.join("manifest.json"), manifest.to_string()).unwrap();
    }
    let study = Study::open(root);
    let _ = study.bundle().load();
    let _ = study.bundle().tables();
    let _ = study.bundle().check_trials();
    fs::write(root.join(FILES[which]), &folder.originals[which]).unwrap();
    Corpus::Keep
});
