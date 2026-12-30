//! Builds study tables for tests.
#![allow(dead_code)] // Each test file uses a part of this.

use std::collections::BTreeMap;

use halbrand_anor::{LabelSource, PlannedRole, TerminalStatus};
use halbrand_westfold::{
    plan, Label, Plan, PlannedTrial, Settings, SplitRole, StudyTables, WestfoldError,
};

/// An empty study of agents A and B.
pub fn study() -> StudyTables {
    let created = halbrand_westfold::Retention {
        days: 30,
        age_s: Some(0.0),
    };
    StudyTables {
        settings: Settings {
            candidates: vec!["A".into(), "B".into()],
            seed: 111,
            ..Settings::default()
        },
        retention: created,
        ..StudyTables::default()
    }
}

/// Every agent on every task in runners X and Y.
pub fn crossed(tasks: usize) -> StudyTables {
    let mut tables = study();
    for task in 0..tasks {
        add_task(&mut tables, task);
    }
    tables
}

pub fn add_task(tables: &mut StudyTables, task: usize) {
    for agent in ["A", "B"] {
        for runner in ["X", "Y"] {
            add(tables, &format!("t{task:02}"), agent, runner);
        }
    }
}

/// Adds a completed run, as a known trial if the agent is a candidate, and returns its ID.
pub fn add(tables: &mut StudyTables, task: &str, agent: &str, runner: &str) -> String {
    let id = format!("{task}/{agent}/{runner}/{}", tables.trials.len());
    let known = tables.settings.candidates.iter().any(|c| c == agent);
    tables.trials.push(PlannedTrial {
        trial_id: id.clone(),
        block_id: task.to_owned(),
        planned_role: if known {
            PlannedRole::Known
        } else {
            PlannedRole::Outsider
        },
        terminal_status: TerminalStatus::Completed,
        dropped_events: Some(0),
    });
    let fields = [("task_lineage", task), ("runner", runner)];
    let fields = fields.map(|(field, value)| (field.to_owned(), Some(value.to_owned())));
    tables.context.insert(id.clone(), fields.into());
    tables.labels.push(Label {
        trial_id: id.clone(),
        target: agent.to_owned(),
        source: LabelSource::VerifiedLab,
        is_sure: true,
    });
    id
}

/// Records a context field for every trial, from its agent, runner and position.
pub fn record(
    tables: &mut StudyTables,
    field: &str,
    value: impl Fn(&str, &str, usize) -> Option<String>,
) {
    for (i, label) in tables.labels.iter().enumerate() {
        if let Some(context) = tables.context.get_mut(&label.trial_id) {
            let runner = context["runner"].clone().unwrap_or_default();
            context.insert(field.to_owned(), value(&label.target, &runner, i));
        }
    }
}

/// Plans the study and stores the splits in it, as Python does.
pub fn plan_and_store(tables: &mut StudyTables) -> Result<Plan, WestfoldError> {
    let made = plan(tables)?;
    if made.splits.changed {
        tables.splits = made.splits.rows.clone();
        tables.splits_made_with = made.splits.made_with.clone();
    }
    Ok(made)
}

/// The part of every group of known trials.
pub fn parts(tables: &StudyTables) -> BTreeMap<String, SplitRole> {
    let known = tables
        .splits
        .iter()
        .filter(|s| !s.group_id.ends_with("::outsider"));
    known.map(|s| (s.group_id.clone(), s.role)).collect()
}
