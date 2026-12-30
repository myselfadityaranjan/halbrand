//! Finds the runs in a folder of traces.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use thiserror::Error;
use unicode_normalization::UnicodeNormalization;
use walkdir::WalkDir;

use crate::action::Actions;
use crate::jobs;
use crate::json::{decode, parse_json};
use crate::layout::{Layout, Name, Pattern};
use crate::trace::read_trace;

/// Why no study can be made from a folder.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ImportError {
    #[error("the layout uses {named}; it can use {{harness}}, {{agent}}, {{task}}, {{run}}, {{version}} and *")]
    UnknownName { named: String },
    #[error("the layout must say where {missing} is in the path")]
    MissingNames { missing: String },
    #[error("there is no folder {folder}")]
    NoFolder { folder: String },
    #[error(
        "the folder {folder} cannot be opened: {reason}. Its runs would be missing from the study"
    )]
    ClosedFolder { folder: String, reason: String },
    #[error("there are no files in {folder}")]
    NoFiles { folder: String },
    #[error(
        "no file in {folder} matches the layout {layout}, for example {example}. Say with --layout \
         where the path names the harness, the agent and the task{hint}"
    )]
    NoMatch {
        folder: String,
        layout: String,
        example: String,
        hint: &'static str,
    },
    #[error(
        "{files} files in {folder} match the layout {layout}, but none of them is a trace that \
         Halbrand can read, for example {example}. It reads the traces of OpenHands and \
         mini-swe-agent v1, and the logs of Harbor{hint}"
    )]
    NoTraces {
        folder: String,
        layout: String,
        files: usize,
        example: String,
        hint: &'static str,
    },
    #[error("no Harbor runs in {folder}: none of its folders has the result.json of a trial")]
    NoTrials { folder: String },
    #[error(
        "none of the {traces} traces in {folder} can be read. The most common reason ({count} \
         times) was {reason}"
    )]
    NoneReadable {
        folder: String,
        traces: usize,
        count: usize,
        reason: String,
    },
    #[error(
        "there are two runs of {task} by {agent} in {harness}, and {file} is the second. If they \
         are repeats, say with {{run}} in the layout where the path numbers them"
    )]
    TwoRuns {
        harness: String,
        agent: String,
        task: String,
        file: String,
    },
    #[error(
        "the {what} '{one}' and '{other}' differ only in capital letters or spaces. Give them the \
         same name if they are the same, or clearly different names"
    )]
    AlmostTheSame {
        what: &'static str,
        one: String,
        other: String,
    },
    #[error("no traces of outsider {missing}; found {found}")]
    NoOutsider { missing: String, found: String },
    #[error(
        "a comparison needs at least two agents, but only {found} was found besides the outsiders"
    )]
    OneAgent { found: String },
    #[error("cutoffs must be different whole numbers above zero")]
    Cutoffs,
}

/// One run of an agent on a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub harness: String,
    /// The version of the harness, if the path or the trace says so.
    pub harness_version: Option<String>,
    pub agent: String,
    pub task: String,
    /// What tells repeated runs of the same task apart.
    pub repeat: Option<String>,
    /// The file that describes the run, relative to the folder.
    pub file: String,
    /// What the agent did, or why its trace does not say so.
    pub trace: Result<Actions, String>,
}

/// Everything in a folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub runs: Vec<Run>,
    /// Files that are not traces.
    pub ignored: Vec<String>,
    /// Harbor trials without a usable `result.json`, so that nothing says which runs they were.
    pub nameless: Vec<String>,
}

/// The files of a folder by their name in it, and why some of them cannot be opened.
pub(crate) type Files = BTreeMap<String, Result<PathBuf, String>>;

/// Reads every run in `folder`. Links are followed, and hidden files are skipped.
pub fn read_folder(folder: &Path, layout: &Layout) -> Result<Found, ImportError> {
    let files = list_files(folder)?;
    let shown = folder.display().to_string();
    if files.is_empty() {
        return Err(ImportError::NoFiles { folder: shown });
    }
    let mut found = match layout {
        Layout::Paths(pattern) => read_paths(&shown, &files, pattern)?,
        Layout::Harbor => jobs::read_jobs(&files),
    };
    if found.runs.is_empty() {
        return Err(ImportError::NoTrials { folder: shown });
    }
    if found.runs.iter().all(|run| run.trace.is_err()) {
        return Err(none_readable(shown, &found.runs));
    }
    for run in &mut found.runs {
        for name in [&mut run.harness, &mut run.agent, &mut run.task] {
            // The same accented letter can be written in two ways that look alike.
            *name = name.nfc().collect();
        }
    }
    Ok(found)
}

fn list_files(folder: &Path) -> Result<Files, ImportError> {
    if !folder.is_dir() {
        return Err(ImportError::NoFolder {
            folder: folder.display().to_string(),
        });
    }
    let hidden = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        path != folder && name.as_encoded_bytes().starts_with(b".")
    };
    let entries = WalkDir::new(folder)
        .follow_links(true)
        .into_iter()
        .filter_entry(|entry| !hidden(entry.path()));
    let mut files = Files::new();
    for entry in entries {
        let problem = match entry {
            Ok(entry) => {
                if entry.file_type().is_file() {
                    files.insert(name_in(folder, entry.path()), Ok(entry.into_path()));
                }
                continue;
            }
            Err(problem) => problem,
        };
        let path = problem.path().unwrap_or(folder).to_owned();
        // A link to a folder above it holds nothing new.
        if problem.loop_ancestor().is_some() || hidden(&path) {
            continue;
        }
        let reason = problem
            .io_error()
            .map_or_else(|| "it cannot be read".to_owned(), said);
        if path.is_dir() {
            return Err(ImportError::ClosedFolder {
                folder: path.display().to_string(),
                reason,
            });
        }
        files.insert(name_in(folder, &path), Err(reason));
    }
    Ok(files)
}

/// The path of a file inside `folder`, with `/` on every system.
fn name_in(folder: &Path, path: &Path) -> String {
    let inside = path.strip_prefix(folder).unwrap_or(path);
    let parts: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}

/// An error of the operating system without its number.
fn said(problem: &io::Error) -> String {
    let text = problem.to_string();
    let end = text.find(" (os error").unwrap_or(text.len());
    text[..end].to_owned()
}

/// The text of a file, or why there is none.
pub(crate) fn text_of(file: &Result<PathBuf, String>) -> Result<String, String> {
    let bytes = match file {
        Ok(path) => std::fs::read(path).map_err(|problem| said(&problem)),
        Err(reason) => Err(reason.clone()),
    };
    let bytes = bytes.map_err(|reason| format!("the file could not be opened ({reason})"))?;
    decode(bytes).ok_or_else(|| "it is not text in UTF-8 or UTF-16".to_owned())
}

/// The actions in a trace, `None` if the file is something else, or why it cannot be read.
pub(crate) fn actions_of(file: &Result<PathBuf, String>) -> Result<Option<Actions>, String> {
    let data = parse_json(&text_of(file)?).ok_or_else(|| "not valid JSON".to_owned())?;
    read_trace(&data).map_err(|problem| problem.to_string())
}

fn read_paths(folder: &str, files: &Files, pattern: &Pattern) -> Result<Found, ImportError> {
    let named: Vec<_> = files
        .iter()
        .map(|(name, file)| (name, file, pattern.names(name)))
        .collect();
    let read: Vec<_> = named
        .into_par_iter()
        .map(|(name, file, names)| {
            let trace = names.and_then(|_| actions_of(file).transpose());
            (name, names, trace)
        })
        .collect();

    let mut found = Found::default();
    let mut matching = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (name, names, trace) in read {
        if names.is_some() {
            matching.push(name);
        }
        let (Some(names), Some(trace)) = (names, trace) else {
            found.ignored.push(name.clone());
            continue;
        };
        let part = |name| names.get(name).map(str::to_owned);
        let written = trace
            .as_ref()
            .ok()
            .and_then(|actions| actions.harness_version.clone());
        let run = Run {
            harness: part(Name::Harness).unwrap_or_default(),
            harness_version: part(Name::Version).or(written),
            agent: part(Name::Agent).unwrap_or_default(),
            task: part(Name::Task).unwrap_or_default(),
            repeat: part(Name::Run),
            file: name.clone(),
            trace,
        };
        let key = [Name::Harness, Name::Agent, Name::Task, Name::Run].map(|n| names.get(n));
        if !seen.insert(key) {
            return Err(ImportError::TwoRuns {
                harness: run.harness,
                agent: run.agent,
                task: run.task,
                file: run.file,
            });
        }
        found.runs.push(run);
    }
    if !found.runs.is_empty() {
        return Ok(found);
    }
    let is_result = |name: &String| name.ends_with("/result.json");
    let hint = if files.keys().any(is_result) {
        ". This looks like a jobs folder of Harbor, which needs --layout harbor"
    } else {
        ""
    };
    let (folder, layout) = (folder.to_owned(), pattern.to_string());
    Err(match matching.first() {
        Some(example) => ImportError::NoTraces {
            folder,
            layout,
            files: matching.len(),
            example: (*example).clone(),
            hint,
        },
        None => ImportError::NoMatch {
            folder,
            layout,
            example: found.ignored[0].clone(),
            hint,
        },
    })
}

fn none_readable(folder: String, runs: &[Run]) -> ImportError {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for run in runs {
        if let Err(reason) = &run.trace {
            let reason = format!("{}/{}: {reason}", run.harness, run.agent);
            *counts.entry(reason).or_default() += 1;
        }
    }
    let most = counts
        .into_iter()
        .max_by(|(a, m), (b, n)| m.cmp(n).then_with(|| b.cmp(a)));
    let (reason, count) = most.unwrap_or_default();
    ImportError::NoneReadable {
        folder,
        traces: runs.len(),
        count,
        reason,
    }
}
