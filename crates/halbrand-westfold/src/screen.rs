//! The plan on one screen.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use halbrand_anor::printable;

use crate::plan::{PlanReport, WarningCode};
use crate::planner::{CoverageStatus, MissingSlot};
use crate::splits::SplitRole;
use crate::text::{count, percent, some_of};

const WIDTH: usize = 96;
/// How many kinds of missing runs are listed before the rest is only counted.
const MOST_ROWS: usize = 10;
/// What each part of a study is for.
const PARTS: [(SplitRole, &str); 7] = [
    (SplitRole::Fit, "learning to tell agents apart"),
    (SplitRole::Selection, "choosing a model"),
    (SplitRole::Calibration, "deciding when to name an agent"),
    (SplitRole::Test, "the final test"),
    (SplitRole::OutsiderDev, "choosing a model"),
    (
        SplitRole::OutsiderCalibration,
        "deciding when to name nobody",
    ),
    (SplitRole::OutsiderTest, "the final test"),
];

impl fmt::Display for PlanReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut sections = vec![
            "Does every agent have a run of every task in every harness (runner)?".to_owned(),
            wrap(&self.answer()),
        ];
        sections.extend(self.missing_runs());
        sections.push(format!("How the runs are used:\n{}", self.parts_table()));
        let notes: Vec<String> = self.notes().iter().map(|note| wrap(note)).collect();
        if !notes.is_empty() {
            sections.push(notes.join("\n"));
        }
        // The answer has already given the warning about coverage.
        let warnings = self.warnings.iter();
        let others = warnings.filter(|text| Some(*text) != self.coverage.warning.as_ref());
        sections.extend(others.map(|text| wrap(&format!("Warning: {text}"))));
        f.write_str(&sections.join("\n\n"))
    }
}

impl PlanReport {
    /// It starts with YES only if the plan is complete.
    fn answer(&self) -> String {
        let coverage = &self.coverage;
        let tasks = count(coverage.blocks, "fit and selection task");
        let confounded = self.status == CoverageStatus::ConfoundedNoOverlap;
        let only = match &self.runners[..] {
            [only] => Some(only),
            _ => None,
        };
        let mut answer = vec![match &coverage.warning {
            _ if self.complete && only.is_some() => format!("YES, in {tasks}."),
            _ if self.complete => format!("YES, in {tasks} and {} harnesses.", self.runners.len()),
            Some(why) if confounded => format!("NO: {why}."),
            _ => "NOT YET.".to_owned(),
        }];
        if !self.complete {
            answer.push(match coverage.missing_count {
                0 if confounded => {
                    "No run is missing, but the runs that link these agents are in other parts."
                        .to_owned()
                }
                0 if coverage.blocks == 0 => "No fit or selection task is left.".to_owned(),
                0 => format!("No run is missing from the {tasks}."),
                n => format!(
                    "{} missing, from {} of {tasks}.",
                    count(n, "run"),
                    coverage.blocks - coverage.complete_blocks
                ),
            });
        }
        if !self.sealed_missing_slots.is_empty() {
            let runs = count(self.sealed_missing_slots.len(), "run");
            answer.push(format!("The calibration and test tasks lack {runs}."));
        }
        if self.unrecorded_trials > 0 {
            let runs = count(self.unrecorded_trials, "planned run");
            answer.push(format!("Records are missing for {runs}."));
        }
        if let Some(only) = only {
            answer.push(format!(
                "There is only one harness, {only}, so nothing shows whether the agents differ in \
                 another one."
            ));
        }
        answer.join(" ")
    }

    /// Which runs to collect, by agent and harness.
    fn missing_runs(&self) -> Option<String> {
        let mut kinds: BTreeMap<(&str, &str, &str), Vec<&str>> = BTreeMap::new();
        let development = &self.coverage.missing_slots;
        for slot in development.iter().chain(&self.sealed_missing_slots) {
            let kind = (&*slot.candidate, &*slot.runner, &*slot.condition);
            kinds.entry(kind).or_default().push(&slot.block_id);
        }
        let start = match self.coverage.recommendations.first() {
            Some(best) => &best.slots[..],
            None => self.sealed_missing_slots.get(..1)?,
        };

        let conditions = self.conditions.len() > 1;
        let row = |agent: &str, harness: &str, condition: &str, tasks: &str| {
            let condition = conditions.then_some(condition);
            let cells = [Some(agent), Some(harness), condition, Some(tasks)];
            let cells = cells.into_iter().flatten();
            cells.map(|cell| Cell::Text(cell.to_owned())).collect()
        };
        let mut rows = vec![row("Agent", "Harness", "Condition", "Missing from")];
        rows.extend(
            kinds
                .iter()
                .take(MOST_ROWS)
                .map(|((agent, harness, condition), tasks)| {
                    let tasks = some_of(tasks.iter().copied(), "task");
                    row(agent, harness, condition, &tasks)
                }),
        );
        let mut text = format!("What to collect:\n{}", table(&rows));
        if kinds.len() > MOST_ROWS {
            let more = kinds.len() - MOST_ROWS;
            let _ = write!(text, "\n  ... and {more} more, listed with --json");
        }
        let runs: Vec<String> = start.iter().map(one_run).collect();
        let _ = write!(text, "\n  -> Start with {}.", runs.join(" and "));
        Some(text)
    }

    fn parts_table(&self) -> String {
        // Related tasks count as one piece of evidence, which is worth a column if there are any.
        let related = self.parts.values().any(|p| p.groups != p.tasks);
        let row = |name: &str, numbers: [String; 6], purpose: &str| {
            let numbers = numbers.into_iter().enumerate();
            let mut cells = vec![Cell::Text(name.to_owned())];
            cells.extend(
                numbers
                    .filter(|(i, _)| *i != 1 || related)
                    .map(|(_, number)| Cell::Number(number)),
            );
            cells.push(Cell::Text(purpose.to_owned()));
            cells
        };
        let headings = [
            "Tasks",
            "Independent",
            "Agents",
            "Runs",
            "Usable",
            "Missing",
        ];
        let mut rows = vec![row("Part", headings.map(str::to_owned), "Used for")];
        for (role, purpose) in PARTS {
            if role == role.for_outsiders() && self.outsiders.trials == 0 {
                continue;
            }
            let part = self.parts.get(&role).cloned().unwrap_or_default();
            let numbers = [
                Some(part.tasks),
                Some(part.groups),
                Some(part.agents),
                Some(part.trials),
                Some(part.usable_trials),
                part.missing_trials,
            ];
            let numbers = numbers.map(|n| n.map_or_else(String::new, |n| n.to_string()));
            rows.push(row(role.as_str(), numbers, purpose));
        }
        table(&rows)
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        let mut problems = self.design_problems.iter();
        let warned = problems.any(|p| p.code == WarningCode::SetupNamesAgent);
        if let (Some(accuracy), Some(chance), false) = (
            self.context_shortcut_accuracy,
            self.context_shortcut_chance,
            warned,
        ) {
            notes.push(format!(
                "The recording setup alone names the right agent in {} of runs. Chance is {}.",
                percent(accuracy),
                percent(chance)
            ));
        }
        let outsiders = count(self.outsiders.trials, "outsider run");
        for (why, trials) in &self.outsiders.excluded {
            let why = why.because();
            notes.push(format!(
                "{trials} of {outsiders} are left out, because {why}."
            ));
        }
        if self.splits.added_trials > 0 {
            notes.push(format!(
                "{} joined after the first plan. No earlier run changed its part.",
                count(self.splits.added_trials, "run")
            ));
        }
        if self.withdrawn_trials > 0 {
            let withdrawn = count(self.withdrawn_trials, "withdrawn run");
            notes.push(format!("{withdrawn} left out."));
        }
        notes
    }
}

fn one_run(slot: &MissingSlot) -> String {
    let condition = match slot.condition.as_str() {
        "default" => String::new(),
        condition => format!(" with condition {condition}"),
    };
    printable(&format!(
        "{} in {} on {}{condition}",
        slot.candidate, slot.runner, slot.block_id
    ))
}

enum Cell {
    Text(String),
    Number(String),
}

/// Lines up columns, with numbers on the right.
fn table(rows: &[Vec<Cell>]) -> String {
    let rows: Vec<Vec<(String, bool)>> = rows
        .iter()
        .map(|row| {
            let cells = row.iter().map(|cell| match cell {
                Cell::Text(text) => (printable(text), false),
                Cell::Number(text) => (printable(text), true),
            });
            cells.collect()
        })
        .collect();
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|i| {
            let cells = rows.iter().filter_map(|row| row.get(i));
            cells
                .map(|(text, _)| text.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let lines: Vec<String> = rows
        .iter()
        .map(|row| {
            let mut line = String::new();
            for ((text, right), width) in row.iter().zip(&widths) {
                let _ = match right {
                    true => write!(line, "  {text:>width$}"),
                    false => write!(line, "  {text:<width$}"),
                };
            }
            line.trim_end().to_owned()
        })
        .collect();
    lines.join("\n")
}

/// Breaks a paragraph into lines that fit on a screen.
fn wrap(text: &str) -> String {
    let mut lines = vec![String::new()];
    for word in printable(text).split_whitespace() {
        let fits = |line: &&mut String| {
            line.is_empty() || line.chars().count() + 1 + word.chars().count() <= WIDTH
        };
        match lines.last_mut().filter(fits) {
            Some(line) => {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(word);
            }
            None => lines.push(word.to_owned()),
        }
    }
    lines.join("\n")
}
