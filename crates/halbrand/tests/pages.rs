//! The commands and the Rust code on the pages of the documentation work, and print what the page
//! shows. `tests/test_docs_python.py` does the same with Python.
//!
//! The line above a block of commands or of Rust says `<!-- run -->`, and it is run here, one after
//! the other in one folder for each page. The line above a later block of text says
//! `<!-- printed -->`, and it is compared with what the last command or the Rust code prints. There,
//! a line `...` stands for any number of lines. If that is not possible, the page says
//! `<!-- not run: why -->` or `<!-- not printed: why -->`.
#![cfg(feature = "cli")]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::LazyLock;

use halbrand::{demo, DiffOptions};
use halbrand_check::MIN_TASKS;
use halbrand_hollin::ScoreLimits;
use halbrand_page_blocks::BLOCKS;
use rayon::prelude::*;
use regex::Regex;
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
    if page.trim().is_empty() {
        return printed.trim().is_empty();
    }
    let page: Vec<&str> = page.trim().lines().collect();
    let parts: Vec<String> = page
        .split(|line| *line == "...")
        .map(|part| part.join("\n").trim_matches('\n').to_owned())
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

/// Says which block a process should run, and stands around what the block prints.
const BLOCK: &str = "HALBRAND_BLOCK";

/// Runs Rust code of a page in a process of its own, and returns what it prints.
fn run_rust(code: &str, folder: &Path) -> Result<String, String> {
    let known = BLOCKS
        .iter()
        .position(|(block, _)| *block == code.trim_end());
    let block = known.ok_or_else(|| format!("this was not compiled:\n{code}"))?;
    static NEW: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"Study::(?:import\([^,]+, |create\()"([^"]+)""#).unwrap());
    for study in NEW.captures_iter(code) {
        let _ = fs::remove_dir_all(folder.join(&study[1]));
    }
    let mut again = Command::new(std::env::current_exe().unwrap());
    again.args(["--exact", "a_block_of_rust", "--nocapture"]);
    again.env(BLOCK, block.to_string()).current_dir(folder);
    let done = again.output().unwrap();
    let said = String::from_utf8(done.stdout).unwrap();
    if !done.status.success() {
        let problem = String::from_utf8_lossy(&done.stderr);
        return Err(format!("{code}fails: {said}{problem}"));
    }
    let printed = said.split(BLOCK).nth(1).expect("what the block prints");
    Ok(printed.to_owned())
}

/// Only does something in the process that [`run_rust`] starts.
#[test]
fn a_block_of_rust() -> ExitCode {
    let Ok(block) = std::env::var(BLOCK) else {
        return ExitCode::SUCCESS;
    };
    print!("{BLOCK}");
    let done = BLOCKS[block.parse::<usize>().unwrap()].1();
    println!("{BLOCK}");
    done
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
        } else if block.kind == "rust" {
            commands.clone_from(&block.text);
            printed = None;
            if block.asks_to_be("run")? {
                printed = Some(run_rust(&block.text, folder)?);
            }
        } else if block.kind == "python" {
            // Another test looks at Python, and at what it prints.
            commands.clear();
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
fn the_commands_and_the_rust_code_on_every_page_print_what_it_shows() {
    let compared = pages().into_par_iter().map(|path| {
        let page = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        let is_run_here = |block: &Block| block.has_commands() || block.kind == "rust";
        if !blocks(&page).iter().any(is_run_here) {
            return 0;
        }
        let folder = tempdir().unwrap();
        prepare(&page, folder.path());
        follow(&page, folder.path()).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
    });
    let compared: usize = compared.sum();
    assert!(compared >= 3, "only {compared} blocks were compared");
}

#[test]
fn the_text_repeats_the_numbers_of_the_code() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    let (margin, lead) = (
        100.0 * DiffOptions::default().margin,
        ScoreLimits::default().min_margin_gap,
    );
    for (page, text) in [
        (
            "compare-versions",
            format!("It is {margin} points of 100 unless you set `--margin`."),
        ),
        (
            "protocols",
            format!("It is at least {lead:.2} above the score of the second best."),
        ),
        (
            "harness-check",
            format!("The check needs at least {MIN_TASKS} tasks."),
        ),
        (
            "harness-check",
            format!("| Fewer than {MIN_TASKS} independent tasks were run by both"),
        ),
    ] {
        let found = fs::read_to_string(docs.join(format!("{page}.md"))).unwrap();
        assert!(found.contains(&text), "{page}.md does not say: {text}");
    }
}

/// The steps in `rust.md`: whether they belong to a study, their names and those of their arguments.
type Steps = BTreeSet<(bool, String, Vec<String>)>;

#[test]
fn the_page_about_rust_lists_every_step() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let page = fs::read_to_string(root.join("../../docs/rust.md")).unwrap();
    let row =
        Regex::new(r"(?m)^\| `(study\.|Study::)?(\w+)\((.*?)\)` \| `halbrand (\w+).*` \|\r?$");
    let row = row.unwrap();
    let listed: Steps = row
        .captures_iter(&page)
        .map(|step| {
            let help = run(&format!("halbrand {} --help", &step[4]), root);
            assert!(help.contains("Usage: "), "{help}");
            let arguments = step[3].split(", ").filter(|name| !name.is_empty());
            let arguments = arguments.map(str::to_owned).collect();
            (step.get(1).is_some(), step[2].to_owned(), arguments)
        })
        .collect();

    let function = Regex::new(r"(?s)^(\w+)\((.*)\) -> Result<").unwrap();
    let argument = Regex::new(r"(\w+): ").unwrap();
    let step = |code: &str, of_study| {
        let signature = code.split(" {\n").next().unwrap();
        let found = function.captures(signature)?;
        let arguments = argument.captures_iter(&found[2]);
        let arguments = arguments.map(|name| name[1].to_owned()).collect();
        Some((of_study, found[1].to_owned(), arguments))
    };
    let mut there = Steps::new();
    for file in fs::read_dir(root.join("src")).unwrap() {
        let file = file.unwrap().path();
        if file.is_dir() || file.ends_with("main.rs") || file.ends_with("demo.rs") {
            continue;
        }
        let code = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
        for methods in code.split("\nimpl Study {").skip(1) {
            let methods = methods.split("\n}").next().unwrap();
            let methods = methods.split("\n    pub fn ").skip(1);
            there.extend(methods.filter_map(|method| step(method, true)));
        }
        let functions = code.split("\npub fn ").skip(1);
        there.extend(functions.filter_map(|function| step(function, false)));
    }
    assert_eq!(listed, there);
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
        ("```rust\nx\n```\n".to_owned(), "write <!-- run -->"),
        (
            "<!-- run -->\n```rust\nx\n```\n".to_owned(),
            "this was not compiled:\nx",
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
    let printed = "a\nb\n\nc\n  d\n";
    for page in [
        "a\nb\n\nc\n  d",
        "a\n...\n  d",
        "...\nc\n  d",
        "a\nb\n...",
        "...\nb\n...\n  d\n",
    ] {
        assert!(shows(page, printed), "{page}");
    }
    for page in [
        "",
        "a",
        "b\n\nc\n  d",
        "a\nc\n  d",
        "d\n...\na",
        "a\n...\nx\n...\n  d",
        "...\nc",
        "a\n...\nd",
    ] {
        assert!(!shows(page, printed), "{page}");
    }
}
