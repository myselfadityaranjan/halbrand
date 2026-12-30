//! Small studies whose results can be worked out by hand.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use halbrand::records::{
    AssignmentRecord, ClockDomain, ContextRecord, InputMode, LabelRecord, LabelSource,
    ObservationRecord, OutcomeRecord, PhysicalUnit, PlannedRole, SourceGranularity, TerminalStatus,
    Trust,
};
use halbrand::{NewStudy, Study};
use halbrand_anor::sha256_hex;
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};

pub const STUDY: &str = r#"
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
views = ["path_v1"]
cutoffs_ms = [800]
primary = "path_v1@800"

[extract]
vocabulary = ["read", "open", "wait"]
"#;

/// One agent's work on one task.
#[derive(Debug, Clone)]
pub struct Run {
    pub task: String,
    pub agent: &'static str,
    pub harness: &'static str,
    pub actions: Vec<&'static str>,
    pub outsider: bool,
    pub status: TerminalStatus,
    pub score: Option<f64>,
    pub solved: Option<bool>,
    /// What the label says, if not the agent.
    pub label: Option<&'static str>,
    /// What the context says, if not the harness.
    pub harness_in_context: Option<&'static str>,
}

impl Run {
    pub fn id(&self) -> String {
        format!("{}/{}/{}", self.task, self.agent, self.harness)
    }
}

pub fn run(
    task: impl Into<String>,
    agent: &'static str,
    harness: &'static str,
    actions: &[&'static str],
) -> Run {
    Run {
        task: task.into(),
        agent,
        harness,
        actions: actions.to_vec(),
        outsider: false,
        status: TerminalStatus::Completed,
        score: None,
        solved: None,
        label: None,
        harness_in_context: None,
    }
}

/// Every known agent takes the same path in both harnesses, and nobody else takes it. There are
/// three outsiders, so that calibration and the test can each have their own.
pub fn easy(tasks: usize) -> Vec<Run> {
    let mut runs = Vec::new();
    for task in 0..tasks {
        for harness in ["X", "Y"] {
            runs.push(run(format!("t{task}"), "A", harness, &["read", "open"]));
            runs.push(run(format!("t{task}"), "B", harness, &["open", "read"]));
            for agent in ["C", "D", "E"] {
                let mut stranger = run(format!("t{task}"), agent, harness, &["wait"; 4]);
                stranger.outsider = true;
                runs.push(stranger);
            }
        }
    }
    runs
}

pub fn assignment(run: &Run) -> AssignmentRecord {
    AssignmentRecord {
        trial_id: run.id(),
        block_id: run.task.clone(),
        planned_role: if run.outsider {
            PlannedRole::Outsider
        } else {
            PlannedRole::Known
        },
        source_revision: "v1".to_owned(),
        started_ms: 0,
        terminal_status: run.status,
        reason: None,
        participant_id: None,
        dropped_events: 0,
    }
}

pub fn events(run: &Run) -> Vec<ObservationRecord> {
    let actions = (0..).zip((100..).step_by(100)).zip(&run.actions);
    actions
        .map(|((seq, at), action)| ObservationRecord {
            trial_id: run.id(),
            stream_id: "main".to_owned(),
            seq,
            event_kind: (*action).to_owned(),
            occurred_ms: at - 10,
            available_ms: at,
            device_ms: None,
            clock_domain: ClockDomain::ServiceAvailability,
            unit: PhysicalUnit::Count,
            value: None,
            dx: None,
            dy: None,
            segment_id: 0,
            input_mode: InputMode::Programmatic,
            quality_flags: Vec::new(),
            revision: 1,
        })
        .collect()
}

pub fn context(run: &Run) -> ContextRecord {
    ContextRecord {
        trial_id: run.id(),
        task_lineage: run.task.clone(),
        application_family: "default".to_owned(),
        runner: run.harness_in_context.unwrap_or(run.harness).to_owned(),
        input_mode: InputMode::Programmatic,
        condition: "default".to_owned(),
        platform: String::new(),
        protocol: String::new(),
        source_granularity: SourceGranularity::EventStream,
        factors: BTreeMap::new(),
    }
}

pub fn label(run: &Run) -> LabelRecord {
    LabelRecord {
        trial_id: run.id(),
        interval_start_ms: 0,
        interval_end_ms: 0,
        target: run.label.unwrap_or(run.agent).to_owned(),
        source: LabelSource::VerifiedLab,
        confidence: 1.0,
        segment_id: None,
    }
}

/// A study with these runs.
pub fn study(folder: &Path, toml: &str, runs: &[Run]) -> Study {
    let study = Study::create(folder, toml, NewStudy::default()).unwrap();
    fill(&study, runs);
    study
}

/// Makes these the runs of a study. It has outcomes if any run has one.
pub fn fill(study: &Study, runs: &[Run]) {
    let bundle = study.bundle();
    let assignments: Vec<_> = runs.iter().map(assignment).collect();
    bundle.write_assignments(&assignments).unwrap();
    let observations: Vec<_> = runs.iter().flat_map(events).collect();
    bundle.write_observations(&observations).unwrap();
    let contexts: Vec<_> = runs.iter().map(context).collect();
    bundle.write_context(&contexts).unwrap();
    let labels: Vec<_> = runs.iter().map(label).collect();
    bundle.write_labels(&labels, Trust::default()).unwrap();
    let ended = runs
        .iter()
        .filter(|r| r.score.is_some() || r.solved.is_some());
    let outcomes: Vec<_> = ended
        .map(|run| OutcomeRecord {
            trial_id: run.id(),
            score: run.score,
            solved: run.solved,
            cost_usd: None,
        })
        .collect();
    if !outcomes.is_empty() {
        bundle.write_outcomes(&outcomes).unwrap();
    }
}

/// Files by their path in a folder.
pub type Files = BTreeMap<String, Vec<u8>>;

/// Every file of a study with its content, except for the lock.
pub fn files(folder: &Path) -> Files {
    let mut found = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else if !path.ends_with(".lock") {
                let name = path.strip_prefix(folder).unwrap();
                found.insert(name.display().to_string(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// Replaces a file of a study by hand, together with its checksum.
pub fn replace(folder: &Path, name: &str, text: &str) {
    let path = folder.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["artifact_checksums"][name] = sha256_hex(text.as_bytes()).into();
    fs::write(folder.join(name), text).unwrap();
    fs::write(path, manifest.to_string()).unwrap();
}

/// A trace of mini-swe-agent. Its comment makes it differ from the other ones.
pub fn trace(name: &str, commands: &[&str], info: Value) -> Value {
    let replies = commands.iter().map(|command| {
        json!({
            "role": "assistant",
            "content": format!("THOUGHT: {name}\n\n```bash\n{command}\n```"),
        })
    });
    json!({
        "trajectory_format": "mini-swe-agent-1",
        "messages": replies.collect::<Vec<_>>(),
        "info": info,
    })
}

pub fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Two agents in two harnesses on some tasks.
pub fn traces(tasks: usize) -> TempDir {
    let folder = tempdir().unwrap();
    for task in 0..tasks {
        for (agent, command) in [("alpha", "cat a.py"), ("beta", "pytest")] {
            for harness in ["one", "two"] {
                let name = format!("traces/{harness}/{agent}/t{task}.json");
                let trace = trace(
                    &name,
                    &[command, "ls"],
                    json!({ "exit_status": "LimitsExceeded" }),
                );
                write(folder.path(), &name, &trace.to_string());
            }
        }
    }
    folder
}
