//! What a check found, as data and on one screen.

use std::collections::BTreeMap;
use std::fmt;

use halbrand_anor::text::{
    count, list_some, listed, with_examples_in, wrap, wrap_after, Table, WIDTH,
};
use serde::ser::{SerializeStruct, Serializer};
use serde::{Deserialize, Serialize};

use crate::check::{MIN_TASKS, NOTABLE};
use crate::estimate::{Estimate, ALPHA};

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
                "These agents share one harness but ran most tasks in different versions of it, so \
                 any difference between them could come from the version."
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
                "What sets these agents apart holds in both harnesses, but so many of their runs \
                 were in different versions of each that this could also explain it."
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

/// What a classifier finds out if it only sees how many actions each run had done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LengthAlone {
    pub within: [Estimate; 2],
    pub across: [Estimate; 2],
    pub drop: Estimate,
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
    /// Whether what sets the agents apart here is the same in both harnesses, if that is settled.
    pub carries_over: Option<bool>,
    /// None if the number of actions is not known for every run.
    pub length_alone: Option<LengthAlone>,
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
    /// For each harness, how much of the comparison is between runs in different versions of it, from
    /// 0 to 1. Runs that do not say their version are taken to be like the others.
    pub versions_apart: Vec<f64>,
    /// Groups of related tasks that both agents ran in both harnesses.
    pub tasks: usize,
    pub runs: usize,
    /// More runs of each agent on these or related tasks, which nothing could be compared with.
    /// Only written down if there are any.
    #[serde(default)]
    pub runs_left_out: [usize; 2],
    pub steps: Vec<AtCutoff>,
    pub verdict: Verdict,
    /// About how many tasks a study needs to settle an answer that is unclear, if the harness does
    /// not matter. This counts the ones that a plan would keep for later tests.
    pub tasks_needed: Option<usize>,
    /// Whether there would be enough tasks if none were kept for later tests.
    pub enough_with_held_back: bool,
}

/// 50 resamples give an error that is rarely this many times too large or too small.
const ERROR_IS_OFF_BY: f64 = 1.5;

impl AtCutoff {
    fn judge(&mut self) {
        let apart = self.within.iter().all(|w| w.low > 0.5);
        self.carries_over = if self.real && self.drop.value >= NOTABLE {
            Some(false)
        } else {
            (apart && self.drop.high < NOTABLE).then_some(true)
        };
    }

    /// The harness in which the agents act alike although they do not in the other one.
    fn alike_only_in(&self) -> Option<usize> {
        let alike = self.within.map(|w| w.high < 0.5 + NOTABLE);
        (alike[0] != alike[1]).then_some(usize::from(alike[1]))
    }

    fn is_lost(&self) -> bool {
        self.carries_over == Some(false)
    }

    /// Whether the number of actions alone is enough to lose what sets the agents apart.
    fn is_lost_by_length(&self) -> bool {
        let lost = |alone: &LengthAlone| alone.drop.value >= NOTABLE && alone.drop.low > 0.0;
        self.is_lost() && self.length_alone.as_ref().is_some_and(lost)
    }

    /// The same numbers if all errors were this many times as large, and `limit` were the limit for
    /// a real drop.
    fn with_errors(&self, times: f64, limit: f64) -> Self {
        let drop = self.drop.with_error(times);
        Self {
            within: self.within.map(|e| e.with_error(times)),
            across: self.across.map(|e| e.with_error(times)),
            within_mean: self.within_mean.map(|e| e.with_error(times)),
            p: drop.p_above_zero(),
            real: drop.p_above_zero() <= limit,
            drop,
            ..self.clone()
        }
    }
}

impl Comparison {
    /// Whether the errors are known well enough for a yes or a no. More resamples could change them
    /// a little, and what the other tests of the report find moves the limit for a real drop.
    pub(crate) fn is_clear(&self, tests: usize) -> bool {
        let findings = |times: f64, limit: f64| {
            let steps = self.steps.iter();
            let mut other = Self {
                steps: steps.map(|s| s.with_errors(times, limit)).collect(),
                ..self.clone()
            };
            other.judge();
            let steps = other.steps.iter().map(|s| s.carries_over);
            (other.verdict, steps.collect::<Vec<_>>())
        };
        // Every rule for a yes or a no is easier to meet with smaller errors, so what holds at both
        // ends holds between them.
        let at_best = findings(1.0 / ERROR_IS_OFF_BY, ALPHA);
        let at_worst = findings(ERROR_IS_OFF_BY, ALPHA / tests.max(1) as f64);
        at_best == at_worst && at_best.0.answer() != Answer::CannotTell
    }

    pub(crate) fn judge(&mut self) {
        self.steps.iter_mut().for_each(AtCutoff::judge);
        let steps = &self.steps;
        let carries_over = |s: &AtCutoff, so: bool| s.carries_over == Some(so);
        let alike = |s: &AtCutoff| {
            s.within_mean.is_some_and(|mean| mean.high < 0.5 + NOTABLE)
                && s.within.iter().all(|w| w.value < 0.5 + NOTABLE)
        };
        self.verdict = if self.ran_in.iter().any(Vec::is_empty) {
            Verdict::NoRuns
        } else if self.harnesses.is_empty() {
            Verdict::Confounded
        } else if self.harnesses.len() == 1 {
            match self.versions_apart[0] > 0.5 {
                true => Verdict::ConfoundedByVersion,
                false => Verdict::OneHarness,
            }
        } else if self.tasks < MIN_TASKS {
            Verdict::TooFewTasks
        } else if steps.iter().any(|s| carries_over(s, false)) {
            Verdict::DependsOnHarness
        } else if !steps.is_empty() && steps.iter().all(alike) {
            Verdict::NoDifference
        } else if steps.iter().any(|s| carries_over(s, true))
            && steps.iter().all(|s| s.drop.high < NOTABLE)
        {
            match (0..2).any(|harness| self.is_more_than_versions(harness)) {
                true => Verdict::Holds,
                false => Verdict::VersionsDiffer,
            }
        } else {
            Verdict::Unclear
        };
    }

    /// If only the version set the agents apart, runs in the same version would be a coin toss. So
    /// a classifier that is right more often than that has seen something else.
    fn is_more_than_versions(&self, harness: usize) -> bool {
        let most = 0.5 + self.versions_apart[harness] / 2.0;
        self.steps.iter().any(|s| s.within[harness].low > most)
    }

    /// Says how many tasks the study needs, if a plan let the check see only `seen` tasks and keeps
    /// `held_back` more.
    pub(crate) fn count_tasks_needed(&mut self, seen: usize, held_back: usize) {
        let needed = match self.verdict {
            Verdict::TooFewTasks => MIN_TASKS as f64,
            Verdict::Unclear => {
                // So many tasks show, four times in five, that a drop is below 10 points.
                let error = self.steps.iter().map(|s| s.drop.error).fold(0.0, f64::max);
                self.tasks as f64 * (2.8 * error / NOTABLE).powi(2)
            }
            _ => return,
        };
        let in_study = (seen + held_back) as f64 / seen as f64;
        self.enough_with_held_back = held_back > 0 && needed <= self.tasks as f64 * in_study;
        if self.verdict == Verdict::Unclear {
            let rounded = ((needed * in_study / 10.0).ceil() * 10.0) as usize;
            self.tasks_needed = Some(rounded).filter(|n| *n > self.tasks);
        }
    }

    /// What to do about the finding.
    pub fn advice(&self) -> Option<&'static str> {
        match self.enough_with_held_back {
            true => Some(CHECK_BEFORE_PLAN),
            false => self.verdict.advice(),
        }
    }
}

const CHECK_BEFORE_PLAN: &str = "The tasks that are kept for later tests would be enough. To use \
                                 them, make the study again and check it before `halbrand plan`.";

impl Serialize for Comparison {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let some_left_out = self.runs_left_out != [0, 0];
        let fields = 13 + usize::from(some_left_out);
        let mut out = serializer.serialize_struct("Comparison", fields)?;
        out.serialize_field("agents", &self.agents)?;
        out.serialize_field("harnesses", &self.harnesses)?;
        out.serialize_field("ran_in", &self.ran_in)?;
        out.serialize_field("versions_apart", &self.versions_apart)?;
        out.serialize_field("answer", &self.verdict.answer())?;
        out.serialize_field("verdict", &self.verdict)?;
        out.serialize_field("finding", self.verdict.finding())?;
        out.serialize_field("advice", &self.advice())?;
        out.serialize_field("tasks", &self.tasks)?;
        out.serialize_field("tasks_needed", &self.tasks_needed)?;
        out.serialize_field("enough_with_held_back", &self.enough_with_held_back)?;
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

/// The versions each agent ran in. `None` stands for runs that do not say.
type Versions = BTreeMap<String, Vec<Option<String>>>;

/// Everything that a check found. Its text form is what `halbrand check` prints.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Report {
    pub comparisons: Vec<Comparison>,
    pub scores: Vec<ScoreComparison>,
    pub harness_effects: Vec<HarnessEffect>,
    /// The versions each agent ran in, by harness. `None` stands for runs that do not say.
    pub versions: BTreeMap<String, Versions>,
    /// How many tests the answers allow for.
    pub tests: usize,
    /// Completed runs that were left out because they have no recorded actions.
    pub without_actions: usize,
    /// What the cutoffs count, such as "steps".
    #[serde(rename = "cutoff_unit")]
    pub unit: String,
    /// Independent tasks, or groups of related ones, that were looked at.
    pub tasks: usize,
    /// Tasks that are kept for a later test and were not looked at.
    pub tasks_held_back: usize,
    /// How many tasks there are in the groups of related tasks, if the study names such groups. Each
    /// group then counts like one task everywhere else.
    pub tasks_in_groups: Option<usize>,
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
        let mut out = serializer.serialize_struct("Report", 11)?;
        out.serialize_field("answer", &self.answer())?;
        out.serialize_field("comparisons", &self.comparisons)?;
        out.serialize_field("scores", &self.scores)?;
        out.serialize_field("harness_effects", &self.harness_effects)?;
        out.serialize_field("versions", &self.versions)?;
        out.serialize_field("tests", &self.tests)?;
        out.serialize_field("without_actions", &self.without_actions)?;
        out.serialize_field("cutoff_unit", &self.unit)?;
        out.serialize_field("tasks", &self.tasks)?;
        out.serialize_field("tasks_held_back", &self.tasks_held_back)?;
        out.serialize_field("tasks_in_groups", &self.tasks_in_groups)?;
        out.end()
    }
}

/// Longer lists are left to the full report.
const MOST_ROWS: usize = 8;
const MOST_CUTOFFS: usize = 4;
/// Lists that take more than two lines show fewer examples.
const LONG_LIST: usize = 2 * WIDTH;
/// How many lines there are on a screen.
pub const SCREEN: usize = 40;

/// A finding, what it is about, and what to do.
struct Section<'a> {
    heading: String,
    about: About<'a>,
    advice: Option<String>,
}

/// The rows of a table, from the most to the least telling.
enum About<'a> {
    Behaviour(Vec<&'a Comparison>),
    Scores(Vec<&'a ScoreComparison>),
}

impl About<'_> {
    fn rows(&self) -> usize {
        match self {
            Self::Behaviour(rows) => rows.len(),
            Self::Scores(rows) => rows.len(),
        }
    }
}

/// The whole check on one screen, with the most serious findings first.
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.in_lines(SCREEN))
    }
}

impl Report {
    /// The text of the report in at most `most` lines, if that is possible.
    pub fn in_lines(&self, most: usize) -> String {
        // First its tables show fewer rows, then its lists are only counted and the remarks on its
        // rows are left out, and in the end some tables are too.
        let mut text = String::new();
        for (width, fewest_rows) in [(LONG_LIST, 1), (0, 1), (0, 0)] {
            text = self.shortened(most, width, fewest_rows);
            if text.lines().count() <= most {
                break;
            }
        }
        text
    }

    /// The report with as many rows as fit into `most` lines, and with lists of up to `width`
    /// characters. The first table always keeps a row.
    fn shortened(&self, most: usize, width: usize, fewest_rows: usize) -> String {
        let mut sections = self.behaviour(width);
        sections.extend(self.score_gaps(width));
        let notes = self.notes(width);
        let rows = sections.iter().map(|section| section.about.rows());
        let mut shown: Vec<usize> = rows.map(|rows| rows.min(MOST_ROWS)).collect();
        loop {
            let text = self.screen(&sections, &shown, &notes, width > 0);
            if text.lines().count() <= most {
                return text;
            }
            let longest = shown.iter_mut().max().filter(|rows| **rows > 1);
            if let Some(rows) = longest {
                *rows -= 1;
                continue;
            }
            let mut later = shown.iter_mut().skip(1).rev();
            match later.find(|rows| **rows > fewest_rows) {
                Some(rows) => *rows = 0,
                None => return text,
            }
        }
    }

    /// The report with this many rows of each table, and with or without remarks on them.
    fn screen(
        &self,
        sections: &[Section],
        shown: &[usize],
        notes: &[String],
        with_remarks: bool,
    ) -> String {
        let question = "Could the harness explain the differences between these agents?";
        let mut lines = vec![question.to_owned()];
        for (section, shown) in sections.iter().zip(shown) {
            lines.extend([String::new(), section.heading.clone()]);
            if *shown > 0 {
                lines.push(match &section.about {
                    About::Behaviour(rows) => self.rates(rows, *shown).to_string(),
                    About::Scores(rows) => self.gaps(&rows[..*shown]).to_string(),
                });
            }
            match section.about.rows() - shown {
                0 => {}
                all if *shown == 0 => {
                    let all = count(all, "comparison");
                    lines.push(format!("  {all}, listed with --json"));
                }
                more => lines.push(format!("  ... and {more} more, listed with --json")),
            }
            if let (About::Behaviour(rows), true) = (&section.about, with_remarks) {
                let remarks = self.remarks(&rows[..*shown]);
                lines.extend(remarks.iter().map(|remark| wrap_after("  ", "  ", remark)));
            }
            let advice = section.advice.iter();
            lines.extend(advice.map(|advice| wrap_after("  -> ", "     ", advice)));
        }
        if !notes.is_empty() {
            lines.push(String::new());
        }
        lines.extend(notes.iter().map(|note| wrap_after("- ", "  ", note)));
        lines.join("\n") + "\n"
    }

    fn behaviour(&self, width: usize) -> Vec<Section<'_>> {
        let is_fine = |c: &Comparison| c.verdict.answer() == Answer::No;
        let all_fine = self.comparisons.iter().all(is_fine);
        let largest_drop = |c: &Comparison| {
            let drops = c.steps.iter().map(|s| s.drop.value);
            drops.fold(f64::NEG_INFINITY, f64::max)
        };
        let mut sections = Vec::new();
        for verdict in Verdict::ALL {
            let rows = self.comparisons.iter().filter(|c| c.verdict == verdict);
            let mut rows: Vec<&Comparison> = rows.collect();
            if rows.is_empty() {
                continue;
            }
            rows.sort_by(|a, b| largest_drop(b).total_cmp(&largest_drop(a)));
            let advice = self.advice(&rows);
            let mut heading = heading(verdict.answer(), verdict.finding());
            if verdict.answer() == Answer::No && !all_fine {
                let names = rows.iter().map(|c| name(&c.agents, &c.harnesses));
                heading = fine(width, &names.collect::<Vec<_>>(), verdict.finding());
                rows.clear();
            }
            sections.push(Section {
                heading,
                about: About::Behaviour(rows),
                advice,
            });
        }
        sections
    }

    /// What to do about comparisons with the same verdict.
    fn advice(&self, rows: &[&Comparison]) -> Option<String> {
        let open = || rows.iter().filter(|row| !row.enough_with_held_back);
        let needed = open().filter_map(|row| row.tasks_needed).max();
        let Some(needed) = needed else {
            let advice = open().next().unwrap_or(&rows[0]).advice();
            return advice.map(String::from);
        };
        let what = self.counted_as(2);
        let kept = match self.tasks_held_back {
            0 => "",
            _ => ", of which a part is again kept for later tests",
        };
        Some(format!(
            "Collect more {what}. If the harness does not matter, about {needed} should settle \
             it{kept}."
        ))
    }

    /// What a task counts as in this report.
    fn counted_as(&self, how_many: usize) -> &'static str {
        match (self.tasks_in_groups, how_many) {
            (None, 1) => "task",
            (None, _) => "tasks",
            (Some(_), 1) => "group of related tasks",
            (Some(_), _) => "groups of related tasks",
        }
    }

    /// The same, above a column.
    fn column_of_tasks(&self) -> &'static str {
        match self.tasks_in_groups {
            Some(_) => "Groups",
            None => "Tasks",
        }
    }

    /// Where the differences between agents are lost, and what could be behind it.
    fn remarks(&self, rows: &[&Comparison]) -> Vec<String> {
        let name = |row: &Comparison| {
            let agents = row.agents.join(" vs ");
            match rows.iter().filter(|r| r.agents == row.agents).count() {
                1 => agents,
                _ => format!("{agents} in {}", row.harnesses.join(", ")),
            }
        };
        let mut remarks = Vec::new();
        let mut any_alike = false;
        for row in rows {
            let Some(mut text) = self.where_lost(row) else {
                continue;
            };
            for (h, harness) in row.harnesses.iter().enumerate() {
                let alike = |s: &AtCutoff| s.is_lost() && s.alike_only_in() == Some(h);
                if let Some(at) = self.steps_of(row, alike) {
                    text += &format!(" At {at}, their runs in {harness} are alike.");
                    any_alike = true;
                }
            }
            remarks.push(format!("{}: {text}", name(row)));
        }
        if any_alike {
            let why = "Runs are alike at first if a harness opens all of them in the same way.";
            remarks.push(why.to_owned());
        }
        let by_length = |row: &&&Comparison| row.steps.iter().any(AtCutoff::is_lost_by_length);
        let by_length = rows.iter().filter(by_length).map(|row| name(row));
        let by_length: Vec<String> = by_length.collect();
        if !by_length.is_empty() {
            remarks.push(format!(
                "The number of actions alone shows this for {}. A step limit in one harness can do \
                 that, or several actions in one step.",
                listed(&by_length)
            ));
        }
        remarks
    }

    /// "lost at 5 steps; not settled at 10 steps; holds at 20 and 40 steps.", if there is a
    /// difference that is lost at some of them only.
    fn where_lost(&self, row: &Comparison) -> Option<String> {
        let lost = row.steps.iter().filter(|s| s.is_lost()).count();
        if lost == 0 || lost == row.steps.len() {
            return None;
        }
        let states = [
            ("lost", Some(false)),
            ("not settled", None),
            ("holds", Some(true)),
        ];
        let said = states.into_iter().filter_map(|(what, state)| {
            let at = self.steps_of(row, |s| s.carries_over == state)?;
            Some(format!("{what} at {at}"))
        });
        Some(said.collect::<Vec<_>>().join("; ") + ".")
    }

    /// "5 and 10 steps", if there are any such steps.
    fn steps_of(&self, row: &Comparison, which: impl Fn(&AtCutoff) -> bool) -> Option<String> {
        let steps = row.steps.iter().filter(|s| which(s));
        let steps: Vec<String> = steps.map(|s| s.cutoff.to_string()).collect();
        (!steps.is_empty()).then(|| format!("{} {}", listed(&steps), self.unit))
    }

    fn score_gaps(&self, width: usize) -> Vec<Section<'_>> {
        let is_fine = |s: &ScoreComparison| s.verdict.answer() == Answer::No;
        let all_fine = self.scores.iter().all(is_fine);
        let mut sections = Vec::new();
        for verdict in ScoreVerdict::ALL {
            let rows = self.scores.iter().filter(|s| s.verdict == verdict);
            let mut rows: Vec<&ScoreComparison> = rows.collect();
            if rows.is_empty() {
                continue;
            }
            let change = |s: &ScoreComparison| s.change.value.abs();
            rows.sort_by(|a, b| change(b).total_cmp(&change(a)));
            let mut heading = heading(verdict.answer(), verdict.finding());
            if verdict.answer() == Answer::No && !all_fine {
                let names = rows.iter().map(|s| name(&s.agents, &s.harnesses));
                heading = fine(width, &names.collect::<Vec<_>>(), verdict.finding());
                rows.clear();
            }
            if sections.is_empty() {
                heading.insert_str(0, "And the differences between their scores?\n\n");
            }
            sections.push(Section {
                heading,
                about: About::Scores(rows),
                advice: None,
            });
        }
        sections
    }

    /// How often a classifier tells the agents apart, in the first `shown` rows.
    fn rates(&self, rows: &[&Comparison], shown: usize) -> Table {
        let last = |row: &Comparison| row.steps.len().saturating_sub(MOST_CUTOFFS);
        let mut table = Table::new().names("Agents").names("Harness");
        if rows[0].harnesses.len() > 1 {
            table = table.numbers(self.column_of_tasks());
        }
        if let Some(row) = rows.iter().find(|row| !row.steps.is_empty()) {
            table = table.words("");
            for step in &row.steps[last(row)..] {
                table = table.numbers(&format!("{} {}", step.cutoff, self.unit));
            }
        }
        for row in &rows[..shown] {
            let mut line = vec![row.agents.join(" vs "), place(row)];
            if row.harnesses.len() > 1 {
                line.push(row.tasks.to_string());
            }
            if !row.steps.is_empty() {
                let last = &row.steps[last(row)..];
                let rates =
                    |of: fn(&AtCutoff) -> &[Estimate; 2]| last.iter().map(move |s| percent(of(s)));
                line.push("within".into());
                line.extend(rates(|s| &s.within));
                table.row(line);
                line = vec![String::new(), String::new(), String::new(), "across".into()];
                line.extend(rates(|s| &s.across));
            }
            table.row(line);
        }
        table
    }

    /// The scores of the agents, and how much the gap between them changes.
    fn gaps(&self, rows: &[&ScoreComparison]) -> Table {
        let mut table = Table::new().names("Agents").names("Harness");
        for heading in [self.column_of_tasks(), "Scores", "Gap", "Change (95%)"] {
            table = table.numbers(heading);
        }
        for row in rows {
            let score = |h: usize| {
                let [a, b] = &row.means[h];
                format!("{:.3} vs {:.3}", a.value, b.value)
            };
            let gap = |h: usize| format!("{:+.3}", row.gaps[h].value);
            let change = &row.change;
            table.row([
                row.agents.join(" vs "),
                row.harnesses[0].clone(),
                row.tasks.to_string(),
                score(0),
                gap(0),
                format!("{:+.3}", change.value),
            ]);
            table.row([
                String::new(),
                row.harnesses[1].clone(),
                String::new(),
                score(1),
                gap(1),
                format!("[{:+.3}, {:+.3}]", change.low, change.high),
            ]);
        }
        table
    }

    /// What else a reader should know, one paragraph each.
    fn notes(&self, width: usize) -> Vec<String> {
        let is_counted = width == 0;
        let mut notes = Vec::new();
        let has_rates = self.comparisons.iter().any(|c| !c.steps.is_empty());
        if has_rates {
            let mut note = "Within and across: how often a classifier says correctly which of two \
                            runs of a task is whose, if it learned from other tasks in the same \
                            harness (within) or in the other (across). 50% is a coin toss, and less \
                            points the other way. It sees only the type, order and number of \
                            actions."
                .to_owned();
            if !is_counted {
                note += " Each number is the mean of both harnesses, and `--json` has both.";
            }
            notes.push(note);
        }
        if let Some(tasks) = self.tasks_in_groups {
            notes.push(format!(
                "The {tasks} tasks belong to {} of related tasks. Each group counts once.",
                count(self.tasks, "group")
            ));
        } else if has_rates || !self.scores.is_empty() {
            notes.push(
                "If some tasks are related, such as tasks from one repository, the answers are too \
                 sure. Name their groups then, with `{group}` in the layout of an import or with \
                 `group_by` in study.toml."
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
                "The harness alone: runs of one agent in two harnesses are told apart {range} of \
                 the time."
            ));
        }
        notes.extend(self.version_notes(is_counted));
        let (kept, what) = (self.tasks_held_back, self.counted_as(self.tasks_held_back));
        match kept {
            0 => {}
            1 => notes.push(format!(
                "1 more {what} is kept for later tests and was not looked at."
            )),
            _ => notes.push(format!(
                "{kept} more {what} are kept for later tests and were not looked at."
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
        notes.extend(self.runs_left_out(is_counted));
        notes
    }

    /// Which versions the agents ran in, if that could matter.
    fn version_notes(&self, is_counted: bool) -> Vec<String> {
        let list = |versions: &Vec<Option<String>>| {
            let names = versions.iter();
            let names = names.map(|v| v.as_deref().unwrap_or("not recorded"));
            names.collect::<Vec<_>>().join(" and ")
        };
        let (mut unequal, mut several, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
        for (harness, agents) in &self.versions {
            let mut used = agents.values();
            let Some(first) = used.next() else {
                continue;
            };
            if used.any(|other| other != first) {
                let of = |(agent, versions)| format!("{agent} {}", list(versions));
                let agents: Vec<String> = agents.iter().map(of).collect();
                unequal.push((harness, agents.join(", ")));
            } else if first.len() > 1 {
                several.push((harness, list(first)));
            } else if first[..] == [None] {
                unknown.push(harness);
            }
        }

        let of_all = |some: usize| format!("{some} of {} harnesses", self.versions.len());
        let said = |found: &[(&String, String)], what: fn(&str) -> String| match found.len() {
            0 => Vec::new(),
            some if is_counted => vec![what(&of_all(some)) + "."],
            _ => {
                let each = found.iter();
                let each = each.map(|(harness, which)| format!("{}: {which}.", what(harness)));
                each.collect()
            }
        };
        let mut notes = said(&unequal, |harness| {
            format!(
                "Not all agents ran in the same version of {harness}, which can also set them apart"
            )
        });
        notes.extend(said(&several, |harness| {
            format!("The runs in {harness} are not all from one version")
        }));
        if !unknown.is_empty() {
            let unknown = match is_counted {
                true => of_all(unknown.len()),
                false => list_some(&unknown, MOST_ROWS),
            };
            notes.push(format!("No version is recorded for {unknown}."));
        }
        notes
    }

    fn runs_left_out(&self, is_counted: bool) -> Option<String> {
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
            let which = match is_counted {
                true => String::new(),
                false => format!(": {}", list.join("; ")),
            };
            format!(
                "A run counts only if both agents have one like it in both harnesses, so some \
                 repeated or related runs were left out{which}."
            )
        })
    }
}

fn heading(answer: Answer, finding: &str) -> String {
    let answer = match answer {
        Answer::Yes => "YES",
        Answer::CannotTell => "CAN'T TELL",
        Answer::No => "NO",
    };
    wrap(&format!("{answer}. {finding}"))
}

/// What needs nothing done is only counted, if something else does.
fn fine(width: usize, comparisons: &[String], finding: &str) -> String {
    let which = with_examples_in(width, comparisons, "comparison");
    wrap(&format!("NO for {which}. {finding}"))
}

fn name(agents: &[String; 2], harnesses: &[String]) -> String {
    format!("{} in {}", agents.join(" vs "), listed(harnesses))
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

fn whole(rate: f64) -> i64 {
    (100.0 * rate).round() as i64
}

/// The mean over both harnesses.
fn percent(rates: &[Estimate; 2]) -> String {
    format!("{}%", whole((rates[0].value + rates[1].value) / 2.0))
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
            carries_over: None,
            length_alone: None,
        }
    }

    fn judged(steps: Vec<AtCutoff>, change: impl Fn(&mut Comparison)) -> Comparison {
        let names = |[a, b]: [&str; 2]| [a.to_string(), b.into()];
        let mut found = Comparison {
            agents: names(["A", "B"]),
            harnesses: names(["X", "Y"]).to_vec(),
            ran_in: [names(["X", "Y"]).to_vec(), names(["X", "Y"]).to_vec()],
            versions_apart: vec![0.0, 0.0],
            tasks: 100,
            runs: 400,
            runs_left_out: [0, 0],
            steps,
            verdict: Verdict::Unclear,
            tasks_needed: None,
            enough_with_held_back: false,
        };
        change(&mut found);
        found.judge();
        found.count_tasks_needed(100, 0);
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
    fn an_answer_is_clear_if_no_error_of_a_usual_size_could_change_it() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let is_clear = |step, tests| judged(vec![step], |_| ()).is_clear(tests);
        // With an interval half as wide again, the drop ends at 9.5 or at 11 points.
        assert!(is_clear(at(clear, (0.05, 0.03), false), 1));
        assert!(!is_clear(at(clear, (0.05, 0.04), false), 1));
        // Then 60 points are still 16 errors, but 15 points are only 1.7.
        assert!(is_clear(at(clear, (0.6, 0.05), true), 1000));
        assert!(!is_clear(at(clear, (0.15, 0.12), true), 1));
        // 3.3 errors are enough for a single test, but not for one of a thousand.
        assert!(is_clear(at(clear, (0.2, 0.08), true), 1));
        assert!(!is_clear(at(clear, (0.2, 0.08), true), 1000));
        // The advice on more tasks needs the best error there is.
        assert!(!is_clear(at(clear, (0.0, 0.9), false), 1));
        // The answer is a clear yes, but whether the second step holds is not clear.
        let lost = || at(clear, (0.6, 0.05), true);
        let both = |second| judged(vec![lost(), second], |_| ()).is_clear(1);
        assert!(both(at(clear, (0.05, 0.03), false)));
        assert!(!both(at(clear, (0.05, 0.04), false)));
    }

    #[test]
    fn what_was_run_decides_before_any_number_does() {
        let verdict = |harnesses: usize, tasks, versions_apart: &[f64]| {
            let steps = vec![at([(0.9, 0.05), (0.8, 0.05)], (0.0, 0.05), false)];
            let ran = |c: &mut Comparison| {
                c.harnesses.truncate(harnesses);
                c.tasks = tasks;
                c.versions_apart = versions_apart.to_vec();
            };
            judged(steps, ran).verdict
        };
        assert_eq!(verdict(2, MIN_TASKS, &[0.0, 0.0]), Verdict::Holds);
        assert_eq!(verdict(2, MIN_TASKS - 1, &[0.0, 0.0]), Verdict::TooFewTasks);
        assert_eq!(verdict(2, 100, &[1.0, 0.0]), Verdict::Holds);
        assert_eq!(verdict(2, 100, &[1.0, 1.0]), Verdict::VersionsDiffer);
        assert_eq!(verdict(1, 100, &[0.5]), Verdict::OneHarness);
        assert_eq!(verdict(1, 100, &[0.51]), Verdict::ConfoundedByVersion);
        assert_eq!(verdict(1, 100, &[1.0]), Verdict::ConfoundedByVersion);
        assert_eq!(verdict(0, 100, &[]), Verdict::Confounded);
        let absent = judged(vec![], |c| {
            c.harnesses.clear();
            c.ran_in[1].clear();
        });
        assert_eq!(absent.verdict, Verdict::NoRuns);
    }

    #[test]
    fn a_difference_holds_only_if_the_versions_cannot_explain_it() {
        // At the low end, a classifier is right 85% of the time in X and 75% in Y. Versions that
        // differ in 70% and 50% of the comparison could do that alone.
        let verdict = |versions_apart: [f64; 2]| {
            let steps = vec![at([(0.9, 0.05), (0.8, 0.05)], (0.0, 0.05), false)];
            judged(steps, |c| c.versions_apart = versions_apart.to_vec()).verdict
        };
        assert_eq!(verdict([0.71, 0.51]), Verdict::VersionsDiffer);
        assert_eq!(verdict([0.69, 1.0]), Verdict::Holds);
        assert_eq!(verdict([1.0, 0.49]), Verdict::Holds);
    }

    #[test]
    fn the_advice_on_more_tasks_follows_from_the_widest_interval() {
        // Half a width of 0.2 is an error of 0.1, and 100 x (2.8 x 0.1 / 0.1)^2 = 784.
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let steps = |half| vec![at(clear, (0.0, half), false), at(clear, (0.0, 0.05), false)];
        assert_eq!(judged(steps(0.2), |_| ()).tasks_needed, Some(790));
        // Settled, or with a drop so close to 10 points that more tasks may not help.
        assert_eq!(judged(steps(0.05), |_| ()).tasks_needed, None);
        let close = vec![at(clear, (0.09, 0.05), false)];
        assert_eq!(judged(close, |_| ()).tasks_needed, None);
        // 100 x (2.8 x 0.035 / 0.1)^2 = 96, which rounds up to the 100 tasks that are there.
        let enough = judged(vec![at(clear, (0.04, 0.07), false)], |_| ());
        assert_eq!((enough.verdict, enough.tasks), (Verdict::Unclear, 100));
        assert_eq!(enough.tasks_needed, None);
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
            tasks: 100,
            tasks_held_back: 0,
            tasks_in_groups: None,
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

- Within and across: how often a classifier says correctly which of two runs of a task is whose,
  if it learned from other tasks in the same harness (within) or in the other (across). 50% is a
  coin toss, and less points the other way. It sees only the type, order and number of actions.
  Each number is the mean of both harnesses, and `--json` has both.
- If some tasks are related, such as tasks from one repository, the answers are too sure. Name
  their groups then, with `{group}` in the layout of an import or with `group_by` in study.toml.
- The harness alone: runs of one agent in two harnesses are told apart 71% to 92% of the time.
- Not all agents ran in the same version of X, which can also set them apart: A 1.0, B 1.0 and
  not recorded.
- No version is recorded for Y.
- 1 more task is kept for later tests and was not looked at.
- 1 completed run has no usable record of actions and was left out.
";
        assert_eq!(full.to_string(), expected);
        let several = Report {
            tasks_held_back: 20,
            without_actions: 3,
            ..full
        };
        let text = several.to_string();
        assert!(
            text.contains("\n- 20 more tasks are kept for later tests and were not looked at.\n")
        );
        assert!(text.ends_with(
            "\n- 3 completed runs have no usable record of actions and were left out.\n"
        ));
    }

    /// The lines between the table and the notes, without line breaks.
    fn remarks(report: &Report) -> String {
        let text = report.to_string();
        let lines = text.lines().skip_while(|line| !line.contains("across"));
        let lines: Vec<&str> = lines.skip(1).take_while(|line| !line.is_empty()).collect();
        let words: Vec<&str> = lines.iter().flat_map(|l| l.split_whitespace()).collect();
        words.join(" ")
    }

    #[test]
    fn a_difference_that_is_lost_at_some_steps_only_is_said_with_the_steps() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let steps = |all: Vec<AtCutoff>| {
            let numbered = all.into_iter().zip([5, 10, 20, 40]);
            let steps = numbered.map(|(step, cutoff)| AtCutoff { cutoff, ..step });
            remarks(&report(vec![judged(steps.collect(), |_| ())]))
        };
        let lost = || at(clear, (0.3, 0.05), true);
        let holds = || at(clear, (0.0, 0.05), false);
        let open = || at(clear, (0.0, 0.2), false);
        let advice = "-> Compare them within one harness at a time, and say which.";
        assert_eq!(steps(vec![lost(), lost()]), advice);
        assert_eq!(
            steps(vec![lost(), lost(), open(), holds()]),
            format!(
                "A vs B: lost at 5 and 10 steps; not settled at 20 steps; holds at 40 steps. \
                 {advice}"
            )
        );
        // In Y, both agents open every run in the same way.
        let same_in_y = at([(0.9, 0.05), (0.5, 0.05)], (0.2, 0.05), true);
        // They may well be alike in X here, but nobody knows.
        let unknown_in_x = at([(0.55, 0.2), (0.9, 0.05)], (0.2, 0.05), true);
        assert_eq!(
            steps(vec![unknown_in_x, holds()]),
            format!("A vs B: lost at 5 steps; holds at 10 steps. {advice}")
        );
        assert_eq!(
            steps(vec![same_in_y, lost(), holds()]),
            format!(
                "A vs B: lost at 5 and 10 steps; holds at 20 steps. At 5 steps, their runs in Y \
                 are alike. Runs are alike at first if a harness opens all of them in the same \
                 way. {advice}"
            )
        );
    }

    #[test]
    fn remarks_name_the_harnesses_if_two_agents_met_in_several_pairs_of_them() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let found = |harness: &str| {
            let steps = vec![
                at(clear, (0.3, 0.05), true),
                AtCutoff {
                    cutoff: 10,
                    ..at(clear, (0.0, 0.05), false)
                },
            ];
            judged(steps, |c| c.harnesses = vec!["X".into(), harness.into()])
        };
        let said = remarks(&report(vec![found("Y"), found("Z")]));
        for harness in ["Y", "Z"] {
            let remark = format!("A vs B in X, {harness}: lost at 5 steps; holds at 10 steps.");
            assert!(said.contains(&remark), "{said}");
        }
    }

    #[test]
    fn a_difference_that_the_number_of_actions_loses_is_said() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let with_length = |drop: (f64, f64), step: AtCutoff| {
            let alone = at(clear, drop, false);
            let length_alone = Some(LengthAlone {
                within: alone.within,
                across: alone.across,
                drop: alone.drop,
            });
            let step = AtCutoff {
                length_alone,
                ..step
            };
            remarks(&report(vec![judged(vec![step], |_| ())]))
        };
        let lost = || at(clear, (0.3, 0.05), true);
        let said =
            "The number of actions alone shows this for A vs B. A step limit in one harness \
                    can do that, or several actions in one step. ->";
        assert!(with_length((0.1, 0.05), lost()).starts_with(said));
        assert!(with_length((0.09, 0.05), lost()).starts_with("->"));
        assert!(with_length((0.1, 0.11), lost()).starts_with("->"));
        assert!(with_length((0.3, 0.05), at(clear, (0.0, 0.2), false)).starts_with("->"));
    }

    #[test]
    fn groups_of_related_tasks_are_called_groups() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let found = judged(vec![at(clear, (0.0, 0.2), false)], |_| ());
        let text = Report {
            tasks_in_groups: Some(500),
            tasks_held_back: 7,
            ..report(vec![found])
        }
        .to_string();
        assert!(
            text.contains("  Agents  Harness  Groups          5 steps\n"),
            "{text}"
        );
        assert!(text.contains(
            "  -> Collect more groups of related tasks. If the harness does not matter, about 790"
        ));
        assert!(text.contains(
            "\n- The 500 tasks belong to 100 groups of related tasks. Each group counts once.\n"
        ));
        assert!(!text.contains("unrelated"), "{text}");
        assert!(text.contains("\n- 7 more groups of related tasks are kept for later tests and"));
        let one = Report {
            tasks: 1,
            tasks_in_groups: Some(8),
            ..report(Vec::new())
        };
        assert!(one
            .to_string()
            .contains("- The 8 tasks belong to 1 group of related tasks."));
    }

    #[test]
    fn the_advice_after_a_plan_counts_the_tasks_that_it_keeps() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let advice = |half, tasks, held_back| {
            let mut found = judged(vec![at(clear, (0.05, half), false)], |c| c.tasks = tasks);
            (found.tasks_needed, found.enough_with_held_back) = (None, false);
            found.count_tasks_needed(100, held_back);
            let json = serde_json::to_value(&found).unwrap();
            let report = Report {
                tasks_held_back: held_back,
                ..report(vec![found.clone()])
            };
            let said = remarks(&report);
            assert_eq!(json["enough_with_held_back"], found.enough_with_held_back);
            (found.tasks_needed, said)
        };
        // Half a width of 0.2 needs 784 tasks. If a plan keeps 1 of 3, that is 1,176 in the study.
        let (needed, said) = advice(0.2, 100, 50);
        assert_eq!(needed, Some(1180));
        assert_eq!(
            said,
            "-> Collect more tasks. If the harness does not matter, about 1180 should settle it, of \
             which a part is again kept for later tests."
        );
        // Half a width of 0.08 needs 125.4 tasks, and there are 126 in all, but not 125.
        let enough =
            "-> The tasks that are kept for later tests would be enough. To use them, make \
                      the study again and check it before `halbrand plan`.";
        assert_eq!(advice(0.08, 100, 26), (Some(160), enough.to_owned()));
        assert!(advice(0.08, 100, 25)
            .1
            .starts_with("-> Collect more tasks. If the harness does not matter, about 160"));
        // Enough tasks for this are no reason to talk about a plan that nobody made.
        let few = "-> Collect more tasks.";
        assert_eq!(advice(0.05, 100, 0), (None, few.to_owned()));
        // Too few tasks were looked at, but 9 of 10 seen and 2 of 20 kept make 10.
        assert_eq!(advice(0.0, 9, 12), (None, enough.to_owned()));
        let more = "-> Run both agents on more of the same tasks in both harnesses.";
        assert_eq!(advice(0.0, 9, 11), (None, more.to_owned()));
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

    /// A comparison of `agent` with B in which the harness makes this much of a difference.
    fn unclear(agent: &str, drop: f64) -> Comparison {
        let steps = vec![at([(0.9, 0.05), (0.8, 0.05)], (drop, 0.2), false)];
        let found = judged(steps, |c| {
            c.agents[0] = agent.into();
            c.tasks = 20;
        });
        assert_eq!(found.verdict, Verdict::Unclear);
        found
    }

    #[test]
    fn the_most_telling_comparisons_come_first_and_the_fine_ones_are_counted() {
        let fine = at([(0.9, 0.05), (0.8, 0.05)], (0.0, 0.05), false);
        let fine = |agent: &str| judged(vec![fine.clone()], |c| c.agents[0] = agent.into());
        let mut small = score(ScoreVerdict::Unclear);
        small.agents[0] = "small".into();
        small.change.value = -0.1;
        let mut large = score(ScoreVerdict::Unclear);
        large.agents[0] = "large".into();
        large.change.value = -0.4;
        let report = Report {
            scores: vec![score(ScoreVerdict::Holds), small, large],
            tasks_held_back: 10,
            ..report(vec![
                fine("C"),
                unclear("D", 0.02),
                unclear("E", 0.05),
                fine("F"),
            ])
        };
        let expected = "\
Could the harness explain the differences between these agents?

CAN'T TELL. The harness may matter, but these tasks do not settle it.
  Agents  Harness  Tasks          5 steps
  E vs B  X, Y        20  within      85%
                          across      80%
  D vs B  X, Y        20  within      85%
                          across      83%
  -> Collect more tasks. If the harness does not matter, about 160 should settle it, of which a
     part is again kept for later tests.

NO for 2 comparisons (C vs B in X and Y, F vs B in X and Y). What sets these agents apart holds
in both harnesses.

And the differences between their scores?

CAN'T TELL. The gap between their scores may change, but these tasks do not settle it.
  Agents      Harness  Tasks          Scores     Gap      Change (95%)
  large vs B  X          100  0.750 vs 0.500  +0.250            -0.400
              Y               0.500 vs 0.625  -0.125  [+0.250, +0.500]
  small vs B  X          100  0.750 vs 0.500  +0.250            -0.100
              Y               0.500 vs 0.625  -0.125  [+0.250, +0.500]

NO for 1 comparison (A vs B in X and Y). The gap between their scores is about the same in both
harnesses.
";
        let text = report.to_string();
        assert!(text.starts_with(expected), "{text}");
    }

    #[test]
    fn a_long_table_gives_up_rows_until_the_report_fits_on_the_screen() {
        let absent = judged(vec![], |c| c.ran_in[1].clear());
        let mut comparisons = vec![absent; 3];
        comparisons.extend((0..108).map(|i| unclear(&format!("agent-{i}"), 0.05)));
        let report = Report {
            scores: vec![score(ScoreVerdict::Unclear); 6],
            ..report(comparisons)
        };
        let text = report.to_string();
        assert_eq!(text.lines().count(), SCREEN, "{text}");
        // All three rows of the short table are there, and as many as fit of the others.
        assert_eq!(
            text.matches("  A vs B  X, Y       100").count(),
            3,
            "{text}"
        );
        let more = text.lines().filter(|l| l.contains("listed with --json"));
        let more: Vec<&str> = more.collect();
        let expected = [
            "  ... and 104 more, listed with --json",
            "  ... and 3 more, listed with --json",
        ];
        assert_eq!(more, expected);
    }

    /// Every answer that agents can get who ran in all harnesses, five times and with long names.
    fn about_long_names() -> Report {
        let agent = |n: usize| format!("agent-{n}-with-a-long-model-name-{n}");
        let harness = |n: usize| format!("harness-{n}-of-the-evaluation-team");
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let steps = [
            at(clear, (0.3, 0.1), true),
            at(clear, (0.0, 0.2), false),
            at([(0.51, 0.05), (0.49, 0.05)], (0.0, 0.05), false),
            at(clear, (0.0, 0.05), false),
        ];
        let comparisons = steps.iter().flat_map(|step| {
            (0..5).map(|n| {
                judged(vec![step.clone()], |c| {
                    c.agents = [agent(n), agent(n + 1)];
                    c.harnesses = vec![harness(n), harness(n + 1)];
                    c.ran_in = [c.harnesses.clone(), c.harnesses.clone()];
                })
            })
        });
        let scores = ScoreVerdict::ALL.into_iter().flat_map(|verdict| {
            (0..5).map(move |n| ScoreComparison {
                agents: [agent(n), agent(n + 1)],
                harnesses: [harness(n), harness(n + 1)],
                ..score(verdict)
            })
        });
        let versions = |n: usize| {
            let version = |a: usize| vec![(n == 0).then(|| format!("1.{a}"))];
            (0..8).map(|a| (agent(a), version(a))).collect()
        };
        Report {
            scores: scores.collect(),
            harness_effects: vec![effect("A", 0.7)],
            versions: (0..6).map(|n| (harness(n), versions(n))).collect(),
            ..report(comparisons.collect())
        }
    }

    #[test]
    fn long_names_leave_room_for_every_answer() {
        let report = about_long_names();
        let text = report.to_string();
        assert!(
            text.contains("No version is recorded for 5 of 6 harnesses."),
            "{text}"
        );
        // The command line says something after it, which takes two lines. Nothing fits on one.
        for most in [SCREEN, SCREEN - 2, 1] {
            let text = report.in_lines(most);
            assert!(text.lines().count() <= most.max(SCREEN - 2), "{text}");
            assert!(text.lines().all(|l| l.chars().count() <= 100), "{text}");
            for verdict in ScoreVerdict::ALL {
                assert!(text.contains(verdict.finding()), "{text}");
            }
            // The most serious answer keeps an example with its numbers.
            let row = "  agent-0-with-a-long-model-name-0 vs agent-1-with-a-long-model-name-1\n  \
                       harness-0-of-the-evaluation-team, harness-1-of-the-evaluation-team\n      \
                       100  within      85%\n";
            assert!(text.contains(row), "{text}");
            assert!(
                text.contains("\n  5 comparisons, listed with --json\n"),
                "{text}"
            );
        }
    }

    #[test]
    fn harnesses_without_a_version_share_one_line() {
        let unknown = BTreeMap::from([("A".to_owned(), vec![None])]);
        let harnesses = ["X", "Y", "Z"].map(|harness| (harness.to_owned(), unknown.clone()));
        let report = Report {
            versions: BTreeMap::from(harnesses),
            ..report(vec![])
        };
        let text = report.to_string();
        assert!(
            text.ends_with("\n\n- No version is recorded for X, Y and Z.\n"),
            "{text}"
        );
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
