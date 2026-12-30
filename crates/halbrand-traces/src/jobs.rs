//! The jobs folder of Harbor, where each trial has a folder of its own.

use std::collections::{BTreeSet, HashMap};

use rayon::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::folder::{composed, text_of, File, Files, Found, Run};
use crate::formats::CONTINUED;
use crate::json::parse_json;
use crate::tools::ToolMap;
use crate::trace::{read_traces, read_value, Outcome, Trace};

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

enum Entry {
    Run(Box<Run>),
    Nameless,
    /// A job, which has a `result.json` and a `config.json` too.
    Job,
}

pub(crate) fn read_jobs(files: &Files, tools: &ToolMap) -> Found {
    let read: Vec<(&String, Entry)> = files
        .par_iter()
        .filter_map(|(name, file)| {
            let folder = name.strip_suffix("result.json");
            if let Some(folder) = folder.filter(|f| f.is_empty() || f.ends_with('/')) {
                return Some((name, read_trial(files, name, folder, &text_of(file), tools)));
            }
            // A trial that was cut off has no result.
            let folder = name.strip_suffix("config.json")?;
            let finished = files.contains_key(&format!("{folder}result.json"));
            let is_trial = || is_trial(&text_of(file).ok().and_then(|text| parse_json(&text)));
            (!finished && is_trial()).then_some((name, Entry::Nameless))
        })
        .collect();

    let mut found = Found::default();
    let mut repeats: HashMap<(String, String, String), usize> = HashMap::new();
    for (name, entry) in read {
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
    found
}

fn is_trial(data: &Option<Value>) -> bool {
    data.as_ref().is_some_and(|d| d.get("trial_name").is_some())
}

fn read_trial(
    files: &Files,
    name: &str,
    folder: &str,
    text: &Result<String, String>,
    tools: &ToolMap,
) -> Entry {
    let data = text.as_ref().ok().and_then(|text| parse_json(text));
    if data.is_some() && !is_trial(&data) {
        return Entry::Job;
    }
    let Some(Ok(trial)) = data.map(serde_json::from_value::<Trial>) else {
        return Entry::Nameless;
    };
    let harness = composed(&trial.agent_info.name);
    let log = read_log(
        files,
        folder,
        trial.exception_info.as_ref(),
        tools,
        &harness,
    );
    let model = trial.agent_info.model_info.and_then(|model| model.name);
    let cost = trial.agent_result.get("cost_usd").and_then(Value::as_f64);
    let cost_of_log = log.as_ref().ok().and_then(|log| log.outcome.cost_usd);
    Entry::Run(Box::new(Run {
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
            score: trial
                .verifier_result
                .pointer("/rewards/reward")
                .and_then(Value::as_f64),
            solved: None,
            cost_usd: cost.or(cost_of_log),
        },
        trace: log.and_then(|log| log.actions.map_err(|problem| problem.to_string())),
        harness,
    }))
}

fn read_log(
    files: &Files,
    folder: &str,
    error: Option<&Exception>,
    tools: &ToolMap,
    harness: &str,
) -> Result<Trace, String> {
    if let Some(error) = error.filter(|error| cut_the_run_short(error)) {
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
    let mut traces = match whole_log(files, folder, log)? {
        Log::Whole(log) => read_value(log, tools, Some(harness)),
        Log::Lines(text) => read_traces(&text, tools, Some(harness)),
    }
    .map_err(|problem| problem.to_string())?;
    match (traces.pop(), traces.len()) {
        (Some(trace), 0) => Ok(trace),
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
fn whole_log(files: &Files, folder: &str, first: &File) -> Result<Log, String> {
    let text = text_of(first)?;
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
        let text = text_of(file.ok_or_else(|| problem("is missing"))?)?;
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

/// Whether an error ended the run, and was neither the agent's own doing nor came after its work.
fn cut_the_run_short(error: &Exception) -> bool {
    // Harbor keeps the score of a run whose error was the agent's own, such as a timeout.
    let agents_own = error.policy.as_ref().is_some_and(|p| p.has_valid_reward);
    !agents_own && !GRADING_ERRORS.contains(&error.exception_type.as_str())
}
