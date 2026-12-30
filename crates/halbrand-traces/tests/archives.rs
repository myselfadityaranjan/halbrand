//! Logs of Inspect as it writes them by default: ZIP files with a part for each sample.

use std::fs;
use std::io::Write as _;
use std::sync::LazyLock;

use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use halbrand_traces::{read_folder, Found, ImportError, Run, ToolMap};
use proptest::prelude::*;
use ruzstd::encoding::{compress_to_vec, CompressionLevel};
use serde_json::{json, Value};
use tempfile::TempDir;

const STORED: u16 = 0;
const DEFLATED: u16 = 8;
const ZSTD: u16 = 93;

/// One part of a ZIP file, with all that can be wrong about it.
#[derive(Clone)]
struct Part {
    name: String,
    method: u16,
    flags: u16,
    checksum: u32,
    size: u32,
    packed: Vec<u8>,
}

fn part(name: &str, content: &str, method: u16) -> Part {
    let mut checksum = Crc::new();
    checksum.update(content.as_bytes());
    let packed = match method {
        DEFLATED => {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(content.as_bytes()).unwrap();
            encoder.finish().unwrap()
        }
        ZSTD => compress_to_vec(content.as_bytes(), CompressionLevel::Fastest),
        _ => content.as_bytes().to_vec(),
    };
    Part {
        name: name.to_owned(),
        method,
        flags: 0,
        checksum: checksum.sum(),
        size: content.len() as u32,
        packed,
    }
}

/// Writes a ZIP file as its specification says.
fn zip(parts: &[Part]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for part in parts {
        let at = out.len() as u32;
        let mut about = Vec::new();
        for number in [20, part.flags, part.method, 0, 0] {
            about.extend(u16::to_le_bytes(number));
        }
        for number in [part.checksum, part.packed.len() as u32, part.size] {
            about.extend(number.to_le_bytes());
        }
        about.extend((part.name.len() as u16).to_le_bytes());
        about.extend([0, 0]);
        out.extend([b"PK\x03\x04", &*about, part.name.as_bytes(), &part.packed].concat());
        list.extend([b"PK\x01\x02\x14\x00", &*about, &[0; 10], &at.to_le_bytes()].concat());
        list.extend(part.name.as_bytes());
    }
    let (at, count) = (out.len() as u32, parts.len() as u16);
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([count.to_le_bytes(), count.to_le_bytes()].concat());
    out.extend([(list.len() as u32).to_le_bytes(), at.to_le_bytes()].concat());
    out.extend([0, 0]);
    out
}

fn log() -> Value {
    serde_json::from_str(include_str!("fixtures/inspect.json")).unwrap()
}

/// The parts that Inspect writes for a log.
fn parts(log: &Value, method: u16) -> Vec<Part> {
    let mut header = log.clone();
    let samples = header.as_object_mut().unwrap().remove("samples").unwrap();
    let start = json!({"version": 2, "eval": log["eval"], "plan": {}});
    let mut parts = vec![part("_journal/start.json", &start.to_string(), method)];
    for sample in samples.as_array().unwrap() {
        let id = sample["id"]
            .as_str()
            .map_or(sample["id"].to_string(), str::to_owned);
        let name = format!("samples/{id}_epoch_{}.json", sample["epoch"]);
        parts.push(part(&name, &sample.to_string(), method));
    }
    parts.push(part("summaries.json", "[]", method));
    parts.push(part("header.json", &header.to_string(), method));
    parts
}

fn read(name: &str, content: &[u8]) -> Result<Found, ImportError> {
    let root = TempDir::new().unwrap();
    fs::write(root.path().join(name), content).unwrap();
    read_folder(root.path(), &"*".parse().unwrap(), &ToolMap::default())
}

/// The runs without what says how the file was packed, by their task and repeat.
fn runs(found: Found) -> Vec<Run> {
    let runs = found.runs.into_iter().map(|run| Run {
        file: String::new(),
        content_sha256: None,
        ..run
    });
    let mut runs: Vec<Run> = runs.collect();
    runs.sort_by_key(|run| (run.task.clone(), run.repeat.clone()));
    runs
}

fn from_json(log: &Value) -> Vec<Run> {
    runs(read("a.json", log.to_string().as_bytes()).unwrap())
}

fn from_zip(parts: &[Part]) -> Vec<Run> {
    runs(read("a.eval", &zip(parts)).unwrap())
}

/// Why each run failed, by its task and repeat.
fn problems(runs: &[Run]) -> Vec<(&str, Option<&str>, &str)> {
    let failed = runs.iter().filter_map(|run| {
        let problem = run.trace.as_ref().err()?;
        Some((&*run.task, run.repeat.as_deref(), &**problem))
    });
    failed.collect()
}

#[test]
fn a_packed_log_says_the_same_as_its_json() {
    let expected = from_json(&log());
    assert_eq!(expected.len(), 4);
    for method in [STORED, DEFLATED, ZSTD] {
        assert_eq!(from_zip(&parts(&log(), method)), expected, "{method}");
    }
}

/// The C library of zstd wrote this file.
#[test]
fn a_log_that_another_program_packed_can_be_read() {
    let packed = include_bytes!("fixtures/inspect_zstd.eval");
    let found = read("a.eval", packed).unwrap();
    assert_eq!(runs(found), from_json(&log()));
}

/// The checksum finds copies, however they are packed.
#[test]
fn copies_are_known_by_what_they_hold() {
    let sha256 = |parts: &[Part]| {
        let found = read("a.eval", &zip(parts)).unwrap();
        found.runs[0].content_sha256.clone().unwrap()
    };
    let packed = sha256(&parts(&log(), DEFLATED));
    assert_eq!(packed, sha256(&parts(&log(), ZSTD)));
    let mut other = log();
    other["samples"][0]["epoch"] = json!(7);
    assert_ne!(packed, sha256(&parts(&other, DEFLATED)));
}

#[test]
fn a_log_that_was_cut_off_has_the_samples_that_were_done() {
    let mut parts = parts(&log(), DEFLATED);
    parts.retain(|part| part.name != "header.json" && part.name != "summaries.json");
    let mut expected = from_json(&log());
    assert_eq!(from_zip(&parts), expected);
    parts.retain(|part| part.name != "samples/8_epoch_1.json");
    expected.retain(|run| run.task != "shop/8");
    assert_eq!(expected.len(), 3);
    assert_eq!(from_zip(&parts), expected);
}

/// Inspect adds a part again if it changes, and does not take the old one out.
#[test]
fn the_last_part_with_a_name_counts() {
    let mut changed = log();
    changed["samples"][0]["scores"] = json!({"match": {"value": "I"}});
    let new = parts(&changed, DEFLATED);
    let twice = [parts(&log(), DEFLATED), new].concat();
    assert_eq!(from_zip(&twice), from_json(&changed));
    assert_ne!(from_json(&changed), from_json(&log()));
}

#[test]
fn a_damaged_sample_is_one_failed_run() {
    type Damage = fn(&mut Part);
    let damage: [(&str, Damage); 7] = [
        ("Invalid checksum", |part| part.checksum ^= 1),
        ("Invalid size", |part| part.size += 1),
        ("Invalid size", |part| part.size -= 1),
        ("it is encrypted", |part| part.flags = 1),
        ("a way that Halbrand does not know", |part| part.method = 12),
        ("it holds more in one piece", |part| part.size = 600 << 20),
        ("it is not valid JSON", |sample| {
            *sample = part(&sample.name, "{\"id\": ", DEFLATED);
        }),
    ];
    for method in [DEFLATED, ZSTD] {
        for (expected, damage) in &damage {
            let mut parts = parts(&log(), method);
            let place = parts
                .iter()
                .position(|part| part.name == "samples/shop-7_epoch_2.json");
            damage(&mut parts[place.unwrap()]);
            let found = from_zip(&parts);
            assert_eq!(found.len(), 4);
            let problems = problems(&found);
            assert_eq!(problems.len(), 2, "{problems:?}");
            let (task, repeat, problem) = problems[1];
            assert_eq!((task, repeat), ("shop/shop-7", Some("2")));
            let start = "its part samples/shop-7_epoch_2.json cannot be read: ";
            assert!(
                problem.starts_with(start) && problem.contains(expected),
                "{problem}"
            );
            // That sample has an error of its own.
            assert_eq!(problems[0].0, "shop/9");
            assert_eq!(found[3].harness, "react");
            assert_eq!(found[3].agent, "example/model-a");
        }
    }
}

#[test]
fn the_name_of_a_damaged_sample_can_look_like_an_epoch() {
    let mut log = log();
    log["samples"][0]["id"] = json!("a_epoch_3");
    log["samples"][0]["epoch"] = json!(2);
    let mut parts = parts(&log, DEFLATED);
    let name = "samples/a_epoch_3_epoch_2.json";
    let damaged = parts.iter_mut().find(|part| part.name == name).unwrap();
    damaged.checksum ^= 1;
    let found = from_zip(&parts);
    let problems = problems(&found);
    let is_named = |(task, repeat, _): &_| (*task, *repeat) == ("shop/a_epoch_3", Some("2"));
    assert!(problems.iter().any(is_named), "{problems:?}");
}

#[test]
fn a_file_that_does_not_say_which_runs_it_holds_is_refused() {
    let refused = |parts: &[Part]| read("a.eval", &zip(parts)).unwrap_err().to_string();
    let good = parts(&log(), DEFLATED);

    let mut nameless = good.clone();
    nameless[1] = part("samples/one.json", "{", DEFLATED);
    let problem = refused(&nameless);
    assert!(problem.contains("its part samples/one.json cannot be read: it is not valid JSON"));

    let mut headless = good.clone();
    headless.last_mut().unwrap().checksum ^= 1;
    let problem = refused(&headless);
    assert!(
        problem.contains("its part header.json cannot be read"),
        "{problem}"
    );

    headless
        .last_mut()
        .unwrap()
        .clone_from(&part("header.json", "{}", DEFLATED));
    let problem = refused(&headless);
    assert!(
        problem.contains("does not name the task and the model"),
        "{problem}"
    );

    let problem = refused(&[part("notes.txt", "x", STORED)]);
    assert!(problem.contains("A ZIP file that is not a log of Inspect cannot be read"));
    assert!(refused(&[]).contains("not a log of Inspect"));

    let bytes = zip(&good);
    let cut = read("a.eval", &bytes[..bytes.len() - 30]).unwrap_err();
    assert!(
        cut.to_string().contains("it is a damaged ZIP file"),
        "{cut}"
    );
    // The file says that it has one more part than it lists.
    let mut bytes = bytes;
    let end = bytes.len() - 12;
    bytes[end] += 1;
    let short = read("a.eval", &bytes).unwrap_err();
    assert!(
        short.to_string().contains("it is a damaged ZIP file"),
        "{short}"
    );
}

/// Each name is there twice: in front of its part, and in the list at the end.
#[test]
fn a_sample_with_a_damaged_name_is_not_lost_without_a_word() {
    let good = zip(&parts(&log(), DEFLATED));
    let name = b"samples/";
    let places: Vec<usize> = (0..good.len())
        .filter(|at| good[*at..].starts_with(name))
        .collect();
    assert_eq!(places.len(), 8);
    for place in places {
        let mut bytes = good.clone();
        bytes[place] = b'S';
        let refused = read("a.eval", &bytes).unwrap_err().to_string();
        assert!(refused.contains("it is a damaged ZIP file (its part "));
        assert!(refused.contains(" has two names)"), "{refused}");
    }
}

#[test]
fn a_log_without_samples_says_how_it_ended() {
    let mut empty = log();
    empty["samples"] = json!([]);
    empty["status"] = json!("cancelled");
    let of = |name, content: &[u8]| {
        let root = TempDir::new().unwrap();
        fs::write(root.path().join(name), content).unwrap();
        fs::write(root.path().join("good.json"), log().to_string()).unwrap();
        let found = read_folder(root.path(), &"*".parse().unwrap(), &ToolMap::default());
        found.unwrap_err().to_string()
    };
    let packed = of("a.eval", &zip(&parts(&empty, DEFLATED)));
    assert!(packed.contains("the run ended with cancelled"), "{packed}");
    let json = of("a.json", empty.to_string().as_bytes());
    assert_eq!(packed.replace(".eval", ".json"), json);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// Whatever happens to a file, no run in it is lost, or read as something that it was not.
    #[test]
    fn damage_never_changes_what_ran(
        method in prop::sample::select(vec![DEFLATED, ZSTD]),
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..4),
        cut in prop::option::weighted(0.2, any::<prop::sample::Index>()),
    ) {
        let mut bytes = zip(&parts(&log(), method));
        for (place, byte) in &changes {
            let place = place.index(bytes.len());
            bytes[place] = *byte;
        }
        if let Some(cut) = cut {
            bytes.truncate(cut.index(bytes.len()));
        }
        static EXPECTED: LazyLock<Vec<Run>> = LazyLock::new(|| from_json(&log()));
        if let Ok(found) = read("a.eval", &bytes) {
            let runs = runs(found);
            // Two changes together can hide both names of a sample.
            prop_assert!(changes.len() > 1 || runs.len() == EXPECTED.len());
            for run in runs {
                prop_assert!(run.trace.is_err() || EXPECTED.contains(&run), "{run:?}");
            }
        }
    }

    #[test]
    fn no_parts_break_the_reader(
        name in "(samples/)?[a-z0-9_]{0,3}(_epoch_)?[0-9]{0,2}(\\.json)?",
        content in ".{0,40}",
        packed in prop::collection::vec(any::<u8>(), 0..60),
        method in prop::sample::select(vec![STORED, DEFLATED, ZSTD, 9, 99]),
        size in any::<u32>(),
        is_garbage in any::<bool>(),
    ) {
        let mut parts = parts(&log(), DEFLATED);
        let mut added = part(&name, &content, method);
        if is_garbage {
            (added.packed, added.size) = (packed, size);
        }
        parts.push(added);
        _ = read("a.eval", &zip(&parts));
    }
}
