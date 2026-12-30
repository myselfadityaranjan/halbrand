//! The jobs folder of Harbor, where each trial has a folder of its own.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use halbrand_anor::sha256_hex;
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::folder::{composed, linked, refuse_if_stopped, Files, Found, ImportError, Run};
use crate::formats::{read, CONTINUED};
use crate::json::parse_json;
use crate::read::{text_within, File};
use crate::room::Share;
use crate::tools::ToolMap;
use crate::trace::{read_value, Context, Outcome, Trace};

/// The logs of a trial in the order in which they are tried. Harbor can write both.
const LOGS: [&str; 2] = ["agent/trajectory.json", "agent/trajectory.atif.jsonl"];

/// Harbor's errors from grading, which starts after the agent has finished.
const GRADING_ERRORS: [&str; 6] = [
    "AddTestsDirError",
    "DownloadVerifierDirError",
    "RewardFileEmptyError",
    "RewardFileNotFoundError",
    "VerifierOutputParseError",
    "VerifierTimeoutError",
];

/// The parts of a trial's `result.json` that say what ran and how it ended.
#[derive(Deserialize)]
struct Trial {
    task_name: String,
    agent_info: Agent,
    #[serde(default)]
    exception_info: Option<Exception>,
    #[serde(default)]
    verifier_result: Value,
    #[serde(default)]
    agent_result: Value,
}

#[derive(Deserialize)]
struct Agent {
    name: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    model_info: Option<Model>,
}

#[derive(Deserialize)]
struct Model {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct Exception {
    exception_type: String,
    #[serde(default)]
    policy: Option<Policy>,
}

#[derive(Deserialize)]
struct Policy {
    #[serde(default)]
    has_valid_reward: bool,
}

impl Exception {
    /// Harbor keeps the reward of a run whose error was the agent's own, such as a timeout. Older
    /// versions do not say so.
    fn left_a_valid_reward(&self) -> bool {
        match &self.policy {
            Some(policy) => policy.has_valid_reward,
            None => self.exception_type == "AgentTimeoutError",
        }
    }

    /// Whether it ended the run, and was neither the agent's own doing nor came after its work.
    fn cut_the_run_short(&self) -> bool {
        !self.left_a_valid_reward() && !GRADING_ERRORS.contains(&self.exception_type.as_str())
    }
}

enum Entry {
    Run(Box<Run>),
    Nameless,
    /// A job, which has a `result.json` and a `config.json` too.
    Job,
}

/// The folders of the trials and of the jobs, each with a `/` at its end.
#[derive(Default)]
pub(crate) struct Places {
    trials: HashSet<String>,
    jobs: HashSet<String>,
}

impl Places {
    pub(crate) fn is_in_trial(&self, name: &str) -> bool {
        let mut ends = name.match_indices('/').map(|(at, _)| at + 1);
        self.trials.contains("") || ends.any(|end| self.trials.contains(&name[..end]))
    }

    /// Whether a job has this file directly in its folder.
    pub(crate) fn is_of_job(&self, name: &str) -> bool {
        self.jobs.contains(folder_of(name))
    }
}

fn folder_of(name: &str) -> &str {
    &name[..name.rfind('/').map_or(0, |at| at + 1)]
}

/// Reads the trials, and says where they are.
pub(crate) fn read_jobs(
    folder: &Path,
    files: &Files,
    tools: &ToolMap,
    stop: &AtomicBool,
) -> Result<(Found, Places), ImportError> {
    let describes_trial =
        |name: &str| name.ends_with("result.json") || name.ends_with("config.json");
    let trials = files.iter().filter(|(name, _)| describes_trial(name));
    let linked = linked(folder, trials);
    let read: Vec<(&String, Entry)> = files
        .par_iter()
        .filter(|(name, _)| !linked.contains(name) && !stop.load(Ordering::Relaxed))
        .filter_map(|(name, file)| {
            let folder = name.strip_suffix("result.json");
            if let Some(folder) = folder.filter(|f| f.is_empty() || f.ends_with('/')) {
                return Some((name, read_trial(files, name, folder, file, tools)));
            }
            // A trial that was cut off has no result.
            let folder = name.strip_suffix("config.json")?;
            let finished = files.contains_key(&format!("{folder}result.json"));
            let is_trial = || is_trial(&json_of(file, &mut Share::new()));
            (!finished && is_trial()).then_some((name, Entry::Nameless))
        })
        .collect();
    refuse_if_stopped(stop)?;

    let mut found = Found {
        linked: linked.into_iter().cloned().collect(),
        ..Found::default()
    };
    found.linked.sort();
    let mut places = Places::default();
    let of_links = found.linked.iter().map(|name| folder_of(name).to_owned());
    places.trials.extend(of_links);
    let mut repeats: HashMap<(String, String, String), usize> = HashMap::new();
    for (name, entry) in read {
        let folders = match entry {
            Entry::Job => &mut places.jobs,
            Entry::Nameless | Entry::Run(_) => &mut places.trials,
        };
        folders.insert(folder_of(name).to_owned());
        match entry {
            Entry::Job => {}
            Entry::Nameless => found.nameless.push(name.clone()),
            Entry::Run(mut run) => {
                let key = (run.harness.clone(), run.agent.clone(), run.task.clone());
                let count = repeats.entry(key).or_default();
                *count += 1;
                run.repeat = (*count > 1).then(|| count.to_string());
                found.runs.push(*run);
            }
        }
    }
    Ok((found, places))
}

fn is_trial(data: &Option<Value>) -> bool {
    data.as_ref().is_some_and(|d| d.get("trial_name").is_some())
}

fn json_of(file: &File, share: &mut Share) -> Option<Value> {
    parse_json(&text_within(file, share).ok()?)
}

/// What a `result.json` says about its trial, or what it is instead.
fn describe(result: &File) -> Result<Trial, Entry> {
    let mut share = Share::new();
    let data = json_of(result, &mut share);
    if data.is_some() && !is_trial(&data) {
        return Err(Entry::Job);
    }
    let trial = data.and_then(|data| serde_json::from_value(data).ok());
    trial.ok_or(Entry::Nameless)
}

fn read_trial(files: &Files, name: &str, folder: &str, result: &File, tools: &ToolMap) -> Entry {
    let trial = match describe(result) {
        Ok(trial) => trial,
        Err(entry) => return entry,
    };
    let harness = composed(&trial.agent_info.name);
    let error = trial.exception_info.as_ref();
    let log = read_log(files, folder, error, tools, &harness);
    let reward = trial.verifier_result.pointer("/rewards/reward");
    let reward = reward.filter(|_| error.is_none_or(Exception::left_a_valid_reward));
    let model = trial.agent_info.model_info.and_then(|model| model.name);
    let cost = trial.agent_result.get("cost_usd").and_then(Value::as_f64);
    let (trace, content_sha256) = match log {
        Ok((trace, sha256)) => (Ok(trace), Some(sha256)),
        Err(reason) => (Err(reason), None),
    };
    let cost_of_log = trace.as_ref().ok().and_then(|t| t.outcome.cost_usd);
    Entry::Run(Box::new(Run {
        group: None,
        harness_version: trial.agent_info.version.filter(|v| !v.is_empty()),
        agent: model
            .filter(|m| !m.is_empty())
            .map_or_else(|| "unknown".to_owned(), |model| composed(&model)),
        // Harbor names the agent after the model, so there is nothing to compare.
        model: None,
        task: composed(&trial.task_name),
        repeat: None,
        file: name.to_owned(),
        outcome: Outcome {
            score: reward.and_then(Value::as_f64),
            solved: None,
            cost_usd: cost.or(cost_of_log),
        },
        trace: trace.and_then(|t| t.actions.map_err(|problem| problem.to_string())),
        content_sha256,
        says_end: true,
        harness,
    }))
}

/// Reads the log of a trial, and gives the checksum of its first file.
fn read_log(
    files: &Files,
    folder: &str,
    error: Option<&Exception>,
    tools: &ToolMap,
    harness: &str,
) -> Result<(Trace, String), String> {
    if let Some(error) = error.filter(|error| error.cut_the_run_short()) {
        return Err(format!("the run was cut short by {}", error.exception_type));
    }
    let log = LOGS
        .iter()
        .find_map(|log| Some((log, files.get(&format!("{folder}{log}"))?)));
    let Some((name, log)) = log else {
        return Err(format!(
            "it has no {}, and no log in the newer format",
            LOGS[0]
        ));
    };
    let mut share = Share::new();
    let text = text_within(log, &mut share)?;
    let sha256 = sha256_hex(text.as_bytes());
    let context = Context {
        tools,
        harness: Some(harness),
    };
    let mut traces = match whole_log(files, folder, text, &mut share)? {
        Log::Whole(log) => read_value(log, context),
        Log::Lines(text) => read(&text, context),
    }
    .map_err(|problem| problem.to_string())?;
    match (traces.pop(), traces.len()) {
        (Some(trace), 0) => Ok((trace, sha256)),
        (Some(_), others) => Err(format!("its {name} holds {} runs", others + 1)),
        (None, _) => Err(format!("its {name} is not a log of Harbor")),
    }
}

enum Log {
    Whole(Value),
    Lines(String),
}

/// Reads a log. With one of its settings, Terminus 2 starts another file each time that it sums up
/// its context. Each file names the next one, and the last one has the costs of all.
fn whole_log(files: &Files, folder: &str, text: String, share: &mut Share) -> Result<Log, String> {
    let Some(mut log) = parse_json(&text) else {
        return Ok(Log::Lines(text));
    };
    let mut seen = BTreeSet::new();
    while let Some(next) = log.get(CONTINUED).and_then(Value::as_str) {
        let next = next.to_owned();
        let problem = |problem| format!("its log goes on in {next}, which {problem}");
        if !seen.insert(next.clone()) {
            return Err(problem("was already part of it"));
        }
        // Only listed files are found, so no name leads out of the folder of the trial.
        let file = files.get(&format!("{folder}agent/{next}"));
        let text = text_within(file.ok_or_else(|| problem("is missing"))?, share)?;
        let mut part = parse_json(&text).ok_or_else(|| problem("is not valid JSON"))?;
        let (Some(steps), Some(more)) = (steps_of(&mut log), steps_of(&mut part)) else {
            return Err(problem(
                "cannot be joined to it, because one of them has no steps",
            ));
        };
        steps.append(more);
        std::mem::swap(steps, more);
        log = part;
    }
    Ok(Log::Whole(log))
}

fn steps_of(log: &mut Value) -> Option<&mut Vec<Value>> {
    log.get_mut("steps")?.as_array_mut()
}
