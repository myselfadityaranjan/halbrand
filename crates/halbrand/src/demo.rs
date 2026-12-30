//! Made-up studies whose answers are known, to try Halbrand without recordings of your own.
//!
//! [`Preset`] lists the studies that are meant to be written to disk. The random ones use the
//! generator of `halbrand-math`, so a seed gives the same study on every system.

mod companion;
mod east_west;
mod harness;
mod nine_agents;
mod people;
mod recorder;

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use halbrand_anor::{
    AssignmentRecord, ContextRecord, LabelRecord, ObservationRecord, OutcomeRecord,
};
use halbrand_bundle::{Bundle, BundleError, NewStudy, Trust};
use halbrand_westfold::TrialSplitRow;
use thiserror::Error;

pub use companion::Companion;
pub use east_west::{east_west, EAST_WEST_ACTIONS};
pub use halbrand_anor::DEFAULT_SEED;
pub use harness::{harness, write_traces};
pub use nine_agents::{archive, NineAgents};
pub use people::{Compared, Rhythm, Rhythms};

/// The largest seed that `study.toml` can hold.
pub const LARGEST_SEED: u64 = i64::MAX as u64;

/// Why a made-up study could not be made.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DemoError {
    /// No study has this name.
    #[error("there is no made-up study called '{0}'; there are {names}", names = names())]
    UnknownPreset(String),
    /// A seed was given to a study without chance.
    #[error("nothing in '{0}' is random, so a seed would change nothing; leave the seed out")]
    NotRandom(Preset),
    /// `study.toml` cannot hold this seed.
    #[error("a seed is a whole number from 0 to {LARGEST_SEED} (got {0})")]
    LargeSeed(u64),
    /// There is no study with this many agents.
    #[error("a made-up study can list 3, 7 or 9 agents, not {0}")]
    AgentCount(String),
    /// Something is already in the folder for the traces.
    #[error("{} already exists and is not an empty folder", .0.display())]
    NotEmpty(PathBuf),
    /// A trace could not be written.
    #[error("{}: {error}", .path.display())]
    Io {
        /// The file or folder that is the problem.
        path: PathBuf,
        /// What the system said.
        error: std::io::Error,
    },
    /// The study could not be written.
    #[error(transparent)]
    Bundle(#[from] BundleError),
}

/// The file and the records of a made-up study.
#[derive(Debug, Clone, PartialEq)]
pub struct MadeUpStudy {
    /// The name of this version of the study.
    pub revision: &'static str,
    /// The content of `study.toml`.
    pub study_toml: String,
    /// The runs that were planned, and how each ended.
    pub assignments: Vec<AssignmentRecord>,
    /// What happened in each run, one action at a time.
    pub observations: Vec<ObservationRecord>,
    /// The task and the conditions of each run.
    pub context: Vec<ContextRecord>,
    /// Which agent each run is from.
    pub labels: Vec<LabelRecord>,
    /// Empty if the plan is to decide.
    pub splits: Vec<TrialSplitRow>,
    /// Empty if nobody measured how well the agents did.
    pub outcomes: Vec<OutcomeRecord>,
}

impl MadeUpStudy {
    fn new(revision: &'static str, study_toml: String) -> Self {
        Self {
            revision,
            study_toml,
            assignments: Vec::new(),
            observations: Vec::new(),
            context: Vec::new(),
            labels: Vec::new(),
            splits: Vec::new(),
            outcomes: Vec::new(),
        }
    }

    /// Writes the study into a new or empty folder.
    pub fn write(&self, folder: impl Into<PathBuf>) -> Result<Bundle, BundleError> {
        let new = NewStudy {
            revision: self.revision,
            owner: "local-researcher",
            scope: "research_only",
        };
        let bundle = Bundle::create(folder, &self.study_toml, new)?;
        bundle.write_assignments(&self.assignments)?;
        bundle.write_observations(&self.observations)?;
        bundle.write_context(&self.context)?;
        bundle.write_labels(&self.labels, Trust::default())?;
        if !self.splits.is_empty() {
            bundle.write_splits(&self.splits, None)?;
        }
        if !self.outcomes.is_empty() {
            bundle.write_outcomes(&self.outcomes)?;
        }
        Ok(bundle)
    }
}

/// A made-up study by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Preset {
    /// Four coding agents in two harnesses, for `halbrand check`. See [`harness`].
    Harness,
    /// Two agents who do the same things in another order. See [`Companion`].
    Companion,
    /// Nine agents and three outsiders under three runners. See [`NineAgents`].
    NineAgents,
}

impl Preset {
    /// All of them, with the one to start with first.
    pub const ALL: [Self; 3] = [Self::Harness, Self::Companion, Self::NineAgents];

    /// The name that `halbrand demo` knows it by.
    pub fn name(self) -> &'static str {
        match self {
            Self::Harness => "harness",
            Self::Companion => "companion",
            Self::NineAgents => "nine_agents",
        }
    }

    /// Whether another seed gives another study.
    pub fn is_random(self) -> bool {
        match self {
            Self::Harness | Self::NineAgents => true,
            Self::Companion => false,
        }
    }

    /// Makes the study. Without a seed, it is [`DEFAULT_SEED`] where one is needed.
    pub fn study(self, seed: Option<u64>) -> Result<MadeUpStudy, DemoError> {
        if seed.is_some() && !self.is_random() {
            return Err(DemoError::NotRandom(self));
        }
        let seed = seed.unwrap_or(DEFAULT_SEED);
        match self {
            Self::Harness => harness(seed),
            Self::Companion => Ok(Companion::default().study()),
            Self::NineAgents => NineAgents::default().study(seed),
        }
    }
}

impl fmt::Display for Preset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Preset {
    type Err = DemoError;

    fn from_str(name: &str) -> Result<Self, DemoError> {
        let found = Self::ALL.into_iter().find(|preset| preset.name() == name);
        found.ok_or_else(|| DemoError::UnknownPreset(name.to_owned()))
    }
}

fn names() -> String {
    Preset::ALL.map(|preset| format!("'{preset}'")).join(", ")
}

/// Makes a made-up study and writes it into a new or empty folder.
pub fn write(
    preset: Preset,
    seed: Option<u64>,
    folder: impl AsRef<Path>,
) -> Result<Bundle, DemoError> {
    // Say that the place is taken before doing any work.
    Bundle::check_is_free(folder.as_ref())?;
    Ok(preset.study(seed)?.write(folder.as_ref())?)
}

fn checked(seed: u64) -> Result<u64, DemoError> {
    match seed {
        0..=LARGEST_SEED => Ok(seed),
        _ => Err(DemoError::LargeSeed(seed)),
    }
}

/// A `study.toml` for 3, 7 or 9 made-up agents called `agent-01` and so on.
pub fn study_toml(agents: usize, seed: u64) -> Result<String, DemoError> {
    if ![3, 7, 9].contains(&agents) {
        return Err(DemoError::AgentCount(agents.to_string()));
    }
    let seed = checked(seed)?;
    let candidates: Vec<String> = (1..=agents).map(|i| format!("agent-{i:02}")).collect();
    Ok(format!(
        r#"version = 1
recipe = "agent"
claim = "model_family"
candidates = {candidates:?}
vary = ["runner", "application_family"]
group_by = ["application_family", "task_lineage"]
views = ["counts_v1", "counts_bit_v1", "path_v1", "order_v1"]
cutoffs_ms = [450, 800]
primary = "path_v1@800"
outside_candidate_test = true
seed = {seed}

[audit]
min_complete_blocks = 1
max_known_errors = 0
max_outside_names = 0
solver_width_cap = 16
"#
    ))
}
