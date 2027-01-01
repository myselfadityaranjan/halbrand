//! Files that real programs wrote while a scripted model told them what to do, so that the calls
//! they made are known. `tests/real-traces/README.md` in the repository says how they were made.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use halbrand_traces::{read_folder, read_traces, Actions, Known, Layout, ToolMap};
use serde_json::{json, Value};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/real");

/// The scenarios that are not simply read as they happened, with a part of each difference.
const DIFFERENT: [(&str, &[&str]); 26] = [
    // No span says that an agent handed over, and the calls of both agents are still one run.
    (
        "agent-framework/handoff",
        &["read search_text read_file edit_file run_command, and not search_text handoff_to_fixer"],
    ),
    ("agent-framework/killed", &["a span of its trace is missing or has no end"]),
    // The server of MCP has another program, and its spans do not name the call they belong to.
    ("ai-sdk/mcp_traced_server", &["a call of 'price' was recorded that can be one of its own"]),
    ("autogen/crew", &["its agent works for a team, a crew or a conversation"]),
    ("autogen/model_error", &["the run did not end by itself: RateLimitError"]),
    ("autogen/single", &["4 without arguments"]),
    ("codex-otel/subagent", &["2 without arguments"]),
    ("codex/killed", &["the run did not end by itself"]),
    // A session is one run, also if it has two turns.
    (
        "codex/two_turns",
        &[
            "read exec_command exec_command exec_command apply_patch exec_command exec_command",
            "missing: apply_patch exec_command exec_command",
        ],
    ),
    ("crewai-openinference/model_error", &["the run did not end by itself: openai.RateLimitError"]),
    ("crewai-openllmetry/mcp", &["a client of MCP recorded its calls"]),
    ("crewai-openllmetry/parallel", &["none of its spans is the call of a tool"]),
    ("gemini-cli/killed", &["it ends with the call of a tool"]),
    // The setting that records the arguments was not on.
    ("google-adk/single_default", &["4 without arguments"]),
    // The model asked for a tool that OpenCode did not offer to it.
    ("harbor/opencode", &["read read grep bash invalid bash bash, and not read grep bash edit"]),
    ("harbor/terminus_tasks", &["the run was cut short by RateLimitError"]),
    // Inspect did not write the sample that it was working on.
    ("inspect/killed", &["missing: read_file search read_file"]),
    // A sample is one run, also if several agents work on it.
    (
        "inspect/workflow",
        &["read read_file search edit_file run_tests", "missing: edit_file run_tests"],
    ),
    ("langgraph-langsmith/model_error", &["the run did not end by itself: Exception"]),
    ("mini-swe-agent-2/killed", &[NO_END]),
    ("openai-agents-official/handoff", &["and not search_text transfer_to_fixer read_file"]),
    ("openai-agents-official/model_error", &[NO_END]),
    ("openai-agents-openllmetry/subagent", &["an agent began while a call of another one went on"]),
    ("openhands-sdk/killed", &[NO_END]),
    ("smolagents/subagent", &["an agent that works itself has another one inside it"]),
    ("swe-agent/killed", &[NO_END]),
];
const NO_END: &str = "nothing says that something ended it";

/// A run as Halbrand reads it.
struct Read {
    harness: Option<String>,
    actions: Result<Actions, String>,
    says_end: bool,
}

/// All folders with a `truth.json`, by the names of their program and scenario.
fn folders(root: &Path) -> BTreeMap<String, PathBuf> {
    let inside = |folder: &Path| {
        let entries = fs::read_dir(folder).into_iter().flatten();
        Vec::from_iter(entries.map(|entry| entry.unwrap().path()))
    };
    let folders = inside(root)
        .into_iter()
        .flat_map(|program| inside(&program));
    let folders = folders.filter(|folder| folder.join("truth.json").exists());
    folders
        .map(|folder| {
            let name = folder.strip_prefix(root).unwrap();
            (name.to_str().unwrap().replace('\\', "/"), folder)
        })
        .collect()
}

/// Reads the files of a folder as an import would do it.
fn read(program: &str, folder: &Path, tools: &ToolMap) -> Result<Vec<Read>, String> {
    for spans in ["spans.jsonl", "traces.jsonl"] {
        if let Ok(text) = fs::read_to_string(folder.join(spans)) {
            let harness = harness_of(program);
            let traces = read_traces(&text, tools, Some(harness)).map_err(|e| e.to_string())?;
            let runs = traces.into_iter().map(|trace| Read {
                harness: Some(harness.to_owned()),
                actions: trace.actions.map_err(|problem| problem.to_string()),
                says_end: trace.origin.says_end,
            });
            return Ok(runs.collect());
        }
    }
    let (inside, layout) = match program {
        "codex" => ("", "{agent}/*/*/*/{task}.jsonl"),
        "harbor" => ("jobs", "harbor"),
        "inspect" => ("", "2*"),
        "openhands-sdk" => ("", "{agent}/{task}/events"),
        "swe-agent" => ("", "{agent}/{task}/*.traj"),
        _ if folder.join("run").exists() => ("run", "*/{task}.traj.json"),
        _ => ("", "{task}.traj.json"),
    };
    let layout: Layout = layout.parse().unwrap();
    let found = read_folder(&folder.join(inside), &layout, tools).map_err(|e| e.to_string())?;
    let runs = found.runs.into_iter().map(|run| Read {
        harness: Some(run.harness),
        actions: run.trace,
        says_end: run.says_end,
    });
    Ok(runs.collect())
}

fn harness_of(program: &str) -> &str {
    match program {
        "codex-otel" => "codex",
        "mini-swe-agent-2" | "mini-swe-agent-3" => "mini-swe-agent",
        "openhands-otel" | "openhands-sdk" => "openhands",
        other => other,
    }
}

/// The name of a tool in the file, which is not always the one that the model used.
fn recorded_name(program: &str, call: &Value) -> String {
    let name = call["asked_as"].as_str().or(call["tool"].as_str()).unwrap();
    match (program, name) {
        ("codex-otel", _) => format!("{}{name}", call["namespace"].as_str().unwrap_or_default()),
        ("openhands-otel", "file_editor") => "FileEditorAction".to_owned(),
        ("openhands-otel", "finish") => "FinishAction".to_owned(),
        ("openhands-otel", "glob") => "GlobAction".to_owned(),
        ("openhands-otel", "grep") => "GrepAction".to_owned(),
        ("openhands-otel", "task") => "TaskAction".to_owned(),
        ("openhands-otel", "terminal") => "TerminalAction".to_owned(),
        ("openai-agents-openinference" | "openai-agents-openllmetry", "transfer_to_fixer") => {
            "handoff".to_owned()
        }
        (_, "delegate_work_to_coworker") if program.starts_with("crewai-openinference") => {
            "Delegate work to coworker".to_owned()
        }
        _ => name.to_owned(),
    }
}

/// What the agent did according to `truth.json`, read with the same rules as the file. Without a
/// call there is nothing to read.
fn happened(program: &str, harness: &str, calls: &[&Value], tools: &ToolMap) -> Option<Actions> {
    let lines = calls.iter().map(|call| {
        let arguments = match &call["arguments"] {
            Value::Object(arguments) => json!(arguments),
            input => json!({"input": input}),
        };
        let tool = recorded_name(program, call);
        let line = json!({"harness": harness, "agent": "a", "task": "t", "tool": tool,
            "arguments": arguments});
        line.to_string()
    });
    let lines = Vec::from_iter(lines).join("\n");
    let traces = read_traces(&lines, tools, None).ok()?;
    Some(traces.into_iter().next()?.actions.unwrap())
}

/// The calls of a run that count. The last command of mini-swe-agent only hands in the result.
fn calls_of(run: &Value) -> Vec<&Value> {
    let calls = run["calls"].as_array().unwrap().iter();
    let hands_in = |call: &&Value| {
        let command = call["arguments"]["command"].as_str();
        command.is_some_and(|command| command.contains("COMPLETE_TASK_AND_SUBMIT"))
    };
    let calls = calls.filter(|call| call["ran"] != false && !hands_in(call));
    calls.collect()
}

/// Rules for the tools that Halbrand does not know. Each value of one argument is another action, so
/// arguments that are read wrongly are other actions.
fn rules(program: &str, harness: &str, calls: &[&Value]) -> ToolMap {
    let actions = ["read", "search", "edit", "run", "test", "other"];
    let mut values: BTreeMap<String, BTreeMap<&str, Vec<&str>>> = BTreeMap::new();
    let known = happened(program, harness, calls, &ToolMap::default());
    let known = known.map(|actions| actions.calls).unwrap_or_default();
    for call in calls {
        let name = recorded_name(program, call);
        if known
            .get(&name)
            .is_some_and(|calls| calls.known != Known::Nowhere)
        {
            continue;
        }
        let of_tool = values.entry(name).or_default();
        for (argument, value) in call["arguments"].as_object().into_iter().flatten() {
            let is_name = |text: &&str| !text.contains(char::is_whitespace);
            if let Some(value) = value.as_str().filter(is_name) {
                let seen = of_tool.entry(argument).or_default();
                if !seen.contains(&value) {
                    seen.push(value);
                }
            }
        }
    }
    let mut rules = String::from("[\"*\"]\n");
    for (tool, arguments) in values {
        let rule = match arguments.first_key_value() {
            None => json!("other").to_string(),
            Some((argument, values)) => {
                let values = values.iter().zip(actions.iter().cycle());
                let values = values.map(|(value, action)| format!("{} = {action:?}", json!(value)));
                let values = Vec::from_iter(values).join(", ");
                format!("{{ by = {argument:?}, values = {{ {values} }} }}")
            }
        };
        rules += &format!("{tool:?} = {rule}\n");
    }
    rules
        .parse()
        .unwrap_or_else(|problem| panic!("{problem}: {rules}"))
}

fn names(actions: &Actions) -> String {
    let names = actions.tools.iter().map(|(_, name)| &**name);
    Vec::from_iter(names).join(" ")
}

/// How many calls have no arguments that could be read.
fn incomplete(actions: &Actions) -> usize {
    actions.calls.values().map(|calls| calls.incomplete).sum()
}

/// How a run differs from what happened, or `None` if its calls are others.
fn compare(run: &Value, truth: &Actions, read: &Read) -> Option<Option<String>> {
    let actions = read.actions.as_ref().ok()?;
    let mut steps = [truth, actions].map(|actions| {
        let shared: BTreeMap<_, _> = actions.shared.iter().copied().collect();
        let steps = actions.tools.iter();
        Vec::from_iter(steps.map(|(at, name)| (name.clone(), shared.get(at).copied())))
    });
    if run["order_is_fixed"] == false {
        steps.iter_mut().for_each(|steps| steps.sort());
    }
    let [truth_steps, steps] = steps;
    let same_names = truth_steps.iter().map(|(name, _)| name);
    if !same_names.eq(steps.iter().map(|(name, _)| name)) {
        return None;
    }
    let was_stopped = matches!(run["ended"].as_str(), Some("killed" | "model error"));
    let lacking = incomplete(actions).saturating_sub(incomplete(truth));
    Some(match lacking {
        0 if steps != truth_steps => Some("other arguments".to_owned()),
        0 if was_stopped && read.says_end => Some("it counts as complete".to_owned()),
        0 if was_stopped => Some(NO_END.to_owned()),
        0 => None,
        count => Some(format!("{count} without arguments")),
    })
}

/// What is different between what happened and what is read, in one line for each run.
fn differences(program: &str, folder: &Path) -> Vec<String> {
    let truth = fs::read_to_string(folder.join("truth.json")).unwrap();
    let truth: Value = serde_json::from_str(&truth).unwrap();
    let runs = truth["runs"].as_array().unwrap();
    let harness = read(program, folder, &ToolMap::default());
    let harness = harness
        .ok()
        .and_then(|runs| runs.into_iter().next()?.harness);
    let harness = harness.unwrap_or_else(|| harness_of(program).to_owned());
    let calls = Vec::from_iter(runs.iter().flat_map(calls_of));
    let tools = rules(program, &harness, &calls);
    let mut read = match read(program, folder, &tools) {
        Ok(runs) => runs,
        Err(problem) => return vec![format!("refused: {problem}")],
    };
    let mut differences = Vec::new();
    let mut unread = Vec::new();
    for run in runs {
        let truth = happened(program, &harness, &calls_of(run), &tools).unwrap_or_default();
        let same = |read: &Read| compare(run, &truth, read);
        // The best one first, because two runs can differ in their arguments alone.
        let exact = read.iter().position(|read| same(read) == Some(None));
        match exact.or_else(|| read.iter().position(|read| same(read).is_some())) {
            Some(at) => differences.extend(same(&read.remove(at)).flatten()),
            None => unread.push(names(&truth)),
        }
    }
    let mut unread = unread.into_iter();
    for run in read {
        let truth = unread.next().unwrap_or_else(|| "a run".to_owned());
        differences.push(match run.actions {
            Ok(actions) => format!("read {}, and not {truth}", names(&actions)),
            Err(problem) => format!("refused: {problem}"),
        });
    }
    differences.extend(unread.map(|truth| format!("missing: {truth}")));
    differences.dedup();
    differences
}

#[test]
fn the_calls_of_real_programs_are_read_as_they_happened() {
    let different = BTreeMap::from(DIFFERENT);
    let folders = folders(Path::new(FIXTURES));
    for name in different.keys() {
        assert!(folders.contains_key(*name), "{name}");
    }
    let mut wrong = Vec::new();
    for (name, folder) in folders {
        let found = differences(name.split('/').next().unwrap(), &folder);
        let expected = different.get(&*name).copied().unwrap_or_default();
        let pairs = found.iter().zip(expected);
        let are_same = pairs.clone().all(|(found, part)| found.contains(part));
        if found.len() != expected.len() || !are_same {
            wrong.push(format!("{name}: {found:#?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Shows what is read from the results of all scenarios:
/// `HALBRAND_REAL_TRACES=folder cargo test --test real -- --ignored --nocapture`
#[test]
#[ignore = "it needs the folder with all results"]
fn all_results() {
    let root = std::env::var("HALBRAND_REAL_TRACES").unwrap();
    for (name, folder) in folders(Path::new(&root)) {
        let found = differences(name.split('/').next().unwrap(), &folder);
        let shown = if found.is_empty() {
            "right".to_owned()
        } else {
            found.join("\n    ")
        };
        println!("{name}: {shown}");
    }
}
