//! What a check found, as data and on one screen.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use halbrand_anor::text::{
    count, list_some, listed, with_examples_in, wrap, wrap_after, Table, SCREEN, WIDTH,
};
use serde::ser::{SerializeStruct, Serializer};
use serde::{Deserialize, Serialize};

use crate::check::{MIN_TASKS, MIN_TASKS_FOR_NO, NOTABLE};
use crate::estimate::{Estimate, ALPHA};

/// Could the harness explain the difference?
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// The harness could explain the differences.
    Yes,
    /// These runs do not settle it.
    CannotTell,
    /// It could not.
    No,
}

/// From the most to the least serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The agents have no completed runs in the same harness. The answer is yes.
    Confounded,
    /// They share one harness, but ran most tasks in different versions of it. The answer is yes.
    ConfoundedByVersion,
    /// What sets them apart in one harness does not fully carry over to the other. The answer is
    /// yes.
    DependsOnHarness,
    /// One of them has no completed run with recorded actions.
    NoRuns,
    /// They share only one harness.
    OneHarness,
    /// Both ran fewer than [`MIN_TASKS`] of the same independent tasks in both harnesses.
    TooFewTasks,
    /// What sets them apart holds in both harnesses, but different versions of these could also
    /// explain it.
    VersionsDiffer,
    /// A harness ran in several versions, each with too few tasks to look at on its own.
    MixedVersions,
    /// Up to the last cutoff, the harness does not seem to matter. But many runs go on after it,
    /// and their lengths speak against a no.
    RunsGoOn,
    /// The harness may matter, but these tasks do not settle it.
    Unclear,
    /// The agents act too much alike to tell apart. The answer is no.
    NoDifference,
    /// What sets them apart holds in both harnesses. The answer is no.
    Holds,
}

impl Verdict {
    const ALL: [Self; 12] = [
        Self::Confounded,
        Self::ConfoundedByVersion,
        Self::DependsOnHarness,
        Self::NoRuns,
        Self::OneHarness,
        Self::TooFewTasks,
        Self::VersionsDiffer,
        Self::MixedVersions,
        Self::RunsGoOn,
        Self::Unclear,
        Self::NoDifference,
        Self::Holds,
    ];

    /// The answer that the verdict stands for.
    pub fn answer(self) -> Answer {
        match self {
            Self::Confounded | Self::ConfoundedByVersion | Self::DependsOnHarness => Answer::Yes,
            Self::NoDifference | Self::Holds => Answer::No,
            _ => Answer::CannotTell,
        }
    }

    /// The verdict as a sentence. `seen` says how much of each run was looked at, such as "40
    /// steps".
    pub fn finding(self, seen: &str) -> String {
        let finding = match self {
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
                "What sets these agents apart holds in both harnesses, but the versions of the \
                 harnesses could also explain it."
            }
            Self::MixedVersions => {
                "These tasks ran in several versions of a harness, each with too few of them to \
                 look at on its own. If only some versions matter, these numbers may not show it."
            }
            Self::RunsGoOn => {
                "In their first {seen}, the harness does not seem to matter. But many runs go on \
                 after that, and their lengths tell these agents apart in at least one harness."
            }
            Self::Unclear => "The harness may matter, but these tasks do not settle it.",
            Self::NoDifference => {
                "In their first {seen}, these agents act too much alike to tell apart."
            },
            Self::Holds => "What sets them apart in their first {seen} holds in both harnesses.",
        };
        finding.replace("{seen}", seen)
    }

    /// What to do about it, or none if the answer is no.
    pub fn advice(self) -> Option<&'static str> {
        Some(match self {
            Self::Confounded => "Run them in the same harness before comparing them.",
            Self::ConfoundedByVersion => "Run them in the same version before comparing them.",
            Self::DependsOnHarness => "Compare them within one harness at a time, and say which.",
            Self::NoRuns => "Find out why. `halbrand import` lists the traces it could not read.",
            Self::OneHarness => {
                "Say which harness the comparison is about, or run both agents in a second one."
            }
            Self::TooFewTasks => {
                "Run both agents on more independent tasks in both harnesses. A check takes at \
                 least 10, and a NO at least 30."
            }
            Self::VersionsDiffer => {
                "Run them in the same version of at least one harness, and record it."
            }
            Self::MixedVersions => "Run both agents on all tasks in one version of each harness.",
            Self::RunsGoOn => "Look at more of each run, with a later cutoff in study.toml.",
            Self::Unclear => "Collect more independent tasks.",
            Self::NoDifference | Self::Holds => return None,
        })
    }
}

/// What a classifier finds out if it only sees how many actions each run had done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LengthAlone {
    /// For each harness, how often it is right after learning from other tasks in the same harness.
    pub within: [Estimate; 2],
    /// For each harness, how often it is right after learning in the other one.
    pub across: [Estimate; 2],
    /// How much lower `across` is than `within`, on average.
    pub drop: Estimate,
}

/// The whole runs of two agents, of which many go on after the last cutoff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WholeRuns {
    /// The mean number of actions of a run, by harness and then by agent.
    pub mean_actions: [[f64; 2]; 2],
    /// Nine of ten runs have at most this many actions.
    pub nine_in_ten: u64,
    /// What a classifier finds out from the number of actions of the whole runs.
    pub length_alone: LengthAlone,
}

impl WholeRuns {
    /// The same numbers if all errors were this many times as large.
    fn with_errors(&self, times: f64) -> Self {
        let mut found = self.clone();
        found.length_alone.drop = self.length_alone.drop.with_error(times);
        found
    }

    /// Whether the lengths of the whole runs agree with a no. They may hardly tell the agents apart,
    /// or do it in both harnesses in the same way.
    ///
    /// Intervals for the first of these would cost half of the right answers with 100 tasks.
    fn agree_with(&self, verdict: Verdict) -> bool {
        let LengthAlone { within, drop, .. } = &self.length_alone;
        within.iter().all(|w| w.value < 0.5 + NOTABLE) && drop.value < NOTABLE
            || verdict == Verdict::Holds && drop.high < NOTABLE
    }
}

/// Two agents in two harnesses, after a certain number of steps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtCutoff {
    /// How much of each run was seen, in the unit of the report.
    pub cutoff: i64,
    /// The views that all of these runs have.
    pub views: Vec<String>,
    /// How often a classifier says correctly which run is whose, for each harness it is tested in.
    /// It learned from other tasks in the same harness, or in the other one.
    pub within: [Estimate; 2],
    /// The same after learning in the other harness.
    pub across: [Estimate; 2],
    /// Only used to reach the verdict. It is not written down, so a report that was read has none.
    #[serde(skip)]
    pub within_mean: Option<Estimate>,
    /// How much lower `across` is than `within`, on average.
    pub drop: Estimate,
    /// The chance of such a drop if there were none.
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
    /// The two agents.
    pub agents: [String; 2],
    /// The harnesses that both agents used, two at a time.
    pub harnesses: Vec<String>,
    /// All harnesses of each agent.
    pub ran_in: [Vec<String>; 2],
    /// For each harness, how much of the comparison is between runs in different versions of it, from
    /// 0 to 1. None if that is not known.
    pub versions_apart: Vec<Option<f64>>,
    /// Only used to reach the verdict: whether too many of the tasks ran in versions that are too
    /// small to look at one by one.
    #[serde(skip)]
    pub mixes_versions: bool,
    /// Groups of related tasks that both agents ran in both harnesses.
    pub tasks: usize,
    /// Runs that were compared.
    pub runs: usize,
    /// More runs of each agent on these or related tasks, which nothing could be compared with.
    /// Only written down if there are any.
    #[serde(default)]
    pub runs_left_out: [usize; 2],
    /// The numbers behind the verdict, one entry for each cutoff. Empty if nothing could be
    /// compared.
    pub steps: Vec<AtCutoff>,
    /// Whether enough of the runs say how long they are to know what follows after the last cutoff.
    #[serde(default = "crate::runs::yes")]
    pub lengths_known: bool,
    /// None if one of the two runs goes on after the last cutoff in at most a tenth of the comparisons
    /// of two runs, or if `lengths_known` is false.
    pub whole_runs: Option<WholeRuns>,
    /// Could the harness explain the difference between them?
    pub verdict: Verdict,
    /// About how many tasks both agents have to run to settle an answer that is unclear, if the
    /// harness does not matter. This counts the ones that a plan would keep for later tests, and the
    /// ones that an agent does not finish. The study may already have that many, if one of the agents
    /// did not run them all.
    pub tasks_needed: Option<usize>,
    /// Whether the tasks that are kept for later tests should settle an unclear answer, or would be
    /// enough to check at all where there are too few.
    pub enough_with_held_back: bool,
}

/// 50 resamples give an error that is rarely this many times too large or too small.
const ERROR_IS_OFF_BY: f64 = 1.5;
/// How many errors away from zero a number has to be to show up in four studies of five.
const POWER: f64 = 2.8;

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

    /// The same numbers of so many tasks if all errors were this many times as large, and `limit`
    /// were the limit for a real drop.
    fn with_errors(&self, times: f64, tasks: usize, limit: f64) -> Self {
        let drop = self.drop.with_error(times);
        Self {
            within: self.within.map(|e| e.with_error(times)),
            within_mean: self.within_mean.map(|e| e.with_error(times)),
            real: drop.p_above(0.0, tasks) <= limit,
            drop,
            ..self.clone()
        }
    }
}

impl Comparison {
    /// Whether the errors are known well enough for a yes or a no. More resamples could change them
    /// a little, and what the other tests of the report find moves the limit for a real drop.
    pub(crate) fn is_clear(&self, tests: usize) -> bool {
        let findings = |found: Self| {
            let steps = found.steps.iter().map(|s| s.carries_over);
            (found.verdict, steps.collect::<Vec<_>>())
        };
        // Every rule for a yes or a no is easier to meet with smaller errors, so what holds at both
        // ends holds between them.
        let at_best = findings(self.with_errors(1.0 / ERROR_IS_OFF_BY, 1));
        let at_worst = findings(self.with_errors(ERROR_IS_OFF_BY, tests));
        // How many tasks an open answer needs follows from the errors, so those have to be good.
        at_best == at_worst && at_best.0 != Verdict::Unclear
    }

    /// What would follow if all errors were this many times as large, in a report where no more than
    /// so many tests find something.
    fn with_errors(&self, times: f64, tests: usize) -> Self {
        let limit = ALPHA / tests.max(1) as f64;
        let steps = self.steps.iter();
        let mut other = Self {
            steps: steps
                .map(|s| s.with_errors(times, self.tasks, limit))
                .collect(),
            whole_runs: self.whole_runs.as_ref().map(|w| w.with_errors(times)),
            ..self.clone()
        };
        other.judge();
        other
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
            match self.versions_apart[0].is_some_and(|apart| apart > 0.5) {
                true => Verdict::ConfoundedByVersion,
                false => Verdict::OneHarness,
            }
        } else if self.tasks < MIN_TASKS {
            Verdict::TooFewTasks
        } else if steps.iter().any(|s| carries_over(s, false)) {
            Verdict::DependsOnHarness
        } else if self.mixes_versions {
            Verdict::MixedVersions
        } else if self.tasks < MIN_TASKS_FOR_NO {
            Verdict::Unclear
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
        let whole_runs = self.whole_runs.as_ref();
        if self.verdict.answer() == Answer::No
            && whole_runs.is_some_and(|w| !w.agree_with(self.verdict))
        {
            self.verdict = Verdict::RunsGoOn;
        }
    }

    /// If only the version set the agents apart, runs in the same version would be a coin toss. So
    /// a classifier that is right more often than that has seen something else. This allows for
    /// chance in every number that is looked at. Where the versions are not known, they could be
    /// apart as well if they are in the other harness.
    fn is_more_than_versions(&self, harness: usize) -> bool {
        let any_apart = self
            .versions_apart
            .iter()
            .flatten()
            .any(|apart| *apart > 0.0);
        let unknown = if any_apart { 1.0 } else { 0.0 };
        let apart = self.versions_apart[harness].unwrap_or(unknown);
        let limit = ALPHA / (self.versions_apart.len() * self.steps.len()) as f64;
        let by_versions = 0.5 + apart / 2.0;
        let is_more = |s: &AtCutoff| s.within[harness].p_above(by_versions, self.tasks) <= limit;
        apart == 0.0 || self.steps.iter().any(is_more)
    }

    /// What is known about the versions in each harness.
    fn versions(&self) -> impl Iterator<Item = String> + '_ {
        let harnesses = self.harnesses.iter().zip(&self.versions_apart);
        harnesses.map(|(harness, apart)| match apart {
            Some(apart) => format!(
                "In {harness}, {}% of the comparison is between different versions",
                whole(*apart)
            ),
            None => format!("In {harness}, not both agents say their version"),
        })
    }

    /// Says how many tasks both agents have to run. So far they have both `tried` some of those that
    /// the check could see, and a plan keeps `held_back` more. New tasks are taken to be like them, so
    /// just as many are of use here.
    pub(crate) fn count_tasks_needed(
        &mut self,
        tried: usize,
        seen: usize,
        held_back: usize,
        tests: usize,
    ) {
        let study = seen + held_back;
        // Errors shrink with the root of the number of tasks.
        let with_all = (seen as f64 / study as f64).sqrt();
        let widest = self.steps.iter().map(|s| s.drop.error).fold(0.0, f64::max);
        // With errors of this size, a study shows four times in five that a drop is below 10 points
        // if there is none.
        let too_wide = |error: f64| POWER * error / NOTABLE;
        let enough = match self.verdict {
            Verdict::TooFewTasks => self.tasks * study >= MIN_TASKS * seen,
            Verdict::Unclear => {
                let with_all_tasks = Self {
                    tasks: self.tasks * study / seen,
                    ..self.clone()
                };
                let settled = with_all_tasks.with_errors(with_all, tests);
                let settled = settled.verdict.answer();
                settled != Answer::CannotTell && too_wide(widest * with_all) <= 1.0
            }
            _ => return,
        };
        self.enough_with_held_back = held_back > 0 && enough;
        if self.verdict == Verdict::Unclear {
            let so_far = (tried * study) as f64 / seen as f64;
            let needed = (so_far * too_wide(widest).powi(2) / 10.0).ceil() * 10.0;
            self.tasks_needed = (needed > so_far).then_some(needed as usize);
        }
    }

    /// What was found, where `unit` is what the cutoffs count.
    pub fn finding(&self, unit: &str) -> String {
        self.verdict.finding(&seen_of_all(&[self], unit))
    }

    /// What to do about the finding, where `unit` is what the cutoffs count.
    pub fn advice(&self, unit: &str) -> Option<String> {
        let advice = match (self.verdict, self.enough_with_held_back) {
            (Verdict::TooFewTasks, true) => Some(
                "Run both agents on more independent tasks in both harnesses. With the ones that \
                 are kept for later tests, there would be enough to check, but a NO takes at \
                 least 30.",
            ),
            (_, true) => Some(
                "The tasks that are kept for later tests should be enough. To use them, make the \
                 study again and check it before `halbrand plan`.",
            ),
            (verdict, false) => verdict.advice(),
        }?;
        Some(match self.later_cutoff().filter(|_| unit == "steps") {
            Some(later) => {
                let cutoffs = self.steps.iter().map(|s| s.cutoff).chain([later]);
                let cutoffs: Vec<String> = cutoffs.map(|c| c.to_string()).collect();
                format!(
                    "{advice} Write `cutoffs_steps = [{}]` there, or read the traces with \
                     `--cutoffs {}`.",
                    cutoffs.join(", "),
                    cutoffs.join(",")
                )
            }
            None => advice.to_owned(),
        })
    }

    /// Where nearly all runs have ended, if that would help to settle the answer.
    fn later_cutoff(&self) -> Option<i64> {
        let whole = self.whole_runs.as_ref();
        let whole = whole.filter(|_| self.verdict == Verdict::RunsGoOn)?;
        let nearly_all = i64::try_from(whole.nine_in_ten).ok()?;
        // A step can hold several actions or none, so the number of actions is only a hint.
        Some((nearly_all.max(2 * self.steps.last()?.cutoff) + 9) / 10 * 10)
    }
}

/// As much of a run as all of these comparisons looked at, such as "40 steps".
fn seen_of_all(rows: &[&Comparison], unit: &str) -> String {
    let last = rows.iter().filter_map(|row| row.steps.last());
    let least = last.map(|s| s.cutoff).min();
    format!("{} {unit}", least.unwrap_or_default())
}

/// A comparison and what its cutoffs count, which its finding names.
struct InUnit<'a>(&'a Comparison, &'a str);

impl Serialize for InUnit<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let Self(found, unit) = self;
        let some_left_out = found.runs_left_out != [0, 0];
        let fields = 15 + usize::from(some_left_out);
        let mut out = serializer.serialize_struct("Comparison", fields)?;
        out.serialize_field("agents", &found.agents)?;
        out.serialize_field("harnesses", &found.harnesses)?;
        out.serialize_field("ran_in", &found.ran_in)?;
        out.serialize_field("versions_apart", &found.versions_apart)?;
        out.serialize_field("answer", &found.verdict.answer())?;
        out.serialize_field("verdict", &found.verdict)?;
        out.serialize_field("finding", &found.finding(unit))?;
        out.serialize_field("advice", &found.advice(unit))?;
        out.serialize_field("tasks", &found.tasks)?;
        out.serialize_field("tasks_needed", &found.tasks_needed)?;
        out.serialize_field("enough_with_held_back", &found.enough_with_held_back)?;
        out.serialize_field("runs", &found.runs)?;
        if some_left_out {
            out.serialize_field("runs_left_out", &found.runs_left_out)?;
        }
        out.serialize_field("steps", &found.steps)?;
        out.serialize_field("lengths_known", &found.lengths_known)?;
        out.serialize_field("whole_runs", &found.whole_runs)?;
        out.end()
    }
}

/// How often one agent's runs of the same task in two harnesses can be told apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HarnessEffect {
    /// The agent.
    pub agent: String,
    /// The two harnesses.
    pub harnesses: [String; 2],
    /// Tasks that it ran in both.
    pub tasks: usize,
    /// How much of each run was seen, in the unit of the report.
    pub cutoffs: Vec<i64>,
    /// For each cutoff, how often a classifier says correctly which run is from which harness.
    pub told_apart: Vec<Estimate>,
}

/// Does the gap between the scores of two agents depend on the harness?
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreVerdict {
    /// The gap changes with the harness. The answer is yes.
    ChangesWithHarness,
    /// These tasks do not settle it.
    Unclear,
    /// The scores of an agent in a harness are so small beside the others that they could have
    /// another unit.
    UnitsDiffer,
    /// The gap is about the same only as long as runs without a score are left out.
    MissingScores,
    /// The gap is about the same in both harnesses. The answer is no.
    Holds,
}

impl ScoreVerdict {
    const ALL: [Self; 5] = [
        Self::ChangesWithHarness,
        Self::Unclear,
        Self::UnitsDiffer,
        Self::MissingScores,
        Self::Holds,
    ];

    /// The answer that the verdict stands for.
    pub fn answer(self) -> Answer {
        match self {
            Self::ChangesWithHarness => Answer::Yes,
            Self::Unclear | Self::UnitsDiffer | Self::MissingScores => Answer::CannotTell,
            Self::Holds => Answer::No,
        }
    }

    /// The verdict as a sentence.
    pub fn finding(self) -> &'static str {
        match self {
            Self::ChangesWithHarness => {
                "The gap between the scores of these agents changes with the harness."
            }
            Self::Unclear => {
                "The gap between their scores may change, but these tasks do not settle it."
            }
            Self::UnitsDiffer => {
                "Some of these scores are so much smaller than the others that they may not have \
                 the same unit."
            }
            Self::MissingScores => {
                "The gap between their scores may be the same only because runs without a score are \
                 left out."
            }
            Self::Holds => "The gap between their scores is about the same in both harnesses.",
        }
    }
}

/// The scores of two agents on the same tasks in two harnesses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreComparison {
    /// The two agents.
    pub agents: [String; 2],
    /// The two harnesses.
    pub harnesses: [String; 2],
    /// Tasks that both agents ran in both harnesses with a score.
    pub tasks: usize,
    /// The mean score, by harness and then by agent.
    pub means: [[Estimate; 2]; 2],
    /// The first agent's score minus the second's, by harness.
    pub gaps: [Estimate; 2],
    /// The first gap minus the second.
    pub change: Estimate,
    /// The lowest and the highest that the change could be if every run that failed, has no score or
    /// is missing had the lowest or the highest score of these agents in these harnesses.
    pub change_with_lost_runs: [Estimate; 2],
    /// How far the scores of these agents in these harnesses are apart. A few that lie far from the
    /// others do not count.
    pub range: f64,
    /// How large the scores are, by harness and then by agent: nine of ten of those that are not 0
    /// are at most this far from it. 0 if there are none.
    pub sizes: [[f64; 2]; 2],
    /// The chance of such a change if there were none.
    pub p: f64,
    /// Does the gap depend on the harness?
    pub verdict: ScoreVerdict,
}

impl ScoreComparison {
    /// `real` says whether chance does not explain the change. If this mixes small versions of a
    /// harness, one of them may change the gap.
    pub(crate) fn judge(&mut self, real: bool, mixes_versions: bool) {
        self.verdict = if real {
            ScoreVerdict::ChangesWithHarness
        } else if self.much_smaller().next().is_some() {
            ScoreVerdict::UnitsDiffer
        } else if !self.is_small(self.change) || self.tasks < MIN_TASKS_FOR_NO || mixes_versions {
            ScoreVerdict::Unclear
        } else if !self.change_with_lost_runs.iter().all(|c| self.is_small(*c)) {
            ScoreVerdict::MissingScores
        } else {
            ScoreVerdict::Holds
        };
    }

    /// Whether a change is surely less than a tenth of the range of the scores.
    fn is_small(&self, change: Estimate) -> bool {
        let limit = NOTABLE * self.range;
        -limit < change.low && change.high < limit
    }

    /// Each agent and harness with scores that are nearly all less than a tenth of the range. That is
    /// how scores in another unit look, and even if they doubled, the change would count as small.
    fn much_smaller(&self) -> impl Iterator<Item = [&str; 2]> {
        let cells = [[0, 0], [0, 1], [1, 0], [1, 1]].into_iter();
        let is_small = |[h, a]: &[usize; 2]| {
            let size = self.sizes[*h][*a];
            size > 0.0 && size <= NOTABLE * self.range
        };
        let small = cells.filter(is_small);
        small.map(|[h, a]| [&*self.agents[a], &*self.harnesses[h]])
    }
}

/// Two agents in two harnesses, or in two versions of one, whose scores were not compared, although
/// some of these runs have one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TooFewScores {
    /// The two agents.
    pub agents: [String; 2],
    /// The two harnesses, or the harness with each of the two versions.
    pub harnesses: [String; 2],
    /// Tasks on which both agents have a score in both harnesses.
    pub tasks: usize,
}

/// Runs of an agent in a harness that say less than its others, or nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LostRuns {
    /// The agent.
    pub agent: String,
    /// The harness that it ran in.
    pub harness: String,
    /// All recorded runs of the agent in the harness, with the failed ones.
    pub runs: usize,
    /// How many of them failed or are incomplete, so that their actions do not count.
    pub failed: usize,
    /// How many of them are completed and have no score, although another run of the task has one.
    pub unscored: usize,
    /// How many are missing: the agent ran the same tasks more often in another harness or version,
    /// and another agent did in this one.
    pub missing: usize,
}

impl LostRuns {
    /// How many runs say less than they should. An entry of a report has at least one.
    pub fn lost(&self) -> usize {
        self.failed + self.unscored + self.missing
    }
}

/// A score that lies so far from the others that it alone could decide an answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutlyingScore {
    /// The agent.
    pub agent: String,
    /// The harness that it ran in.
    pub harness: String,
    /// The score.
    pub score: f64,
}

/// The versions each agent ran in. `None` stands for runs that do not say.
type Versions = BTreeMap<String, BTreeSet<Option<String>>>;

/// Runs of two agents on the same tasks that were not compared, because too few of these tasks ran in
/// the same versions of the harnesses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotCompared {
    /// The two agents.
    pub agents: [String; 2],
    /// The harnesses that they share.
    pub harnesses: Vec<String>,
    /// How many runs there are in each version.
    pub runs: BTreeMap<String, usize>,
}

/// Everything that a check found. Its text form is what `halbrand check` prints.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Report {
    /// Each pair of agents, by how they act.
    pub comparisons: Vec<Comparison>,
    /// Each pair of agents, by their scores. Empty if the runs have none.
    pub scores: Vec<ScoreComparison>,
    /// How different the runs of one agent are in two harnesses. Empty if no agent ran enough tasks
    /// in two.
    pub harness_effects: Vec<HarnessEffect>,
    /// The versions each agent ran in, by harness. `None` stands for runs that do not say.
    pub versions: BTreeMap<String, Versions>,
    /// Runs of two agents on the same tasks that are in no comparison, because of their versions.
    pub not_compared: Vec<NotCompared>,
    /// How many tests the answers allow for.
    pub tests: usize,
    /// Completed runs that were left out because they have no recorded actions.
    pub without_actions: usize,
    /// The most common reason for that, unless it is that nothing was recorded.
    #[serde(default)]
    pub why_without_actions: Option<String>,
    /// Where runs failed, have no score or are missing. Those with the most come first.
    #[serde(default)]
    pub lost_runs: Vec<LostRuns>,
    /// Scores that lie far outside the others, from the farthest on.
    #[serde(default)]
    pub outlying_scores: Vec<OutlyingScore>,
    /// Where fewer than [`MIN_TASKS`] have all scores that a comparison takes.
    #[serde(default)]
    pub too_few_scores: Vec<TooFewScores>,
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
        let not_compared = self.too_few_scores.iter().map(|_| Answer::CannotTell);
        let all = behaviour.chain(scores).chain(not_compared);
        all.min().unwrap_or(Answer::CannotTell)
    }

    /// What is missing from the runs or odd about them, and what that can do to the answers.
    pub fn warnings(&self) -> Vec<String> {
        let lost = |of: fn(&LostRuns) -> [usize; 2]| {
            let some = self.lost_runs.iter().map(|lost| (lost, of(lost)));
            let some = some.filter(|(_, [lost, _])| *lost > 0);
            let some = some.map(|(LostRuns { agent, harness, .. }, [lost, all])| {
                format!("{lost} of {all} of {agent} in {harness}")
            });
            list_some_if_any(some)
        };
        let failed = lost(|f| [f.failed, f.runs]).map(|failed| {
            format!(
                "Failed and incomplete runs are left out, except for known scores: {failed}. If the \
                 agent or the harness made them fail, the answers may be wrong."
            )
        });
        let unscored = lost(|f| [f.unscored, f.runs]).map(|unscored| {
            format!(
                "Some completed runs have no usable score, although other runs of the same task have \
                 one: {unscored}. If that has to do with how good they were, the answers about scores \
                 may be wrong."
            )
        });
        let missing = lost(|f| [f.missing, f.runs + f.missing]).map(|missing| {
            format!(
                "Some runs are missing: {missing}. The agent ran the same tasks more often in another \
                 harness or version, and another agent did in this one. If that has to do with how \
                 good the runs were, the answers may be wrong."
            )
        });
        let outlying = self.outlying_scores.iter();
        let outlying = outlying.map(|s| format!("{} of {} in {}", s.score, s.agent, s.harness));
        let outlying = list_some_if_any(outlying).map(|outlying| {
            format!(
                "Some scores lie far outside the others: {outlying}. Make sure that they are right, \
                 because a single one can decide an answer."
            )
        });
        let much_smaller = self.scores.iter().flat_map(|s| s.much_smaller());
        let much_smaller: BTreeSet<[&str; 2]> = much_smaller.collect();
        let much_smaller = much_smaller.iter();
        let much_smaller = much_smaller.map(|[agent, harness]| format!("{agent} in {harness}"));
        let much_smaller = list_some_if_any(much_smaller).map(|much_smaller| {
            format!(
                "Some scores are much smaller than those they are compared with: nearly all of \
                 {much_smaller}. Make sure that all scores have the same unit, such as 0.7 or 70%, \
                 but not both."
            )
        });
        [
            failed,
            unscored,
            missing,
            outlying,
            much_smaller,
            self.unknown_lengths(),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Which comparisons say nothing about the runs after the last cutoff.
    fn unknown_lengths(&self) -> Option<String> {
        let unknown = self.comparisons.iter().filter(|c| !c.lengths_known);
        let rows: Vec<&Comparison> = unknown.collect();
        let names = rows.iter().map(|c| name(&c.agents, &c.harnesses));
        let which = list_some_if_any(names)?;
        let seen = seen_of_all(&rows, &self.unit);
        Some(format!(
            "Many runs do not say how long they were, so nothing is known about what they did after \
             {seen}: {which}."
        ))
    }
}

fn list_some_if_any(items: impl Iterator<Item = String>) -> Option<String> {
    let items: Vec<String> = items.collect();
    (!items.is_empty()).then(|| list_some(&items, MOST_ROWS))
}

impl Serialize for Report {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let comparisons = self.comparisons.iter().map(|c| InUnit(c, &self.unit));
        let mut out = serializer.serialize_struct("Report", 16)?;
        out.serialize_field("answer", &self.answer())?;
        out.serialize_field("comparisons", &comparisons.collect::<Vec<_>>())?;
        out.serialize_field("scores", &self.scores)?;
        out.serialize_field("harness_effects", &self.harness_effects)?;
        out.serialize_field("versions", &self.versions)?;
        out.serialize_field("not_compared", &self.not_compared)?;
        out.serialize_field("tests", &self.tests)?;
        out.serialize_field("without_actions", &self.without_actions)?;
        out.serialize_field("why_without_actions", &self.why_without_actions)?;
        out.serialize_field("lost_runs", &self.lost_runs)?;
        out.serialize_field("outlying_scores", &self.outlying_scores)?;
        out.serialize_field("too_few_scores", &self.too_few_scores)?;
        out.serialize_field("cutoff_unit", &self.unit)?;
        out.serialize_field("tasks", &self.tasks)?;
        out.serialize_field("tasks_held_back", &self.tasks_held_back)?;
        out.serialize_field("tasks_in_groups", &self.tasks_in_groups)?;
        out.end()
    }
}

/// Longer lists are left to the full report.
const MOST_ROWS: usize = 8;
/// The full report, for readers of the command line, of a Rust program and of Python.
const IN_JSON: &str = "the JSON report (--json on the command line)";
/// A table shows this many rows before the notes below it are shortened.
const FEW_ROWS: usize = 3;
const MOST_CUTOFFS: usize = 4;
/// Lists that take more than two lines show fewer examples.
const LONG_LIST: usize = 2 * WIDTH;
const SHORT_LIST: usize = WIDTH;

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
        // First its tables show fewer rows, then its lists are shorter or only counted, then the
        // remarks on its rows are left out, and in the end some tables are too.
        let ways = [
            (LONG_LIST, true, FEW_ROWS),
            (SHORT_LIST, true, FEW_ROWS),
            (0, true, FEW_ROWS),
            (0, false, 1),
            (0, false, 0),
        ];
        let mut text = String::new();
        for (width, with_remarks, fewest_rows) in ways {
            text = self.shortened(most, width, with_remarks, fewest_rows);
            if text.lines().count() <= most {
                break;
            }
        }
        text
    }

    /// The report with as many rows as fit into `most` lines, but at least `fewest_rows` of each
    /// table, and with lists of up to `width` characters. The first table always keeps a row.
    fn shortened(
        &self,
        most: usize,
        width: usize,
        with_remarks: bool,
        fewest_rows: usize,
    ) -> String {
        // Without its names, a no does not say what may be compared.
        let names = if fewest_rows > 0 {
            width.max(SHORT_LIST)
        } else {
            width
        };
        let mut sections = self.behaviour(names);
        sections.extend(self.score_gaps(names));
        let notes = self.notes(width);
        let rows = sections.iter().map(|section| section.about.rows());
        let mut shown: Vec<usize> = rows.map(|rows| rows.min(MOST_ROWS)).collect();
        loop {
            let text = self.screen(&sections, &shown, &notes, with_remarks);
            if text.lines().count() <= most {
                return text;
            }
            let longest = shown.iter_mut().max();
            let longest = longest.filter(|rows| **rows > fewest_rows.max(1));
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
                    lines.push(format!("  {all}, listed in {IN_JSON}"));
                }
                more => lines.push(format!("  ... and {more} more, listed in {IN_JSON}")),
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
            let finding = verdict.finding(&seen_of_all(&rows, &self.unit));
            let mut heading = heading(verdict.answer(), &finding);
            if verdict.answer() == Answer::No && !all_fine {
                let names = rows.iter().map(|c| name(&c.agents, &c.harnesses));
                heading = all_of(verdict.answer(), width, names, &finding);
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
        let what = self.counted_as(2);
        let longest = open().max_by_key(|row| row.later_cutoff());
        let advice = longest.unwrap_or(&rows[0]).advice(&self.unit)?;
        let advice = advice.replace("independent tasks", what);
        let Some(needed) = open().filter_map(|row| row.tasks_needed).max() else {
            return Some(advice);
        };
        let kept = match self.tasks_held_back {
            0 => "",
            _ => ", of which a part is again kept for later tests",
        };
        if needed <= self.tasks + self.tasks_held_back {
            return Some(format!(
                "The study has enough {what}, but not both agents ran them. Run both on about \
                 {needed} of the same ones{kept}."
            ));
        }
        Some(format!(
            "{advice} If the harness does not matter, about {needed} should settle it{kept}."
        ))
    }

    /// Whether the study says of some tasks that they are related. A group can also be one task.
    fn has_related_tasks(&self) -> bool {
        self.tasks_in_groups.is_some_and(|tasks| tasks > self.tasks)
    }

    /// What a task counts as in this report.
    fn counted_as(&self, how_many: usize) -> &'static str {
        match (self.has_related_tasks(), how_many) {
            (false, 1) => "task",
            (false, _) => "tasks",
            (true, 1) => "group of related tasks",
            (true, _) => "groups of related tasks",
        }
    }

    /// The same, above a column.
    fn column_of_tasks(&self) -> &'static str {
        match self.has_related_tasks() {
            true => "Groups",
            false => "Tasks",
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
            let mut said = Vec::from_iter(self.where_lost(row));
            for (h, harness) in row.harnesses.iter().enumerate() {
                let alike = |s: &AtCutoff| s.is_lost() && s.alike_only_in() == Some(h);
                if let Some(at) = self.steps_of(row, alike) {
                    said.push(format!("At {at}, their runs in {harness} are alike."));
                    any_alike = true;
                }
            }
            if let (Verdict::RunsGoOn, Some(whole)) = (row.verdict, &row.whole_runs) {
                let means = row.harnesses.iter().zip(whole.mean_actions);
                let means = means.map(|(h, [a, b])| format!("{a:.0} vs {b:.0} in {h}"));
                let means = means.collect::<Vec<_>>().join(" and ");
                said.push(format!(
                    "The mean number of actions of a whole run is {means}."
                ));
            }
            if row.verdict == Verdict::VersionsDiffer {
                said.extend(row.versions().map(|text| text + "."));
            }
            if !said.is_empty() {
                remarks.push(format!("{}: {}", name(row), said.join(" ")));
            }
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
        let all_fine = self.scores.iter().all(is_fine) && self.too_few_scores.is_empty();
        let mut sections = Vec::new();
        for verdict in ScoreVerdict::ALL {
            if verdict == ScoreVerdict::Holds && !self.too_few_scores.is_empty() {
                let names = self.too_few_scores.iter();
                let names = names.map(|s| name(&s.agents, &s.harnesses));
                let why = format!(
                    "Fewer than {MIN_TASKS} {} have a score from both agents in both harnesses.",
                    self.counted_as(2)
                );
                sections.push(Section {
                    heading: all_of(Answer::CannotTell, width, names, &why),
                    about: About::Scores(Vec::new()),
                    advice: None,
                });
            }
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
                heading = all_of(verdict.answer(), width, names, verdict.finding());
                rows.clear();
            }
            sections.push(Section {
                heading,
                about: About::Scores(rows),
                advice: None,
            });
        }
        if let Some(first) = sections.first_mut() {
            let question = "And the differences between their scores?\n\n";
            first.heading.insert_str(0, question);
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
        let last_cutoffs = self.comparisons.iter().filter_map(|c| c.steps.last());
        let last_cutoffs = last_cutoffs.map(|s| s.cutoff);
        let has_rates = last_cutoffs.clone().next().is_some();
        if let Some(last) = last_cutoffs.max() {
            let seen = format!("{last} {}", self.unit);
            let note = match width < LONG_LIST {
                true => format!(
                    "Within and across: how often a classifier knows which run is whose, if it \
                     learned in the same harness (within) or in the other (across). It sees the \
                     first {seen}. 50% is a coin toss."
                ),
                false => format!(
                    "Within and across: how often a classifier says correctly which of two runs of \
                     a task is whose, if it learned from other tasks in the same harness (within) \
                     or in the other (across). 50% is a coin toss. Below 50%, it swaps the \
                     two. It sees only the type, order and number of the actions in the first \
                     {seen}. Each number is a mean; {IN_JSON} has it for each harness."
                ),
            };
            notes.push(note);
        }
        if let Some(tasks) = self.tasks_in_groups.filter(|_| self.has_related_tasks()) {
            notes.push(format!(
                "The {tasks} tasks belong to {} {}. Each group counts once.",
                self.tasks,
                self.counted_as(self.tasks)
            ));
        } else if self.tasks_in_groups.is_none() && (has_rates || !self.scores.is_empty()) {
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
        notes.extend(self.not_compared(is_counted));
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
        let why = self.why_without_actions.as_ref();
        let why = why.map_or(String::new(), |why| format!(" Most often, {why}."));
        match self.without_actions {
            0 => {}
            1 => notes.push(format!(
                "1 completed run has no usable record of actions and was left out.{why}"
            )),
            n => notes.push(format!(
                "{n} completed runs have no usable record of actions and were left out.{why}"
            )),
        }
        notes.extend(self.runs_left_out(is_counted));
        notes
    }

    /// Which versions the agents ran in, if that could matter.
    fn version_notes(&self, is_counted: bool) -> Vec<String> {
        let list = |versions: &BTreeSet<Option<String>>| {
            let unknown = versions.contains(&None).then(|| "not recorded".to_owned());
            let known = versions.iter().flatten().cloned();
            list_some(
                &unknown.into_iter().chain(known).collect::<Vec<_>>(),
                MOST_ROWS,
            )
        };
        let (mut unequal, mut several, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
        let mut like_others = Vec::new();
        let mut some_unknown = false;
        for (harness, agents) in &self.versions {
            let named: BTreeSet<&String> = agents.values().flatten().flatten().collect();
            let is_partly_known = agents.values().any(|versions| versions.contains(&None));
            let is_partly_known = is_partly_known && !named.is_empty();
            some_unknown |= is_partly_known;
            let mut each = agents.values().map(|versions| versions.iter().flatten());
            if let (true, [only]) = (is_partly_known, &Vec::from_iter(named)[..]) {
                if each.all(|mut known| known.next().is_some()) {
                    like_others.push((harness, (*only).clone()));
                    continue;
                }
            }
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
            } else if first.contains(&None) {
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
        notes.extend(said(&like_others, |harness| {
            format!("Some runs in {harness} do not say their version, and count like the others")
        }));
        notes.extend(said(&several, |harness| {
            format!("The runs in {harness} are not all from one version")
        }));
        if !several.is_empty() {
            notes.push(
                "Versions with more than a tenth of the tasks are looked at one by one.".into(),
            );
        }
        if !unknown.is_empty() {
            let named = list_some(&unknown, MOST_ROWS);
            let is_long = named.chars().count() > WIDTH / 2;
            let unknown = match is_counted && is_long {
                true => of_all(unknown.len()),
                false => named,
            };
            notes.push(format!("No version is recorded for {unknown}."));
        }
        if some_unknown {
            notes.push("Record the version of every run.".into());
        }
        notes
    }

    /// Which runs are in no comparison because of their versions.
    fn not_compared(&self, is_counted: bool) -> Vec<String> {
        let all = self.not_compared.len();
        if is_counted && all > 0 {
            return vec![format!(
                "Runs left out for their versions are listed in {IN_JSON}."
            )];
        }
        let shown = self.not_compared.iter().take(MOST_ROWS);
        let more = (all > MOST_ROWS).then(|| format!("More such runs are listed in {IN_JSON}."));
        shown.map(NotCompared::to_string).chain(more).collect()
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
            list.push(format!("and {more} more, listed in {IN_JSON}"));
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

impl fmt::Display for NotCompared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let runs = |(place, runs): (&String, &usize)| format!("{runs} in {place}");
        let runs: Vec<String> = self.runs.iter().map(runs).collect();
        write!(
            f,
            "Some runs of {} on the same tasks in {} were not compared, because too few of these \
             tasks ran in the same versions: {}.",
            self.agents.join(" and "),
            self.harnesses.join(" and "),
            listed(&runs)
        )
    }
}

impl Answer {
    fn in_text(self) -> &'static str {
        match self {
            Self::Yes => "YES",
            Self::CannotTell => "CAN'T TELL",
            Self::No => "NO",
        }
    }
}

fn heading(answer: Answer, finding: &str) -> String {
    wrap(&format!("{}. {finding}", answer.in_text()))
}

/// The same with the names of the comparisons, where no table shows them.
fn all_of(
    answer: Answer,
    width: usize,
    comparisons: impl Iterator<Item = String>,
    finding: &str,
) -> String {
    let which = with_examples_in(width, &Vec::from_iter(comparisons), "comparison");
    wrap(&format!("{} for {which}. {finding}", answer.in_text()))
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
            versions_apart: vec![Some(0.0); 2],
            mixes_versions: false,
            tasks: 100,
            runs: 400,
            runs_left_out: [0, 0],
            steps,
            lengths_known: true,
            whole_runs: None,
            verdict: Verdict::Unclear,
            tasks_needed: None,
            enough_with_held_back: false,
        };
        change(&mut found);
        found.judge();
        found.count_tasks_needed(100, 100, 0, 1);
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
        // Agents that are alike could be told apart 58% or 61% of the time.
        let alike = |half| at([(0.52, half); 2], (0.0, 0.05), false);
        assert!(is_clear(alike(0.04), 1));
        assert!(!is_clear(alike(0.06), 1));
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
        let verdict = |harnesses: usize, tasks, versions_apart: &[Option<f64>]| {
            let steps = vec![at([(0.9, 0.05), (0.8, 0.05)], (0.0, 0.05), false)];
            let ran = |c: &mut Comparison| {
                c.harnesses.truncate(harnesses);
                c.tasks = tasks;
                c.versions_apart = versions_apart.to_vec();
            };
            judged(steps, ran).verdict
        };
        let (none, all) = (Some(0.0), Some(1.0));
        let of = |tasks| verdict(2, tasks, &[none, none]);
        assert_eq!(of(MIN_TASKS - 1), Verdict::TooFewTasks);
        assert_eq!(of(MIN_TASKS), Verdict::Unclear);
        assert_eq!(verdict(2, 100, &[all, none]), Verdict::Holds);
        assert_eq!(verdict(2, 100, &[all, all]), Verdict::VersionsDiffer);
        assert_eq!(verdict(1, 100, &[None]), Verdict::OneHarness);
        assert_eq!(verdict(1, 100, &[Some(0.5)]), Verdict::OneHarness);
        let most = verdict(1, 100, &[Some(0.51)]);
        assert_eq!(most, Verdict::ConfoundedByVersion);
        assert_eq!(verdict(1, 100, &[all]), Verdict::ConfoundedByVersion);
        assert_eq!(verdict(0, 100, &[]), Verdict::Confounded);
        let absent = judged(vec![], |c| {
            c.harnesses.clear();
            c.ran_in[1].clear();
        });
        assert_eq!(absent.verdict, Verdict::NoRuns);
    }

    #[test]
    fn a_no_takes_thirty_tasks_however_clear_the_numbers_are() {
        let holds = || at([(0.9, 0.05), (0.8, 0.05)], (0.0, 0.05), false);
        let alike = || at([(0.3, 0.05), (0.3, 0.05)], (0.0, 0.05), false);
        let drops = || at([(0.9, 0.05), (0.8, 0.05)], (0.3, 0.05), true);
        let verdict = |step, tasks| judged(vec![step], |c| c.tasks = tasks).verdict;
        assert_eq!(
            [29, 30].map(|n| verdict(holds(), n)),
            [Verdict::Unclear, Verdict::Holds]
        );
        assert_eq!(
            [29, 30].map(|n| verdict(alike(), n)),
            [Verdict::Unclear, Verdict::NoDifference]
        );
        assert_eq!(verdict(drops(), 10), Verdict::DependsOnHarness);
        let scores = |tasks| {
            let mut found = ScoreComparison {
                tasks,
                change: Estimate::new(0.0, 0.01),
                change_with_lost_runs: [Estimate::new(0.0, 0.01); 2],
                ..score(ScoreVerdict::Unclear)
            };
            found.judge(false, false);
            found.verdict
        };
        assert_eq!(
            [29, 30].map(scores),
            [ScoreVerdict::Unclear, ScoreVerdict::Holds]
        );
        // The tasks that are kept for later tests count for what they could settle.
        let mut few = judged(vec![holds()], |c| c.tasks = 20);
        few.count_tasks_needed(20, 20, 9, 1);
        assert!(!few.enough_with_held_back);
        few.count_tasks_needed(20, 20, 10, 1);
        assert!(few.enough_with_held_back);
    }

    /// Runs of which many go on after the last cutoff. Their lengths tell the agents apart this
    /// often in each harness, and `drop` of that is lost in the other one.
    fn going_on(within: [f64; 2], drop: (f64, f64)) -> Option<WholeRuns> {
        let AtCutoff {
            within,
            across,
            drop,
            ..
        } = at(within.map(|value| (value, 0.05)), drop, false);
        Some(WholeRuns {
            mean_actions: [[62.4, 118.0], [60.0, 61.0]],
            nine_in_ten: 113,
            length_alone: LengthAlone {
                within,
                across,
                drop,
            },
        })
    }

    #[test]
    fn a_no_has_to_hold_for_the_whole_runs_too() {
        let holds = || at([(0.9, 0.05), (0.8, 0.05)], (0.0, 0.05), false);
        let alike = || at([(0.5, 0.05), (0.5, 0.05)], (0.0, 0.05), false);
        let verdict = |step, runs: Option<WholeRuns>| {
            judged(vec![step], |c| c.whole_runs = runs.clone()).verdict
        };
        let hardly = || going_on([0.59, 0.59], (0.0, 0.2));
        assert_eq!(verdict(alike(), hardly()), Verdict::NoDifference);
        assert_eq!(verdict(holds(), hardly()), Verdict::Holds);
        // The one is longer than the other, and that is the same in both harnesses.
        let longer = || going_on([0.7, 0.7], (0.0, 0.09));
        assert_eq!(verdict(alike(), longer()), Verdict::RunsGoOn);
        assert_eq!(verdict(holds(), longer()), Verdict::Holds);
        // It is longer in one harness only, or that is not settled, or a few runs of the one are
        // longer in one harness and a few of the other in the other.
        for runs in [
            going_on([0.61, 0.5], (0.05, 0.06)),
            going_on([0.59, 0.59], (0.1, 0.05)),
            going_on([0.5, 0.9], (0.4, 0.05)),
        ] {
            assert_eq!(verdict(alike(), runs.clone()), Verdict::RunsGoOn);
            assert_eq!(verdict(holds(), runs.clone()), Verdict::RunsGoOn);
            // It is no reason for a yes, and none against one.
            let unclear = at([(0.9, 0.05), (0.8, 0.05)], (0.0, 0.15), false);
            assert_eq!(verdict(unclear, runs.clone()), Verdict::Unclear);
            let lost = at([(0.9, 0.05), (0.8, 0.05)], (0.3, 0.05), true);
            assert_eq!(verdict(lost, runs), Verdict::DependsOnHarness);
        }
        // More resamples could settle whether it is the same in both harnesses.
        let is_clear =
            |runs| judged(vec![holds()], |c| c.whole_runs = going_on([0.7; 2], runs)).is_clear(1);
        assert!(is_clear((0.0, 0.05)) && !is_clear((0.0, 0.09)));
    }

    #[test]
    fn a_no_about_several_comparisons_covers_the_steps_that_all_of_them_saw() {
        let up_to = |cutoff| {
            let alike = at([(0.5, 0.05), (0.5, 0.05)], (0.0, 0.05), false);
            judged(vec![AtCutoff { cutoff, ..alike }], |_| ())
        };
        for cutoffs in [[40, 20], [20, 40]] {
            let text = report(cutoffs.map(up_to).into()).to_string();
            assert!(
                text.contains("NO. In their first 20 steps, these agents"),
                "{text}"
            );
        }
    }

    #[test]
    fn runs_that_go_on_need_a_later_cutoff() {
        let alike = || at([(0.5, 0.05), (0.5, 0.05)], (0.0, 0.05), false);
        let found = |cutoff, most| {
            judged(vec![alike(), AtCutoff { cutoff, ..alike() }], |c| {
                c.whole_runs = going_on([0.9, 0.5], (0.0, 0.05));
                c.whole_runs.as_mut().unwrap().nine_in_ten = most;
            })
        };
        let text = report(vec![found(40, 113)]).to_string();
        for said in [
            "CAN'T TELL. In their first 40 steps, the harness does not seem to matter. But many runs",
            "A vs B: The mean number of actions of a whole run is 62 vs 118 in X and 60 vs 61 in Y.",
            "`cutoffs_steps = [5, 40, 120]`",
            "`--cutoffs 5,40,120`.",
        ] {
            assert!(text.split_whitespace().collect::<Vec<_>>().join(" ").contains(said), "{text}");
        }
        // With several events in a step or none, their number does not say how many steps there are.
        assert!(found(40, 45).advice("steps").unwrap().contains(" 80]`"));
        assert!(found(40, 120).advice("steps").unwrap().contains(" 120]`"));
        assert_eq!(
            found(5000, 113).advice("ms").unwrap(),
            "Look at more of each run, with a later cutoff in study.toml."
        );
        // One advice for several comparisons reaches the end of the longest runs.
        let both = report(vec![found(40, 90), found(40, 200), found(40, 100)]);
        assert!(both.to_string().contains("--cutoffs 5,40,200"), "{both}");
    }

    #[test]
    fn a_difference_holds_only_if_the_versions_cannot_explain_it() {
        // A classifier is right 90% of the time in X and 80% in Y, each with an error of 2.5 points.
        // Of two numbers, one is 2.24 errors too high in one study of 40. That leaves 84.4% and
        // 74.4%, which versions that differ in 68.8% and 48.8% of the comparison could explain.
        let clear = || at([(0.9, 0.05), (0.8, 0.05)], (0.0, 0.05), false);
        let of = |steps: usize, versions_apart: [Option<f64>; 2]| {
            let steps = (0..steps).map(|_| clear()).collect();
            judged(steps, |c| c.versions_apart = versions_apart.to_vec()).verdict
        };
        let verdict = |versions_apart| of(1, versions_apart);
        assert_eq!(verdict([Some(0.69), Some(0.49)]), Verdict::VersionsDiffer);
        assert_eq!(verdict([Some(0.68), Some(1.0)]), Verdict::Holds);
        assert_eq!(verdict([Some(1.0), Some(0.48)]), Verdict::Holds);
        // With more numbers to look at, one of them is more often high by chance: 2.73 errors.
        let four = |versions_apart| of(4, versions_apart);
        assert_eq!(four([Some(0.68), Some(1.0)]), Verdict::VersionsDiffer);
        assert_eq!(four([Some(0.665), Some(1.0)]), Verdict::VersionsDiffer);
        assert_eq!(four([Some(0.66), Some(1.0)]), Verdict::Holds);
        // Versions that are the same explain nothing, however small the difference is.
        assert_eq!(four([Some(0.0), Some(1.0)]), Verdict::Holds);
        // Nobody knows whether they are apart in Y too, but the difference in X is enough.
        assert_eq!(verdict([Some(0.69), None]), Verdict::VersionsDiffer);
        assert_eq!(verdict([None, Some(0.49)]), Verdict::VersionsDiffer);
        assert_eq!(verdict([Some(0.68), None]), Verdict::Holds);
        // Nothing says that they are apart anywhere.
        assert_eq!(verdict([None, None]), Verdict::Holds);
        assert_eq!(verdict([None, Some(0.0)]), Verdict::Holds);
    }

    #[test]
    fn a_difference_that_barely_shows_still_holds_if_the_versions_are_the_same() {
        // 60% is 2.1 errors above a coin toss.
        let steps = vec![at([(0.6, 0.095), (0.6, 0.095)], (0.0, 0.05), false)];
        assert_eq!(judged(steps, |_| ()).verdict, Verdict::Holds);
    }

    #[test]
    fn small_versions_together_are_never_a_no() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let chance = [(0.51, 0.05), (0.49, 0.05)];
        let mixed = |step| judged(vec![step], |c| c.mixes_versions = true);
        let holds = mixed(at(clear, (0.0, 0.05), false));
        assert_eq!(holds.verdict, Verdict::MixedVersions);
        assert_eq!(holds.verdict.answer(), Answer::CannotTell);
        // More tasks are no help here, and neither are more resamples.
        let open = mixed(at(clear, (0.0, 0.2), false));
        assert_eq!((open.verdict, open.tasks_needed), (holds.verdict, None));
        assert!(open.is_clear(1));
        let alike = mixed(at(chance, (0.0, 0.05), false));
        assert_eq!(alike.verdict, Verdict::MixedVersions);
        // What they lose together is lost.
        let lost = mixed(at(clear, (0.3, 0.05), true));
        assert_eq!(lost.verdict, Verdict::DependsOnHarness);
        assert_eq!(
            remarks(&report(vec![holds])),
            "-> Run both agents on all tasks in one version of each harness."
        );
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
            not_compared: vec![],
            tests: 1,
            without_actions: 0,
            why_without_actions: None,
            lost_runs: Vec::new(),
            outlying_scores: Vec::new(),
            too_few_scores: Vec::new(),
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
            change_with_lost_runs: [at(0.375); 2],
            range: 1.0,
            sizes: [[1.0; 2]; 2],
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
            agents.collect::<BTreeMap<String, BTreeSet<Option<String>>>>()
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
            why_without_actions: None,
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
  coin toss. Below 50%, it swaps the two. It sees only the type, order and number of the actions
  in the first 5 steps. Each number is a mean; the JSON report (--json on the command line) has
  it for each harness.
- If some tasks are related, such as tasks from one repository, the answers are too sure. Name
  their groups then, with `{group}` in the layout of an import or with `group_by` in study.toml.
- The harness alone: runs of one agent in two harnesses are told apart 71% to 92% of the time.
- Some runs in X do not say their version, and count like the others: 1.0.
- No version is recorded for Y.
- Record the version of every run.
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
        assert_eq!(steps(vec![lost()]), advice);
        assert_eq!(
            steps(vec![lost(), lost(), open(), holds()]),
            format!(
                "A vs B: lost at 5 and 10 steps; not settled at 20 steps; holds at 40 steps. \
                 {advice}"
            )
        );
        // In Y, both agents open every run in the same way.
        let same_in_y = || at([(0.9, 0.05), (0.5, 0.05)], (0.2, 0.05), true);
        // They may well be alike in X here, but nobody knows.
        let unknown_in_x = at([(0.55, 0.2), (0.9, 0.05)], (0.2, 0.05), true);
        assert_eq!(
            steps(vec![unknown_in_x, holds()]),
            format!("A vs B: lost at 5 steps; holds at 10 steps. {advice}")
        );
        assert_eq!(
            steps(vec![same_in_y(), lost(), holds()]),
            format!(
                "A vs B: lost at 5 and 10 steps; holds at 20 steps. At 5 steps, their runs in Y \
                 are alike. Runs are alike at first if a harness opens all of them in the same \
                 way. {advice}"
            )
        );
        // The same reason counts if nothing is left at any number of steps.
        assert_eq!(
            steps(vec![same_in_y(), same_in_y()]),
            format!(
                "A vs B: At 5 and 10 steps, their runs in Y are alike. Runs are alike at first if \
                 a harness opens all of them in the same way. {advice}"
            )
        );
    }

    #[test]
    fn what_is_known_about_the_versions_is_said_if_they_could_explain_it() {
        let said = |versions_apart: [Option<f64>; 2]| {
            let steps = vec![at([(0.9, 0.05), (0.8, 0.05)], (0.0, 0.05), false)];
            let found = judged(steps, |c| c.versions_apart = versions_apart.to_vec());
            remarks(&report(vec![found]))
        };
        assert_eq!(
            said([Some(0.904), None]),
            "A vs B: In X, 90% of the comparison is between different versions. In Y, not both \
             agents say their version. -> Run them in the same version of at least one harness, \
             and record it."
        );
        assert_eq!(said([Some(0.1), None]), "");
    }

    #[test]
    fn remarks_are_about_the_rows_that_are_shown() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let found = |i: usize| {
            let steps = vec![
                at(clear, (0.3, 0.05), true),
                AtCutoff {
                    cutoff: 10,
                    ..at(clear, (0.0, 0.05), false)
                },
            ];
            judged(steps, |c| c.agents[1] = format!("B{i}"))
        };
        let said = remarks(&report((0..MOST_ROWS + 2).map(found).collect()));
        assert!(said.contains(&format!("A vs B{}: lost", MOST_ROWS - 1)));
        assert!(
            !said.contains(&format!("A vs B{MOST_ROWS}: lost")),
            "{said}"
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

        // More tasks from the same group do not help.
        let few = Report {
            tasks: 1,
            tasks_in_groups: Some(500),
            ..report(vec![judged(vec![], |c| c.tasks = 1)])
        };
        let text = few.to_string();
        assert!(
            text.contains(
                "  -> Run both agents on more groups of related tasks in both harnesses."
            ),
            "{text}"
        );
        assert!(text.contains("\n- The 500 tasks belong to 1 group of related tasks."));
    }

    #[test]
    fn a_study_can_say_that_no_task_is_related_to_another() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let text = Report {
            tasks_in_groups: Some(100),
            ..report(vec![judged(vec![at(clear, (0.0, 0.2), false)], |_| ())])
        }
        .to_string();
        assert!(text.contains("  Agents  Harness  Tasks "), "{text}");
        assert!(!text.contains("related"), "{text}");
    }

    /// The advice on two agents that could use `tasks` of the 100 that were seen.
    fn advice_after_a_plan(
        drop: (f64, f64),
        tasks: usize,
        held_back: usize,
    ) -> (Option<usize>, String) {
        let steps = vec![at([(0.9, 0.05), (0.8, 0.05)], drop, false)];
        let mut found = judged(steps, |c| c.tasks = tasks);
        (found.tasks_needed, found.enough_with_held_back) = (None, false);
        found.count_tasks_needed(100, 100, held_back, 1);
        let json = serde_json::to_value(InUnit(&found, "steps")).unwrap();
        assert_eq!(json["enough_with_held_back"], found.enough_with_held_back);
        let report = Report {
            tasks_held_back: held_back,
            ..report(vec![found.clone()])
        };
        (found.tasks_needed, remarks(&report))
    }

    #[test]
    fn the_advice_counts_all_tasks_of_the_study() {
        // Half a width of 0.2 needs 7.84 times as many tasks.
        let (needed, said) = advice_after_a_plan((0.05, 0.2), 100, 50);
        assert_eq!(needed, Some(1180));
        assert_eq!(
            said,
            "-> Collect more tasks. If the harness does not matter, about 1180 should settle it, of \
             which a part is again kept for later tests."
        );
        // If an agent finished only 40 of them, it will not finish all of the new ones either.
        let (needed, said) = advice_after_a_plan((0.05, 0.2), 40, 0);
        assert_eq!(needed, Some(790));
        assert_eq!(
            said,
            "-> Collect more tasks. If the harness does not matter, about 790 should settle it."
        );
    }

    #[test]
    fn the_advice_counts_only_tasks_that_both_agents_tried() {
        let advice = |tried: &[(usize, f64)], held_back| {
            let found = tried.iter().map(|(tried, half)| {
                let steps = vec![at([(0.9, 0.05), (0.8, 0.05)], (0.0, *half), false)];
                let mut found = judged(steps, |_| ());
                found.count_tasks_needed(*tried, 100, held_back, 1);
                found
            });
            let found: Vec<Comparison> = found.collect();
            let needed: Vec<_> = found.iter().map(|c| c.tasks_needed).collect();
            let report = Report {
                tasks_held_back: held_back,
                ..report(found)
            };
            (needed, remarks(&report))
        };
        // An agent ran 10 of the 100 tasks, and 7.84 times as many are needed.
        let (needed, said) = advice(&[(10, 0.2)], 0);
        assert_eq!(needed, [Some(80)]);
        assert_eq!(
            said,
            "-> The study has enough tasks, but not both agents ran them. Run both on about 80 of \
             the same ones."
        );
        // A plan keeps a third of all tasks, so it also keeps a third of those.
        let (needed, said) = advice(&[(10, 0.2)], 50);
        assert_eq!(needed, [Some(120)]);
        assert!(said.ends_with(
            "Run both on about 120 of the same ones, of which a part is again kept for later tests."
        ));
        // 13 x 7.84 = 102 tasks are more than there are.
        let (needed, said) = advice(&[(13, 0.2)], 0);
        assert_eq!(needed, [Some(110)]);
        let more =
            "-> Collect more tasks. If the harness does not matter, about 110 should settle it.";
        assert_eq!(said, more);
        // One advice for several comparisons is for the one that needs the most.
        let (needed, said) = advice(&[(10, 0.2), (13, 0.2)], 0);
        assert_eq!(needed, [Some(80), Some(110)]);
        assert!(said.ends_with(more), "{said}");
        // 100 tasks are not more than 100.
        let (needed, said) = advice(&[(12, 0.2)], 0);
        assert_eq!(needed, [Some(100)]);
        assert!(said.contains("Run both on about 100"), "{said}");
    }

    #[test]
    fn the_advice_says_if_the_tasks_that_a_plan_keeps_should_be_enough() {
        let enough = "-> The tasks that are kept for later tests should be enough. To use them, \
                      make the study again and check it before `halbrand plan`.";
        // With 126 tasks instead of 100, half a width of 0.08 would be 0.0713. With 125 it would be
        // 0.0716, and that is too wide to show four times in five that there is no drop.
        let said = |drop, held_back| advice_after_a_plan(drop, 100, held_back).1;
        assert_eq!(said((0.028, 0.08), 26), enough);
        assert!(said((0.028, 0.08), 25)
            .starts_with("-> Collect more tasks. If the harness does not matter, about 160"));
        // Here, the drop would still reach 10 points.
        assert!(said((0.029, 0.08), 26)
            .starts_with("-> Collect more tasks. If the harness does not matter, about 160"));
        // Enough tasks for this are no reason to talk about a plan that nobody made.
        assert_eq!(said((0.05, 0.05), 0), "-> Collect more tasks.");
    }

    #[test]
    fn enough_tasks_to_check_are_not_enough_for_an_answer() {
        let (needed, said) = advice_after_a_plan((0.0, 0.0), 9, 12);
        assert_eq!(needed, None);
        assert_eq!(
            said,
            "-> Run both agents on more tasks in both harnesses. With the ones that are kept for \
             later tests, there would be enough to check, but a NO takes at least 30."
        );
        // 9 of 100 seen and 11% more make 9.99.
        let (_, said) = advice_after_a_plan((0.0, 0.0), 9, 11);
        assert_eq!(
            said,
            "-> Run both agents on more tasks in both harnesses. A check takes at least 10, and a \
             NO at least 30."
        );
    }

    #[test]
    fn the_advice_is_for_the_comparison_that_needs_the_most() {
        let clear = [(0.9, 0.05), (0.8, 0.05)];
        let open = |half| judged(vec![at(clear, (0.0, half), false)], |_| ());
        let said = remarks(&report(vec![open(0.15), open(0.2), open(0.12)]));
        assert!(said.ends_with("about 790 should settle it."), "{said}");
    }

    #[test]
    fn runs_that_were_not_compared_are_said_with_their_versions() {
        let not_compared = NotCompared {
            agents: ["A", "B"].map(String::from),
            harnesses: ["X", "Y"].map(String::from).to_vec(),
            runs: BTreeMap::from([("X 3".into(), 6), ("Y 1".into(), 4)]),
        };
        let text = |n| {
            let report = Report {
                not_compared: vec![not_compared.clone(); n],
                ..report(vec![])
            };
            report.to_string()
        };
        let one = text(1);
        let words: Vec<&str> = one.split_whitespace().collect();
        assert!(words.join(" ").ends_with(
            "Some runs of A and B on the same tasks in X and Y were not compared, because too \
             few of these tasks ran in the same versions: 6 in X 3 and 4 in Y 1."
        ));
        assert_eq!(text(MOST_ROWS).matches("Some runs").count(), MOST_ROWS);
        let many = text(MOST_ROWS + 1);
        assert_eq!(many.matches("Some runs").count(), MOST_ROWS);
        assert!(many.ends_with(
            "\n- More such runs are listed in the JSON report (--json on the command line).\n"
        ));
    }

    #[test]
    fn the_versions_are_said_in_one_short_note() {
        let versions = |all: &[Option<&str>]| -> BTreeSet<_> {
            all.iter().map(|v| v.map(String::from)).collect()
        };
        let note = |ours: &BTreeSet<Option<String>>, theirs: &BTreeSet<Option<String>>| {
            let agents = [("A", ours), ("B", theirs)];
            let agents = agents.map(|(agent, versions)| (agent.to_string(), versions.clone()));
            let report = Report {
                versions: BTreeMap::from([("X".to_string(), agents.into())]),
                ..report(vec![])
            };
            report.version_notes(false).join(" ")
        };
        let same = |versions: &BTreeSet<Option<String>>| note(versions, versions);
        let nine: Vec<String> = (1..=9).map(|v| v.to_string()).collect();
        let nine: Vec<Option<&str>> = nine.iter().map(|v| Some(v.as_str())).collect();
        let several = "The runs in X are not all from one version:";
        let end = "Versions with more than a tenth of the tasks are looked at one by one.";
        assert_eq!(
            same(&versions(&nine[..8])),
            format!("{several} 1, 2, 3, 4, 5, 6, 7 and 8. {end}")
        );
        assert_eq!(
            same(&versions(&nine)),
            format!("{several} 1, 2, 3, 4, 5, 6, 7, 8 and 1 more. {end}")
        );
        let record = "Record the version of every run.";
        assert_eq!(
            same(&versions(&[None, Some("1"), Some("2")])),
            format!("{several} not recorded, 1 and 2. {end} {record}")
        );
        let (one, unknown) = (versions(&[Some("1")]), versions(&[None]));
        assert_eq!(same(&one), "");
        assert_eq!(same(&unknown), "No version is recorded for X.");
        assert_eq!(
            note(&one, &versions(&[None, Some("1")])),
            format!(
                "Some runs in X do not say their version, and count like the others: 1. {record}"
            )
        );
        // Nothing says that B ran in the same version as A.
        assert_eq!(
            note(&one, &unknown),
            format!(
                "Not all agents ran in the same version of X, which can also set them apart: A 1, \
                 B not recorded. {record}"
            )
        );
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
        let written = |runs| serde_json::to_value(InUnit(&left_out(runs), "steps")).unwrap();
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
            many.ends_with("; and 1 more, listed in the JSON report (--json on the command line)."),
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
            let more = text
                .lines()
                .filter(|l| l.contains("listed in the JSON report"));
            more.map(String::from).collect::<Vec<_>>()
        };
        assert!(rows(MOST_ROWS).is_empty());
        let more = "  ... and 2 more, listed in the JSON report (--json on the command line)";
        assert_eq!(rows(10), [more; 2]);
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
  -> Collect more tasks. If the harness does not matter, about 790 should settle it, of which a
     part is again kept for later tests.

NO for 2 comparisons (C vs B in X and Y, F vs B in X and Y). What sets them apart in their first
5 steps holds in both harnesses.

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
        assert!(
            text.lines().count() <= SCREEN && text.lines().count() + 2 > SCREEN,
            "{text}"
        );
        // All three rows of the short table are there, and as many as fit of the others.
        assert_eq!(
            text.matches("  A vs B  X, Y       100").count(),
            3,
            "{text}"
        );
        let more = text
            .lines()
            .filter(|l| l.contains("listed in the JSON report"));
        let more: Vec<&str> = more.collect();
        let expected = [
            "  ... and 105 more, listed in the JSON report (--json on the command line)",
            "  ... and 3 more, listed in the JSON report (--json on the command line)",
        ];
        assert_eq!(more, expected);
    }

    /// Every answer that agents can get who ran in all harnesses, five times and with long names.
    /// One screen has no room for every verdict at once.
    const COMMON: [ScoreVerdict; 3] = [
        ScoreVerdict::ChangesWithHarness,
        ScoreVerdict::Unclear,
        ScoreVerdict::Holds,
    ];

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
        let scores = COMMON.into_iter().flat_map(|verdict| {
            (0..5).map(move |n| ScoreComparison {
                agents: [agent(n), agent(n + 1)],
                harnesses: [harness(n), harness(n + 1)],
                ..score(verdict)
            })
        });
        let versions = |n: usize| {
            let version = |a: usize| BTreeSet::from([(n == 0).then(|| format!("1.{a}"))]);
            (0..8).map(|a| (agent(a), version(a))).collect()
        };
        let left = |n: usize| NotCompared {
            agents: [agent(n), agent(n + 1)],
            harnesses: vec![harness(n), harness(n + 1)],
            runs: (0..9)
                .map(|v| (format!("{} 1.{v}", harness(n)), 7))
                .collect(),
        };
        Report {
            scores: scores.collect(),
            harness_effects: vec![effect("A", 0.7)],
            versions: (0..6).map(|n| (harness(n), versions(n))).collect(),
            not_compared: (0..5).map(left).collect(),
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
            for verdict in COMMON {
                assert!(text.contains(verdict.finding()), "{text}");
            }
            // The most serious answer keeps an example with its numbers.
            let row = "  agent-0-with-a-long-model-name-0 vs agent-1-with-a-long-model-name-1\n  \
                       harness-0-of-the-evaluation-team, harness-1-of-the-evaluation-team\n      \
                       100  within      85%\n";
            assert!(text.contains(row), "{text}");
            assert!(
                text.contains(
                    "\n  5 comparisons, listed in the JSON report (--json on the command line)\n"
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn harnesses_without_a_version_share_one_line() {
        let unknown = BTreeMap::from([("A".to_owned(), BTreeSet::from([None]))]);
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
    fn a_report_says_why_most_runs_cannot_be_used() {
        let without = |n: usize, why: Option<&str>| Report {
            without_actions: n,
            why_without_actions: why.map(String::from),
            ..report(vec![])
        };
        let text = without(2, Some("the run is odd")).to_string();
        let said = "- 2 completed runs have no usable record of actions and were left out. Most \
                    often, the run is\n  odd.\n";
        assert!(text.ends_with(said), "{text}");
        let text = without(2, None).to_string();
        assert!(text.ends_with("and were left out.\n"), "{text}");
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
                ScoreVerdict::UnitsDiffer,
                "CAN'T TELL. Some of these scores are so much smaller",
            ),
            (
                ScoreVerdict::MissingScores,
                "CAN'T TELL. The gap between their scores may be the same only because runs without",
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
    fn scores_that_cannot_be_compared_leave_the_answer_open() {
        let too_few = |agent: &str| TooFewScores {
            agents: [agent, "B"].map(String::from),
            harnesses: ["X", "Y"].map(String::from),
            tasks: 9,
        };
        let some = |scores, too_few_scores| Report {
            scores,
            too_few_scores,
            ..report(vec![])
        };
        let only = some(vec![], vec![too_few("C")]);
        assert_eq!(only.answer(), Answer::CannotTell);
        let said = "And the differences between their scores?\n\n\
                    CAN'T TELL for 1 comparison (C vs B in X and Y). Fewer than 10 tasks have a \
                    score from both\nagents in both harnesses.\n";
        assert!(only.to_string().contains(said), "{only}");
        let with = |verdict| some(vec![score(verdict)], vec![too_few("C")]);
        let after_a_no = with(ScoreVerdict::Holds);
        assert_eq!(after_a_no.answer(), Answer::CannotTell);
        let text = after_a_no.to_string();
        let open = text
            .find("scores?\n\nCAN'T TELL for 1 comparison (C vs B in X and Y). Fewer")
            .unwrap();
        assert!(
            open < text
                .find("NO for 1 comparison (A vs B in X and Y). The gap")
                .unwrap()
        );
        let after_a_yes = with(ScoreVerdict::ChangesWithHarness);
        assert_eq!(after_a_yes.answer(), Answer::Yes);
        assert_eq!(after_a_yes.to_string().matches("their scores?").count(), 1);
    }

    #[test]
    fn scores_hold_if_even_a_change_at_the_end_of_the_interval_is_small() {
        let judged = |low, high, real, range, mixes_versions| {
            let some = Estimate::new(0.0, 0.1);
            let change = Estimate { low, high, ..some };
            let mut found = ScoreComparison {
                agents: ["A", "B"].map(String::from),
                harnesses: ["X", "Y"].map(String::from),
                tasks: 100,
                means: [[some; 2]; 2],
                gaps: [some; 2],
                change,
                change_with_lost_runs: [change; 2],
                range,
                sizes: [[range; 2]; 2],
                p: 0.5,
                verdict: ScoreVerdict::Unclear,
            };
            found.judge(real, mixes_versions);
            found.verdict
        };
        let verdict = |low, high, real, range| judged(low, high, real, range, false);
        use ScoreVerdict::Unclear;
        assert_eq!(verdict(-0.09, 0.09, false, 1.0), ScoreVerdict::Holds);
        assert_eq!(verdict(-0.1, 0.05, false, 1.0), Unclear);
        assert_eq!(verdict(-0.05, 0.1, false, 1.0), Unclear);
        // On a scale from 0 to 100, a change of 9 points is small as well.
        assert_eq!(verdict(-9.0, 9.0, false, 100.0), ScoreVerdict::Holds);
        assert_eq!(verdict(-11.0, 9.0, false, 100.0), Unclear);
        assert_eq!(
            verdict(0.01, 0.09, true, 1.0),
            ScoreVerdict::ChangesWithHarness
        );
        // What lost runs could do only takes a no back.
        use ScoreVerdict::{ChangesWithHarness, Holds, MissingScores, UnitsDiffer};
        let lost = |lowest, highest| ScoreComparison {
            change_with_lost_runs: [lowest, highest].map(|change| Estimate::new(change, 0.01)),
            change: Estimate::new(0.0, 0.01),
            ..score(Unclear)
        };
        let verdicts = |mut found: ScoreComparison| {
            [(false, false), (false, true), (true, false)].map(|(real, mixed)| {
                found.judge(real, mixed);
                found.verdict
            })
        };
        for lost in [lost(0.0, 0.2), lost(-0.2, 0.0), lost(-0.2, 0.2)] {
            let expected = [MissingScores, Unclear, ChangesWithHarness];
            assert_eq!(verdicts(lost), expected);
        }
        let nothing_lost = || lost(0.0, 0.0);
        let expected = [Holds, Unclear, ChangesWithHarness];
        assert_eq!(verdicts(nothing_lost()), expected);
        // More tasks would not help if the units differ.
        let sized = |size: f64| ScoreComparison {
            sizes: [[1.0, 1.0], [1.0, size]],
            ..nothing_lost()
        };
        let expected = [UnitsDiffer, UnitsDiffer, ChangesWithHarness];
        assert_eq!(verdicts(sized(0.1)), expected);
        for fine in [0.11, 0.0] {
            assert_eq!(verdicts(sized(fine))[0], Holds);
        }
        // Small versions may change the gap in opposite ways.
        let mixed = |real| judged(-0.09, 0.09, real, 1.0, true);
        assert_eq!(mixed(false), Unclear);
        assert_eq!(mixed(true), ScoreVerdict::ChangesWithHarness);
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
