//! Finds the runs in a folder of traces.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use halbrand_anor::text::listed;
use halbrand_anor::LONGEST_TEXT;
use rayon::prelude::*;
use thiserror::Error;
use unicode_normalization::UnicodeNormalization;
use walkdir::WalkDir;

use crate::action::Actions;
use crate::formats::LOOKED_AT;
use crate::jobs;
use crate::layout::{Layout, Name, Names, Pattern};
use crate::read::{
    is_own_file, look_at, read_event_files, read_export_files, read_file, said, Content, File, Look,
};
use crate::spans::Spans;
use crate::study::TaskKey;
use crate::tools::{tools_used, ToolList, ToolMap, UnknownTools};
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

/// The endings that files with traces have.
const ENDINGS: [&str; 5] = ["json", "jsonl", "ndjson", "traj", "eval"];

/// A count with the right word after it.
pub(crate) fn counted(count: usize, one: &str, more: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { more })
}

/// Why no study can be made from a folder.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImportError {
    /// The layout uses a name that means nothing.
    #[error("the layout uses {named}; it can use {{harness}}, {{agent}}, {{task}}, {{group}}, {{run}}, {{version}} and *")]
    UnknownName {
        /// The name, with its braces.
        named: String,
    },
    /// Neither the path nor the file says which run it is.
    #[error(
        "the layout must say where {missing} is in the path, because {file} does not say it{hint}"
    )]
    MissingNames {
        /// What is missing, such as `{agent}`.
        missing: String,
        /// The file.
        file: String,
        /// What can help, as the rest of the message. It can be empty.
        hint: String,
    },
    /// The path and the file name different tasks.
    #[error(
        "the path of {file} names the task {in_path}, but the file says that it is {in_file}. \
         Correct the name, or write * instead of {{task}} in the layout to use what the files say"
    )]
    OtherTask {
        /// The file.
        file: String,
        /// The task in the path.
        in_path: String,
        /// The task in the file.
        in_file: String,
    },
    /// A file is damaged, so nobody knows which runs are missing.
    #[error(
        "{file} cannot be read, and nothing else says which runs it holds: {reason}. Correct it, or \
         move it out of the folder if it holds no runs"
    )]
    Broken {
        /// The file.
        file: String,
        /// What is wrong with it.
        reason: String,
    },
    /// Nothing says what some of the tools do.
    #[error("{0}")]
    UnknownTools(UnknownTools),
    /// The folder does not exist.
    #[error("there is no folder {folder}")]
    NoFolder {
        /// The folder.
        folder: String,
    },
    /// The system does not let Halbrand read a folder.
    #[error(
        "the folder {folder} cannot be opened: {reason}. Its runs would be missing from the study"
    )]
    ClosedFolder {
        /// The folder.
        folder: String,
        /// What the system says.
        reason: String,
    },
    /// The folder holds no files.
    #[error("there are no files in {folder}")]
    NoFiles {
        /// The folder.
        folder: String,
    },
    /// No path fits the layout.
    #[error(
        "no file in {folder} matches the layout {layout}, for example {example}. Say in the layout \
         (--layout on the command line) where the path names the harness, the agent and the \
         task{hint}"
    )]
    NoMatch {
        /// The folder.
        folder: String,
        /// The layout.
        layout: String,
        /// One of the files.
        example: String,
        /// What can help, as the rest of the message. It can be empty.
        hint: String,
    },
    /// Files fit the layout, but none of them is a trace.
    #[error(
        "{} the layout {layout}, but in no format that Halbrand knows, for example {example}. The \
         formats, and one that you can write yourself, are in docs/import.md{hint}",
        counted(*.files, &format!("file in {folder} fits"), &format!("files in {folder} fit"))
    )]
    NoTraces {
        /// The folder.
        folder: String,
        /// The layout.
        layout: String,
        /// How many files fit it.
        files: usize,
        /// One of them.
        example: String,
        /// What can help, as the rest of the message. It can be empty.
        hint: String,
    },
    /// The folder holds no result of Harbor.
    #[error(
        "no Harbor runs in {folder}: none of its folders has the result.json of a trial{hint}"
    )]
    NoTrials {
        /// The folder.
        folder: String,
        /// What can help, as the rest of the message. It can be empty.
        hint: String,
    },
    /// There are traces, but none of them can be used.
    #[error(
        "none of the traces in {folder} can be read. The most common reason ({count} of {traces}) \
         was {reason}"
    )]
    NoneReadable {
        /// The folder.
        folder: String,
        /// How many traces there are.
        traces: usize,
        /// How many of them have the most common problem.
        count: usize,
        /// That problem.
        reason: String,
    },
    /// Two files hold the same run, and nothing tells them apart.
    #[error(
        "there are two runs of {task} by {agent} in {harness}, and {file} is the second. If they \
         are repeats, {advice}"
    )]
    TwoRuns {
        /// The harness.
        harness: String,
        /// The agent.
        agent: String,
        /// The task.
        task: String,
        /// The second file.
        file: String,
        /// What to do if they are repeats, and which of the two files cannot be read, as the end of
        /// the message.
        advice: Box<str>,
    },
    /// Two names look like one name with a typing mistake.
    #[error(
        "the {what} '{one}' and '{other}' differ only in capital letters or spaces. Give them the \
         same name if they are the same, or clearly different names"
    )]
    AlmostTheSame {
        /// What they name, such as `agents`.
        what: &'static str,
        /// The first name.
        one: String,
        /// The second name.
        other: String,
    },
    /// Only some runs name the group of their task.
    #[error(
        "{with} names the group of its task, but {without} does not. Name the group of every run \
         or of none. A task that is related to no other one is a group of its own"
    )]
    NoGroup {
        /// The file of a run that does.
        with: String,
        /// The file of a run that does not.
        without: String,
    },
    /// The name of an agent is too long, has several lines or cannot be seen.
    #[error(
        "an agent cannot be named '{name}', because a name is one line of at most {LONGEST_TEXT} \
         characters, some of them visible. Correct it in the traces"
    )]
    OddAgent {
        /// The name.
        name: String,
    },
    /// An agent that should be an outsider has no runs.
    #[error("no traces of outsider {missing}; found {found}")]
    NoOutsider {
        /// The agents without runs.
        missing: String,
        /// The agents that have some.
        found: String,
    },
    /// There are not two agents to compare.
    #[error("a comparison needs at least two agents, but {found}")]
    OneAgent {
        /// What there is instead, as part of a sentence.
        found: String,
    },
    /// Nearly every run has its own agent or its own task, so the names must be wrong.
    #[error(
        "there are only {runs} runs for {agents} agents (counted in each harness) and {tasks} \
         tasks, so almost no two agents ran the same task. Most likely the name of the agent or of \
         the task is another one in every run, for example because it holds a number or a date. \
         Give the same agent and the same task the same name everywhere"
    )]
    TooSparse {
        /// How many runs there are.
        runs: usize,
        /// How many agents there are, counted in each harness.
        agents: usize,
        /// How many tasks there are.
        tasks: usize,
    },
    /// The cutoffs are not different whole numbers above 0.
    #[error("cutoffs must be different whole numbers above zero")]
    Cutoffs,
    /// The program asked the import to stop.
    #[error("the import was stopped before it was done")]
    Stopped,
}

/// One run of an agent on a task.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The harness.
    pub harness: String,
    /// The version of the harness, if the path or the trace says so.
    pub harness_version: Option<String>,
    /// The agent.
    pub agent: String,
    /// The model that the trace names, which should fit the name of the agent.
    pub model: Option<String>,
    /// The task, without its group.
    pub task: String,
    /// The tasks that this one belongs to. Tasks of two groups differ, even if their names do not.
    pub group: Option<String>,
    /// What tells repeated runs of the same task apart.
    pub repeat: Option<String>,
    /// The file that describes the run, relative to the folder.
    pub file: String,
    /// What the agent did, or why its trace does not say so.
    pub trace: Result<Actions, String>,
    /// Whether something would say that an outage ended the run.
    pub says_end: bool,
    /// What else there is to say about a run that was read from spans of OpenTelemetry.
    pub spans: Option<Spans>,
    /// How the run ended. One that was cut short has a cost, but no result.
    pub outcome: Outcome,
    /// The checksum of what the file holds, to find copies.
    pub content_sha256: Option<String>,
}

impl Run {
    /// The name of the task, which starts with its group if it has one.
    pub fn task_name(&self) -> String {
        TaskKey::of(self).to_string()
    }
}

/// Everything in a folder.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// The runs that the files hold.
    pub runs: Vec<Run>,
    /// Files that nothing here can read as traces.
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

/// Files with traces whose path does not fit the layout, so that they are not in the study.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outside {
    /// The traces.
    pub traces: Vec<String>,
    /// Packed files, which can hold traces.
    pub packed: Vec<String>,
    /// Files that may be traces, but are damaged, and what is wrong with them.
    pub damaged: Vec<(String, String)>,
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

    /// Like [`tools`](Self::tools), but fails if nothing says what one of them does.
    pub(crate) fn known_tools(&self) -> Result<ToolList, ImportError> {
        let tools = self.tools();
        match UnknownTools::among(&tools) {
            Some(unknown) => Err(ImportError::UnknownTools(unknown)),
            None => Ok(tools),
        }
    }
}

/// How to number the runs in a file that names them itself.
const IN_LINES: &str = "tell them apart with 'run' in their lines";

impl Run {
    /// How to name the run in a message.
    pub(crate) fn shown(&self) -> String {
        let (harness, agent, task, file) = (&self.harness, &self.agent, &self.task, &self.file);
        format!("the run of {task} by {agent} in {harness} (in {file})")
    }

    /// The names that no other run has together.
    fn key(&self) -> [Option<&str>; 5] {
        let (group, repeat) = (self.group.as_deref(), self.repeat.as_deref());
        let names = [&self.harness, &self.agent, &self.task];
        let [harness, agent, task] = names.map(|name| Some(name.as_str()));
        [harness, agent, group, task, repeat]
    }

    /// Why this run cannot be in a study with these others, one of which has the same names.
    fn is_second(&self, others: &[Self], advice: &str) -> ImportError {
        let first = others.iter().find(|run| run.key() == self.key());
        let mut both = first.into_iter().chain([self]);
        let unread = both.find_map(|run| match &run.trace {
            Err(reason) if run.content_sha256.is_none() => Some(format!(
                ". But {} cannot be read, so it may be no run of its own: {reason}",
                run.file
            )),
            _ => None,
        });
        ImportError::TwoRuns {
            harness: self.harness.clone(),
            agent: self.agent.clone(),
            task: self.task.clone(),
            file: self.file.clone(),
            advice: format!("{advice}{}", unread.unwrap_or_default()).into(),
        }
    }
}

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
        Layout::Harbor => read_harbor(folder, files, tools, stop)?,
    };
    if found.runs.is_empty() {
        let hint = found.outside.traces.first().map(|file| {
            format!(
                ". {file} is a trace, so say in the layout (--layout on the command line) where \
                 its path names the harness, the agent and the task"
            )
        });
        return Err(ImportError::NoTrials {
            folder: shown,
            hint: hint.unwrap_or_default(),
        });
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

/// The sources whose files all lead to places that others lead to as well. One without a link in its
/// paths counts, or else the first one.
pub(crate) fn linked<'a>(
    folder: &Path,
    sources: impl Iterator<Item = (&'a String, Vec<&'a File>)> + Send,
) -> HashSet<&'a String> {
    let real_folder = folder.canonicalize().unwrap_or_default();
    let sources = sources.par_bridge().map(|(name, files)| {
        let places = places(files.iter().copied());
        let is_link = files.iter().zip(&places).any(|(file, place)| {
            let inside = file.as_ref().ok().and_then(|p| p.strip_prefix(folder).ok());
            *place != inside.map(|inside| real_folder.join(inside))
        });
        (is_link, name, places)
    });
    let mut sources: Vec<(bool, &String, Vec<Option<PathBuf>>)> = sources.collect();
    sources.sort();
    let mut seen = HashSet::new();
    let again = sources
        .into_iter()
        .filter_map(|(_, name, places)| are_seen(places, &mut seen).then_some(name));
    again.collect()
}

/// Where these files are, without any link in their paths. Each folder is looked up only once,
/// because a run can have thousands of files with one event each.
fn places<'a>(files: impl Iterator<Item = &'a File>) -> Vec<Option<PathBuf>> {
    let mut folders: HashMap<&Path, Option<PathBuf>> = HashMap::new();
    let place = |file: &'a File| {
        let path = file.as_ref().ok()?;
        match (path.parent(), path.file_name()) {
            (Some(folder), Some(name)) if folder != Path::new("") && !path.is_symlink() => {
                let place = folders.entry(folder);
                let place = place.or_insert_with(|| folder.canonicalize().ok());
                Some(place.as_ref()?.join(name))
            }
            _ => path.canonicalize().ok(),
        }
    };
    files.map(place).collect()
}

/// Whether all of these places were seen before. From now on, they are.
fn are_seen(places: Vec<Option<PathBuf>>, seen: &mut HashSet<PathBuf>) -> bool {
    places.into_iter().fold(true, |were_seen, place| {
        let is_new = place.is_none_or(|place| seen.insert(place));
        were_seen && !is_new
    })
}

/// The path of a file inside `folder`, with `/` on every system.
fn name_in(folder: &Path, path: &Path) -> String {
    let inside = path.strip_prefix(folder).unwrap_or(path);
    let parts: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}

/// One or more files that together hold one trace or several.
enum Source {
    File(File),
    /// A folder of `OpenHands` with a file for each event, and the numbers of the events.
    Events(Vec<(usize, File)>),
    /// The parts of an export of OpenTelemetry, by their names in the folder.
    Export(Vec<(String, File)>),
}

/// What an import does with a file.
enum Use {
    Runs(Result<Content, TraceError>),
    /// It is a trace, but nothing says of which run.
    Outside,
    /// It has to be unpacked first.
    Packed,
    /// It cannot be read for this reason, so it can be a damaged trace.
    Damaged(TraceError),
    Ignored,
}

impl Use {
    /// Whether the path counts, because not every run in the file says everything about itself.
    fn needs_names(&self) -> bool {
        match self {
            Self::Runs(Ok(content)) => content.traces.iter().any(|trace| !trace.origin.complete),
            Self::Runs(Err(_)) => true,
            Self::Outside | Self::Packed | Self::Damaged(_) | Self::Ignored => false,
        }
    }
}

impl Source {
    fn files(&self) -> Vec<&File> {
        match self {
            Self::File(file) => vec![file],
            Self::Events(files) => files.iter().map(|(_, file)| file).collect(),
            Self::Export(files) => files.iter().map(|(_, file)| file).collect(),
        }
    }

    fn read(&self, tools: &ToolMap, harness: Option<&str>) -> Result<Content, TraceError> {
        let context = Context { tools, harness };
        match self {
            Self::File(file) => read_file(file, context),
            Self::Events(files) => read_event_files(files, context),
            Self::Export(files) => read_export_files(files, context),
        }
    }

    /// Whether the file was written for Halbrand, and so says everything about its runs.
    fn is_own(&self) -> bool {
        // Any other file can be one long line, which would be read twice.
        self.is_named(&["jsonl"]) && self.has_own_lines()
    }

    fn has_own_lines(&self) -> bool {
        matches!(self, Self::File(Ok(path)) if is_own_file(path))
    }

    fn is_named(&self, endings: &[&str]) -> bool {
        matches!(self, Self::File(Ok(path)) if ends_in(path, endings))
    }

    fn look(&self) -> Look {
        match self {
            Self::File(Ok(path)) => look_at(path),
            Self::File(Err(_)) => Look::Nothing,
            Self::Events(_) => Look::Json,
            Self::Export(_) => Look::Export,
        }
    }

    /// What to do with a file whose path says nothing.
    fn outside(&self, tools: &ToolMap) -> Use {
        match self.look() {
            Look::Packed => return Use::Packed,
            Look::Nothing | Look::Other if !self.is_named(&ENDINGS) => return Use::Ignored,
            Look::Nothing | Look::Other | Look::Json | Look::Export => {}
        }
        let is_run = |trace: &Trace| match &trace.actions {
            Ok(_) => true,
            Err(problem) => problem.is_of_run(),
        };
        let problem = match self.read(tools, None) {
            Ok(content) if content.traces.iter().any(is_run) => return Use::Outside,
            Ok(content) => content.traces.into_iter().find_map(|t| t.actions.err()),
            Err(problem) => Some(problem),
        };
        match problem {
            None
            | Some(TraceError::NoActions | TraceError::NoReplies { .. } | TraceError::NoSpans) => {
                Use::Ignored
            }
            // Many files have fields with the same names.
            Some(TraceError::Line { .. }) if !self.has_own_lines() => Use::Ignored,
            Some(problem) => Use::Damaged(problem),
        }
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

    /// What an export says that can name its runs.
    fn offer(&self, tools: &ToolMap) -> Option<String> {
        let content = self.read(tools, None).ok()?;
        content.traces.first()?.origin.offer()
    }
}

fn ends_in(path: &Path, endings: &[&str]) -> bool {
    let ending = path.extension().and_then(|ending| ending.to_str());
    ending.is_some_and(|ending| endings.iter().any(|one| ending.eq_ignore_ascii_case(one)))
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

/// Puts the exports of OpenTelemetry together that the layout gives the same names, under the first
/// of their paths. A program can start a new file at any time, also in the middle of a run.
fn join_exports(sources: &mut BTreeMap<String, Source>, pattern: &Pattern, stop: &AtomicBool) {
    let mut alike: HashMap<Names, Vec<&String>> = HashMap::new();
    for file in sources.keys() {
        let names = pattern.names(file);
        if let Some(names) = names.filter(|names| names.get(Name::Task).is_some()) {
            alike.entry(names).or_default().push(file);
        }
    }
    let exports = alike
        .into_par_iter()
        .filter(|(_, files)| files.len() > 1 && !stop.load(Ordering::Relaxed))
        .filter_map(|(_, files)| parts_of_export(files, sources));
    let exports: Vec<Vec<String>> = exports.collect();
    for names in exports {
        let first = names[0].clone();
        let parts = names.into_iter().filter_map(|name| {
            let Source::File(file) = sources.remove(&name)? else {
                return None;
            };
            Some((name, file))
        });
        let parts = Source::Export(parts.collect());
        sources.insert(first, parts);
    }
}

/// Which of these files hold one export together, if several do.
fn parts_of_export(
    mut files: Vec<&String>,
    sources: &BTreeMap<String, Source>,
) -> Option<Vec<String>> {
    let mut has_export = false;
    files.retain(|file| {
        let look = sources[*file].look();
        has_export |= look == Look::Export;
        // An empty file can be the next part. One that is packed or cannot be opened must not go
        // unnoticed.
        matches!(look, Look::Export | Look::Nothing | Look::Packed)
    });
    (has_export && files.len() > 1).then(|| files.into_iter().cloned().collect())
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
    let mut sources = sources(files);
    join_exports(&mut sources, pattern, stop);
    let mut found = read_sources(folder, &sources, Some(pattern), tools, stop)?;
    let matching = sources.iter();
    let matching = matching.filter(|(name, _)| pattern.names(name).is_some());
    let matching: Vec<_> = matching.collect();
    let used = matching.iter().flat_map(|(_, source)| source.files());
    let outside = &mut found.outside;
    forget_links(&mut outside.traces, &sources, used);
    let wider = pattern.with_open_end();
    let mut traces = outside.traces.iter();
    let fits = !outside.traces.is_empty() && traces.all(|name| wider.names(name).is_some());
    outside.wider = fits.then(|| wider.to_string());
    outside.layout = pattern.to_string();
    if !found.runs.is_empty() {
        return Ok(found);
    }
    let named = || {
        let mut some = sources.iter().take(LOOKED_AT);
        some.find(|(_, source)| source.names_runs(tools))
    };
    let offered = || {
        let mut some = sources.iter().take(LOOKED_AT);
        some.find_map(|(file, source)| Some((file, source.offer(tools)?)))
    };
    let hint = if has_results {
        ". This looks like a jobs folder of Harbor, which needs the layout 'harbor'".to_owned()
    } else if let (Some(file), Some(wider)) = (found.outside.traces.first(), &found.outside.wider) {
        format!(". {file} is a trace, and the layout '{wider}' fits it")
    } else if let Some((file, _)) = named() {
        let folders = "*/".repeat(file.matches('/').count());
        let ending = Path::new(file).extension().unwrap_or_default();
        let layout = format!("{folders}*.{}", ending.to_string_lossy());
        format!(". {file} names its runs itself, so the layout '{layout}' is enough for it")
    } else if let Some((file, offer)) = offered() {
        format!(". {file} holds {offer}, some of which can be these names")
    } else {
        String::new()
    };
    let (folder, layout) = (folder.display().to_string(), pattern.to_string());
    Err(match matching.first() {
        Some(example) => ImportError::NoTraces {
            folder,
            layout,
            files: matching.len(),
            example: example.0.clone(),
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

/// Reads the trials of Harbor, and the files in the format of Halbrand that stand beside them.
fn read_harbor(
    folder: &Path,
    files: Files,
    tools: &ToolMap,
    stop: &AtomicBool,
) -> Result<Found, ImportError> {
    let (mut found, places) = jobs::read_jobs(folder, &files, tools, stop)?;
    let (of_trials, others): (Files, Files) = files
        .into_iter()
        .partition(|(name, _)| places.is_in_trial(name));
    let sources = sources(others);
    let mut own = read_sources(folder, &sources, None, tools, stop)?;
    let trials: HashSet<_> = found.runs.iter().map(Run::key).collect();
    if let Some(run) = own.runs.iter().find(|run| trials.contains(&run.key())) {
        return Err(run.is_second(&found.runs, IN_LINES));
    }
    found.runs.append(&mut own.runs);
    found.linked.append(&mut own.linked);
    // The job itself has some files beside its trials.
    own.ignored.retain(|name| !places.is_of_job(name));
    found.ignored = own.ignored;
    found.outside = own.outside;
    forget_links(&mut found.outside.traces, &sources, of_trials.values());
    found.outside.layout = Layout::Harbor.to_string();
    Ok(found)
}

/// Reads the runs of every file whose path the pattern fits, or that names its runs itself.
fn read_sources(
    folder: &Path,
    sources: &BTreeMap<String, Source>,
    pattern: Option<&Pattern>,
    tools: &ToolMap,
    stop: &AtomicBool,
) -> Result<Found, ImportError> {
    let named: Vec<_> = sources
        .par_iter()
        .map(|(name, source)| {
            let names = pattern.and_then(|pattern| pattern.names(name));
            let has_runs = names.is_some() || source.is_own();
            (name, source, names, has_runs)
        })
        .collect();
    let with_runs = named.iter().filter(|(.., has_runs)| *has_runs);
    let linked = linked(
        folder,
        with_runs.map(|(name, source, ..)| (*name, source.files())),
    );
    let read: Vec<_> = named
        .into_par_iter()
        .filter(|(name, ..)| !linked.contains(name) && !stop.load(Ordering::Relaxed))
        .map(|(name, source, names, has_runs)| {
            let harness = names.as_ref().and_then(|names| names.get(Name::Harness));
            let harness = harness.map(composed);
            let used = if has_runs {
                Use::Runs(source.read(tools, harness.as_deref()))
            } else {
                source.outside(tools)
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
    let mut seen = HashSet::new();
    for (file, names, used) in read {
        if let (Some(pattern), Some(names)) = (pattern, &names) {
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
                found.outside.traces.push(file.clone());
                continue;
            }
            Use::Packed => {
                found.outside.packed.push(file.clone());
                continue;
            }
            Use::Damaged(problem) => {
                found
                    .outside
                    .damaged
                    .push((file.clone(), problem.to_string()));
                continue;
            }
            Use::Runs(Err(problem)) => vec![broken(file, &names, problem)?],
            Use::Runs(Ok(Content { traces, sha256 })) => traces
                .into_iter()
                .map(|trace| {
                    let is_named = trace.origin.complete || names.get(Name::Agent).is_some();
                    found.agents_from_files |= !is_named;
                    if trace.origin.complete {
                        advice = IN_LINES;
                    }
                    run(file, &names, trace, &sha256)
                })
                .collect::<Result<Vec<_>, _>>()?,
        };
        if runs.is_empty() {
            found.ignored.push(file.clone());
        }
        for run in runs {
            if !seen.insert(run.key().map(|name| name.map(str::to_owned))) {
                return Err(run.is_second(&found.runs, advice));
            }
            found.runs.push(run);
        }
    }
    Ok(found)
}

/// Leaves out the traces that are links to files in the study, or to each other.
fn forget_links<'a>(
    traces: &mut Vec<String>,
    sources: &BTreeMap<String, Source>,
    used: impl Iterator<Item = &'a File>,
) {
    if traces.is_empty() {
        return;
    }
    let mut seen: HashSet<PathBuf> = places(used).into_iter().flatten().collect();
    traces.retain(|name| {
        let files = sources[name].files();
        !are_seen(places(files.into_iter()), &mut seen)
    });
}

/// Names a run by its path, and by its file where the path says nothing.
fn run(file: &str, names: &Names, trace: Trace, sha256: &str) -> Result<Run, ImportError> {
    let origin = trace.origin;
    let empty = Names::default();
    let names = if origin.complete { &empty } else { names };
    let in_path = |name| names.get(name).map(composed);
    let in_file = |name: &Option<String>| name.as_deref().map(composed);
    let group = in_path(Name::Group).or_else(|| in_file(&origin.group));
    if let (Some(in_path), Some(in_file)) = (in_path(Name::Task), in_file(&origin.task)) {
        if in_path != in_file && !joins(&in_file, group.as_deref(), &in_path) {
            return Err(ImportError::OtherTask {
                file: file.to_owned(),
                in_path,
                in_file,
            });
        }
    }
    let hint = match (origin.offer(), &origin.agent, &origin.model) {
        (Some(offer), ..) => format!(
            ". It holds {offer}. If some of these are the names, put them into the path of the file"
        ),
        (None, None, Some(model)) => format!(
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
        let missing = missing.map(|(name, _)| format!("{{{}}}", name.text()));
        return Err(ImportError::MissingNames {
            missing: listed(&Vec::from_iter(missing)),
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
        group,
        // The path can number the files, and each file its own runs.
        repeat: match (in_path(Name::Run), origin.repeat) {
            (Some(of_file), Some(in_file)) => Some(format!("{of_file}/{in_file}")),
            (of_file, in_file) => of_file.or(in_file),
        },
        file: file.to_owned(),
        outcome: match trace.actions {
            Err(TraceError::CutShort { .. }) => trace.outcome.without_result(),
            _ => trace.outcome,
        },
        trace: trace.actions.map_err(|problem| problem.to_string()),
        says_end: origin.says_end,
        spans: origin.spans,
        content_sha256: Some(sha256.to_owned()),
    })
}

/// Whether a name is that of a task with its group in front, such as `django__django-11099` for
/// the task `django-11099` of the group `django`.
fn joins(name: &str, group: Option<&str>, task: &str) -> bool {
    let rest = group.and_then(|group| name.strip_prefix(group));
    let between = rest.and_then(|rest| rest.strip_suffix(task));
    between.is_some_and(|text| !text.contains(char::is_alphanumeric))
}

/// A file that cannot be read is one failed run, if its path says which one.
fn broken(file: &str, names: &Names, problem: TraceError) -> Result<Run, ImportError> {
    let name = |name| names.get(name).map(composed);
    let [Some(harness), Some(agent), Some(task)] = Name::REQUIRED.map(name) else {
        return Err(ImportError::Broken {
            file: file.to_owned(),
            reason: problem.to_string(),
        });
    };
    Ok(Run {
        harness,
        harness_version: name(Name::Version),
        agent,
        model: None,
        task,
        group: name(Name::Group),
        repeat: name(Name::Run),
        file: file.to_owned(),
        trace: Err(problem.to_string()),
        says_end: false,
        spans: None,
        outcome: Outcome::default(),
        content_sha256: None,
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::AtomicBool;

    use tempfile::TempDir;

    use super::{join_exports, Layout, Source};

    #[test]
    fn no_export_is_joined_after_a_stop() {
        let folder = TempDir::new().unwrap();
        let names = ["h/a/t/1.jsonl", "h/a/t/2.jsonl"];
        let sources = || {
            let files = names.iter().enumerate().map(|(number, name)| {
                let path = folder.path().join(number.to_string());
                fs::write(&path, "{\"resourceSpans\": []}").unwrap();
                ((*name).to_owned(), Source::File(Ok(path)))
            });
            files.collect()
        };
        let Ok(Layout::Paths(pattern)) = "{harness}/{agent}/{task}/*.jsonl".parse() else {
            panic!("this is a pattern");
        };
        for (is_stopped, left) in [(false, &names[..1]), (true, &names)] {
            let mut sources = sources();
            join_exports(&mut sources, &pattern, &AtomicBool::new(is_stopped));
            assert_eq!(Vec::from_iter(sources.keys()), left, "{is_stopped}");
        }
    }
}
