//! The Agent Trajectory Interchange Format (ATIF), version 2: one row on each line.

use std::collections::BTreeSet;

use serde_json::Value;

use super::atif::{record, Call, Step};
use super::{Line, Traces};
use crate::action::Action;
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
    let known: BTreeSet<&str> = rows("trajectory")
        .filter_map(|row| row.get("trajectory_id")?.as_str())
        .collect();
    let is_main = |row: &&Value| {
        let parent = row.pointer("/trajectory/parent_trajectory_id");
        let parent = parent.and_then(Value::as_str);
        parent.is_none_or(|parent| !known.contains(parent))
    };
    rows("trajectory")
        .filter(is_main)
        .map(|row| {
            let id = text(row, "trajectory_id")?;
            let own =
                rows("step").filter(|step| step.get("trajectory_id").is_some_and(|t| t == id));
            let steps: Result<Vec<_>, _> = own.filter_map(|row| step(row).transpose()).collect();
            Ok(trace(field(row, "trajectory")?, steps, context))
        })
        .collect()
}

fn trace(trajectory: &Value, steps: Result<Vec<Step>, TraceError>, context: Context) -> Trace {
    let harness = text_at(trajectory, "/agent/name");
    let version = text_at(trajectory, "/agent/version");
    let model = text_at(trajectory, "/agent/model/name");
    let named = field(trajectory, "agent").and_then(|agent| text(agent, "name"));
    let actions = named.and_then(|harness| {
        let mut actions = record(&steps?, harness, context.recorder(harness))?;
        actions.harness_version.clone_from(&version);
        Ok(actions)
    });
    Trace {
        origin: Origin {
            harness,
            harness_version: version,
            agent: model.clone(),
            model,
            ..Origin::default()
        },
        actions,
        outcome: Outcome {
            cost_usd: number_at(trajectory, "/final_metrics/total_cost_usd"),
            ..Outcome::default()
        },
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
        "shell_command" => match member("command").and_then(Value::as_str) {
            Some(command) => Meaning::Shell(read_script(command)),
            None => Meaning::Does(Action::Other),
        },
        "script_exec" => Meaning::Does(Action::Run),
        "file_read" => Meaning::Does(Action::Read),
        "file_list" if member("glob_pattern").is_some() => Meaning::Does(Action::Search),
        "file_list" => Meaning::Does(Action::Read),
        "file_search" => Meaning::Does(Action::Search),
        "file_write" | "file_move" | "file_delete" => Meaning::Does(Action::Edit),
        "synthetic_context" => Meaning::Ignore,
        // Nothing says what such a tool does.
        "mcp_tool" | "extension" | "multi" => return None,
        _ => Meaning::Does(Action::Other),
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
        ] {
            assert_eq!(canonical(&action), expected, "{action}");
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
