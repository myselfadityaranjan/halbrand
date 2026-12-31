//! The plan on one screen.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use halbrand_anor::text::{
    count, percent, printable, with_examples_in, wrap, wrap_after, Table, SCREEN,
};

use crate::plan::{PlanReport, WarningCode};
use crate::planner::{CoverageStatus, MissingSlot};
use crate::splits::SplitRole;

/// How many kinds of missing runs are listed before the rest is only counted.
const MOST_ROWS: usize = 10;
/// How much of a line there is for tasks beside the names of an agent and a harness.
const TASKS_WIDTH: usize = 62;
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

/// The whole plan on one screen. If it is too long, it lists fewer of the missing runs.
impl fmt::Display for PlanReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut rows = MOST_ROWS;
        let mut text = self.with_rows(rows);
        while text.lines().count() > SCREEN && rows > 1 {
            rows -= 1;
            text = self.with_rows(rows);
        }
        f.write_str(&text)
    }
}

impl PlanReport {
    /// The text with up to this many kinds of missing runs.
    fn with_rows(&self, rows: usize) -> String {
        let mut sections = vec![
            "Does every agent have a run of every task in every harness (runner)?".to_owned(),
            wrap(&self.answer()),
        ];
        sections.extend(self.missing_runs(rows));
        sections.push(format!("How the runs are used:\n{}", self.parts_table()));
        let notes: Vec<String> = self.notes().iter().map(|note| wrap(note)).collect();
        if !notes.is_empty() {
            sections.push(notes.join("\n"));
        }
        // The answer has already given the warning about coverage.
        let warnings = self.warnings.iter();
        let others = warnings.filter(|text| Some(*text) != self.coverage.warning.as_ref());
        sections.extend(others.map(|text| wrap(&format!("Warning: {text}"))));
        sections.join("\n\n")
    }

    /// Whether every run is there. It starts with YES only if the plan is complete.
    pub fn answer(&self) -> String {
        let coverage = &self.coverage;
        let mut tasks = count(coverage.blocks, "fit and selection task");
        if self.has_related_tasks() {
            let parts = [SplitRole::Fit, SplitRole::Selection].map(|role| self.parts.get(&role));
            let independent: usize = parts.into_iter().flatten().map(|part| part.groups).sum();
            let _ = write!(tasks, " ({independent} independent)");
        }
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

    /// Which runs to collect, by agent and harness, in up to `rows` rows.
    fn missing_runs(&self, rows: usize) -> Option<String> {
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
        let mut table = Table::new().names("Agent").names("Harness");
        if conditions {
            table = table.names("Condition");
        }
        table = table.words("Missing from");
        for ((agent, harness, condition), tasks) in kinds.iter().take(rows) {
            let condition = conditions.then_some(*condition);
            let tasks = with_examples_in(TASKS_WIDTH, tasks, "task");
            let cells = [Some(*agent), Some(*harness), condition, Some(&tasks)];
            table.row(cells.into_iter().flatten());
        }
        let mut text = format!("What to collect:\n{table}");
        if kinds.len() > rows {
            let more = kinds.len() - rows;
            let _ = write!(
                text,
                "\n  ... and {more} more, listed in the JSON report (--json on the command line)"
            );
        }
        let runs: Vec<String> = start.iter().map(one_run).collect();
        let start = format!("Start with {}.", runs.join(" and "));
        let _ = write!(text, "\n{}", wrap_after("  -> ", "     ", &start));
        Some(text)
    }

    /// Whether some tasks count as one piece of evidence together.
    fn has_related_tasks(&self) -> bool {
        self.parts.values().any(|part| part.groups != part.tasks)
    }

    fn parts_table(&self) -> String {
        let related = self.has_related_tasks();
        let is_shown = |column: usize| column != 1 || related;
        let headings = [
            "Tasks",
            "Independent",
            "Agents",
            "Runs",
            "Usable",
            "Missing",
        ];
        let headings = headings.into_iter().enumerate();
        let headings = headings.filter(|(i, _)| is_shown(*i));
        let table = Table::new().words("Part");
        let table = headings.fold(table, |table, (_, heading)| table.numbers(heading));
        let mut table = table.words("Used for");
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
            let numbers = numbers.into_iter().enumerate();
            let numbers = numbers.filter(|(i, _)| is_shown(*i));
            let numbers = numbers.map(|(_, n)| n.map_or_else(String::new, |n| n.to_string()));
            let mut cells = vec![role.as_str().to_owned()];
            cells.extend(numbers);
            cells.push(purpose.to_owned());
            table.row(cells);
        }
        table.to_string()
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.has_related_tasks() {
            notes.push(
                "A repeat counts as a task here. Independent counts repeats and related tasks once."
                    .to_owned(),
            );
        }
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
        if let Some(needed) = self.context_shortcut_pairs_need_tasks {
            notes.push(format!(
                "It takes {needed} independent fit and selection tasks to tell whether two fields \
                 of the recording setup give the agent away together, and there are fewer."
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
