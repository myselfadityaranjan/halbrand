//! Which planned trials a view can use, and the tables that they make.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::{InputKind, VocabularyCoverage};
use crate::error::{invalid, EstelError, EstelResult};
use crate::table::{FrontierTable, Groups};

/// A development trial as it was planned, whatever came of it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedTrial {
    /// The run.
    pub trial_id: String,
    /// Its task.
    pub block_id: String,
    /// The agent behind it, if anyone recorded that.
    pub label: Option<String>,
    /// The harness.
    pub runner: String,
    /// The condition.
    pub condition: String,
    /// `completed`, or what happened instead.
    pub terminal_status: String,
    /// How many of its events the recorder lost.
    pub dropped_events: u64,
}

/// What a view shows of one trial. Other fields of a feature view are ignored.
#[derive(Debug, Clone, Deserialize)]
pub struct TrialView {
    /// `issued` if the view has a result for this run, and what is wrong otherwise.
    pub state: String,
    /// Why there is no result, as a code.
    pub reason: Option<String>,
    /// The evidence as readable text.
    pub exact_key: Option<String>,
    /// The valid numbers, written as text.
    pub input_key: Option<String>,
}

/// A place in the design, which can hold several runs: block, agent, harness and condition.
type Slot<'a> = (&'a str, &'a str, &'a str, &'a str);

impl PlannedTrial {
    fn slot(&self) -> Option<Slot<'_>> {
        let label = self.label.as_deref()?;
        Some((&self.block_id, label, &self.runner, &self.condition))
    }
}

/// Why a trial can be neither named nor learned from, or None if it can.
pub fn why_unusable(
    terminal_status: &str,
    dropped_events: u64,
    view: &TrialView,
) -> Option<String> {
    if terminal_status != "completed" {
        return Some(terminal_status.to_string());
    }
    if dropped_events > 0 {
        return Some(format!("dropped_{dropped_events}_events"));
    }
    if view.state != "issued" || view.exact_key.is_none() {
        let reason = view.reason.as_ref().filter(|reason| !reason.is_empty());
        return Some(reason.unwrap_or(&view.state).clone());
    }
    None
}

/// What the study planned, before any view decides which trials have evidence.
pub(super) struct Design<'a> {
    pub known: &'a [PlannedTrial],
    pub blocks: BTreeSet<&'a str>,
    /// For each block, the combinations of agent, harness and condition that nobody planned.
    unplanned: BTreeMap<&'a str, Vec<String>>,
}

impl<'a> Design<'a> {
    pub fn new(known: &'a [PlannedTrial], candidates: &[String]) -> EstelResult<Self> {
        if known.is_empty() {
            return Err(EstelError::NoKnownTrials);
        }
        let planned: BTreeSet<Slot> = known.iter().filter_map(PlannedTrial::slot).collect();
        let runners: BTreeSet<&str> = planned.iter().map(|slot| slot.2).collect();
        let conditions: BTreeSet<&str> = planned.iter().map(|slot| slot.3).collect();
        let blocks: BTreeSet<&str> = known.iter().map(|t| t.block_id.as_str()).collect();
        let mut unplanned: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for &block in &blocks {
            for candidate in candidates {
                for &runner in &runners {
                    for &condition in &conditions {
                        if !planned.contains(&(block, candidate, runner, condition)) {
                            let slot =
                                format!("slot_not_assigned:{candidate}/{runner}/{condition}");
                            unplanned.entry(block).or_default().push(slot);
                        }
                    }
                }
            }
        }
        Ok(Self {
            known,
            blocks,
            unplanned,
        })
    }

    pub fn labels(&self) -> Vec<Option<&'a str>> {
        self.known.iter().map(|t| t.label.as_deref()).collect()
    }
}

/// The two keys of a trial that can be used.
#[derive(Clone, Copy)]
pub(super) struct Keys<'a> {
    exact: &'a str,
    input: &'a str,
}

impl<'a> Keys<'a> {
    fn of(trial: &PlannedTrial, view: &'a TrialView) -> Result<Self, String> {
        match why_unusable(&trial.terminal_status, trial.dropped_events, view) {
            Some(why) => Err(why),
            None => Ok(Self {
                exact: view.exact_key.as_deref().ok_or("no_key")?,
                input: view.input_key.as_deref().ok_or("no_input_key")?,
            }),
        }
    }

    fn get(&self, kind: InputKind) -> &'a str {
        match kind {
            InputKind::ExactKey => self.exact,
            InputKind::FeatureVector => self.input,
        }
    }
}

/// What one view shows of the planned trials.
pub(super) struct Evidence<'a> {
    pub design: &'a Design<'a>,
    /// In the order of the planned trials.
    known: Vec<Result<Keys<'a>, String>>,
    outsiders: BTreeMap<&'a str, Option<Keys<'a>>>,
    /// Blocks that no rule can complete, and why.
    pub incomplete: BTreeMap<String, Vec<String>>,
    /// Trials that cannot be used but are not missed, because another run of the same agent, task,
    /// harness and condition can. With the reason for each.
    pub failed_repeats: BTreeMap<&'a str, String>,
    pub vocabulary: Option<&'a VocabularyCoverage>,
}

impl<'a> Evidence<'a> {
    pub fn new(
        design: &'a Design<'a>,
        outsiders: &'a [PlannedTrial],
        views: &'a BTreeMap<String, TrialView>,
        vocabulary: Option<&'a VocabularyCoverage>,
    ) -> EstelResult<Self> {
        let look = |trial: &PlannedTrial| match views.get(&trial.trial_id) {
            Some(view) => Ok(Keys::of(trial, view)),
            None => invalid(format!(
                "a view says nothing about trial '{}'",
                trial.trial_id
            )),
        };
        let known: Vec<_> = design.known.iter().map(look).collect::<EstelResult<_>>()?;
        let outsiders = outsiders
            .iter()
            .map(|trial| Ok((trial.trial_id.as_str(), look(trial)?.ok())))
            .collect::<EstelResult<_>>()?;

        let owned = |(block, why): (&&str, &Vec<String>)| ((*block).to_string(), why.clone());
        let mut incomplete: BTreeMap<String, Vec<String>> =
            design.unplanned.iter().map(owned).collect();
        let trials = || design.known.iter().zip(&known);
        let usable = trials().filter(|(_, keys)| keys.is_ok());
        let met: BTreeSet<Slot> = usable.filter_map(|(trial, _)| trial.slot()).collect();
        let mut failed_repeats = BTreeMap::new();
        for (trial, keys) in trials() {
            let why = match (keys, &trial.label) {
                (Err(why), _) => why,
                (Ok(_), None) => "no_label",
                (Ok(_), Some(_)) => continue,
            };
            let why = format!("{why}:{}", trial.trial_id);
            if trial.slot().is_some_and(|slot| met.contains(&slot)) {
                failed_repeats.insert(trial.trial_id.as_str(), why);
            } else {
                incomplete
                    .entry(trial.block_id.clone())
                    .or_default()
                    .push(why);
            }
        }
        Ok(Self {
            design,
            known,
            outsiders,
            incomplete,
            failed_repeats,
            vocabulary,
        })
    }

    pub fn known_usable(&self) -> usize {
        let known = self.known.iter().zip(self.design.known);
        known
            .filter(|(keys, trial)| keys.is_ok() && trial.label.is_some())
            .count()
    }

    /// Why no known trial can be used, if none can: the most frequent reason.
    pub fn nothing_usable(&self) -> Option<String> {
        (self.known_usable() == 0).then(|| {
            most_frequent(self.reasons())
                .unwrap_or("no_label")
                .to_string()
        })
    }

    /// For each known trial that cannot be used, why.
    fn reasons(&self) -> impl Iterator<Item = &str> {
        let known = self.known.iter().zip(self.design.known);
        known.filter_map(|(keys, trial)| match keys {
            Err(why) => Some(why.as_str()),
            Ok(_) => trial.label.is_none().then_some("no_label"),
        })
    }

    pub fn outsiders_assigned(&self) -> usize {
        self.outsiders.len()
    }

    pub fn outsiders_usable(&self) -> usize {
        self.outsiders.values().flatten().count()
    }

    /// The block, key and label of every known trial that can be used.
    pub fn rows<'s>(
        &'s self,
        kind: InputKind,
        labels: &'s [Option<&'a str>],
    ) -> impl Iterator<Item = (&'a str, &'a str, &'a str)> + 's {
        let trials = self.design.known.iter().zip(&self.known).zip(labels);
        trials.filter_map(move |((trial, keys), label)| {
            let key = keys.as_ref().ok()?.get(kind);
            Some((trial.block_id.as_str(), key, (*label)?))
        })
    }

    /// The table for one kind of key, with the right labels or shuffled ones.
    pub fn table(&self, kind: InputKind, labels: &[Option<&'a str>]) -> EstelResult<FrontierTable> {
        let blocks = self.design.blocks.iter();
        let mut groups: Groups = blocks.map(|b| ((*b).to_string(), Vec::new())).collect();
        for (block, key, label) in self.rows(kind, labels) {
            if let Some(rows) = groups.get_mut(block) {
                rows.push((key.to_string(), label.to_string()));
            }
        }
        let outsiders = self.outsiders.iter().map(|(id, keys)| {
            let key = keys.map(|keys| keys.get(kind).to_string());
            ((*id).to_string(), key)
        });
        FrontierTable::new(
            groups,
            self.incomplete.keys().cloned().collect(),
            outsiders.collect(),
        )
    }

    /// Blocks in which every trial in a harness has one of these keys, for each harness.
    pub fn blocks_by_runner(
        &self,
        kind: InputKind,
        keys: &BTreeSet<&str>,
    ) -> BTreeMap<String, Vec<String>> {
        let mut found: BTreeMap<&str, BTreeMap<&str, bool>> = BTreeMap::new();
        for (trial, seen) in self.design.known.iter().zip(&self.known) {
            if self.failed_repeats.contains_key(trial.trial_id.as_str()) {
                continue;
            }
            let safe = seen
                .as_ref()
                .is_ok_and(|seen| keys.contains(seen.get(kind)));
            let blocks = found.entry(&trial.runner).or_default();
            *blocks.entry(&trial.block_id).or_insert(true) &= safe;
        }
        let all_safe = |blocks: BTreeMap<&str, bool>| {
            let safe = blocks.into_iter().filter(|(_, safe)| *safe);
            safe.map(|(block, _)| block.to_string()).collect()
        };
        found
            .into_iter()
            .map(|(runner, blocks)| (runner.to_string(), all_safe(blocks)))
            .collect()
    }

    /// The input key for each exact key, if the two tell exactly the same trials apart. Then one
    /// table answers for both.
    pub fn same_split(&self) -> Option<BTreeMap<&'a str, &'a str>> {
        let known = self.known.iter().flatten();
        let mut there: BTreeMap<&str, &str> = BTreeMap::new();
        let mut back: BTreeMap<&str, &str> = BTreeMap::new();
        for keys in known.chain(self.outsiders.values().flatten()) {
            if *there.entry(keys.exact).or_insert(keys.input) != keys.input
                || *back.entry(keys.input).or_insert(keys.exact) != keys.exact
            {
                return None;
            }
        }
        Some(there)
    }
}

/// The reason that occurs most often. Of several, the last one in the alphabet.
pub(super) fn most_frequent<'a>(reasons: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for reason in reasons {
        *counts.entry(reason).or_default() += 1;
    }
    let most = counts.into_iter().max_by_key(|(_, count)| *count);
    most.map(|(reason, _)| reason)
}

/// Refuses a study in which no view can use a single known trial, and says what is wrong most
/// often. An audit of nothing would look like a study that failed.
pub(super) fn require_some<'a>(views: impl Iterator<Item = &'a Evidence<'a>>) -> EstelResult<()> {
    let views: Vec<_> = views.collect();
    if views.iter().any(|view| view.known_usable() > 0) {
        return Ok(());
    }
    // Without a single view that fits the traces there is something else to report.
    let Some(reason) = most_frequent(views.iter().flat_map(|view| view.reasons())) else {
        return Ok(());
    };
    let trials = views.first().map_or(0, |view| view.known.len());
    let advice = match reason {
        "no_label" => ". Write a label for each trial that says which agent made it",
        "no_visible_events_at_cutoff" | "insufficient_uninterrupted_actions" => {
            ". Check that the observations were written, or choose a later cutoff"
        }
        _ => "",
    };
    Err(EstelError::NoUsableEvidence {
        trials,
        reason: reason.to_string(),
        advice,
    })
}
