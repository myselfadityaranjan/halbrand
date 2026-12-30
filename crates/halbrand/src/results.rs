//! How well runs did, in a form in which they can be compared.

use std::collections::BTreeMap;

use halbrand_bundle::Contents;

use crate::tables::Trial;

/// What a run recorded about its result.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Known {
    pub score: Option<f64>,
    pub solved: Option<bool>,
}

/// Whether a run solved its task cannot be compared with a score, so all runs are judged by one of
/// the two.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Score,
    Solved,
}

impl Known {
    /// The result as a number. A solved task counts as 1.
    pub fn number(self, kind: Kind) -> Option<f64> {
        match kind {
            Kind::Score => self.score,
            Kind::Solved => self.solved.map(|solved| f64::from(u8::from(solved))),
        }
    }
}

/// What the study says about the results of these trials.
pub(crate) fn known<'a>(
    contents: &'a Contents,
    trials: impl Iterator<Item = &'a Trial<'a>>,
) -> BTreeMap<&'a str, Known> {
    let of_trial = |outcome: &halbrand_anor::OutcomeRecord| Known {
        score: outcome.score,
        solved: outcome.solved,
    };
    let outcomes = contents.tables.outcomes.iter();
    let outcomes: BTreeMap<&str, Known> = outcomes
        .map(|outcome| (&*outcome.trial_id, of_trial(outcome)))
        .collect();
    trials
        .filter_map(|trial| Some((trial.id(), *outcomes.get(trial.id())?)))
        .collect()
}

/// The kind of result that more of these runs have, and a warning if some have only the other one.
pub(crate) fn usual_kind(results: impl Iterator<Item = Known>) -> (Kind, Option<String>) {
    let (mut runs, mut scored, mut judged) = (0, 0, 0);
    for known in results {
        runs += usize::from(known.score.is_some() || known.solved.is_some());
        scored += usize::from(known.score.is_some());
        judged += usize::from(known.solved.is_some());
    }
    let (kind, compared, what) = if scored >= judged {
        (Kind::Score, scored, "the scores are")
    } else {
        (Kind::Solved, judged, "the latter is")
    };
    let warning = (1..runs).contains(&scored).then(|| {
        let left_out = match runs - compared {
            0 => String::new(),
            n => format!(" That leaves out {n} of the runs."),
        };
        format!(
            "Of {runs} runs with a result, {scored} recorded a score and {judged} whether they \
             solved their task. The two cannot be compared with each other, so only {what} \
             compared.{left_out}"
        )
    });
    (kind, warning)
}
