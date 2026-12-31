//! From recorded trials to the runs that a check compares.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::{AssessmentState, ObservationRecord, SourceGranularity};
use halbrand_gil::{ExtractOptions, Extractor, GilResult, ViewKind};
use halbrand_ithil::{replay_trial, ReplayConfig, ReplaySummary};
use rayon::prelude::*;
use serde::Deserialize;

use crate::check::Study;
use crate::runs::{CheckError, Measure, Run};

/// The recorded trials of a study, and what to ask about them.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trials {
    /// Every two of these are compared.
    pub agents: Vec<String>,
    /// What to look at in each run, such as "counts_v1".
    pub views: Vec<String>,
    /// How much of each run to look at, in `unit`. Each view is taken at each of these.
    pub cutoffs: Vec<i64>,
    /// What the cutoffs count, such as "steps" or "ms".
    pub unit: String,
    /// How the views read the actions.
    pub extract: ExtractOptions,
    /// The recorded runs of all agents.
    pub trials: Vec<Trial>,
    /// Tasks that are kept for a later test and are not among the trials.
    #[serde(default)]
    pub tasks_held_back: usize,
    /// How many tasks the groups hold, if the study names groups of related tasks.
    #[serde(default)]
    pub tasks_in_groups: Option<usize>,
    /// Makes the division of the tasks repeatable.
    pub seed: u64,
}

/// One run of an agent on a task, as it was recorded.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trial {
    /// The name of the run. Its events carry the same one.
    pub trial_id: String,
    /// The agent.
    pub agent: String,
    /// The harness that it ran in.
    pub harness: String,
    /// The version of the harness, or none if the run does not say it.
    #[serde(default)]
    pub harness_version: Option<String>,
    /// Runs are compared with runs of the same task, under the same conditions.
    pub task: String,
    /// The whole task, if `task` stands for one round of it, such as the second run of each agent.
    /// Two versions of a harness are compared on whole tasks, because they can have different rounds.
    #[serde(default)]
    pub repeat_of: Option<String>,
    /// Tasks that are related to each other share a group, which counts once.
    pub group: String,
    /// Whether the run ended normally and all of its events were kept.
    pub completed: bool,
    /// How well the run did, if that is known. It counts even if the run is not `completed`, so
    /// leave it out if something other than the agent ended the run.
    #[serde(default)]
    pub score: Option<f64>,
    /// What the run cost in US dollars, if that is known.
    #[serde(default)]
    pub cost_usd: Option<f64>,
    /// How much was recorded. The order of the events may be missing.
    pub source_granularity: SourceGranularity,
    /// The events of the run, in any order.
    pub observations: Vec<ObservationRecord>,
}

impl Trials {
    /// Measures every trial with every view at every cutoff.
    pub fn measure(self) -> Result<Study, CheckError> {
        let views: Vec<(ViewKind, Extractor)> = self
            .views
            .iter()
            .map(|name| {
                let kind = ViewKind::parse(name)?;
                Ok((kind, Extractor::new(kind, &self.extract)?))
            })
            .collect::<GilResult<_>>()
            .map_err(|e| CheckError::Settings(e.to_string()))?;
        if views.iter().any(|(kind, _)| kind.uses_vocabulary()) {
            check_vocabulary(&self.trials, &self.extract.vocabulary)?;
        }
        let measures = self.views.iter().flat_map(|view| {
            self.cutoffs.iter().map(|&cutoff| Measure {
                view: view.clone(),
                cutoff,
            })
        });
        let measures = measures.collect();
        let runs: Vec<Result<Run, CheckError>> = self
            .trials
            .into_par_iter()
            .map(|trial| {
                let Seen {
                    features,
                    lengths,
                    unusable,
                } = seen(&trial, &views, &self.cutoffs, &self.unit)?;
                let actions = match features.iter().any(Option::is_some) {
                    true => actions(&trial),
                    false => BTreeMap::new(),
                };
                Ok(Run {
                    agent: trial.agent,
                    harness: trial.harness,
                    harness_version: trial.harness_version,
                    task: trial.task,
                    repeat_of: trial.repeat_of,
                    group: trial.group,
                    completed: trial.completed,
                    features,
                    score: trial.score,
                    cost_usd: trial.cost_usd,
                    actions,
                    lengths,
                    unusable,
                })
            })
            .collect();
        Ok(Study {
            // The first bad trial is the one that is named, whichever thread found one first.
            runs: runs.into_iter().collect::<Result<_, _>>()?,
            agents: self.agents,
            measures,
            unit: self.unit,
            tasks_held_back: self.tasks_held_back,
            tasks_in_groups: self.tasks_in_groups,
            seed: self.seed,
        })
    }
}

/// What the measures see of a trial.
#[derive(Clone)]
struct Seen {
    /// One vector for each view and cutoff, or none where the view needs an order that the trial does
    /// not have.
    features: Vec<Option<Vec<f64>>>,
    /// The number of actions behind each vector.
    lengths: Vec<u64>,
    /// Why there is no vector although there are events.
    unusable: Option<String>,
}

/// There is no vector if no view found usable actions, because runs that did nothing look alike and
/// must not count as agents that act alike. Nor is there one if the record contradicts itself.
fn seen(
    trial: &Trial,
    views: &[(ViewKind, Extractor)],
    cutoffs: &[i64],
    unit: &str,
) -> Result<Seen, CheckError> {
    let nothing = Seen {
        features: vec![None; views.len() * cutoffs.len()],
        lengths: Vec::new(),
        unusable: None,
    };
    if !trial.completed || trial.observations.is_empty() {
        return Ok(nothing);
    }
    let unusable = |why: String| Seen {
        unusable: Some(why),
        ..nothing.clone()
    };
    let (mut found, mut acted, mut silence) = (nothing.clone(), false, None);
    for (c, &cutoff) in cutoffs.iter().enumerate() {
        let replay = replay(trial, cutoff)?;
        if replay.state == AssessmentState::Degraded {
            let why = "the run has different events with the same number (`seq`)";
            return Ok(unusable(why.to_owned()));
        }
        found.lengths.push(replay.visible_events().len() as u64);
        let ordered = replay.source_granularity == SourceGranularity::EventStream;
        for (v, (kind, extractor)) in views.iter().enumerate() {
            if kind.requires_adjacency() && !ordered {
                continue;
            }
            let view = extractor
                .row(&replay)
                .map_err(|e| refused(trial, e.to_string()))?;
            acted |= view.state == AssessmentState::Issued;
            silence = view.reason;
            let known = view.values.iter().zip(&view.validity_mask);
            let values = known.map(|(value, known)| if *known { *value } else { 0.0 });
            found.features[v * cutoffs.len() + c] = Some(values.collect());
        }
    }
    // The measures go through all cutoffs of one view, and then through those of the next one.
    found.lengths = found.lengths.repeat(views.len());
    if acted {
        return Ok(found);
    }
    let is_late = found.lengths.iter().all(|seen| *seen == 0);
    Ok(unusable(match (is_late, silence) {
        (true, _) => {
            let last = cutoffs.iter().max().copied().unwrap_or_default();
            format!("the run has no action in the first {last} {unit}, counted from its start")
        }
        (_, Some(reason)) => format!("the views see nothing in the run ({reason})"),
        _ => "the views need the order of its events, which was not recorded".to_owned(),
    }))
}

/// How often the whole run did each kind of action. An event that was sent twice counts once.
///
/// There is nothing if parts of the run cannot be read. That is no error, because a malformed event
/// after the last cutoff must not stop a check that never looks at it.
fn actions(trial: &Trial) -> BTreeMap<String, u64> {
    let mut found = BTreeMap::new();
    let whole = replay(trial, i64::MAX).ok();
    let whole = whole.filter(|whole| whole.state != AssessmentState::Degraded);
    for event in whole.iter().flat_map(ReplaySummary::visible_events) {
        *found.entry(event.event_kind.clone()).or_default() += 1;
    }
    found
}

fn replay(trial: &Trial, cutoff: i64) -> Result<ReplaySummary, CheckError> {
    let config = ReplayConfig {
        source_granularity: trial.source_granularity,
        ..ReplayConfig::at_cutoff(cutoff)
    };
    replay_trial(&trial.trial_id, &trial.observations, &config)
        .map_err(|e| refused(trial, e.to_string()))
}

fn refused(trial: &Trial, detail: String) -> CheckError {
    CheckError::Trial {
        trial_id: trial.trial_id.clone(),
        detail,
    }
}

/// Views that count listed actions see nothing if none of the recorded ones is listed.
fn check_vocabulary(trials: &[Trial], vocabulary: &[String]) -> Result<(), CheckError> {
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for event in trials.iter().flat_map(|t| &t.observations) {
        *kinds.entry(event.event_kind.as_str()).or_default() += 1;
    }
    if kinds.is_empty() || vocabulary.iter().any(|v| kinds.contains_key(v.as_str())) {
        return Ok(());
    }
    let mut most: Vec<(&str, usize)> = kinds.into_iter().collect();
    most.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let seen: BTreeSet<&str> = most.iter().take(12).map(|(kind, _)| *kind).collect();
    Err(CheckError::Settings(format!(
        "the action vocabulary ({}) matches none of the recorded events ({}); list the actions to \
         count under [extract] vocabulary in study.toml",
        vocabulary.join(", "),
        seen.into_iter().collect::<Vec<_>>().join(", ")
    )))
}
