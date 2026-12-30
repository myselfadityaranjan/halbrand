//! The commands on the pages of the documentation work, and print what the page shows.
//!
//! `<!-- run -->` before a block of commands has them run here, one after the other in one folder
//! for each page. `<!-- printed -->` before a later block compares that with what the last command
//! prints. A line `...` stands for any number of lines.
#![cfg(feature = "cli")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use halbrand::demo;
use tempfile::tempdir;

fn pages() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let docs = fs::read_dir(root.join("docs")).unwrap();
    let docs = docs.map(|file| file.unwrap().path());
    let mut pages: Vec<PathBuf> = docs
        .filter(|path| path.extension().is_some_and(|name| name == "md"))
        .collect();
    pages.push(root.join("README.md"));
    pages.sort();
    pages
}

/// What is inside the block that `text` starts with, and what follows it.
fn block(text: &str) -> (&str, &str) {
    let (_, inside) = text.split_once("```").unwrap();
    let (_, inside) = inside.split_once('\n').unwrap();
    inside.split_once("\n```\n").unwrap()
}

/// Whether a page shows this, apart from the lines that it leaves out.
fn shows(page: &str, printed: &str) -> bool {
    let page: Vec<&str> = page.trim().lines().collect();
    let parts: Vec<String> = page
        .split(|line| *line == "...")
        .map(|part| part.join("\n").trim().to_owned())
        .collect();
    let printed = format!("\n{}\n", printed.trim());
    let mut rest = &*printed;
    for (i, part) in parts
        .iter()
        .enumerate()
        .filter(|(_, part)| !part.is_empty())
    {
        let part = format!("\n{part}\n");
        match rest.find(&part) {
            Some(at) if i > 0 || at == 0 => rest = &rest[at + part.len() - 1..],
            _ => return false,
        }
    }
    parts.last().is_some_and(|last| last.is_empty()) || rest == "\n"
}

/// Runs one line of a page and returns what it prints.
fn run(line: &str, folder: &Path) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(
        words[0], "halbrand",
        "only halbrand can be run here: {line}"
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_halbrand"));
    let done = command
        .args(&words[1..])
        .current_dir(folder)
        .output()
        .unwrap();
    let problem = String::from_utf8_lossy(&done.stderr);
    assert!(
        matches!(done.status.code(), Some(0 | 3 | 4)),
        "{line}: {problem}"
    );
    String::from_utf8(done.stdout).unwrap()
}

/// Runs what a page marks, and returns how many blocks it compared.
fn follow(page: &str) -> usize {
    let folder = tempdir().unwrap();
    // What a page takes for granted. Some pages make it themselves.
    if !page.contains("--traces traces\n") {
        demo::write_traces(demo::DEFAULT_SEED, &folder.path().join("traces")).unwrap();
        if !page.contains("--out study.hb\n") {
            run("halbrand import traces --out study.hb", folder.path());
        }
    }
    let mut compared = 0;
    for part in page.split("<!-- run -->\n").skip(1) {
        let (commands, after) = block(part);
        let mut printed = String::new();
        for line in commands.lines() {
            printed = run(line, folder.path());
        }
        if let Some((_, after)) = after.split_once("<!-- printed -->\n") {
            let shown = block(after).0;
            assert!(
                shows(shown, &printed),
                "{commands}\nprints this now:\n{printed}"
            );
            compared += 1;
        }
    }
    compared
}

#[test]
fn the_commands_on_every_page_print_what_it_shows() {
    let mut compared = 0;
    for path in pages() {
        let page = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        if page.contains("<!-- run -->") {
            println!("{}", path.display());
            compared += follow(&page);
        }
    }
    assert!(compared >= 2, "only {compared} blocks were compared");
}

#[test]
fn a_page_may_only_leave_lines_out() {
    let printed = "a\nb\n\nc\nd\n";
    for page in [
        "a\nb\n\nc\nd",
        "a\n...\nd",
        "...\nc\nd",
        "a\nb\n...",
        "...\nb\n...\nd\n",
    ] {
        assert!(shows(page, printed), "{page}");
    }
    for page in [
        "a",
        "b\n\nc\nd",
        "a\nc\nd",
        "d\n...\na",
        "a\n...\nx\n...\nd",
        "...\nc",
    ] {
        assert!(!shows(page, printed), "{page}");
    }
}
