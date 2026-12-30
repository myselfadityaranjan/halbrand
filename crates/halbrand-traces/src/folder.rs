//! Finds the runs in a folder of traces.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use halbrand_anor::sha256_hex;
use rayon::prelude::*;
use serde_json::Value;
use thiserror::Error;
use unicode_normalization::UnicodeNormalization;
use walkdir::WalkDir;

use crate::action::Actions;
use crate::formats::is_own;
use crate::jobs;
use crate::json::{decode, decode_start, parse_json};
use crate::layout::{Layout, Name, Names, Pattern};
use crate::tools::{tools_used, ToolList, ToolMap, UnknownTools};
use crate::trace::{read_events, read_traces, Origin, Outcome, Trace};

/// How many lines, or files, are looked at to find out what something is.
pub(crate) const LOOKED_AT: usize = 10;
/// The endings that files with traces have.
const ENDINGS: [&str; 5] = ["json", "jsonl", "ndjson", "traj", "eval"];
/// How many bytes of a file are read at first to find these lines.
const START: u64 = 1 << 16;

/// Why no study can be made from a folder.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ImportError {
    #[error("the layout uses {named}; it can use {{harness}}, {{agent}}, {{task}}, {{run}}, {{version}} and *")]
    UnknownName { named: String },
    #[error(
        "the layout must say where {missing} is in the path, because {file} does not say it{hint}"
    )]
    MissingNames {
        missing: String,
        file: String,
        hint: String,
    },
    #[error(
        "the path of {file} names the task {in_path}, but the file says that it is {in_file}. \
         Correct the name, or write * instead of {{task}} in the layout to use what the files say"
    )]
    OtherTask {
        file: String,
        in_path: String,
        in_file: String,
    },
    #[error(
        "{file} cannot be read, and nothing else says which runs it holds: {reason}. Correct it, or \
         move it out of the folder if it holds no runs"
    )]
    Broken { file: String, reason: String },
    #[error("{0}")]
    UnknownTools(UnknownTools),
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
        hint: String,
    },
    #[error(
        "{files} files in {folder} match the layout {layout}, but none of them is in a format that \
         Halbrand knows, for example {example}. The formats, and one that you can write yourself, \
         are in docs/data-contract.md{hint}"
    )]
    NoTraces {
        folder: String,
        layout: String,
        files: usize,
        example: String,
        hint: String,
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
         are repeats, {advice}"
    )]
    TwoRuns {
        harness: String,
        agent: String,
        task: String,
        file: String,
        advice: &'static str,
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
    #[error(
        "there are only {runs} runs for {agents} agents (counted in each harness) and {tasks} \
         tasks, so almost no two agents ran the same task. Most likely the name of the agent or of \
         the task is another one in every run, for example because it holds a number or a date. \
         Give the same agent and the same task the same name everywhere"
    )]
    TooSparse {
        runs: usize,
        agents: usize,
        tasks: usize,
    },
    #[error("cutoffs must be different whole numbers above zero")]
    Cutoffs,
    #[error("the import was stopped before it was done")]
    Stopped,
}

/// One run of an agent on a task.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub harness: String,
    /// The version of the harness, if the path or the trace says so.
    pub harness_version: Option<String>,
    pub agent: String,
    /// The model that the trace names, which should fit the name of the agent.
    pub model: Option<String>,
    pub task: String,
    /// What tells repeated runs of the same task apart.
    pub repeat: Option<String>,
    /// The file that describes the run, relative to the folder.
    pub file: String,
    /// What the agent did, or why its trace does not say so.
    pub trace: Result<Actions, String>,
    /// Whether something would say that an outage ended the run.
    pub says_end: bool,
    pub outcome: Outcome,
    /// The checksum of what the file holds, to find copies.
    pub content_sha256: Option<String>,
}

/// Everything in a folder.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub runs: Vec<Run>,
    /// Files that are not traces.
    pub ignored: Vec<String>,
    /// Traces that the layout says nothing about.
    pub outside: Outside,
    /// Files whose path the layout can split into names in more than one way.
    pub ambiguous: Vec<String>,
    /// Links to files that were read under another name, which is not a second run.
    pub linked: Vec<String>,
    /// Harbor trials without a usable `result.json`, so that nothing says which runs they were.
    pub nameless: Vec<String>,
    /// Whether the agents are named after the models in the files, because no path names them.
    pub agents_from_files: bool,
    /// Sections of the tool map that fit no harness here.
    pub unused_sections: Vec<String>,
}

/// Traces whose path does not fit the layout, so that they are not in the study.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outside {
    pub traces: Vec<String>,
    /// The layout that they do not fit.
    pub layout: String,
    /// A layout that fits them too, if a small change is enough.
    pub wider: Option<String>,
}

impl Found {
    /// The tools that the agents used, by harness.
    #[must_use]
    pub fn tools(&self) -> ToolList {
        let readable = self.runs.iter();
        let readable = readable.filter_map(|run| Some((&*run.harness, run.trace.as_ref().ok()?)));
        ToolList {
            tools: tools_used(readable),
            unused_sections: self.unused_sections.clone(),
        }
    }
}

/// A file, or why it cannot be opened.
pub(crate) type File = Result<PathBuf, String>;
/// The files of a folder by their name in it.
pub(crate) type Files = BTreeMap<String, File>;

/// Reads every run in `folder`, which can also be a single file. Links are followed, but a file
/// counts once, and hidden files are skipped.
pub fn read_folder(folder: &Path, layout: &Layout, tools: &ToolMap) -> Result<Found, ImportError> {
    read_folder_until(folder, layout, tools, &AtomicBool::new(false))
}

/// Like [`read_folder`], but fails with [`ImportError::Stopped`] soon after `stop` becomes true.
pub fn read_folder_until(
    folder: &Path,
    layout: &Layout,
    tools: &ToolMap,
    stop: &AtomicBool,
) -> Result<Found, ImportError> {
    let files = list_files(folder)?;
    let shown = folder.display().to_string();
    if files.is_empty() {
        return Err(ImportError::NoFiles { folder: shown });
    }
    let mut found = match layout {
        Layout::Paths(pattern) => read_paths(folder, files, pattern, tools, stop)?,
        Layout::Harbor => jobs::read_jobs(folder, &files, tools, stop)?,
    };
    if found.runs.is_empty() {
        return Err(ImportError::NoTrials { folder: shown });
    }
    if found.runs.iter().all(|run| run.trace.is_err()) {
        return Err(none_readable(shown, &found.runs));
    }
    let names = found.runs.iter().flat_map(|run| {
        let of_trace = run
            .trace
            .iter()
            .flat_map(|actions| actions.sections.clone());
        of_trace.chain(tools.sections_for(&run.harness))
    });
    found.unused_sections = tools.sections_besides(&names.collect());
    Ok(found)
}

/// A name with its accented letters written in one way, because the two ways look alike.
pub(crate) fn composed(name: &str) -> String {
    name.nfc().collect()
}

/// Readers skip what is left once they should stop, so what they found is not complete then.
pub(crate) fn refuse_if_stopped(stop: &AtomicBool) -> Result<(), ImportError> {
    match stop.load(Ordering::Relaxed) {
        true => Err(ImportError::Stopped),
        false => Ok(()),
    }
}

fn list_files(folder: &Path) -> Result<Files, ImportError> {
    if folder.is_file() {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        return Ok(Files::from([(name.into_owned(), Ok(folder.to_owned()))]));
    }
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

/// The files that lead to the same place as another one. One without a link in its path counts, or
/// else the first one.
pub(crate) fn linked<'a>(
    folder: &Path,
    files: impl Iterator<Item = (&'a String, &'a File)>,
) -> HashSet<&'a String> {
    let folder = folder.canonicalize().unwrap_or_default();
    let places = files.filter_map(|(name, file)| {
        let place = file.as_ref().ok()?.canonicalize().ok()?;
        Some((place != folder.join(name), name, place))
    });
    let mut places: Vec<(bool, &String, PathBuf)> = places.collect();
    places.sort();
    let mut seen = HashSet::new();
    let again = places
        .into_iter()
        .filter(|(_, _, place)| !seen.insert(place.clone()));
    again.map(|(_, name, _)| name).collect()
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
pub(crate) fn text_of(file: &File) -> Result<String, String> {
    let bytes = match file {
        Ok(path) => std::fs::read(path).map_err(|problem| said(&problem)),
        Err(reason) => Err(reason.clone()),
    };
    let bytes = bytes.map_err(|reason| format!("the file could not be opened ({reason})"))?;
    if bytes.starts_with(b"PK\x03\x04") {
        return Err(
            "it is a ZIP file. If it is a log of Inspect, turn it into JSON with 'inspect log \
             convert --to json'"
                .to_owned(),
        );
    }
    decode(bytes).ok_or_else(|| "it is not text in UTF-8 or UTF-16".to_owned())
}

/// One or more files that together hold one trace or several.
enum Source {
    File(File),
    /// A folder of `OpenHands` with a file for each event, and the numbers of the events.
    Events(Vec<(usize, File)>),
}

/// What an import does with a file.
enum Use {
    Runs(Result<Content, String>),
    /// It is a trace, but nothing says of which run.
    Outside,
    Ignored,
}

impl Use {
    /// Whether the path counts, because not every run in the file says everything about itself.
    fn needs_names(&self) -> bool {
        match self {
            Self::Runs(Ok(content)) => content.traces.iter().any(|trace| !trace.origin.complete),
            Self::Runs(Err(_)) => true,
            Self::Outside | Self::Ignored => false,
        }
    }
}

/// What one or more files say, with the checksum of their text.
struct Content {
    traces: Vec<Trace>,
    sha256: String,
}

impl Source {
    /// The file, or the first of several.
    fn file(&self) -> Option<&File> {
        match self {
            Self::File(file) => Some(file),
            Self::Events(files) => files.first().map(|(_, file)| file),
        }
    }

    fn read(&self, tools: &ToolMap, harness: Option<&str>) -> Result<Content, String> {
        match self {
            Self::File(file) => {
                let text = text_of(file)?;
                let traces = read_traces(&text, tools, harness);
                Ok(Content {
                    traces: traces.map_err(|problem| problem.to_string())?,
                    sha256: sha256_hex(text.as_bytes()),
                })
            }
            Self::Events(files) => {
                let mut texts = String::new();
                let events = files.iter().enumerate().map(|(expected, (number, file))| {
                    if *number > expected {
                        return Err(format!("its event {expected} is missing"));
                    }
                    if *number < expected {
                        return Err(format!("two of its files hold the event {number}"));
                    }
                    let text = text_of(file)?;
                    texts.push_str(&text);
                    let event = parse_json(&text);
                    event.ok_or_else(|| format!("its event {number} is not valid JSON"))
                });
                let events: Vec<_> = events.collect::<Result<_, _>>()?;
                Ok(Content {
                    traces: vec![read_events(&events, tools, harness)],
                    sha256: sha256_hex(texts.as_bytes()),
                })
            }
        }
    }

    /// Whether the file was written for Halbrand, and so says everything about its runs.
    fn is_own(&self) -> bool {
        let Self::File(Ok(path)) = self else {
            return false;
        };
        // Any other file can be one long line, which would be read twice.
        let is_lines = path.extension().is_some_and(|ending| ending == "jsonl");
        is_lines
            && first_lines(path).is_ok_and(|lines| {
                let values = lines.iter().filter_map(|line| parse_json(line));
                let values: Vec<Value> = values.collect();
                values
                    .split_first()
                    .is_some_and(|(first, others)| is_own(first, others, 2))
            })
    }

    /// Whether the file shows what an agent did.
    fn is_trace(&self, tools: &ToolMap) -> bool {
        let can_be = match self {
            Self::File(Ok(path)) => {
                let ending = path.extension().and_then(|ending| ending.to_str());
                ending.is_some_and(|ending| ENDINGS.contains(&ending))
            }
            Self::File(Err(_)) => false,
            Self::Events(_) => true,
        };
        let content = can_be.then(|| self.read(tools, None).ok()).flatten();
        content.is_some_and(|content| content.traces.iter().any(|trace| trace.actions.is_ok()))
    }

    /// Whether the file says everything that a layout could say about its runs.
    fn names_runs(&self, tools: &ToolMap) -> bool {
        let content = self.read(tools, None).ok();
        let first = content.and_then(|content| content.traces.into_iter().next());
        first.is_some_and(|trace| {
            let Origin {
                harness,
                agent,
                task,
                ..
            } = &trace.origin;
            harness.is_some() && agent.is_some() && task.is_some()
        })
    }
}

/// The first lines of a file that hold something.
fn first_lines(path: &Path) -> io::Result<Vec<String>> {
    let mut file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    let mut more = START;
    loop {
        let read = file.by_ref().take(more).read_to_end(&mut bytes)?;
        let is_whole = (read as u64) < more;
        let text = decode_start(&bytes);
        // The last line can go on in what was not read.
        let end = if is_whole {
            text.len()
        } else {
            text.rfind('\n').unwrap_or(0)
        };
        let lines = text[..end].lines().filter(|line| !line.trim().is_empty());
        let lines: Vec<String> = lines.take(LOOKED_AT).map(str::to_owned).collect();
        if is_whole || lines.len() == LOOKED_AT {
            return Ok(lines);
        }
        more = 4 * bytes.len() as u64;
    }
}

/// Puts the files that hold one event each together, under the name of their folder.
fn sources(files: Files) -> BTreeMap<String, Source> {
    let mut sources = BTreeMap::new();
    let mut events: BTreeMap<String, Vec<(usize, File)>> = BTreeMap::new();
    for (name, file) in files {
        match event_number(&name) {
            Some((folder, number)) => {
                let of_folder = events.entry(folder.to_owned()).or_default();
                of_folder.push((number, file));
            }
            None => _ = sources.insert(name, Source::File(file)),
        }
    }
    for (folder, mut files) in events {
        files.sort_by_key(|(number, _)| *number);
        sources.insert(folder, Source::Events(files));
    }
    sources
}

/// The folder and the number in a path such as `run/events/event-00012-<id>.json`.
fn event_number(path: &str) -> Option<(&str, usize)> {
    let (folder, name) = path.rsplit_once('/')?;
    if folder != "events" && !folder.ends_with("/events") {
        return None;
    }
    let inside = name.strip_prefix("event-")?.strip_suffix(".json")?;
    let (number, _) = inside.split_once('-')?;
    Some((folder, number.parse().ok()?))
}

fn read_paths(
    folder: &Path,
    files: Files,
    pattern: &Pattern,
    tools: &ToolMap,
    stop: &AtomicBool,
) -> Result<Found, ImportError> {
    let has_results = files.keys().any(|name| name.ends_with("/result.json"));
    let sources = sources(files);
    let named: Vec<_> = sources
        .par_iter()
        .map(|(name, source)| {
            let names = pattern.names(name);
            let has_runs = names.is_some() || source.is_own();
            (name, source, names, has_runs)
        })
        .collect();
    let with_runs = named.iter().filter(|(.., has_runs)| *has_runs);
    let linked = linked(
        folder,
        with_runs.filter_map(|(name, source, ..)| Some((*name, source.file()?))),
    );
    let read: Vec<_> = named
        .into_par_iter()
        .filter(|(name, ..)| !linked.contains(name) && !stop.load(Ordering::Relaxed))
        .map(|(name, source, names, has_runs)| {
            let harness = names.as_ref().and_then(|names| names.get(Name::Harness));
            let harness = harness.map(composed);
            let used = if has_runs {
                Use::Runs(source.read(tools, harness.as_deref()))
            } else if source.is_trace(tools) {
                Use::Outside
            } else {
                Use::Ignored
            };
            (name, names, used)
        })
        .collect();
    refuse_if_stopped(stop)?;

    let mut found = Found {
        linked: linked.into_iter().cloned().collect(),
        ..Found::default()
    };
    found.linked.sort();
    let mut matching = Vec::new();
    let mut outside = Vec::new();
    let mut seen = HashSet::new();
    for (file, names, used) in read {
        if let Some(names) = &names {
            matching.push(file);
            if used.needs_names() && pattern.is_ambiguous(file, names) {
                found.ambiguous.push(file.clone());
            }
        }
        let names = names.unwrap_or_default();
        let mut advice = match names.get(Name::Run) {
            None => "say with {run} in the layout where the path numbers them",
            Some(_) => "number them differently, because {run} is the same in both paths",
        };
        let runs = match used {
            Use::Ignored => Vec::new(),
            Use::Outside => {
                outside.push(file);
                continue;
            }
            Use::Runs(Err(reason)) => vec![broken(file, &names, reason)?],
            Use::Runs(Ok(Content { traces, sha256 })) => traces
                .into_iter()
                .map(|trace| {
                    let is_named = trace.origin.complete || names.get(Name::Agent).is_some();
                    found.agents_from_files |= !is_named;
                    if trace.origin.complete {
                        advice = "tell them apart with 'run' in their lines";
                    }
                    run(file, &names, trace, &sha256)
                })
                .collect::<Result<Vec<_>, _>>()?,
        };
        if runs.is_empty() {
            found.ignored.push(file.clone());
        }
        for run in runs {
            let key = (
                run.harness.clone(),
                run.agent.clone(),
                run.task.clone(),
                run.repeat.clone(),
            );
            if !seen.insert(key) {
                return Err(ImportError::TwoRuns {
                    harness: run.harness,
                    agent: run.agent,
                    task: run.task,
                    file: run.file,
                    advice,
                });
            }
            found.runs.push(run);
        }
    }
    found.outside = outside_of(pattern, &sources, outside, &matching);
    if !found.runs.is_empty() {
        return Ok(found);
    }
    let named = || {
        let mut some = sources.iter().take(LOOKED_AT);
        some.find(|(_, source)| source.names_runs(tools))
    };
    let hint = if has_results {
        ". This looks like a jobs folder of Harbor, which needs --layout harbor".to_owned()
    } else if let (Some(file), Some(wider)) = (found.outside.traces.first(), &found.outside.wider) {
        format!(". {file} is a trace, and --layout '{wider}' fits it")
    } else if let Some((file, _)) = named() {
        let folders = "*/".repeat(file.matches('/').count());
        let ending = Path::new(file).extension().unwrap_or_default();
        let layout = format!("{folders}*.{}", ending.to_string_lossy());
        format!(". {file} names its runs itself, so --layout '{layout}' is enough for it")
    } else {
        String::new()
    };
    let (folder, layout) = (folder.display().to_string(), pattern.to_string());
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
            example: sources.keys().next().cloned().unwrap_or_default(),
            hint,
        },
    })
}

/// The traces that the layout does not fit, besides links to files that it fits.
fn outside_of(
    pattern: &Pattern,
    sources: &BTreeMap<String, Source>,
    traces: Vec<&String>,
    matching: &[&String],
) -> Outside {
    let place = |name: &String| match sources.get(name)?.file()? {
        Ok(path) => path.canonicalize().ok(),
        Err(_) => None,
    };
    let mut seen: HashSet<PathBuf> = match traces.first() {
        Some(_) => matching.iter().filter_map(|name| place(name)).collect(),
        None => HashSet::new(),
    };
    let own = traces
        .into_iter()
        .filter(|name| place(name).is_none_or(|place| seen.insert(place)));
    let traces: Vec<String> = own.cloned().collect();
    let wider = pattern.with_open_end();
    let fits = !traces.is_empty() && traces.iter().all(|name| wider.names(name).is_some());
    Outside {
        traces,
        layout: pattern.to_string(),
        wider: fits.then(|| wider.to_string()),
    }
}

/// Names a run by its path, and by its file where the path says nothing.
fn run(file: &str, names: &Names, trace: Trace, sha256: &str) -> Result<Run, ImportError> {
    let origin = trace.origin;
    let empty = Names::default();
    let names = if origin.complete { &empty } else { names };
    let in_path = |name| names.get(name).map(composed);
    let in_file = |name: &Option<String>| name.as_deref().map(composed);
    if let (Some(in_path), Some(in_file)) = (in_path(Name::Task), in_file(&origin.task)) {
        if in_path != in_file {
            return Err(ImportError::OtherTask {
                file: file.to_owned(),
                in_path,
                in_file,
            });
        }
    }
    let hint = match (&origin.agent, &origin.model) {
        (None, Some(model)) => format!(
            ". It records the model {model}, which is known to be wrong in some files of this \
             format"
        ),
        _ => String::new(),
    };
    let required = [
        (Name::Harness, &origin.harness),
        (Name::Agent, &origin.agent),
        (Name::Task, &origin.task),
    ];
    let required = required.map(|(name, value)| (name, in_path(name).or_else(|| in_file(value))));
    let [Some(harness), Some(agent), Some(task)] = required.clone().map(|(_, value)| value) else {
        let missing = required.iter().filter(|(_, value)| value.is_none());
        return Err(ImportError::MissingNames {
            missing: listed(missing.map(|(name, _)| *name)),
            file: file.to_owned(),
            hint,
        });
    };
    Ok(Run {
        harness,
        harness_version: in_path(Name::Version).or(origin.harness_version),
        agent,
        model: origin.model,
        task,
        // The path can number the files, and each file its own runs.
        repeat: match (in_path(Name::Run), origin.repeat) {
            (Some(of_file), Some(in_file)) => Some(format!("{of_file}/{in_file}")),
            (of_file, in_file) => of_file.or(in_file),
        },
        file: file.to_owned(),
        trace: trace.actions.map_err(|problem| problem.to_string()),
        says_end: origin.says_end,
        outcome: trace.outcome,
        content_sha256: Some(sha256.to_owned()),
    })
}

/// A file that cannot be read is one failed run, if its path says which one.
fn broken(file: &str, names: &Names, reason: String) -> Result<Run, ImportError> {
    let name = |name| names.get(name).map(composed);
    let [Some(harness), Some(agent), Some(task)] = Name::REQUIRED.map(name) else {
        return Err(ImportError::Broken {
            file: file.to_owned(),
            reason,
        });
    };
    Ok(Run {
        harness,
        harness_version: name(Name::Version),
        agent,
        model: None,
        task,
        repeat: name(Name::Run),
        file: file.to_owned(),
        trace: Err(reason),
        says_end: false,
        outcome: Outcome::default(),
        content_sha256: None,
    })
}

fn listed(names: impl Iterator<Item = Name>) -> String {
    let names: Vec<String> = names.map(|name| format!("{{{}}}", name.text())).collect();
    names.join(" and ")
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
