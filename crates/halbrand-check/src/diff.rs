//! Compares two versions of one agent: is the new one worse, and does it act differently?
//!
//! ```
//! use halbrand_check::diff::{compare, Answer, Versions};
//! use halbrand_check::{Effort, Run};
//!
//! // 100 tasks. The old version solves all of them, and the new one fails in every fifth.
//! let run = |agent: &str, task: usize, solved: bool| Run {
//!     agent: agent.into(),
//!     harness: "mini".into(),
//!     task: format!("task-{task}"),
//!     group: format!("task-{task}"),
//!     score: Some(f64::from(solved)),
//!     ..Run::default()
//! };
//! let report = compare(
//!     Versions {
//!         old: (0..100).map(|task| run("v1", task, true)).collect(),
//!         new: (0..100).map(|task| run("v2", task, task % 5 > 0)).collect(),
//!         ..Versions::default()
//!     },
//!     Effort::default(),
//! )?;
//! assert_eq!(report.answer(), Answer::Worse);
//! println!("{report}");
//! # Ok::<(), halbrand_check::CheckError>(())
//! ```

mod behaviour;
mod change;
mod fair;
mod halves;
mod page;
mod report;
mod results;
mod shuffles;
mod tasks;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use behaviour::{Behaviour, Change, ToldApart, Verdict as BehaviourVerdict};
pub use fair::Unfair;
pub use report::{Answer, Comparison, Report};
pub use results::{ChangedTask, Outcome, Range, Results, Unknown, Verdict};

use crate::check::{Effort, Study};
use crate::runs::{shown, too_large, CheckError, Measure, Run, Shape};
use crate::trials::Trials;
use crate::watch::{unwatched, Watch, Work};
use tasks::Tasks;

/// A loss of 5 points in the solve rate is accepted, unless the caller says otherwise.
pub const USUAL_MARGIN: f64 = 0.05;

/// The runs of two versions of one agent, and what to ask about them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Versions {
    /// The runs of the old version. All of them name one agent.
    pub old: Vec<Run>,
    /// The runs of the new version.
    pub new: Vec<Run>,
    /// What was looked at in each run, one entry for each table of features.
    pub measures: Vec<Measure>,
    /// What the cutoffs count, such as "steps" or "ms".
    pub unit: String,
    /// The largest loss that is still accepted, as a share of the range of scores.
    pub margin: f64,
    /// The lowest and the highest score that a run can have. If you leave it out, that is from 0 to
    /// 1, or as far as the scores of these runs go.
    pub scores: Option<[f64; 2]>,
    /// Whether tasks or repeats were left out on purpose. Otherwise, a run that is not there may be
    /// one that failed.
    pub partial: bool,
    /// Whether another version of the harness is part of the change. Otherwise, a run is only compared
    /// with runs of the same task in the same one.
    pub with_harness: bool,
    /// Makes the division of the tasks repeatable.
    pub seed: u64,
}

impl Default for Versions {
    fn default() -> Self {
        Self {
            old: Vec::new(),
            new: Vec::new(),
            measures: Vec::new(),
            unit: "steps".into(),
            margin: USUAL_MARGIN,
            scores: None,
            partial: false,
            with_harness: false,
            seed: 0,
        }
    }
}

impl Versions {
    /// The runs of two studies, which are measured in the same way.
    pub fn measure(old: Trials, new: Trials) -> Result<Self, CheckError> {
        // Otherwise, the same number could stand for different actions.
        if old.extract != new.extract {
            return Err(CheckError::Settings(
                "the two studies measure runs differently; give both the same [extract] settings \
                 in study.toml"
                    .into(),
            ));
        }
        Self::of(old.measure()?, new.measure()?)
    }

    /// The runs of two studies that were measured in the same way.
    pub fn of(old: Study, new: Study) -> Result<Self, CheckError> {
        if (&old.measures, &old.unit) != (&new.measures, &new.unit) {
            return Err(CheckError::Settings(
                "the two studies measure runs differently; give both the same views and cutoffs in \
                 study.toml"
                    .into(),
            ));
        }
        Ok(Self {
            old: old.runs,
            new: new.runs,
            measures: new.measures,
            unit: new.unit,
            seed: new.seed,
            ..Self::default()
        })
    }
}

/// How many runs were in one version of a harness. `None` stands for runs that do not say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HarnessRuns {
    /// The version of the harness.
    pub version: Option<String>,
    /// How many runs there are.
    pub runs: usize,
}

/// One version of the agent, and what became of the runs that are compared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    /// The agent.
    pub agent: String,
    /// The harnesses it ran in, with the versions of each.
    pub harnesses: BTreeMap<String, Vec<HarnessRuns>>,
    /// Its tasks. A task that it ran in several harnesses counts once.
    pub tasks: usize,
    /// Its runs.
    pub runs: usize,
    /// The fewest and the most runs of a task in one harness, among those that it ran at all.
    pub runs_per_task: [usize; 2],
    /// Runs that did not end normally and have no score. They count as not solved.
    pub crashed: usize,
    /// Runs that ended normally and have no recorded actions.
    pub without_actions: usize,
}

impl Version {
    fn new(agent: String, runs: &[Run]) -> Self {
        let mut harnesses: BTreeMap<&str, BTreeMap<Option<&str>, usize>> = BTreeMap::new();
        let mut repeats: BTreeMap<[&str; 2], usize> = BTreeMap::new();
        for run in runs {
            let versions = harnesses.entry(&run.harness).or_default();
            *versions.entry(run.harness_version.as_deref()).or_default() += 1;
            *repeats.entry([&run.harness, &run.task]).or_default() += 1;
        }
        let in_version = |(version, runs): (Option<&str>, usize)| HarnessRuns {
            version: version.map(String::from),
            runs,
        };
        let harnesses = harnesses.into_iter().map(|(harness, versions)| {
            let runs = versions.into_iter().map(in_version).collect();
            (harness.to_string(), runs)
        });
        let repeats = || repeats.values().copied();
        let count = |of: fn(&Run) -> bool| runs.iter().filter(|run| of(run)).count();
        Self {
            agent,
            harnesses: harnesses.collect(),
            tasks: runs.iter().map(|r| &r.task).collect::<BTreeSet<_>>().len(),
            runs: runs.len(),
            runs_per_task: [repeats().min(), repeats().max()].map(Option::unwrap_or_default),
            crashed: count(|r| !r.completed && r.score.is_none()),
            without_actions: count(|r| r.completed && r.actions.is_empty()),
        }
    }
}

/// The name of the agent whose runs these are.
fn agent(which: &'static str, runs: &[Run]) -> Result<String, CheckError> {
    let agents: BTreeSet<&str> = runs.iter().map(|r| r.agent.as_str()).collect();
    let names: Vec<String> = agents.iter().map(|agent| shown(agent)).collect();
    match Vec::from_iter(agents)[..] {
        [one] => Ok(one.into()),
        [] => Err(CheckError::Version {
            which,
            detail: "has no runs".into(),
        }),
        ref many => Err(CheckError::SeveralAgents {
            which,
            agents: many.iter().map(|name| (*name).to_owned()).collect(),
            listed: page::listed(&names),
        }),
    }
}

/// What is wrong with a run that has the right shape.
fn problem(run: &Run, scores: Option<[f64; 2]>) -> Option<String> {
    if run.task.is_empty() {
        return Some("it does not say which task it is for".into());
    }
    let ([lowest, highest], score) = (scores?, run.score?);
    let inside = lowest <= score && score <= highest;
    (!inside).then(|| format!("the score is {score}, but scores go from {lowest} to {highest}"))
}

/// Says whether the new version gets worse results than the old one, and whether it acts
/// differently.
pub fn compare(versions: Versions, effort: Effort) -> Result<Report, CheckError> {
    unwatched(|watch| compare_watched(versions, effort, watch))
}

/// Like [`compare`], for somebody who may stop it, or wants to know how far it is.
pub fn compare_watched(
    versions: Versions,
    effort: Effort,
    watch: Watch,
) -> Result<Report, CheckError> {
    let Versions {
        mut old,
        mut new,
        measures,
        unit,
        margin,
        scores,
        partial,
        with_harness,
        seed,
    } = versions;
    if !(margin > 0.0 && margin < 1.0) {
        return Err(CheckError::Settings(format!(
            "the margin is a share of the range of scores, so it must be between 0 and 1, not \
             {margin}"
        )));
    }
    let mut ends = scores.into_iter().flatten();
    if let Some(problem) = ends.find_map(|end| too_large("one end of the range of scores", end)) {
        return Err(CheckError::Settings(problem));
    }
    if scores.is_some_and(|[lowest, highest]| !(highest - lowest).is_finite() || lowest >= highest)
    {
        return Err(CheckError::Settings(
            "the lowest score must be smaller than the highest one".into(),
        ));
    }
    let mut shape = Shape::new(&measures);
    for (which, runs) in [("old", &mut old), ("new", &mut new)] {
        let all = runs.len();
        for (index, run) in runs.iter_mut().enumerate() {
            if let Some(detail) = shape.problem(run).or_else(|| problem(run, scores)) {
                let task = match run.task.as_str() {
                    "" => String::new(),
                    task => format!(" (task {})", shown(task)),
                };
                let run = format!("{} of {all} in the {which} version{task}", index + 1);
                return Err(CheckError::Malformed { run, detail });
            }
            if run.group.is_empty() {
                run.group.clone_from(&run.task);
            }
        }
    }
    let [old_agent, new_agent] = [agent("old", &old)?, agent("new", &new)?];
    let left_out = fair::leave_out_other_harnesses([&mut old, &mut new]);
    let versions = [Version::new(old_agent, &old), Version::new(new_agent, &new)];
    if versions.iter().any(|v| v.harnesses.len() > 1) {
        // A run is only compared with runs in the same harness.
        for run in old.iter_mut().chain(&mut new) {
            run.task = format!("{} in {}", run.task, run.harness);
        }
    }
    // The actions and the costs are shuffled, and the actions are learned.
    let (on_actions, on_costs) = (shuffles::PARTS + effort.rounds(), shuffles::PARTS);
    let work = Work::new(watch, on_actions + on_costs);
    let comparison = left_out.and_then(|other_harnesses| {
        let tasks: Tasks = tasks::by_task([&old, &new], with_harness);
        let sides = versions.each_ref();
        if let Some(unfair) = fair::unfair(sides, &tasks, partial) {
            return Err(unfair);
        }
        let (results, unknown) = results::results(&tasks, scores, margin, partial, seed);
        Ok(Comparison {
            results,
            unknown,
            behaviour: behaviour::behaviour(
                &tasks,
                &measures,
                effort,
                seed,
                &work.parts(on_actions),
            ),
            cost: behaviour::cost(&tasks, seed, &work.parts(on_costs)),
            harness_changes: match with_harness {
                true => fair::harness_changes(sides),
                false => BTreeMap::new(),
            },
            other_harnesses,
            look_alike: fair::same_runs(&tasks),
            partial,
            unit,
        })
    });
    if work.is_stopped() {
        return Err(CheckError::Stopped);
    }
    work.all_done();
    let [old, new] = versions;
    Ok(Report {
        old,
        new,
        comparison,
    })
}
