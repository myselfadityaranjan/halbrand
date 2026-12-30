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
mod flips;
mod page;
mod report;
mod results;
mod tasks;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use behaviour::{Behaviour, Change, ToldApart, Verdict as BehaviourVerdict};
pub use fair::Unfair;
pub use report::{Answer, Comparison, Report};
pub use results::{ChangedTask, Outcome, Results, Unknown, Verdict};

use crate::check::{Effort, Study};
use crate::runs::{CheckError, Measure, Run, Shape};
use tasks::Tasks;

/// A loss of 5 points in the solve rate is accepted, unless the caller says otherwise.
pub const USUAL_MARGIN: f64 = 0.05;

/// The runs of two versions of one agent, and what to ask about them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Versions {
    pub old: Vec<Run>,
    pub new: Vec<Run>,
    pub measures: Vec<Measure>,
    /// What the cutoffs count, such as "steps" or "ms".
    pub unit: String,
    /// The largest loss that is still accepted, as a share of the range of scores.
    pub margin: f64,
    /// Whether tasks or repeats were left out on purpose. Otherwise, a run that is not there may be
    /// one that failed.
    pub partial: bool,
    /// Whether a new version of the harness is part of the change.
    pub with_harness: bool,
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
            partial: false,
            with_harness: false,
            seed: 0,
        }
    }
}

impl Versions {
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

/// One version of the agent, and what became of its runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    pub agent: String,
    /// The versions of each harness it ran in. `None` stands for runs that do not say.
    pub harnesses: BTreeMap<String, BTreeSet<Option<String>>>,
    pub tasks: usize,
    pub runs: usize,
    /// Runs that did not end normally and have no score. They count as failed.
    pub crashed: usize,
    /// Runs that ended normally and have no recorded actions.
    pub without_actions: usize,
}

impl Version {
    fn new(which: &'static str, runs: &[Run]) -> Result<Self, CheckError> {
        let wrong = |detail: String| Err(CheckError::Version { which, detail });
        let agents: BTreeSet<&str> = runs.iter().map(|r| r.agent.as_str()).collect();
        let agent = match Vec::from_iter(&agents)[..] {
            [] => return wrong("has no runs".into()),
            [one] => one.to_string(),
            _ => {
                let names = Vec::from_iter(agents).join(", ");
                return wrong(format!(
                    "holds runs of several agents ({names}); choose one"
                ));
            }
        };
        let mut harnesses: BTreeMap<String, BTreeSet<Option<String>>> = BTreeMap::new();
        for run in runs {
            let versions = harnesses.entry(run.harness.clone()).or_default();
            versions.insert(run.harness_version.clone());
        }
        let count = |of: fn(&Run) -> bool| runs.iter().filter(|run| of(run)).count();
        Ok(Self {
            agent,
            harnesses,
            tasks: runs.iter().map(|r| &r.task).collect::<BTreeSet<_>>().len(),
            runs: runs.len(),
            crashed: count(|r| !r.completed && r.score.is_none()),
            without_actions: count(|r| r.completed && r.actions.is_empty()),
        })
    }
}

/// Says whether the new version gets worse results than the old one, and whether it acts
/// differently.
pub fn compare(versions: Versions, effort: Effort) -> Result<Report, CheckError> {
    let Versions {
        mut old,
        mut new,
        measures,
        unit,
        margin,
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
    let mut shape = Shape::new(&measures);
    for (index, run) in old.iter().chain(&new).enumerate() {
        shape.check(index, run)?;
    }
    let versions = [Version::new("old", &old)?, Version::new("new", &new)?];
    if versions.iter().any(|v| v.harnesses.len() > 1) {
        // A run is only compared with runs in the same harness.
        for run in old.iter_mut().chain(&mut new) {
            run.task = format!("{} in {}", run.task, run.harness);
        }
    }
    let tasks: Tasks = tasks::by_task([&old, &new]);
    let sides = versions.each_ref();
    let comparison = match fair::unfair(sides, &tasks, partial, with_harness) {
        Some(unfair) => Err(unfair),
        None => {
            let (results, unknown) = results::results(&tasks, margin, partial);
            Ok(Comparison {
                results,
                unknown,
                behaviour: behaviour::behaviour(&tasks, &measures, effort, seed),
                cost: behaviour::cost(&tasks, seed),
                harness_changes: fair::harness_changes(sides),
                partial,
                unit,
            })
        }
    };
    let [old, new] = versions;
    Ok(Report {
        old,
        new,
        comparison,
    })
}
