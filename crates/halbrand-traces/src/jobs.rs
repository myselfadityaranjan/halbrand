//! The jobs folder of Harbor, where each trial has a folder of its own.

use std::collections::HashMap;

use rayon::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::action::Actions;
use crate::folder::{actions_of, text_of, Files, Found, Run};
use crate::json::parse_json;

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

pub(crate) fn read_jobs(files: &Files) -> Found {
    let read: Vec<(&String, Entry)> = files
        .par_iter()
        .filter_map(|(name, file)| {
            let folder = name.strip_suffix("result.json");
            if let Some(folder) = folder.filter(|f| f.is_empty() || f.ends_with('/')) {
                return Some((name, read_trial(files, name, folder, &text_of(file))));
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

fn read_trial(files: &Files, name: &str, folder: &str, text: &Result<String, String>) -> Entry {
    let data = text.as_ref().ok().and_then(|text| parse_json(text));
    if data.is_some() && !is_trial(&data) {
        return Entry::Job;
    }
    let Some(Ok(trial)) = data.map(serde_json::from_value::<Trial>) else {
        return Entry::Nameless;
    };
    let trace = read_log(files, folder, trial.exception_info.as_ref());
    let model = trial.agent_info.model_info.and_then(|model| model.name);
    Entry::Run(Box::new(Run {
        harness: trial.agent_info.name,
        harness_version: trial.agent_info.version.filter(|v| !v.is_empty()),
        agent: model
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "unknown".to_owned()),
        task: trial.task_name,
        repeat: None,
        file: name.to_owned(),
        trace,
    }))
}

fn read_log(files: &Files, folder: &str, error: Option<&Exception>) -> Result<Actions, String> {
    if let Some(error) = error.filter(|error| cut_the_run_short(error)) {
        return Err(format!("the run was cut short by {}", error.exception_type));
    }
    let Some(log) = files.get(&format!("{folder}agent/trajectory.json")) else {
        let newer = files.contains_key(&format!("{folder}agent/trajectory.atif.jsonl"));
        return Err(if newer {
            "it only has an ATIF version 2 log; run Harbor with --atif-version 1".to_owned()
        } else {
            "it has no agent/trajectory.json".to_owned()
        });
    };
    let actions = actions_of(log)?;
    actions.ok_or_else(|| "its agent/trajectory.json is not an ATIF version 1 log".to_owned())
}

/// Whether an error ended the run, and was neither the agent's own doing nor came after its work.
fn cut_the_run_short(error: &Exception) -> bool {
    // Harbor keeps the score of a run whose error was the agent's own, such as a timeout.
    let agents_own = error.policy.as_ref().is_some_and(|p| p.has_valid_reward);
    !agents_own && !GRADING_ERRORS.contains(&error.exception_type.as_str())
}
