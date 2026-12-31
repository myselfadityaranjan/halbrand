//! `docs/commands.md` must list the commands, options, defaults and exit codes that exist, and
//! `docs/pipelines.md` all exit codes in one table. No page may name an option that does not exist.
#![cfg(feature = "cli")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use halbrand::demo::DEFAULT_SEED;
use halbrand_anor::AuditConfig;
use tempfile::tempdir;

const PAGE: &str = include_str!("../../../docs/commands.md");
/// Has the only table of all exit codes.
const PIPELINES: &str = include_str!("../../../docs/pipelines.md");

fn help(command: &str) -> String {
    let mut halbrand = Command::new(env!("CARGO_BIN_EXE_halbrand"));
    halbrand.args(command.split_whitespace()).arg("--help");
    let done = halbrand.output().unwrap();
    String::from_utf8(done.stdout).unwrap()
}

/// The lines below a heading, up to the next empty line.
fn section<'a>(text: &'a str, heading: &str) -> Vec<&'a str> {
    let lines = text.lines().skip_while(|line| *line != heading).skip(1);
    lines.take_while(|line| !line.is_empty()).collect()
}

/// The name of each command, in the order of `halbrand --help`.
fn commands() -> Vec<String> {
    let help = help("");
    let groups = [
        "Compare agents:",
        "Recognition studies, which train a model to name agents:",
    ];
    let lines = groups.iter().flat_map(|group| section(&help, group));
    let names = lines.map(|line| line.split_whitespace().next().unwrap().to_owned());
    names.collect()
}

/// The part of the page about one command.
fn about(command: &str) -> &'static str {
    let heading = format!("\n## `halbrand {command}`\n");
    let rest = PAGE.split_once(&heading).expect(&heading).1;
    rest.split("\n## ").next().unwrap()
}

/// The cells of the first table in a text, without its two lines at the top.
fn table(text: &str) -> Vec<Vec<String>> {
    let lines = text.lines().skip_while(|line| !line.starts_with('|'));
    let rows = lines.take_while(|line| line.starts_with('|')).skip(2);
    let cells = |line: &str| {
        let line = line.trim_matches('|').replace("\\|", "\u{0}");
        let cells = line.split('|');
        cells
            .map(|cell| cell.trim().replace('\u{0}', "|"))
            .collect()
    };
    rows.map(cells).collect()
}

/// The words in backquotes.
fn quoted(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

/// An argument or option, as the help of a command describes it.
#[derive(Debug)]
struct Argument {
    /// Its name, with what has to follow it.
    name: String,
    text: String,
}

impl Argument {
    /// What the help says in brackets, such as `[default: 5]`.
    fn note(&self, what: &str) -> Option<&str> {
        let rest = self.text.split_once(&format!("[{what}: "))?.1;
        Some(rest.split_once(']').unwrap().0)
    }
}

fn arguments(help: &str) -> Vec<Argument> {
    let mut found: Vec<Argument> = Vec::new();
    for line in [section(help, "Arguments:"), section(help, "Options:")].concat() {
        let text = line.trim_start();
        let indent = line.len() - text.len();
        if indent > 6 {
            let last = found.last_mut().unwrap();
            last.text += &format!(" {text}");
            continue;
        }
        let (name, text) = text.split_once("  ").unwrap();
        found.push(Argument {
            name: name.to_owned(),
            text: text.trim().to_owned(),
        });
    }
    found.retain(|argument| argument.name != "-h, --help");
    found
}

#[test]
fn every_command_is_listed_with_its_words() {
    let listed = PAGE.split("## Exit codes").next().unwrap();
    let rows = listed.lines().filter(|line| line.starts_with("| [`"));
    let rows: Vec<&str> = rows.map(|line| quoted(line)[0]).collect();
    assert_eq!(rows, commands());
    let sections = PAGE.lines().filter_map(|line| {
        let name = line.strip_prefix("## `halbrand ")?;
        name.strip_suffix('`')
    });
    assert_eq!(sections.collect::<Vec<_>>(), commands());
}

#[test]
fn every_argument_is_listed_with_its_default_and_its_values() {
    let settings = serde_json::to_value(AuditConfig::default()).unwrap();
    for command in commands() {
        let help = help(&command);
        let usage = help.lines().find_map(|line| line.strip_prefix("Usage: "));
        let usage = usage.unwrap();
        let expected = format!("Usage: `{usage}`");
        let page = about(&command);
        assert!(page.lines().any(|line| line == expected), "{expected}");

        let arguments = arguments(&help);
        let rows = table(page);
        let names: Vec<&str> = rows.iter().map(|row| quoted(&row[0])[0]).collect();
        let expected: Vec<&str> = arguments.iter().map(|a| &*a.name).collect();
        assert_eq!(names, expected, "{command}");
        for (argument, row) in arguments.iter().zip(&rows) {
            let place = format!("{command}: {argument:?}");
            let [_, default, meaning] = &row[..] else {
                panic!("{place} needs three cells");
            };
            assert!(!meaning.is_empty(), "{place}");
            assert_eq!(
                default == "required",
                usage.contains(&argument.name),
                "{place}"
            );
            match argument.note("default") {
                Some(known) => assert_eq!(default.trim_matches('`'), known, "{place}"),
                // The help says these two only below the options, or not at all.
                None if command == "audit" && default.contains('`') => {
                    assert!(settings.get(quoted(default)[0]).is_some(), "{place}");
                }
                None if argument.name == "--seed <N>" => {
                    assert_eq!(*default, DEFAULT_SEED.to_string());
                }
                None if default.starts_with("required") => {}
                None => assert!(!default.contains('`') && !default.is_empty(), "{place}"),
            }
            let values = argument.note("possible values").unwrap_or_default();
            for value in values.split(", ").filter(|value| !value.is_empty()) {
                assert!(quoted(meaning).contains(&value), "{place} can be {value}");
            }
        }
    }
}

#[test]
fn options_that_exclude_each_other_are_named() {
    let folder = tempdir().unwrap();
    // Every command stops at once, because this is neither a study nor free for a new one.
    fs::create_dir(folder.path().join("full")).unwrap();
    fs::write(folder.path().join("full/notes.txt"), "").unwrap();
    let words = |name: &str| -> Vec<String> {
        let (option, value) = name.split_once(' ').unwrap_or((name, ""));
        let value = match value {
            "" => "",
            "<LOWEST> <HIGHEST>" => "0 1",
            "<POINTS>" | "<N>" => "5",
            "<MODEL>" => "logistic",
            "<FORMAT>" => "text",
            "<PRESET>" => "harness",
            _ => "full",
        };
        let words = format!("{option} {value}");
        words.split_whitespace().map(str::to_owned).collect()
    };
    for command in commands() {
        let rows = table(about(&command));
        let names: Vec<&str> = rows.iter().map(|row| quoted(&row[0])[0]).collect();
        let options = names.iter().enumerate();
        let options: Vec<(usize, &&str)> = options.filter(|(_, n)| n.starts_with("--")).collect();
        let places = names.len() - options.len();
        for (i, (row, one)) in options.iter().enumerate() {
            for (other_row, other) in &options[i + 1..] {
                let mut halbrand = Command::new(env!("CARGO_BIN_EXE_halbrand"));
                halbrand.arg(&command).args(vec!["full"; places]);
                halbrand.args(words(one)).args(words(other));
                let done = halbrand.current_dir(folder.path()).output().unwrap();
                let said = String::from_utf8(done.stderr).unwrap();
                let excludes = |row: usize, name: &str| {
                    let name = name.split(' ').next().unwrap();
                    let rest = rows[row][2].split_once("Not together with ");
                    rest.is_some_and(|(_, rest)| quoted(rest).contains(&name))
                };
                assert_eq!(
                    excludes(*row, other) || excludes(*other_row, one),
                    said.contains("cannot be used with"),
                    "{command} {one} {other}: {said}"
                );
            }
        }
    }
}

/// Options of git, gh and cargo that a page names without the program.
const OF_OTHERS: [&str; 4] = ["--branch", "--edit-last", "--release", "--workflow"];

/// The text of a page without its blocks of code. Other tests run those.
fn without_blocks(page: &str) -> String {
    let mut in_block = false;
    let mut text = String::new();
    for line in page.lines() {
        if line.trim_start().starts_with("```") {
            in_block = !in_block;
        } else if !in_block {
            text += line;
            text.push('\n');
        }
    }
    text
}

#[test]
fn every_option_in_the_text_of_a_page_exists() {
    let options = |command: &str| -> BTreeSet<String> {
        let help = help(command);
        let names = arguments(&help).into_iter().map(|argument| argument.name);
        let names = names.flat_map(|name| name.split(' ').map(str::to_owned).collect::<Vec<_>>());
        let options = names.filter(|word| word.starts_with("--"));
        options.chain(["--help".to_owned()]).collect()
    };
    let commands: BTreeMap<String, BTreeSet<String>> = commands()
        .into_iter()
        .map(|command| (command.clone(), options(&command)))
        .collect();
    let mut any: BTreeSet<String> = commands.values().flatten().cloned().collect();
    any.extend(options(""));
    any.extend(OF_OTHERS.map(str::to_owned));

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let docs = fs::read_dir(root.join("docs")).unwrap();
    let mut pages: Vec<PathBuf> = docs.map(|file| file.unwrap().path()).collect();
    pages.retain(|path| path.extension().is_some_and(|name| name == "md"));
    pages.extend(["README.md", "KNOWN_ISSUES.md", "CHANGELOG.md"].map(|name| root.join(name)));
    let mut found = 0;
    for page in pages {
        let text = without_blocks(&fs::read_to_string(&page).unwrap());
        for code in quoted(&text) {
            let mut words = code.split_whitespace().peekable();
            words.next_if_eq(&"halbrand");
            let options = match words.peek() {
                Some(word) if word.starts_with("--") => &any,
                Some(word) => match commands.get(*word) {
                    Some(options) => options,
                    None => continue,
                },
                None => continue,
            };
            for option in words.filter(|word| word.starts_with("--")) {
                assert!(options.contains(option), "{}: `{code}`", page.display());
                found += 1;
            }
        }
    }
    assert!(found > 100, "only {found} options");
}

/// The exit codes that a sentence of the help or the page names.
fn codes(sentence: &str) -> BTreeSet<i32> {
    let words = sentence.split(|c: char| !c.is_ascii_digit());
    words.filter_map(|word| word.parse().ok()).collect()
}

#[test]
fn the_exit_codes_are_the_ones_that_commands_give() {
    let help_of_all = help("");
    let listed = section(&help_of_all, "Exit codes:");
    let listed = listed.iter().map(|line| line.split_whitespace().next());
    let listed: Vec<&str> = listed.map(Option::unwrap).collect();
    let rows = table(PIPELINES.split_once("\n## Exit codes\n").unwrap().1);
    assert_eq!(rows.iter().map(|row| &row[0]).collect::<Vec<_>>(), listed);

    // The transcripts next to this file show what each command really does.
    let mut seen: BTreeMap<String, BTreeSet<i32>> = BTreeMap::new();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/commands");
    for file in fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|name| name != "txt") {
            continue;
        }
        let text = fs::read_to_string(path).unwrap();
        for part in text.split("$ halbrand ").skip(1) {
            let command = part.split_whitespace().next().unwrap();
            let code = part.split_once("\n[exit ").map_or(0, |(_, rest)| {
                rest.split_once(']').unwrap().0.parse().unwrap()
            });
            seen.entry(command.to_owned()).or_default().insert(code);
        }
    }
    for command in commands() {
        let says = |text: &str| {
            let line = text.lines().find(|line| line.starts_with("Exit codes: "));
            line.map(str::to_owned)
        };
        let sentence = says(about(&command));
        assert_eq!(sentence, says(&help(&command)), "{command}");
        let mut known = sentence.map_or(BTreeSet::from([0]), |sentence| codes(&sentence));
        // Every command can fail. Another test stops a command.
        known.insert(2);
        let mut seen = seen.remove(&command).expect(&command);
        seen.insert(2);
        assert_eq!(seen, known, "{command}");
    }
}
