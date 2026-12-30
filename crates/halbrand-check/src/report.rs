//! What a check found, as data and on one screen.

use std::collections::BTreeMap;
use std::fmt;

use halbrand_anor::printable;
use serde::ser::{SerializeStruct, Serializer};
use serde::{Deserialize, Serialize};

use crate::check::{MIN_TASKS, NOTABLE};
use crate::estimate::Estimate;

/// Could the harness explain the difference?
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Yes,
    CannotTell,
    No,
}

/// From the most to the least serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Confounded,
    ConfoundedByVersion,
    DependsOnHarness,
    NoRuns,
    OneHarness,
    TooFewTasks,
    VersionsDiffer,
    Unclear,
    NoDifference,
    Holds,
}

impl Verdict {
    const ALL: [Self; 10] = [
        Self::Confounded,
        Self::ConfoundedByVersion,
        Self::DependsOnHarness,
        Self::NoRuns,
        Self::OneHarness,
        Self::TooFewTasks,
        Self::VersionsDiffer,
        Self::Unclear,
        Self::NoDifference,
        Self::Holds,
    ];

    pub fn answer(self) -> Answer {
        match self {
            Self::Confounded | Self::ConfoundedByVersion | Self::DependsOnHarness => Answer::Yes,
            Self::NoDifference | Self::Holds => Answer::No,
            _ => Answer::CannotTell,
        }
    }

    pub fn finding(self) -> &'static str {
        match self {
            Self::Confounded => {
                "These agents have no completed runs in the same harness, so any difference \
                 between them could come from it."
            }
            Self::ConfoundedByVersion => {
                "These agents share one harness but ran in different versions of it, so any \
                 difference between them could come from the version."
            }
            Self::DependsOnHarness => {
                "What sets these agents apart in one harness does not fully carry over to the other."
            }
            Self::NoRuns => {
                "At least one of these agents has no completed run with a usable record of actions."
            }
            Self::OneHarness => {
                "These agents have completed runs in only one shared harness, so nothing shows \
                 whether a difference holds elsewhere."
            }
            Self::TooFewTasks => {
                "Too few independent tasks were run by both agents in both harnesses."
            }
            Self::VersionsDiffer => {
                "What sets these agents apart holds in both harnesses, but they ran in different \
                 versions of each, which could also explain it."
            }
            Self::Unclear => "The harness may matter, but these tasks do not settle it.",
            Self::NoDifference => "These agents act too much alike to tell apart.",
            Self::Holds => "What sets these agents apart holds in both harnesses.",
        }
    }

    pub fn advice(self) -> Option<&'static str> {
        Some(match self {
            Self::Confounded => "Run them in the same harness before comparing them.",
            Self::ConfoundedByVersion => "Run them in the same version before comparing them.",
            Self::DependsOnHarness => "Compare them within one harness at a time, and say which.",
            Self::NoRuns => "Find out why. `halbrand import` lists the traces it could not read.",
            Self::OneHarness => {
                "Say which harness the comparison is about, or run both agents in a second one."
            }
            Self::TooFewTasks => "Run both agents on more of the same tasks in both harnesses.",
            Self::VersionsDiffer => "Run them in the same version of at least one harness.",
            Self::Unclear => "Collect more tasks.",
            Self::NoDifference | Self::Holds => return None,
        })
    }
}

/// Two agents in two harnesses, after a certain number of steps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtCutoff {
    pub cutoff: i64,
    pub views: Vec<String>,
    /// How often a classifier says correctly which run is whose, for each harness it is tested in.
    /// It learned from other tasks in the same harness, or in the other one.
    pub within: [Estimate; 2],
    pub across: [Estimate; 2],
    /// Only used to reach the verdict. It is not written down, so a report that was read has none.
    #[serde(skip)]
    pub within_mean: Option<Estimate>,
    /// How much lower `across` is than `within`, on average.
    pub drop: Estimate,
    pub p: f64,
    /// Whether the drop is a real one, allowing for all tests of the report.
    pub real: bool,
}

/// What was found out about two agents in two harnesses. What follows from `verdict` is written
/// along with it, and ignored when it is read back.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Comparison {
    pub agents: [String; 2],
    /// The harnesses that both agents used, two at a time.
    pub harnesses: Vec<String>,
    /// All harnesses of each agent.
    pub ran_in: [Vec<String>; 2],
    /// For each harness, whether the agents are known to have run in different versions of it.
    pub versions_apart: Vec<bool>,
    /// Groups of related tasks that both agents ran in both harnesses.
    pub tasks: usize,
    pub runs: usize,
    /// More runs of each agent on these or related tasks, which nothing could be compared with.
    /// Only written down if there are any.
    #[serde(default)]
    pub runs_left_out: [usize; 2],
    pub steps: Vec<AtCutoff>,
    pub verdict: Verdict,
}

impl Comparison {
    pub(crate) fn judge(&mut self) {
        let steps = &self.steps;
        let apart = |s: &AtCutoff| s.within.iter().all(|w| w.low > 0.5);
        let alike = |s: &AtCutoff| {
            s.within_mean.is_some_and(|mean| mean.high < 0.5 + NOTABLE)
                && s.within.iter().all(|w| w.value < 0.5 + NOTABLE)
        };
        self.verdict = if self.ran_in.iter().any(Vec::is_empty) {
            Verdict::NoRuns
        } else if self.harnesses.is_empty() {
            Verdict::Confounded
        } else if self.harnesses.len() == 1 {
            match self.versions_apart[0] {
                true => Verdict::ConfoundedByVersion,
                false => Verdict::OneHarness,
            }
        } else if self.tasks < MIN_TASKS {
            Verdict::TooFewTasks
        } else if steps.iter().any(|s| s.real && s.drop.value >= NOTABLE) {
            Verdict::DependsOnHarness
        } else if !steps.is_empty() && steps.iter().all(alike) {
            Verdict::NoDifference
        } else if steps.iter().any(apart) && steps.iter().all(|s| s.drop.high < NOTABLE) {
            match self.versions_apart.iter().all(|apart| *apart) {
                true => Verdict::VersionsDiffer,
                false => Verdict::Holds,
            }
        } else {
            Verdict::Unclear
        };
    }

    /// About how many tasks would show, four times in five, that a drop is below 10 points.
    pub fn tasks_needed(&self) -> Option<usize> {
        if self.verdict != Verdict::Unclear {
            return None;
        }
        let error = self.steps.iter().map(|s| s.drop.error).fold(0.0, f64::max);
        let needed = self.tasks as f64 * (2.8 * error / NOTABLE).powi(2);
        Some(((needed / 10.0).ceil() * 10.0) as usize).filter(|n| *n > self.tasks)
    }
}

impl Serialize for Comparison {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let some_left_out = self.runs_left_out != [0, 0];
        let fields = 12 + usize::from(some_left_out);
        let mut out = serializer.serialize_struct("Comparison", fields)?;
        out.serialize_field("agents", &self.agents)?;
        out.serialize_field("harnesses", &self.harnesses)?;
        out.serialize_field("ran_in", &self.ran_in)?;
        out.serialize_field("versions_apart", &self.versions_apart)?;
        out.serialize_field("answer", &self.verdict.answer())?;
        out.serialize_field("verdict", &self.verdict)?;
        out.serialize_field("finding", self.verdict.finding())?;
        out.serialize_field("advice", &self.verdict.advice())?;
        out.serialize_field("tasks", &self.tasks)?;
        out.serialize_field("tasks_needed", &self.tasks_needed())?;
        out.serialize_field("runs", &self.runs)?;
        if some_left_out {
            out.serialize_field("runs_left_out", &self.runs_left_out)?;
        }
        out.serialize_field("steps", &self.steps)?;
        out.end()
    }
}

/// How often one agent's runs of the same task in two harnesses can be told apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HarnessEffect {
    pub agent: String,
    pub harnesses: [String; 2],
    pub tasks: usize,
    pub cutoffs: Vec<i64>,
    pub told_apart: Vec<Estimate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreVerdict {
    ChangesWithHarness,
    Unclear,
    Holds,
}

impl ScoreVerdict {
    const ALL: [Self; 3] = [Self::ChangesWithHarness, Self::Unclear, Self::Holds];

    pub fn answer(self) -> Answer {
        match self {
            Self::ChangesWithHarness => Answer::Yes,
            Self::Unclear => Answer::CannotTell,
            Self::Holds => Answer::No,
        }
    }

    pub fn finding(self) -> &'static str {
        match self {
            Self::ChangesWithHarness => {
                "The gap between the scores of these agents changes with the harness."
            }
            Self::Unclear => {
                "The gap between their scores may change, but these tasks do not settle it."
            }
            Self::Holds => "The gap between their scores is about the same in both harnesses.",
        }
    }
}

/// The scores of two agents on the same tasks in two harnesses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreComparison {
    pub agents: [String; 2],
    pub harnesses: [String; 2],
    pub tasks: usize,
    /// The mean score, by harness and then by agent.
    pub means: [[Estimate; 2]; 2],
    /// The first agent's score minus the second's, by harness.
    pub gaps: [Estimate; 2],
    /// The first gap minus the second.
    pub change: Estimate,
    pub p: f64,
    pub verdict: ScoreVerdict,
}

impl ScoreComparison {
    /// `real` says whether chance does not explain the change, and `scale` how far apart two
    /// scores can be.
    pub(crate) fn judge(&mut self, real: bool, scale: f64) {
        let limit = NOTABLE * scale;
        self.verdict = if real {
            ScoreVerdict::ChangesWithHarness
        } else if -limit < self.change.low && self.change.high < limit {
            ScoreVerdict::Holds
        } else {
            ScoreVerdict::Unclear
        };
    }
}

/// Everything that a check found. Its text form is what `halbrand check` prints.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Report {
    pub comparisons: Vec<Comparison>,
    pub scores: Vec<ScoreComparison>,
    pub harness_effects: Vec<HarnessEffect>,
    /// The versions each agent ran in, by harness. `None` stands for runs that do not say.
    pub versions: BTreeMap<String, BTreeMap<String, Vec<Option<String>>>>,
    /// How many tests the answers allow for.
    pub tests: usize,
    /// Completed runs that were left out because they have no recorded actions.
    pub without_actions: usize,
    /// What the cutoffs count, such as "steps".
    #[serde(rename = "cutoff_unit")]
    pub unit: String,
    /// Tasks that are kept for a later test and were not looked at.
    pub tasks_held_back: usize,
}

impl Report {
    /// The most serious answer to any of the comparisons.
    pub fn answer(&self) -> Answer {
        let behaviour = self.comparisons.iter().map(|c| c.verdict.answer());
        let scores = self.scores.iter().map(|s| s.verdict.answer());
        behaviour.chain(scores).min().unwrap_or(Answer::CannotTell)
    }
}

impl Serialize for Report {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serializer.serialize_struct("Report", 9)?;
        out.serialize_field("answer", &self.answer())?;
        out.serialize_field("comparisons", &self.comparisons)?;
        out.serialize_field("scores", &self.scores)?;
        out.serialize_field("harness_effects", &self.harness_effects)?;
        out.serialize_field("versions", &self.versions)?;
        out.serialize_field("tests", &self.tests)?;
        out.serialize_field("without_actions", &self.without_actions)?;
        out.serialize_field("cutoff_unit", &self.unit)?;
        out.serialize_field("tasks_held_back", &self.tasks_held_back)?;
        out.end()
    }
}

const WIDTH: usize = 96;
/// Longer lists are left to the full report.
const MOST_ROWS: usize = 8;
const MOST_CUTOFFS: usize = 4;

/// The whole check on one screen, with the most serious findings first.
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "Could the harness explain the differences between these agents?"
        )?;
        for verdict in Verdict::ALL {
            let rows: Vec<&Comparison> = self
                .comparisons
                .iter()
                .filter(|c| c.verdict == verdict)
                .collect();
            if rows.is_empty() {
                continue;
            }
            heading(f, verdict.answer(), verdict.finding())?;
            self.comparisons(f, &rows)?;
            let needed = rows.iter().filter_map(|c| c.tasks_needed()).max();
            match (verdict.advice(), needed) {
                (_, Some(n)) => {
                    writeln!(f, "  -> Collect more tasks. About {n} should settle it.")?
                }
                (Some(advice), None) => writeln!(f, "  -> {advice}")?,
                (None, None) => {}
            }
        }
        if !self.scores.is_empty() {
            writeln!(f, "\nAnd the differences between their scores?")?;
            for verdict in ScoreVerdict::ALL {
                let rows = self.scores.iter().filter(|s| s.verdict == verdict);
                let rows: Vec<&ScoreComparison> = rows.collect();
                if !rows.is_empty() {
                    heading(f, verdict.answer(), verdict.finding())?;
                    scores(f, &rows)?;
                }
            }
        }
        let notes = self.notes();
        if !notes.is_empty() {
            writeln!(f)?;
        }
        notes.iter().try_for_each(|note| paragraph(f, note))
    }
}

impl Report {
    fn comparisons(&self, f: &mut fmt::Formatter<'_>, rows: &[&Comparison]) -> fmt::Result {
        let steps = &rows[0].steps;
        let shown = steps.len().saturating_sub(MOST_CUTOFFS);
        let mut table = vec![vec!["Agents".to_string(), "Harness".into()]];
        if rows[0].harnesses.len() > 1 {
            table[0].push("Tasks".into());
        }
        if !steps.is_empty() {
            table[0].push(String::new());
            let head = |s: &AtCutoff| format!("{} {}", s.cutoff, self.unit);
            table[0].extend(steps[shown..].iter().map(head));
        }
        for row in rows.iter().take(MOST_ROWS) {
            let mut line = vec![row.agents.join(" vs "), place(row)];
            if row.harnesses.len() > 1 {
                line.push(row.tasks.to_string());
            }
            if !row.steps.is_empty() {
                let last = &row.steps[row.steps.len().saturating_sub(MOST_CUTOFFS)..];
                let rates =
                    |of: fn(&AtCutoff) -> &[Estimate; 2]| last.iter().map(move |s| percent(of(s)));
                line.push("within".into());
                line.extend(rates(|s| &s.within));
                table.push(line);
                line = vec![String::new(), String::new(), String::new(), "across".into()];
                line.extend(rates(|s| &s.across));
            }
            table.push(line);
        }
        write_table(f, &table)?;
        more(f, rows.len())
    }

    /// What else a reader should know, one paragraph each.
    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.comparisons.iter().any(|c| !c.steps.is_empty()) {
            notes.push(
                "Within and across: given one run of each agent on the same task, how often a \
                 classifier says correctly which is whose. It learned from other tasks, in the same \
                 harness (within) or in the other one (across). 50% is a coin toss, and less means \
                 that the difference points the other way. Only the type, order and number of \
                 actions count."
                    .to_owned(),
            );
        }
        let last = |e: &HarnessEffect| e.told_apart.last().map(|r| whole(r.value));
        let effects = self.harness_effects.iter().filter_map(last);
        if let (Some(low), Some(high)) = (effects.clone().min(), effects.max()) {
            let range = match low == high {
                true => format!("{low}%"),
                false => format!("{low}% to {high}%"),
            };
            notes.push(format!(
                "How much the harness itself changes: two runs of the same agent on the same task, \
                 one in each harness, are told apart {range} of the time."
            ));
        }
        for (harness, agents) in &self.versions {
            let known: Vec<&Option<String>> = agents.values().flatten().collect();
            if known.iter().all(|v| v.is_none()) {
                notes.push(format!("The version of {harness} is not recorded."));
            } else if known.iter().any(|v| *v != known[0]) {
                let of = |(agent, versions): (&String, &Vec<Option<String>>)| {
                    let names = versions
                        .iter()
                        .map(|v| v.as_deref().unwrap_or("not recorded"));
                    format!("{agent} {}", names.collect::<Vec<_>>().join(" and "))
                };
                let list: Vec<String> = agents.iter().map(of).collect();
                notes.push(format!(
                    "Not all agents ran in the same version of {harness}, which can also set them \
                     apart: {}.",
                    list.join(", ")
                ));
            }
        }
        match self.tasks_held_back {
            0 => {}
            1 => notes.push("1 more task is kept for later tests and was not looked at.".into()),
            n => notes.push(format!(
                "{n} more tasks are kept for later tests and were not looked at."
            )),
        }
        match self.without_actions {
            0 => {}
            1 => notes
                .push("1 completed run has no usable record of actions and was left out.".into()),
            n => notes.push(format!(
                "{n} completed runs have no usable record of actions and were left out."
            )),
        }
        notes.extend(self.runs_left_out());
        notes
    }

    fn runs_left_out(&self) -> Option<String> {
        let of = |c: &Comparison| {
            let runs = c.agents.iter().zip(c.runs_left_out);
            let runs = runs.filter(|(_, n)| *n > 0);
            let runs: Vec<String> = runs.map(|(agent, n)| format!("{n} of {agent}")).collect();
            let (runs, agents) = (runs.join(" and "), c.agents.join(" vs "));
            format!("{runs} in {agents} ({})", c.harnesses.join(", "))
        };
        let some = self
            .comparisons
            .iter()
            .filter(|c| c.runs_left_out != [0, 0]);
        let mut list: Vec<String> = some.map(of).collect();
        let more = list.len().saturating_sub(MOST_ROWS);
        list.truncate(MOST_ROWS);
        if more > 0 {
            list.push(format!("and {more} more, listed with --json"));
        }
        (!list.is_empty()).then(|| {
            format!(
                "A run counts only if both agents have one like it in both harnesses, so some \
                 repeated or related runs were left out: {}.",
                list.join("; ")
            )
        })
    }
}

fn heading(f: &mut fmt::Formatter<'_>, answer: Answer, finding: &str) -> fmt::Result {
    let answer = match answer {
        Answer::Yes => "YES",
        Answer::CannotTell => "CAN'T TELL",
        Answer::No => "NO",
    };
    writeln!(f)?;
    paragraph(f, &format!("{answer}. {finding}"))
}

fn place(row: &Comparison) -> String {
    if !row.harnesses.is_empty() {
        return row.harnesses.join(", ");
    }
    let of = |(agent, ran_in): (&String, &Vec<String>)| match ran_in.is_empty() {
        true => format!("{agent}: none"),
        false => format!("{agent}: {}", ran_in.join(", ")),
    };
    let places = row.agents.iter().zip(&row.ran_in).map(of);
    places.collect::<Vec<_>>().join("; ")
}

fn scores(f: &mut fmt::Formatter<'_>, rows: &[&ScoreComparison]) -> fmt::Result {
    let head = [
        "Agents",
        "Harness",
        "Tasks",
        "Scores",
        "Gap",
        "Change (95%)",
    ];
    let mut table = vec![head.map(String::from).to_vec()];
    for row in rows.iter().take(MOST_ROWS) {
        let score = |h: usize| {
            let [a, b] = &row.means[h];
            format!("{:.3} vs {:.3}", a.value, b.value)
        };
        let gap = |h: usize| format!("{:+.3}", row.gaps[h].value);
        let change = &row.change;
        table.push(vec![
            row.agents.join(" vs "),
            row.harnesses[0].clone(),
            row.tasks.to_string(),
            score(0),
            gap(0),
            format!("{:+.3}", change.value),
        ]);
        table.push(vec![
            String::new(),
            row.harnesses[1].clone(),
            String::new(),
            score(1),
            gap(1),
            format!("[{:+.3}, {:+.3}]", change.low, change.high),
        ]);
    }
    write_table(f, &table)?;
    more(f, rows.len())
}

fn more(f: &mut fmt::Formatter<'_>, rows: usize) -> fmt::Result {
    match rows.checked_sub(MOST_ROWS) {
        Some(n) if n > 0 => writeln!(f, "  ... and {n} more, listed with --json"),
        _ => Ok(()),
    }
}

fn whole(rate: f64) -> i64 {
    (100.0 * rate).round() as i64
}

/// The mean over both harnesses.
fn percent(rates: &[Estimate; 2]) -> String {
    format!("{}%", whole((rates[0].value + rates[1].value) / 2.0))
}

/// Columns side by side: the first two and any with words to the left, numbers to the right.
fn write_table(f: &mut fmt::Formatter<'_>, table: &[Vec<String>]) -> fmt::Result {
    let safe = |line: &Vec<String>| line.iter().map(|cell| printable(cell)).collect();
    let table: Vec<Vec<String>> = table.iter().map(safe).collect();
    let columns = table.iter().map(Vec::len).max().unwrap_or(0);
    let width = |i: usize| {
        let cells = table.iter().filter_map(|line| line.get(i));
        cells.map(|c| c.chars().count()).max().unwrap_or(0)
    };
    let widths: Vec<usize> = (0..columns).map(width).collect();
    for line in &table {
        let mut text = String::from(" ");
        for (i, (cell, width)) in line.iter().zip(&widths).enumerate() {
            text.push_str(&match i < 2 || cell == "within" {
                true => format!(" {cell:<width$} "),
                false => format!(" {cell:>width$} "),
            });
        }
        writeln!(f, "{}", text.trim_end())?;
    }
    Ok(())
}

pub(crate) fn paragraph(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    lines(text, WIDTH)
        .iter()
        .try_for_each(|line| writeln!(f, "{line}"))
}

/// An entry of a list.
pub(crate) fn entry(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    let lines = lines(text, WIDTH - 2);
    let marks = std::iter::once("-").chain(std::iter::repeat(" "));
    let mut lines = marks.zip(&lines);
    lines.try_for_each(|(mark, line)| writeln!(f, "{mark} {line}"))
}

fn lines(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace().map(printable) {
        let line = &lines[lines.len() - 1];
        if !line.is_empty() && line.chars().count() + word.chars().count() >= width {
            lines.push(String::new());
        }
        let last = lines.len() - 1;
        if !lines[last].is_empty() {
            lines[last].push(' ');
        }
        lines[last].push_str(&word);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `within` in each harness, then the drop, each as value and half the width of its interval.
    fn at(within: [(f64, f64); 2], drop: (f64, f64), real: bool) -> AtCutoff {
        let estimate = |(value, half): (f64, f64)| Estimate {
            value,
            error: half / 2.0,
            low: value - half,
            high: value + half,
        };
        let [a, b] = within;
        AtCutoff {
            cutoff: 5,
            views: vec!["counts_v1".into()],
            within: within.map(estimate),
            across: within.map(|(w, half)| estimate((w - drop.0, half))),
            within_mean: Some(estimate(((a.0 + b.0) / 2.0, a.1.max(b.1)))),
            drop: estimate(drop),
            p: 0.5,
            real,
        }
    }

    fn judged(steps: Vec<AtCutoff>, change: impl Fn(&mut Comparison)) -> Comparison {
        let names = |[a, b]: [&str; 2]| [a.to_string(), b.into()];
        let mut found = Comparison {
            agents: names(["A", "B"]),
            harnesses: names(["X", "Y"]).to_vec(),
            ran_in: [names(["X", "Y"]).to_vec(), names(["X", "Y"]).to_vec()],
            versions_apart: vec![false, false],
            tasks: 100,
            runs: 400,
            runs_left_out: [0, 0],
            steps,
            verdict: Verdict::Unclear,
        };
        change(&mut found);
        found.judge();
        found
    }

    #[test]
    fn each_rule_decides_on_its_own() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let chance = [(0.51, 0.05), (0.49, 0.05)];
        let verdict = |steps| judged(steps, |_| ()).verdict;

        // YES needs both a drop of 10 points and one that chance does not explain.
        assert_eq!(
            verdict(vec![at(clear, (0.1, 0.05), true)]),
            Verdict::DependsOnHarness
        );
        assert_eq!(
            verdict(vec![at(clear, (0.09, 0.05), true)]),
            Verdict::Unclear
        );
        assert_eq!(
            verdict(vec![at(clear, (0.3, 0.4), false)]),
            Verdict::Unclear
        );

        // NO needs a small drop even at the far end of its interval, and agents that differ in
        // both harnesses.
        assert_eq!(
            verdict(vec![at(clear, (0.04, 0.05), false)]),
            Verdict::Holds
        );
        assert_eq!(
            verdict(vec![at(clear, (0.04, 0.07), false)]),
            Verdict::Unclear
        );
        let in_one = [(0.9, 0.05), (0.52, 0.05)];
        assert_eq!(
            verdict(vec![at(in_one, (0.04, 0.05), false)]),
            Verdict::Unclear
        );

        assert_eq!(
            verdict(vec![at(chance, (0.0, 0.2), false)]),
            Verdict::NoDifference
        );
        // Under 60%, but not certainly, on average or in one of the harnesses.
        let wide = [(0.55, 0.06), (0.55, 0.06)];
        assert_eq!(verdict(vec![at(wide, (0.0, 0.2), false)]), Verdict::Unclear);
        let one_high = [(0.61, 0.03), (0.5, 0.03)];
        assert_eq!(
            verdict(vec![at(one_high, (0.0, 0.2), false)]),
            Verdict::Unclear
        );
        assert_eq!(verdict(vec![]), Verdict::Unclear);
    }

    #[test]
    fn a_number_at_a_limit_never_makes_the_answer_no() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let verdict = |step| judged(vec![step], |_| ()).verdict;
        // The drop could be 10 points.
        assert_eq!(verdict(at(clear, (0.05, 0.05), false)), Verdict::Unclear);
        // One harness could be at chance.
        let at_chance = [(0.6, 0.1), (0.9, 0.1)];
        let step = at(at_chance, (0.0, 0.05), false);
        assert_eq!(step.within[0].low, 0.5);
        assert_eq!(verdict(step), Verdict::Unclear);
        // The mean could be 60%, or one harness is.
        let mean = at([(0.5, 0.1), (0.5, 0.1)], (0.0, 0.2), false);
        assert_eq!(mean.within_mean.unwrap().high, 0.6);
        assert_eq!(verdict(mean), Verdict::Unclear);
        let one = [(0.6, 0.01), (0.5, 0.01)];
        assert_eq!(verdict(at(one, (0.0, 0.2), false)), Verdict::Unclear);
    }

    #[test]
    fn one_cutoff_is_enough_for_yes_and_every_cutoff_counts_for_no() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let chance = [(0.51, 0.05), (0.49, 0.05)];
        let holds = || at(clear, (0.0, 0.05), false);
        let alike = || at(chance, (0.0, 0.05), false);
        let drops = || at(clear, (0.3, 0.1), true);
        let open = || at(clear, (0.0, 0.2), false);
        let verdict = |steps| judged(steps, |_| ()).verdict;
        assert_eq!(verdict(vec![holds(), drops()]), Verdict::DependsOnHarness);
        assert_eq!(verdict(vec![holds(), open()]), Verdict::Unclear);
        assert_eq!(verdict(vec![alike(), alike()]), Verdict::NoDifference);
        // They differ only late, and in the same way in both harnesses.
        assert_eq!(verdict(vec![alike(), holds()]), Verdict::Holds);
    }

    #[test]
    fn what_was_run_decides_before_any_number_does() {
        let verdict = |harnesses: usize, tasks, versions_apart: &[bool]| {
            let steps = vec![at([(0.9, 0.05), (0.8, 0.05)], (0.0, 0.05), false)];
            let ran = |c: &mut Comparison| {
                c.harnesses.truncate(harnesses);
                c.tasks = tasks;
                c.versions_apart = versions_apart.to_vec();
            };
            judged(steps, ran).verdict
        };
        assert_eq!(verdict(2, MIN_TASKS, &[false, false]), Verdict::Holds);
        assert_eq!(
            verdict(2, MIN_TASKS - 1, &[false, false]),
            Verdict::TooFewTasks
        );
        assert_eq!(verdict(2, 100, &[true, false]), Verdict::Holds);
        assert_eq!(verdict(2, 100, &[true, true]), Verdict::VersionsDiffer);
        assert_eq!(verdict(1, 100, &[false]), Verdict::OneHarness);
        assert_eq!(verdict(1, 100, &[true]), Verdict::ConfoundedByVersion);
        assert_eq!(verdict(0, 100, &[]), Verdict::Confounded);
        let absent = judged(vec![], |c| {
            c.harnesses.clear();
            c.ran_in[1].clear();
        });
        assert_eq!(absent.verdict, Verdict::NoRuns);
    }

    #[test]
    fn the_advice_on_more_tasks_follows_from_the_widest_interval() {
        // Half a width of 0.2 is an error of 0.1, and 100 x (2.8 x 0.1 / 0.1)^2 = 784.
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let steps = |half| vec![at(clear, (0.0, half), false), at(clear, (0.0, 0.05), false)];
        assert_eq!(judged(steps(0.2), |_| ()).tasks_needed(), Some(790));
        // Settled, or with a drop so close to 10 points that more tasks may not help.
        assert_eq!(judged(steps(0.05), |_| ()).tasks_needed(), None);
        let close = vec![at(clear, (0.09, 0.05), false)];
        assert_eq!(judged(close, |_| ()).tasks_needed(), None);
        // 100 x (2.8 x 0.035 / 0.1)^2 = 96, which rounds up to the 100 tasks that are there.
        let enough = judged(vec![at(clear, (0.04, 0.07), false)], |_| ());
        assert_eq!((enough.verdict, enough.tasks), (Verdict::Unclear, 100));
        assert_eq!(enough.tasks_needed(), None);
    }

    fn report(comparisons: Vec<Comparison>) -> Report {
        Report {
            comparisons,
            scores: vec![],
            harness_effects: vec![],
            versions: BTreeMap::new(),
            tests: 1,
            without_actions: 0,
            unit: "steps".into(),
            tasks_held_back: 0,
        }
    }

    fn effect(agent: &str, told_apart: f64) -> HarnessEffect {
        HarnessEffect {
            agent: agent.into(),
            harnesses: ["X", "Y"].map(String::from),
            tasks: 100,
            cutoffs: vec![5, 10],
            // The report quotes the last cutoff.
            told_apart: vec![Estimate::new(0.5, 0.1), Estimate::new(told_apart, 0.1)],
        }
    }

    fn score(verdict: ScoreVerdict) -> ScoreComparison {
        let at = |value| Estimate::new(value, 0.01);
        ScoreComparison {
            agents: ["A", "B"].map(String::from),
            harnesses: ["X", "Y"].map(String::from),
            tasks: 100,
            means: [[at(0.75), at(0.5)], [at(0.5), at(0.625)]],
            gaps: [at(0.25), at(-0.125)],
            change: Estimate {
                low: 0.25,
                high: 0.5,
                ..at(0.375)
            },
            p: 0.001,
            verdict,
        }
    }

    #[test]
    fn a_full_report_reads_like_this() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let turned = judged(vec![at(clear, (0.6, 0.05), true)], |_| ());
        let versions = |all: &[(&str, &[Option<&str>])]| {
            let of = |v: &[Option<&str>]| v.iter().map(|v| v.map(String::from)).collect();
            let agents = all.iter().map(|(agent, v)| (agent.to_string(), of(v)));
            agents.collect::<BTreeMap<String, Vec<Option<String>>>>()
        };
        let full = Report {
            scores: vec![score(ScoreVerdict::ChangesWithHarness)],
            harness_effects: vec![effect("A", 0.92), effect("B", 0.71)],
            versions: BTreeMap::from([
                (
                    "X".into(),
                    versions(&[("A", &[Some("1.0")]), ("B", &[Some("1.0"), None])]),
                ),
                ("Y".into(), versions(&[("A", &[None]), ("B", &[None])])),
                (
                    "Z".into(),
                    versions(&[("A", &[Some("1")]), ("B", &[Some("1")])]),
                ),
            ]),
            without_actions: 1,
            tasks_held_back: 1,
            ..report(vec![turned])
        };
        let expected = "\
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents  Harness  Tasks          5 steps
  A vs B  X, Y       100  within      85%
                          across      25%
  -> Compare them within one harness at a time, and say which.

And the differences between their scores?

YES. The gap between the scores of these agents changes with the harness.
  Agents  Harness  Tasks          Scores     Gap      Change (95%)
  A vs B  X          100  0.750 vs 0.500  +0.250            +0.375
          Y               0.500 vs 0.625  -0.125  [+0.250, +0.500]

Within and across: given one run of each agent on the same task, how often a classifier says
correctly which is whose. It learned from other tasks, in the same harness (within) or in the
other one (across). 50% is a coin toss, and less means that the difference points the other way.
Only the type, order and number of actions count.
How much the harness itself changes: two runs of the same agent on the same task, one in each
harness, are told apart 71% to 92% of the time.
Not all agents ran in the same version of X, which can also set them apart: A 1.0, B 1.0 and not
recorded.
The version of Y is not recorded.
1 more task is kept for later tests and was not looked at.
1 completed run has no usable record of actions and was left out.
";
        assert_eq!(full.to_string(), expected);
        let several = Report {
            tasks_held_back: 20,
            without_actions: 3,
            ..full
        };
        let text = several.to_string();
        assert!(text.contains("\n20 more tasks are kept for later tests and were not looked at.\n"));
        assert!(text
            .ends_with("\n3 completed runs have no usable record of actions and were left out.\n"));
    }

    #[test]
    fn a_report_leaves_out_what_there_is_nothing_to_say_about() {
        let one_harness = judged(vec![], |c| {
            c.harnesses.truncate(1);
            c.versions_apart.truncate(1);
        });
        let expected = "\
Could the harness explain the differences between these agents?

CAN'T TELL. These agents have completed runs in only one shared harness, so nothing shows
whether a difference holds elsewhere.
  Agents  Harness
  A vs B  X
  -> Say which harness the comparison is about, or run both agents in a second one.
";
        assert_eq!(report(vec![one_harness]).to_string(), expected);
    }

    #[test]
    fn one_number_stands_for_effects_that_round_to_the_same() {
        let text = |effects| {
            let report = Report {
                harness_effects: effects,
                ..report(vec![])
            };
            report.to_string()
        };
        let same = text(vec![effect("A", 0.704), effect("B", 0.696)]);
        assert!(same.contains("told apart 70% of the"), "{same}");
        let other = text(vec![effect("A", 0.704), effect("B", 0.706)]);
        assert!(other.contains("told apart 70% to 71% of the"), "{other}");
    }

    #[test]
    fn runs_without_a_counterpart_are_counted_for_each_agent() {
        let left_out = |runs| judged(vec![], |c| c.runs_left_out = runs);
        let last_line = |found: Vec<Comparison>| {
            let text = report(found).to_string();
            let note = text.split("left out: ").nth(1).map(str::to_owned);
            note.map(|note| note.split_whitespace().collect::<Vec<_>>().join(" "))
        };
        assert_eq!(last_line(vec![left_out([0, 0])]), None);
        let written = |runs| serde_json::to_value(left_out(runs)).unwrap();
        assert_eq!(written([0, 0]).get("runs_left_out"), None);
        assert_eq!(written([0, 2])["runs_left_out"], serde_json::json!([0, 2]));
        let found = vec![left_out([400, 0]), left_out([0, 0]), left_out([1, 20])];
        assert_eq!(
            last_line(found).unwrap(),
            "400 of A in A vs B (X, Y); 1 of A and 20 of B in A vs B (X, Y)."
        );
        let many = last_line(vec![left_out([0, 3]); MOST_ROWS + 1]).unwrap();
        assert_eq!(many.matches("3 of B").count(), MOST_ROWS);
        assert!(
            many.ends_with("; and 1 more, listed with --json."),
            "{many}"
        );
    }

    #[test]
    fn long_lists_end_with_how_many_more_there_are() {
        let rows = |n: usize| {
            let absent = judged(vec![], |c| c.ran_in[1].clear());
            let report = Report {
                scores: vec![score(ScoreVerdict::Holds); n],
                ..report(vec![absent; n])
            };
            let text = report.to_string();
            let more = text.lines().filter(|l| l.contains("listed with --json"));
            more.map(String::from).collect::<Vec<_>>()
        };
        assert!(rows(MOST_ROWS).is_empty());
        assert_eq!(rows(10), ["  ... and 2 more, listed with --json"; 2]);
    }

    #[test]
    fn every_finding_about_scores_is_said() {
        for (verdict, said) in [
            (
                ScoreVerdict::ChangesWithHarness,
                "YES. The gap between the scores",
            ),
            (
                ScoreVerdict::Unclear,
                "CAN'T TELL. The gap between their scores may",
            ),
            (
                ScoreVerdict::Holds,
                "NO. The gap between their scores is about",
            ),
        ] {
            let report = Report {
                scores: vec![score(verdict)],
                ..report(vec![])
            };
            assert!(report.to_string().contains(said), "{report}");
        }
    }

    #[test]
    fn scores_hold_if_even_a_change_at_the_end_of_the_interval_is_small() {
        let verdict = |low, high, real, scale| {
            let some = Estimate::new(0.0, 0.1);
            let mut found = ScoreComparison {
                agents: ["A", "B"].map(String::from),
                harnesses: ["X", "Y"].map(String::from),
                tasks: 100,
                means: [[some; 2]; 2],
                gaps: [some; 2],
                change: Estimate { low, high, ..some },
                p: 0.5,
                verdict: ScoreVerdict::Unclear,
            };
            found.judge(real, scale);
            found.verdict
        };
        assert_eq!(verdict(-0.09, 0.09, false, 1.0), ScoreVerdict::Holds);
        assert_eq!(verdict(-0.1, 0.05, false, 1.0), ScoreVerdict::Unclear);
        assert_eq!(verdict(-0.05, 0.1, false, 1.0), ScoreVerdict::Unclear);
        // On a scale from 0 to 100, a change of 9 points is small as well.
        assert_eq!(verdict(-9.0, 9.0, false, 100.0), ScoreVerdict::Holds);
        assert_eq!(verdict(-11.0, 9.0, false, 100.0), ScoreVerdict::Unclear);
        assert_eq!(
            verdict(0.01, 0.09, true, 1.0),
            ScoreVerdict::ChangesWithHarness
        );
    }

    #[test]
    fn the_most_serious_answer_is_the_answer() {
        assert!(Answer::Yes < Answer::CannotTell && Answer::CannotTell < Answer::No);
        let mut sorted = Verdict::ALL;
        sorted.sort();
        assert_eq!(sorted, Verdict::ALL);
        for pair in Verdict::ALL.windows(2) {
            assert!(pair[0].answer() <= pair[1].answer(), "{pair:?}");
        }
        // Only the answers that need nothing done come without advice.
        for verdict in Verdict::ALL {
            assert_eq!(verdict.advice().is_none(), verdict.answer() == Answer::No);
        }
    }
}
