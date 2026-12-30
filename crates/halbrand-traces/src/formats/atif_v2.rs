//! The Agent Trajectory Interchange Format (ATIF), version 2: one row on each line.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::atif::{known_at, record, Call, Step};
use super::{Line, Traces};
use crate::action::{Action, Actions};
use crate::fields::{field, number_at, optional_list, text, text_at};
use crate::shell::read_script;
use crate::time::millis;
use crate::tools::Meaning;
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

pub(super) fn is_log(first: &Value) -> bool {
    let version = first
        .pointer("/meta/schema_version")
        .and_then(Value::as_str);
    version.is_some_and(|version| version.starts_with("ATIF-v"))
}

/// Reads the main trajectories. What subagents did is not included, and neither are the steps that
/// were taken back.
pub(super) fn read(lines: &[Line], context: Context) -> Traces {
    let meta = &lines[0].1["meta"];
    let version = text(meta, "schema_version")?;
    if !version.starts_with("ATIF-v2") {
        return Err(TraceError::UnknownVersion {
            format: "ATIF",
            version: version.to_owned(),
        });
    }
    if meta
        .get("document_type")
        .is_some_and(|kind| kind == "events")
    {
        return Err(TraceError::Unsupported {
            what: "a stream of ATIF events",
            instead: "Turn it into a document of the type 'trajectories' first",
        });
    }
    let rows = |kind: &'static str| {
        let rows = lines.iter().map(|(_, row)| row);
        rows.filter(move |row| row.get("type").is_some_and(|t| t == kind))
    };
    let known: BTreeSet<&str> = rows("trajectory").filter_map(id).collect();
    let mut runs: Vec<Run> = Vec::new();
    let mut run_of: BTreeMap<&str, usize> = BTreeMap::new();
    for row in rows("trajectory") {
        let trajectory = field(row, "trajectory")?;
        let parent = trajectory.get("parent_trajectory_id");
        let parent = parent.and_then(Value::as_str);
        let run = match parent.filter(|parent| known.contains(parent)) {
            None => {
                runs.push(Run::new(trajectory));
                runs.len() - 1
            }
            Some(parent) => match run_of.get(parent) {
                Some(run) if goes_on(trajectory) => {
                    runs[*run].is_split = true;
                    *run
                }
                _ => continue,
            },
        };
        run_of.insert(text(row, "trajectory_id")?, run);
    }
    for row in rows("step") {
        if let Some(run) = id(row).and_then(|id| run_of.get(id)) {
            runs[*run].steps.push(row);
        }
    }
    Ok(runs.iter().map(|run| run.trace(context)).collect())
}

fn id(row: &Value) -> Option<&str> {
    row.get("trajectory_id")?.as_str()
}

/// Whether this trajectory goes on with the work of its parent. Any other child is the work of a
/// subagent, or was taken back.
fn goes_on(trajectory: &Value) -> bool {
    let reason = trajectory.get("parent_reason");
    reason.is_some_and(|reason| reason == "continuation")
}

/// A main trajectory, and the rows of its steps and of those that go on with it.
struct Run<'a> {
    trajectory: &'a Value,
    steps: Vec<&'a Value>,
    /// Whether other trajectories go on with this one.
    is_split: bool,
}

impl<'a> Run<'a> {
    const fn new(trajectory: &'a Value) -> Self {
        Self {
            trajectory,
            steps: Vec::new(),
            is_split: false,
        }
    }

    fn trace(&self, context: Context) -> Trace {
        let harness = text_at(self.trajectory, "/agent/name");
        let version = known_at(self.trajectory, "/agent/version");
        let model = known_at(self.trajectory, "/agent/model/name");
        let cost_usd = number_at(self.trajectory, "/final_metrics/total_cost_usd");
        Trace {
            origin: Origin {
                harness,
                harness_version: version.clone(),
                agent: model.clone(),
                model,
                ..Origin::default()
            },
            actions: self.actions(context).map(|actions| Actions {
                harness_version: version,
                ..actions
            }),
            outcome: Outcome {
                // The costs of the parts can overlap.
                cost_usd: cost_usd.filter(|_| !self.is_split),
                ..Outcome::default()
            },
        }
    }

    fn actions(&self, context: Context) -> Result<Actions, TraceError> {
        if goes_on(self.trajectory) {
            return Err(TraceError::Unsupported {
                what: "a log that goes on with a trajectory from another file",
                instead: "Import a file that holds both",
            });
        }
        let harness = text(field(self.trajectory, "agent")?, "name")?;
        let steps = self.steps.iter().filter_map(|row| step(row).transpose());
        let steps: Vec<Step> = steps.collect::<Result<_, _>>()?;
        record(&steps, harness, context.recorder(harness))
    }
}

/// A step of the agent, or `None` if the row holds something else.
fn step(row: &Value) -> Result<Option<Step<'_>>, TraceError> {
    let step = field(row, "step")?;
    // The steps of the best of several candidates are merged into the main trajectory. Any other
    // step from elsewhere was already done there.
    let copied = step
        .get("original_trajectory_id")
        .is_some_and(|id| !id.is_null())
        && step
            .get("original_trajectory_reason")
            .is_none_or(|reason| reason != "candidate");
    if text(step, "source")? != "agent" || copied {
        return Ok(None);
    }
    let actions = optional_list(step, "actions")?;
    let wrappers: BTreeSet<&str> = actions
        .iter()
        .filter_map(|action| action.get("parent_action_id")?.as_str())
        .collect();
    let mut calls = Vec::new();
    for action in actions {
        let kind = action.get("type").and_then(Value::as_str).unwrap_or("tool");
        let id = action.get("action_id").and_then(Value::as_str);
        // A call that only wraps other calls says less than they do.
        let is_wrapper = id.is_some_and(|id| wrappers.contains(id));
        if !matches!(kind, "tool" | "user_interaction") || is_wrapper {
            continue;
        }
        calls.push(Call {
            tool: text(action, "name")?,
            arguments: action.get("arguments").unwrap_or(&Value::Null),
            meaning: action.get("canonical").and_then(canonical),
        });
    }
    let at = step.get("start_time").and_then(millis);
    Ok(Some(Step { calls, at }))
}

/// What the log itself says that a call does, in terms that are the same for every harness.
fn canonical(action: &Value) -> Option<Meaning> {
    const SHARED: [&str; 4] = ["type", "reason", "mcp", "extensions"];
    let fields = action.as_object()?;
    let kind = fields.get("type").and_then(Value::as_str);
    let kind = kind.or_else(|| {
        let mut members = fields.keys().map(String::as_str);
        members.find(|name| !SHARED.contains(name))
    });
    let member = |name: &str| fields.get(kind?)?.get(name);
    Some(match kind.unwrap_or("mcp_tool") {
        "shell_command" => {
            let command = member("command")?.as_str()?;
            Meaning::Shell(read_script(command))
        }
        "script_exec" => Meaning::Does(Action::Run),
        "file_read" => Meaning::Does(Action::Read),
        "file_list" if member("glob_pattern").is_some() => Meaning::Does(Action::Search),
        "file_list" => Meaning::Does(Action::Read),
        "file_search" => Meaning::Does(Action::Search),
        "file_write" | "file_move" | "file_delete" => Meaning::Does(Action::Edit),
        "search" if member("source").is_some_and(|source| source == "codebase") => {
            Meaning::Does(Action::Search)
        }
        "elicitation" | "generate_media" | "message_read" | "message_send"
        | "resource_discovery" | "search" | "shell_send_input" | "skill_activate"
        | "skill_reference" | "skill_script" | "subagent" | "task_list" | "task_status"
        | "task_stop" | "timer" | "web_fetch" => Meaning::Does(Action::Other),
        "synthetic_context" => Meaning::Ignore,
        // Such a type says nothing about what the tool does, or the standard does not have it.
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_the_log_says_about_a_call() {
        let does = |action| Some(Meaning::Does(action));
        for (action, expected) in [
            (
                json!({"type": "file_read", "file_read": {"path": "a"}}),
                does(Action::Read),
            ),
            (
                json!({"reason": "r", "file_write": {"path": "a"}}),
                does(Action::Edit),
            ),
            (json!({"file_delete": {"path": "a"}}), does(Action::Edit)),
            (json!({"file_search": {"query": "a"}}), does(Action::Search)),
            (json!({"file_list": {"directory": "."}}), does(Action::Read)),
            (
                json!({"file_list": {"directory": ".", "glob_pattern": "*"}}),
                does(Action::Search),
            ),
            (json!({"script_exec": {"source": "1"}}), does(Action::Run)),
            (json!({"web_fetch": {"url": "u"}}), does(Action::Other)),
            (
                json!({"type": "search", "search": {"query": "a", "source": "web"}}),
                does(Action::Other),
            ),
            (
                json!({"search": {"query": "a", "source": "codebase"}}),
                does(Action::Search),
            ),
            (json!({"synthetic_context": {}}), Some(Meaning::Ignore)),
            (
                json!({"shell_command": {"command": "pytest"}}),
                Some(Meaning::Shell(read_script("pytest"))),
            ),
            (
                json!({"type": "mcp_tool", "mcp": {"server_name": "s"}}),
                None,
            ),
            (json!({"mcp": {"server_name": "s"}}), None),
            // The standard has no such type, and this command is missing.
            (json!({"type": "from_the_future"}), None),
            (json!({"shell_command": {"cmd": "ls"}}), None),
        ] {
            assert_eq!(canonical(&action), expected, "{action}");
        }
    }

    /// The types of the standard that touch neither the code nor the machine.
    #[test]
    fn every_other_type_of_the_standard_is_known() {
        let types = "subagent message_send message_read elicitation timer task_status task_list \
                     task_stop shell_send_input skill_activate skill_reference skill_script \
                     generate_media resource_discovery";
        for kind in types.split_whitespace() {
            let found = canonical(&json!({"type": kind}));
            assert_eq!(found, Some(Meaning::Does(Action::Other)), "{kind}");
        }
    }

    #[test]
    fn a_log_names_its_fields() {
        let row = json!({"step": {"source": "agent", "actions": [{"arguments": {}}]}});
        let problem = step(&row).err().map(|problem| problem.to_string());
        assert_eq!(
            problem.as_deref(),
            Some("it has an unexpected structure: 'name' is missing")
        );
    }
}
