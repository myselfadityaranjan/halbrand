//! What every command prints, as the files in `tests/commands` show it. Python checks the same files
//! with the command that pip installs. `tests/commands/rewrite.sh` writes them anew.
#![cfg(feature = "cli")]

use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use rayon::prelude::*;
use regex::{Captures, Regex};
use tempfile::tempdir;

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/commands");

/// The words of a command, as a shell reads them. Quotes keep spaces together.
fn words(line: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quote = None;
    for c in line.chars() {
        match quote {
            Some(end) if c == end => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == ' ' => words.push(String::new()),
            _ => words.last_mut().unwrap().push(c),
        }
    }
    words
}

/// Replaces what differs from one version or one computer to the next: the version, times,
/// checksums, and the last digits of long numbers.
fn without_noise(text: &str) -> String {
    static NOISE: LazyLock<Regex> = LazyLock::new(|| {
        let time = r"(?<time>\d{4}-\d\d-\d\dT[\d:.]+(?:Z|\+00:00))";
        let checksum = r"(?<sha256>\b[0-9a-f]{64}\b|\b[0-9a-f]{16}\b)";
        let number = r"(?<number>-?\d+\.\d{7,}(?:e-?\d+)?|-?\d+(?:\.\d+)?e-?\d+\b)";
        Regex::new(&format!("{time}|{checksum}|{number}")).unwrap()
    });
    let text = text.replace(env!("CARGO_PKG_VERSION"), "{version}");
    let plain = |found: &Captures| match (found.name("time"), found.name("number")) {
        (Some(_), _) => "{time}".to_owned(),
        (_, Some(number)) => format!("{:.6}", number.as_str().parse::<f64>().unwrap()),
        _ => "{sha256}".to_owned(),
    };
    NOISE.replace_all(&text, plain).into_owned()
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Runs every command of a transcript in a folder of its own, and writes down what it printed.
fn replay(transcript: &str) -> String {
    let folder = tempdir().unwrap();
    copy(&Path::new(FOLDER).join("files"), folder.path());
    let mut found = String::new();
    for line in transcript.lines().filter(|line| line.starts_with("$ ")) {
        let words = words(line.strip_prefix("$ halbrand").unwrap());
        let mut command = Command::new(env!("CARGO_BIN_EXE_halbrand"));
        command.args(&words[1..]).current_dir(folder.path());
        let done = command.output().unwrap();
        let [out, err] = [done.stdout, done.stderr].map(|text| String::from_utf8(text).unwrap());
        writeln!(found, "{line}").unwrap();
        found += &without_noise(&out);
        for line in without_noise(&err).lines() {
            writeln!(found, "! {line}").unwrap();
        }
        match done.status.code() {
            Some(0) => found.push('\n'),
            code => writeln!(found, "[exit {}]\n", code.unwrap()).unwrap(),
        }
    }
    found
}

fn transcripts() -> Vec<PathBuf> {
    let files = fs::read_dir(FOLDER).unwrap();
    let files = files.map(|file| file.unwrap().path());
    files
        .filter(|path| path.extension().is_some_and(|name| name == "txt"))
        .collect()
}

#[test]
fn every_command_prints_what_its_file_shows() {
    let rewrite = std::env::var_os("HALBRAND_REWRITE").is_some();
    let wrong = transcripts().into_par_iter().filter_map(|path| {
        let expected = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        let found = replay(&expected);
        if rewrite {
            fs::write(&path, &found).unwrap();
            return None;
        }
        let mut lines = found.lines().zip(expected.lines()).enumerate();
        let first = lines.find(|(_, (found, expected))| found != expected);
        let (line, (now, before)) = match first {
            Some((i, lines)) => (i + 1, lines),
            None if found == expected => return None,
            None => (0, ("another number of lines", "")),
        };
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        Some(format!(
            "{name}, line {line}\n  now:    {now}\n  before: {before}"
        ))
    });
    let wrong: Vec<String> = wrong.collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Each command of the transcripts, with what follows it.
fn commands() -> Vec<(String, String)> {
    let mut found = Vec::new();
    for path in transcripts() {
        let text = fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        for part in text.split("$ halbrand").skip(1) {
            let (command, printed) = part.split_once('\n').unwrap();
            found.push((command.trim().to_owned(), printed.to_owned()));
        }
    }
    found
}

#[test]
fn json_is_one_object_that_names_its_command() {
    let mut seen = BTreeSet::new();
    for (command, printed) in commands() {
        if !command.contains("--json") || printed.contains("[exit 2]") {
            continue;
        }
        let json = printed.split("\n[exit").next().unwrap();
        let object: serde_json::Value = serde_json::from_str(json).expect(&command);
        assert_eq!(object["format"], 1, "{command}");
        let name = command.split(' ').next().unwrap();
        assert_eq!(object["command"], name);
        seen.insert(name.to_owned());
    }
    let all = "audit check compare diff fit import new plan report test withdraw";
    assert_eq!(Vec::from_iter(seen).join(" "), all);
}

#[test]
fn a_text_fits_on_one_screen() {
    for (command, printed) in commands() {
        if ["json", "markdown", "md"]
            .iter()
            .any(|w| command.ends_with(w))
        {
            continue;
        }
        let lines = printed.trim_end().lines();
        let lines: Vec<&str> = lines.filter(|line| !line.starts_with("! ")).collect();
        assert!(lines.len() <= 40, "{command} prints {} lines", lines.len());
        let widest = lines.iter().map(|line| line.chars().count()).max();
        assert!(widest.unwrap_or(0) <= 100, "{command}");
    }
}

#[test]
fn a_mistake_is_one_line_that_says_error() {
    let mistakes = commands()
        .into_iter()
        .filter(|(_, printed)| printed.contains("[exit 2]"));
    for (command, printed) in mistakes {
        // These show the whole help, or lines to put into a file.
        if command.is_empty() || command.contains("unknown-tools") {
            continue;
        }
        let lines: Vec<&str> = printed.trim_end().lines().collect();
        assert_eq!(lines.len(), 2, "{command}: {printed}");
        assert!(lines[0].starts_with("! error: "), "{command}: {printed}");
    }
}
