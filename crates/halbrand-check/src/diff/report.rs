//! What a comparison found, as data, on one screen, and as Markdown for a pull request.

use std::collections::BTreeMap;
use std::fmt;

use halbrand_anor::text::{count, percent};
use serde::ser::{SerializeStruct, Serializer};
use serde::Serialize;

use super::behaviour::{Behaviour, Change, Verdict as Acts};
use super::fair::{in_versions, Unfair};
use super::page::{listed, name, Page, Part};
use super::results::{ChangedTask, Outcome, Range, Results, Unknown, Verdict};
use super::{HarnessRuns, Version};
use crate::check::MIN_TASKS;
use crate::estimate::Estimate;

/// Is the new version worse?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// It does worse.
    Worse,
    /// These runs do not settle it.
    CannotTell,
    /// If it does worse at all, then by less than the accepted loss.
    NoWorse,
    /// It does better.
    Better,
}

/// Two versions of one agent, side by side.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The old version.
    pub old: Version,
    /// The new version.
    pub new: Version,
    /// What was found, or why the two could not be compared.
    pub comparison: Result<Comparison, Unfair>,
}

/// What a fair comparison found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    /// Whether the new version does worse.
    pub results: Results,
    /// Runs without a known result, for the old and the new version.
    pub unknown: [Unknown; 2],
    /// None if not both versions have runs with recorded actions on the same tasks.
    pub behaviour: Option<Behaviour>,
    /// US dollars for each run. None if that is not known for both versions.
    pub cost: Option<Change>,
    /// If the harness is part of the change: every harness that ran in several versions, with the runs
    /// of the old and the new version in each.
    pub harness_changes: BTreeMap<String, [Vec<HarnessRuns>; 2]>,
    /// How many runs of the old and the new version were left out, by harness, because the versions
    /// have no task in common there.
    pub other_harnesses: BTreeMap<String, [usize; 2]>,
    /// Whether every run of the new version looks like one of the old version, although too little
    /// was recorded to be sure that it is the same.
    pub look_alike: bool,
    /// Whether tasks or repeats were left out on purpose.
    pub partial: bool,
    /// What the cutoffs count.
    pub unit: String,
}

/// More kinds of action are counted.
const MOST_ACTIONS: usize = 6;

impl Report {
    /// Is the new version worse? Only the results count, not how the versions act.
    pub fn answer(&self) -> Answer {
        match &self.comparison {
            Err(_) => Answer::CannotTell,
            Ok(found) => found.results.verdict.answer(),
        }
    }

    /// The answer in one sentence.
    pub fn finding(&self) -> String {
        match &self.comparison {
            Err(unfair) => unfair.finding(),
            Ok(found) => found.finding(),
        }
    }

    /// What to do next, if there is something to do.
    pub fn advice(&self) -> Option<String> {
        match &self.comparison {
            Err(unfair) => Some(unfair.advice().into()),
            Ok(found) => found.advice(),
        }
    }

    /// The same report for a pull request.
    pub fn to_markdown(&self) -> String {
        self.page().markdown()
    }

    fn page(&self) -> Page {
        let mut parts = vec![
            Part::Question(self.question()),
            Part::Answer(self.answer().word(), self.finding()),
        ];
        parts.extend(self.advice().map(Part::Advice));
        if let Ok(found) = &self.comparison {
            parts.push(found.numbers());
            parts.extend(found.results.changed_tasks());
            found.behaviour(&mut parts);
        }
        parts.push(Part::Notes(self.notes()));
        Page(parts)
    }

    fn question(&self) -> String {
        let (old, new) = (&self.old.agent, &self.new.agent);
        if old == new {
            format!(
                "Is the new version of {} worse than the old one?",
                name(new)
            )
        } else {
            let (old, new) = (name(old), name(new));
            format!("Is the new version ({new}) worse than the old one ({old})?")
        }
    }

    fn notes(&self) -> Vec<String> {
        let side = |which, version: &Version| {
            let runs = count(version.runs, "run");
            let tasks = count(version.tasks, "task");
            format!("{which}: {}, {runs} of {tasks}.", name(&version.agent))
        };
        let mut notes = vec![format!(
            "{} {} {}",
            side("Old", &self.old),
            side("New", &self.new),
            self.harness()
        )];
        if let Ok(found) = &self.comparison {
            found.notes([&self.old, &self.new], &mut notes);
        }
        notes
    }

    /// Every harness, with its versions if they are the same on both sides.
    fn harness(&self) -> String {
        let known = |runs: &Vec<HarnessRuns>| -> Option<Vec<String>> {
            let versions = runs.iter().map(|of| of.version.as_deref());
            versions.map(|version| version.map(name)).collect()
        };
        let shown = |(harness, runs): (&String, &Vec<HarnessRuns>)| match known(runs) {
            Some(old) if self.new.harnesses.get(harness).and_then(known).as_ref() == Some(&old) => {
                format!("{} {}", name(harness), listed(&old))
            }
            _ => name(harness),
        };
        let mut shown: Vec<String> = self.old.harnesses.iter().map(shown).collect();
        let others = self.new.harnesses.keys();
        shown.extend(
            others
                .filter(|h| !self.old.harnesses.contains_key(*h))
                .map(|h| name(h)),
        );
        let word = if shown.len() == 1 {
            "Harness"
        } else {
            "Harnesses"
        };
        format!("{word}: {}.", listed(&shown))
    }
}

impl Answer {
    fn word(self) -> &'static str {
        match self {
            Self::Worse => "WORSE",
            Self::CannotTell => "CAN'T TELL",
            Self::NoWorse => "NO WORSE",
            Self::Better => "BETTER",
        }
    }
}

impl Verdict {
    /// The answer that the verdict stands for.
    pub fn answer(self) -> Answer {
        match self {
            Self::Worse => Answer::Worse,
            Self::Better => Answer::Better,
            Self::NoWorse => Answer::NoWorse,
            Self::Unclear | Self::MissingResults | Self::NoScores => Answer::CannotTell,
        }
    }
}

impl Results {
    /// `solves fewer tasks`.
    fn does(&self, more: bool) -> &'static str {
        match (self.outcome, more) {
            (Outcome::Solved, false) => "solves fewer tasks",
            (Outcome::Solved, true) => "solves more tasks",
            (Outcome::Score, false) => "gets lower scores",
            (Outcome::Score, true) => "gets higher scores",
            (Outcome::Finished, false) => "finishes fewer runs",
            (Outcome::Finished, true) => "finishes more runs",
        }
    }

    /// `82.0%`, or `0.713` for scores.
    fn level(&self, value: f64) -> String {
        match self.outcome {
            Outcome::Score => number(value, self.digits()),
            _ => format!("{:.1}%", 100.0 * value),
        }
    }

    /// Enough to see a loss of the margin.
    fn digits(&self) -> usize {
        match self.outcome {
            Outcome::Score => digits(3, self.margin),
            _ => digits(1, 100.0 * self.margin),
        }
    }

    /// `5 points`, or `0.05` for scores.
    fn size(&self, change: f64) -> String {
        let short = |value: f64| {
            let text = number(value, self.digits());
            let (value, power) = text.split_at(text.find('e').unwrap_or(text.len()));
            value.trim_end_matches('0').trim_end_matches('.').to_owned() + power
        };
        match self.outcome {
            Outcome::Score => short(change),
            _ => format!("{} points", short(100.0 * change)),
        }
    }

    fn change(&self) -> String {
        match self.outcome {
            Outcome::Score => with_interval(&self.change, |x| signed(x, self.digits())),
            _ => {
                let points = |x: f64| signed(100.0 * x, 1);
                let Estimate {
                    value, low, high, ..
                } = &self.change;
                format!(
                    "{} points ({} to {})",
                    points(*value),
                    points(*low),
                    points(*high)
                )
            }
        }
    }

    fn changed_tasks(&self) -> Option<Part> {
        let (worse, better) = match (self.outcome, self.single_runs) {
            (Outcome::Solved, true) => ("Solved only before", "Solved only now"),
            (Outcome::Solved, false) => ("Solved less often", "Solved more often"),
            (Outcome::Score, _) => ("Lower score", "Higher score"),
            (Outcome::Finished, true) => ("Finished only before", "Finished only now"),
            (Outcome::Finished, false) => ("Finished less often", "Finished more often"),
        };
        let line = |label: &str, tasks: &[ChangedTask]| {
            let names: Vec<String> = tasks.iter().map(|t| name(&t.task)).collect();
            (!names.is_empty()).then(|| format!("{label} ({}): {}", tasks.len(), listed(&names)))
        };
        let lines = [line(worse, &self.worse), line(better, &self.better)];
        let lines: Vec<String> = lines.into_iter().flatten().collect();
        (!lines.is_empty()).then_some(Part::Notes(lines))
    }
}

impl Comparison {
    fn finding(&self) -> String {
        let results = &self.results;
        let margin = results.size(results.margin);
        match results.verdict {
            Verdict::Worse => format!("The new version {}.", results.does(false)),
            Verdict::Better => format!("The new version {}.", results.does(true)),
            Verdict::NoWorse if results.change.high < 0.0 => format!(
                "The new version {}, but the loss is smaller than the {margin} that you accept.",
                results.does(false)
            ),
            Verdict::NoWorse => {
                format!("If the new version loses anything, it is less than {margin}.")
            }
            Verdict::Unclear => format!(
                "With {}, the new version could be worse by {margin} or more, but it could also be \
                 as good as the old one.",
                self.tasks()
            ),
            Verdict::MissingResults => {
                format!(
                    "The answer depends on runs that are missing or cannot be compared: {}.",
                    self.missing()
                )
            }
            Verdict::NoScores => {
                "There are no scores for both versions, so nothing shows which one \
                                  gets better results."
                    .into()
            }
        }
    }

    fn advice(&self) -> Option<String> {
        let results = &self.results;
        match results.verdict {
            Verdict::Worse | Verdict::Better | Verdict::NoWorse => None,
            Verdict::Unclear => Some(self.more_tasks()),
            Verdict::MissingResults if self.unknown.iter().any(|u| u.missing > 0) => Some(
                "Find out why they are missing, and run them again. If they were left out on \
                 purpose, say that the runs are partial."
                    .into(),
            ),
            Verdict::MissingResults if self.unknown.iter().any(|u| u.other_harness > 0) => Some(
                "Run both versions in the same version of the harness, or say that the harness is \
                 part of the change."
                    .into(),
            ),
            Verdict::MissingResults => Some("Give every run a score.".into()),
            Verdict::NoScores => Some("Add a score to every run of both versions.".into()),
        }
    }

    /// What counts once.
    fn units(&self) -> &'static str {
        match self.results.groups < self.results.tasks {
            true => "groups of related tasks",
            false => "tasks",
        }
    }

    /// How many tasks would settle it.
    fn more_tasks(&self) -> String {
        let results = &self.results;
        let margin = results.size(results.margin);
        let which = match results.groups < results.tasks {
            true => "Tasks of new groups help the most.",
            false => "New tasks help at least as much as repeated runs.",
        };
        let seen = if results.change.value < 0.0 {
            "loss"
        } else {
            "gain"
        };
        match (results.tasks_for_this_change, results.tasks_needed) {
            (Some(tasks), Some(needed)) => format!(
                "If the {seen} is really as large as it looks, about {tasks} tasks usually show it. \
                 It takes about {needed} to tell a loss of {margin} from no loss. {which}"
            ),
            (None, Some(needed)) if needed > results.tasks => format!(
                "About {needed} tasks usually tell a loss of {margin} from no loss. {which}"
            ),
            _ => "This many tasks are usually enough, so the true change may be a small loss. Only \
                  many more tasks would show that."
                .into(),
        }
    }

    /// `100 tasks`, or `100 tasks in 12 related groups`.
    fn tasks(&self) -> String {
        let tasks = count(self.results.tasks, "task");
        if self.results.groups < self.results.tasks {
            format!("{tasks} in {}", count(self.results.groups, "related group"))
        } else {
            tasks
        }
    }

    /// `the new version has 3 missing runs and 1 run without a score`.
    fn missing(&self) -> String {
        let side = |(which, unknown): (&str, &Unknown)| {
            let kinds = [
                (unknown.missing, "missing run", ""),
                (unknown.unscored, "unscored run", ""),
                (
                    unknown.other_harness,
                    "run",
                    " in another version of the harness",
                ),
            ];
            let kinds = kinds.into_iter().filter(|(n, ..)| *n > 0);
            let kinds: Vec<String> = kinds.map(|(n, kind, more)| count(n, kind) + more).collect();
            (!kinds.is_empty()).then(|| format!("the {which} version has {}", listed(&kinds)))
        };
        let sides = ["old", "new"].into_iter().zip(&self.unknown);
        listed(&sides.filter_map(side).collect::<Vec<_>>())
    }

    fn numbers(&self) -> Part {
        let results = &self.results;
        let label = match results.outcome {
            Outcome::Solved => "Solved",
            Outcome::Score => "Mean score",
            Outcome::Finished => "Finished",
        };
        let head = ["Per run", "Old", "New", "Change (95% interval)"];
        let mut rows = vec![
            head.map(String::from).to_vec(),
            vec![
                label.into(),
                results.level(results.old),
                results.level(results.new),
                results.change(),
            ],
        ];
        if let Some(behaviour) = &self.behaviour {
            rows.push(self.row("Actions".into(), &behaviour.length, "", 1));
        }
        if let Some(cost) = &self.cost {
            rows.push(self.row("Cost".into(), cost, "$", 2));
        }
        Part::Table(rows)
    }

    fn row(&self, label: String, change: &Change, unit: &str, digits: usize) -> Vec<String> {
        let digits = self::digits(digits, change.old.max(change.new));
        let level = |x: f64| format!("{unit}{}", number(x, digits));
        let moved = |x: f64| {
            let text = signed(x, digits);
            match text.strip_prefix(['+', '-']) {
                Some(size) => format!("{}{unit}{size}", &text[..1]),
                None => format!("{unit}{text}"),
            }
        };
        let interval = match &change.change {
            Some(estimate) => with_interval(estimate, moved),
            None => format!(
                "{} (too few {})",
                moved(change.new - change.old),
                self.units()
            ),
        };
        vec![label, level(change.old), level(change.new), interval]
    }

    fn behaviour(&self, parts: &mut Vec<Part>) {
        parts.push(Part::Question("Does it act differently?".into()));
        let Some(found) = &self.behaviour else {
            let why = "There are no tasks on which both versions have runs with recorded actions.";
            parts.push(Part::Answer("CAN'T TELL", why.into()));
            return;
        };
        let strength = found.told_apart.last().map(|seen| {
            let Estimate {
                value, low, high, ..
            } = seen.rate;
            format!(
                "After {} {}, a classifier tells which version a run is from {} of the time ({} to \
                 {}). A guess is right 50% of the time.",
                seen.cutoff,
                self.unit,
                percent(value),
                percent(low.max(0.0)),
                percent(high.min(1.0))
            )
        });
        let strength = strength.unwrap_or_else(|| match found.groups < MIN_TASKS {
            true => format!("There are too few {} to say how strongly.", self.units()),
            false => "How strongly is not known, because these runs have no features.".into(),
        });
        let (word, text) = match found.verdict {
            Acts::Different => ("YES", strength),
            Acts::Alike => (
                "NO",
                format!("{strength} No kind of action changed clearly."),
            ),
            Acts::Unclear if found.told_apart.is_empty() && found.groups >= MIN_TASKS => (
                "CAN'T TELL",
                "No kind of action changed clearly. These runs have no features, so nothing shows \
                 whether the order changed."
                    .into(),
            ),
            Acts::Unclear => (
                "CAN'T TELL",
                format!(
                    "No clear difference was found, but there are too few {} to rule one out.",
                    self.units()
                ),
            ),
        };
        parts.push(Part::Answer(word, text));
        if found.verdict != Acts::Different {
            return;
        }
        let mut changed: Vec<(&String, &Change)> = found
            .actions
            .iter()
            .filter(|(_, change)| change.real)
            .collect();
        changed.sort_by(|(_, a), (_, b)| (b.new - b.old).abs().total_cmp(&(a.new - a.old).abs()));
        if changed.is_empty() {
            let text = if found.length.real {
                "It does more or fewer actions in all, but no single kind stands out."
            } else {
                "No single kind of action stands out. The difference is in their order, or spread \
                 over many of them."
            };
            parts.push(Part::Text(text.into()));
            return;
        }
        let head = ["Actions per run", "Old", "New", "Change (95% interval)"];
        let mut rows = vec![head.map(String::from).to_vec()];
        let shown = changed.iter().take(MOST_ACTIONS);
        rows.extend(shown.map(|(kind, change)| self.row(name(kind), change, "", 1)));
        parts.push(Part::Table(rows));
        if changed.len() > MOST_ACTIONS {
            let more = count(changed.len() - MOST_ACTIONS, "other kind");
            parts.push(Part::Text(format!("{more} of action changed as well.")));
        }
    }

    fn notes(&self, versions: [&Version; 2], notes: &mut Vec<String>) {
        let changes = self.harness_changes.iter().map(|(harness, [old, new])| {
            let (old, new) = (in_versions(old), in_versions(new));
            format!("{} went from {old} to {new}", name(harness))
        });
        let changes: Vec<String> = changes.collect();
        if !changes.is_empty() {
            notes.push(format!(
                "{}, so the answer is about that change too.",
                listed(&changes)
            ));
        }
        let others = self.other_harnesses.iter();
        let others =
            others.map(|(harness, [old, new])| format!("{} ({old} old, {new} new)", name(harness)));
        let others: Vec<String> = others.collect();
        if !others.is_empty() {
            notes.push(format!(
                "Runs in {} are left out, because the two versions have no task in common there.",
                listed(&others)
            ));
        }
        if versions.iter().any(|v| {
            v.harnesses
                .values()
                .flatten()
                .any(|of| of.version.is_none())
        }) {
            notes.push(
                "Some runs do not say which version of the harness they ran in. If it changed, the \
                 answer is about that change too."
                    .into(),
            );
        }
        let results = &self.results;
        let [old, new] = versions.map(|v| v.crashed);
        if old + new > 0 && results.outcome != Outcome::Finished {
            let failed = match results.outcome {
                Outcome::Solved => "not solved",
                _ => "the lowest score",
            };
            let mut note = format!(
                "{} of the old version and {new} of the new one crashed without a score. They count \
                 as {failed}.",
                count(old, "run")
            );
            if let Some(verdict) = results.without_crashes {
                let word = verdict.answer().word();
                note += &format!(" Without them, the answer would be {word}.");
            }
            notes.push(note);
        }
        let missing = self.missing();
        if !missing.is_empty() && results.verdict != Verdict::MissingResults {
            let rest = match results.verdict {
                Verdict::Unclear | Verdict::NoScores => "They are left out.",
                _ => {
                    "The answer would be the same if all of them had gone for the new version, or all \
                     against it."
                }
            };
            notes.push(format!("Not all runs can be compared: {missing}. {rest}"));
        }
        if versions[0].runs_per_task != versions[1].runs_per_task
            || versions
                .iter()
                .any(|v| v.runs_per_task[0] < v.runs_per_task[1])
        {
            let [old, new] = versions.map(|v| match v.runs_per_task {
                [fewest, most] if fewest < most => format!("{fewest} to {most} runs"),
                [_, most] => count(most, "run"),
            });
            notes.push(format!(
                "The old version has {old} per task, and the new one has {new}. Each task counts once."
            ));
        }
        if results.outcome == Outcome::Score {
            let Range {
                lowest,
                highest,
                given,
            } = results.range;
            notes.push(match given {
                true => format!(
                    "The margin is a share of the range of scores, which was given as {lowest} to \
                     {highest}."
                ),
                false => format!(
                    "The margin is a share of the range of scores. That was not given, so {lowest} \
                     to {highest} is assumed."
                ),
            });
        }
        if self.look_alike {
            notes.push(
                "Every run of the new version looks like a run of the old one. So little was recorded \
                 that this can be chance. Check that the new version was run."
                    .into(),
            );
        }
        if self.partial {
            notes.push("Only tasks that both versions ran are compared.".into());
        }
        if versions[0].harnesses.len() > 1 {
            notes.push(
                "Runs are only compared with runs in the same harness. A task in two harnesses \
                 counts as two related tasks."
                    .into(),
            );
        }
        if results.groups < results.tasks {
            notes.push(format!(
                "There are {}. Each group counts once.",
                self.tasks()
            ));
        }
        let [old, new] = versions.map(|v| v.without_actions);
        if old + new > 0 && self.behaviour.is_some() {
            notes.push(format!(
                "{} of the old version and {new} of the new one have no recorded actions. They \
                 say nothing on whether the versions act differently.",
                count(old, "run")
            ));
        }
        if let Some(cost) = self.cost.filter(|cost| cost.tasks < results.tasks) {
            notes.push(format!(
                "The cost is only known on {} for both versions.",
                count(cost.tasks, "task")
            ));
        }
        if let Some(cost) = self.cost.filter(|cost| cost.real) {
            let word = if cost.new > cost.old { "more" } else { "less" };
            let share = 100.0 * (cost.new / cost.old - 1.0).abs();
            notes.push(match cost.old > 0.0 {
                true => format!("A run of the new version costs {share:.0}% {word}."),
                false => format!("A run of the new version costs {word}."),
            });
        }
        notes.push(
            "If nothing changed, about 1 comparison in 40 still says WORSE, and about 1 in 40 says \
             YES to the second question."
                .into(),
        );
    }
}

impl Serialize for Report {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serializer.serialize_struct("Report", 8)?;
        out.serialize_field("format", &1)?;
        out.serialize_field("answer", &self.answer())?;
        out.serialize_field("finding", &self.finding())?;
        out.serialize_field("advice", &self.advice())?;
        out.serialize_field("old", &self.old)?;
        out.serialize_field("new", &self.new)?;
        out.serialize_field("unfair", &self.comparison.as_ref().err())?;
        out.serialize_field("comparison", &self.comparison.as_ref().ok())?;
        out.end()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.page().fmt(f)
    }
}

fn with_interval(estimate: &Estimate, show: impl Fn(f64) -> String) -> String {
    let Estimate {
        value, low, high, ..
    } = *estimate;
    format!("{} ({} to {})", show(value), show(low), show(high))
}

/// Enough decimals for two digits of a number, so that a small one does not look like zero.
fn digits(least: usize, number: f64) -> usize {
    let below = [10.0, 1.0, 0.1, 0.01].iter().filter(|size| number < **size);
    least.max(below.count())
}

/// `1.3`, or `1.300e12` for a number that is too long for a table.
fn number(value: f64, digits: usize) -> String {
    match value.abs() < 1e9 {
        true => format!("{value:.digits$}"),
        false => format!("{value:.3e}"),
    }
}

/// `+1.3`, `-0.4`, or `0.0` for anything that rounds to zero.
fn signed(value: f64, digits: usize) -> String {
    let size = number(value.abs(), digits);
    match size.contains(|c: char| c.is_ascii_digit() && c != '0') {
        true if value < 0.0 => format!("-{size}"),
        true => format!("+{size}"),
        false => size,
    }
}
