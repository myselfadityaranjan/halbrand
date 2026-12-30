//! The commands on the pages of the documentation work, and print what the page shows.
//!
//! The line above a block of commands says `<!-- run -->`, and they are run here, one after the
//! other in one folder for each page. The line above a later block of text says `<!-- printed -->`,
//! and it is compared with what the last command prints. There, a line `...` stands for any number
//! of lines. If that is not possible, the page says `<!-- not run: why -->` or
//! `<!-- not printed: why -->`.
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

/// A block of code on a page.
struct Block<'a> {
    /// The line above it.
    above: &'a str,
    /// Its language, and sometimes a title.
    kind: &'a str,
    text: String,
}

fn blocks(page: &str) -> Vec<Block<'_>> {
    let mut found = Vec::new();
    let mut above = "";
    let mut lines = page.lines();
    while let Some(line) = lines.next() {
        if let Some(kind) = line.strip_prefix("```") {
            let inside = lines.by_ref().take_while(|line| *line != "```");
            let text = inside.map(|line| format!("{line}\n")).collect();
            found.push(Block { above, kind, text });
        }
        above = line;
    }
    found
}

impl Block<'_> {
    fn has_commands(&self) -> bool {
        let is_command = |line: &str| line.starts_with("halbrand ");
        ["sh", "bash"].contains(&self.kind) && self.text.lines().any(is_command)
    }

    /// The name of the file that a page shows.
    fn file(&self) -> Option<&str> {
        let (language, title) = self.kind.split_once(" title=")?;
        ["json", "toml"]
            .contains(&language)
            .then(|| title.trim_matches('"'))
    }

    /// Whether the line above asks for something. Fails if it says neither this nor why not.
    fn asks_to_be(&self, what: &str) -> Result<bool, String> {
        if self.above == format!("<!-- {what} -->") {
            return Ok(true);
        }
        let why = self.above.strip_prefix(&format!("<!-- not {what}: "));
        match why.and_then(|why| why.strip_suffix(" -->")) {
            Some(why) if !why.trim().is_empty() => Ok(false),
            _ => Err(format!(
                "write <!-- {what} --> or <!-- not {what}: why --> above this:\n{}",
                self.text
            )),
        }
    }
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
    let (line, file) = match line.split_once(" > ") {
        Some((line, file)) => (line, Some(file)),
        None => (line, None),
    };
    let words: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(
        words[0], "halbrand",
        "only halbrand can be run here: {line}"
    );
    // A page may show several ways to make the same study.
    if let Some(at) = words.iter().position(|word| *word == "--out") {
        let _ = fs::remove_dir_all(folder.join(words[at + 1]));
    }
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
    if let Some(file) = file {
        fs::write(folder.join(file), &done.stdout).unwrap();
        return String::new();
    }
    String::from_utf8(done.stdout).unwrap()
}

/// Makes the traces and the study that pages take for granted, if a page does not make them.
fn prepare(page: &str, folder: &Path) {
    if !page.contains("--traces traces\n") {
        demo::write_traces(demo::DEFAULT_SEED, &folder.join("traces")).unwrap();
        if !page.contains("--out study.hb\n") {
            run("halbrand import traces --out study.hb", folder);
        }
    }
    // Two versions of an agent.
    let made = tempdir().unwrap();
    demo::write_traces(demo::DEFAULT_SEED, &made.path().join("all")).unwrap();
    for (name, agent) in [("traces-old", "careful"), ("traces-new", "quick")] {
        for harness in ["editor", "terminal"] {
            let target = folder.join(name).join(harness);
            fs::create_dir_all(&target).unwrap();
            let runs = made.path().join("all").join(harness).join(agent);
            fs::rename(runs, target.join(agent)).unwrap();
        }
    }
}

/// Runs in a folder what is on a page, and returns how many blocks it compared.
fn follow(page: &str, folder: &Path) -> Result<usize, String> {
    // What the last command printed, if it was run.
    let mut printed = None;
    let mut commands = String::new();
    let mut compared = 0;
    for block in blocks(page) {
        if let Some(file) = block.file() {
            fs::write(folder.join(file), &block.text).unwrap();
        } else if block.has_commands() {
            commands.clone_from(&block.text);
            printed = None;
            if block.asks_to_be("run")? {
                for line in commands.lines() {
                    printed = Some(run(line, folder));
                }
            }
        } else if block.kind.starts_with("text")
            && !commands.is_empty()
            && block.asks_to_be("printed")?
        {
            let printed = printed
                .as_ref()
                .ok_or_else(|| format!("this was not run:\n{commands}"))?;
            if !shows(&block.text, printed) {
                return Err(format!("{commands}prints this now:\n{printed}"));
            }
            compared += 1;
        }
    }
    Ok(compared)
}

#[test]
fn the_commands_on_every_page_print_what_it_shows() {
    let mut compared = 0;
    for path in pages() {
        let page = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        // The README says nothing about its blocks yet.
        if path.ends_with("README.md") && !page.contains("<!-- run -->") {
            continue;
        }
        if blocks(&page).iter().any(Block::has_commands) {
            let folder = tempdir().unwrap();
            prepare(&page, folder.path());
            let found = follow(&page, folder.path());
            compared += found.unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        }
    }
    assert!(compared >= 3, "only {compared} blocks were compared");
}

#[test]
fn a_page_has_to_say_what_becomes_of_each_block() {
    let folder = tempdir().unwrap();
    let follow = |page: &str| follow(page, folder.path());
    let command = "```sh\nhalbrand --version\n```\n";
    let text = "```text\n...\nx\n```\n";
    let run = format!("<!-- run -->\n{command}");
    for (page, expected) in [
        (
            command.to_owned(),
            "write <!-- run --> or <!-- not run: why --> above this",
        ),
        (
            format!("<!-- not run:  -->\n{command}"),
            "write <!-- run -->",
        ),
        (
            format!("{run}\n{text}"),
            "write <!-- printed --> or <!-- not printed: why -->",
        ),
        (
            format!("{run}\n<!-- printed -->\n{text}"),
            "prints this now:\nhalbrand",
        ),
        (
            format!("<!-- not run: an example -->\n{command}<!-- printed -->\n{text}"),
            "this was not run",
        ),
    ] {
        let why = follow(&page).unwrap_err();
        assert!(why.contains(expected), "{page}: {why}");
    }
    let page = format!("{text}\n{run}\n<!-- not printed: an example -->\n{text}");
    assert_eq!(follow(&page), Ok(0));
    assert_eq!(
        follow(&format!("{run}<!-- printed -->\n```text\n...\n```\n")),
        Ok(1)
    );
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
