//! Trials whose events look incomplete.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use halbrand_anor::{AssignmentRecord, TerminalStatus};

use crate::table::{Column, Table};

/// Completed trials that lack events, although nothing in the study says why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IncompleteTrials {
    /// Trials without any event, in the order of the assignments.
    pub without_events: Vec<String>,
    /// Trials with a stream that does not begin with event 0, in the order of the assignments.
    pub without_start: Vec<String>,
}

impl IncompleteTrials {
    /// Looks through the events, of which `trial_id`, `stream_id` and `seq` are needed.
    pub(crate) fn find(
        assignments: &[AssignmentRecord],
        events: &Table,
        withdrawn: &BTreeSet<String>,
    ) -> Self {
        let (with_events, without_start) = streams(events);
        let mut found = Self::default();
        for trial in assignments {
            let id = trial.trial_id.as_str();
            if trial.terminal_status != TerminalStatus::Completed || withdrawn.contains(id) {
                continue;
            }
            if !with_events.contains(id) {
                found.without_events.push(id.to_owned());
            } else if without_start.contains(id) && trial.dropped_events == 0 {
                found.without_start.push(id.to_owned());
            }
        }
        found
    }

    /// Only those of the given trials.
    #[must_use]
    pub fn among(mut self, trials: &BTreeSet<String>) -> Self {
        self.without_events.retain(|id| trials.contains(id));
        self.without_start.retain(|id| trials.contains(id));
        self
    }

    /// One sentence for each problem, with examples and what to do.
    #[must_use]
    pub fn warnings(&self) -> Vec<String> {
        [
            warning(
                &self.without_events,
                "no events",
                "either observations are missing, or the agent did nothing, which the \
                 terminal_status no_action says",
            ),
            warning(
                &self.without_start,
                "events that do not start at seq 0, so the start counts as lost",
                "number the events of each stream from 0, or set dropped_events",
            ),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

fn warning(trials: &[String], problem: &str, advice: &str) -> Option<String> {
    let count = match trials.len() {
        0 => return None,
        1 => "1 completed trial has".to_owned(),
        more => format!("{more} completed trials have"),
    };
    let more = if trials.len() > 3 { ", ..." } else { "" };
    let examples = trials[..trials.len().min(3)].join(", ");
    Some(format!("{count} {problem} ({examples}{more}): {advice}"))
}

/// The trials that have events, and those with a stream whose first event is missing.
fn streams(events: &Table) -> (HashSet<&str>, HashSet<&str>) {
    let columns = ["trial_id", "stream_id", "seq"].map(|name| events.column(name));
    let [Some(Column::Text(trials)), Some(Column::Text(names)), Some(Column::UInt64(numbers))] =
        columns
    else {
        return Default::default();
    };
    let mut first: BTreeMap<_, u64> = BTreeMap::new();
    for (row, seq) in numbers.iter().enumerate() {
        let stream = (trials.place_of(row), names.place_of(row));
        let seq = seq.unwrap_or(0);
        first
            .entry(stream)
            .and_modify(|known| *known = seq.min(*known))
            .or_insert(seq);
    }
    let late = first.iter().filter(|(_, seq)| **seq > 0);
    let late = late.filter_map(|((trial, _), _)| trials.distinct().get((*trial)?));
    (
        trials.distinct().iter().map(String::as_str).collect(),
        late.map(String::as_str).collect(),
    )
}
