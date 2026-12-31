//! The jobs folder of Harbor, where each trial has a folder of its own.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use halbrand_anor::sha256_hex;
use rayon::prelude::*;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::folder::{composed, linked, refuse_if_stopped, Files, Found, ImportError, Run};
use crate::formats::{read, CONTINUED};
use crate::json::parse_json;
use crate::read::{text_in, texts_of, File};
use crate::room::shared_room;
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

/// Harbor's errors that are the agent's own doing, so that the reward counts. Older versions leave
/// this out of the `result.json`.
const AGENT_ERRORS: [&str; 8] = [
    "AgentSafetyRefusalError",
    "AgentTimeoutError",
    "ContentPolicyViolationError",
    "ContextLengthExceededError",
    "ContextWindowExceededError",
    "NonZeroAgentExitCodeError",
    "OutputLengthExceededError",
    "OutputTokenExceededError",
];

/// The parts of a trial's `result.json` that say what ran and how it ended.
#[derive(Deserialize)]
struct Trial {
    task_name: String,
    agent_info: Agent,
    #[serde(default)]
    exception_info: Option<Exception>,
    #[serde(default, rename = "verifier_result", deserialize_with = "reward")]
    score: Option<f64>,
    #[serde(default, rename = "agent_result", deserialize_with = "cost")]
    cost_usd: Option<f64>,
}

/// These parts can hold anything, which is not kept.
fn number_in<'a, D: Deserializer<'a>>(part: D, place: &str) -> Result<Option<f64>, D::Error> {
    let part = Value::deserialize(part)?;
    Ok(part.pointer(place).and_then(Value::as_f64))
}

fn reward<'a, D: Deserializer<'a>>(part: D) -> Result<Option<f64>, D::Error> {
    number_in(part, "/rewards/reward")
}

fn cost<'a, D: Deserializer<'a>>(part: D) -> Result<Option<f64>, D::Error> {
    number_in(part, "/cost_usd")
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
    /// Harbor keeps the reward of a run whose error was the agent's own, such as a timeout.
    fn left_a_valid_reward(&self) -> bool {
        match &self.policy {
            Some(policy) => policy.has_valid_reward,
            None => AGENT_ERRORS.contains(&self.exception_type.as_str()),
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
    let linked = linked(folder, trials.map(|(name, file)| (name, vec![file])));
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
            let is_trial = || with_json(file, |data| data.get("trial_name").is_some());
            (!finished && is_trial() == Some(true)).then_some((name, Entry::Nameless))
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

/// Hands the values in a file to `read`, which must not keep them.
fn with_json<T>(file: &File, read: impl FnOnce(Value) -> T) -> Option<T> {
    let held = text_in(shared_room(), file).ok()?;
    let [text] = &held.value;
    parse_json(text).map(read)
}

/// What a `result.json` says about its trial, or what it is instead.
fn describe(result: &File) -> Result<Trial, Entry> {
    let trial = with_json(result, |data| match data.get("trial_name") {
        None => Err(Entry::Job),
        Some(_) => serde_json::from_value(data).map_err(|_| Entry::Nameless),
    });
    trial.unwrap_or(Err(Entry::Nameless))
}

fn read_trial(files: &Files, name: &str, folder: &str, result: &File, tools: &ToolMap) -> Entry {
    let trial = match describe(result) {
        Ok(trial) => trial,
        Err(entry) => return entry,
    };
    let harness = composed(&trial.agent_info.name);
    let error = trial.exception_info.as_ref();
    let log = read_log(files, folder, error, tools, &harness);
    let has_valid_score = error.is_none_or(Exception::left_a_valid_reward);
    let score = trial.score.filter(|_| has_valid_score);
    let model = trial.agent_info.model_info.and_then(|model| model.name);
    let (trace, content_sha256) = match log {
        Ok((trace, sha256)) => (Ok(trace), Some(sha256)),
        Err(reason) => (Err(reason), None),
    };
    let cost_of_log = trace.as_ref().ok().and_then(|t| t.outcome.cost_usd);
    let spans = trace.as_ref().ok().and_then(|t| t.origin.spans.clone());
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
            score,
            solved: None,
            cost_usd: trial.cost_usd.or(cost_of_log),
        },
        trace: trace.and_then(|t| t.actions.map_err(|problem| problem.to_string())),
        content_sha256,
        says_end: true,
        spans,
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
    let context = Context {
        tools,
        harness: Some(harness),
    };
    let (sha256, traces) = {
        let held = text_in(shared_room(), log)?;
        let [text] = &held.value;
        let is_whole = !text.contains(CONTINUED);
        let traces = is_whole.then(|| read(text, context));
        (sha256_hex(text.as_bytes()), traces)
    };
    let mut traces = match traces {
        Some(traces) => traces.map_err(|problem| problem.to_string())?,
        None => read_parts(&parts_of(files, folder, log)?, context)?,
    };
    match (traces.pop(), traces.len()) {
        (Some(trace), 0) => Ok((trace, sha256)),
        (Some(_), others) => Err(format!("its {name} holds {} runs", others + 1)),
        (None, _) => Err(format!("its {name} is not a log of Harbor")),
    }
}

/// A file in which a log goes on, by its name. The first part has none.
type Part<'a> = (String, &'a File);

fn not_joined(next: &str, problem: &str) -> String {
    format!("its log goes on in {next}, which {problem}")
}

/// All files of a log. With one of its settings, Terminus 2 starts another file each time that it
/// sums up its context, and each file names the next one.
fn parts_of<'a>(files: &'a Files, folder: &str, log: &'a File) -> Result<Vec<Part<'a>>, String> {
    let mut parts = Vec::new();
    let mut seen = BTreeSet::new();
    let mut part = (String::new(), log);
    loop {
        let next = with_json(part.1, |data| {
            let next = data.get(CONTINUED).and_then(Value::as_str);
            next.map(str::to_owned)
        });
        parts.push(part);
        let Some(next) = next.flatten() else {
            return Ok(parts);
        };
        if !seen.insert(next.clone()) {
            return Err(not_joined(&next, "was already part of it"));
        }
        // Only listed files are found, so no name leads out of the folder of the trial.
        let file = files.get(&format!("{folder}agent/{next}"));
        let file = file.ok_or_else(|| not_joined(&next, "is missing"))?;
        part = (next, file);
    }
}

/// Reads a log from all of its parts. The last one has the costs of all.
fn read_parts(parts: &[Part], context: Context) -> Result<Vec<Trace>, String> {
    let files: Vec<&File> = parts.iter().map(|(_, file)| *file).collect();
    let texts = texts_of(&files, |_, problem| problem)?;
    let mut texts = parts.iter().zip(&texts.value);
    let Some((_, first)) = texts.next() else {
        return Ok(Vec::new());
    };
    let Some(mut log) = parse_json(first) else {
        // The newer format has a value on each line, and never goes on elsewhere.
        return read(first, context).map_err(|problem| problem.to_string());
    };
    for ((name, _), text) in texts {
        let part = parse_json(text);
        let mut part = part.ok_or_else(|| not_joined(name, "is not valid JSON"))?;
        let (Some(steps), Some(more)) = (steps_of(&mut log), steps_of(&mut part)) else {
            let problem = "cannot be joined to it, because one of them has no steps";
            return Err(not_joined(name, problem));
        };
        steps.append(more);
        std::mem::swap(steps, more);
        log = part;
    }
    read_value(log, context).map_err(|problem| problem.to_string())
}

fn steps_of(log: &mut Value) -> Option<&mut Vec<Value>> {
    log.get_mut("steps")?.as_array_mut()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::AtomicBool;

    use serde_json::json;
    use tempfile::TempDir;

    use super::read_jobs;
    use crate::folder::Files;
    use crate::room::{waits, FREE};
    use crate::tools::ToolMap;

    #[test]
    fn every_file_of_a_trial_waits_for_room() {
        let blank = " ".repeat(usize::try_from(FREE).unwrap());
        let result = json!({"trial_name": "1", "task_name": "t", "agent_info": {"name": "h"}});
        let last = include_str!("../tests/fixtures/atif_v1.json");
        let first = last.replacen('{', r#"{"continued_trajectory_ref": "2.json","#, 1);
        let texts = [
            ("result.json", result.to_string()),
            ("agent/trajectory.json", first),
            ("agent/2.json", last.to_owned()),
        ];
        for (large, _) in &texts {
            let folder = TempDir::new().unwrap();
            fs::create_dir(folder.path().join("agent")).unwrap();
            let files = texts.iter().map(|(name, text)| {
                let path = folder.path().join(name);
                let blank = if name == large { &blank } else { "" };
                fs::write(&path, format!("{text}{blank}")).unwrap();
                ((*name).to_owned(), Ok(path))
            });
            let files: Files = files.collect();
            let (tools, stop) = (ToolMap::default(), AtomicBool::new(false));
            let read = || {
                let (found, _) = read_jobs(folder.path(), &files, &tools, &stop).unwrap();
                found.runs[0].trace.is_ok()
            };
            assert_eq!(waits(read), (true, true), "{large}");
        }
    }
}
