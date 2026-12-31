//! The answer for one view, and the one for the whole study.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use serde::{Deserialize, Serialize};

use super::evidence::Evidence;
use super::{InputKind, Request, ViewReport};
use crate::error::EstelResult;
use crate::frontier::{FrontierPoint, FrontierReport};
use crate::limits::StopReason;

/// Whether some rule meets the request on the development trials of one view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Answer {
    /// Some rule does, and rules for shuffled names do not.
    TestOnFreshData(Pass),
    /// Some rule does, but so do rules for shuffled names.
    BoundIsUninformative(Pass),
    /// The known agents can be told apart, but no outsider could be used.
    OutsidersNotAssessed {
        /// All runs of outsiders.
        outsiders_assigned: usize,
    },
    /// The solver stopped before it could decide.
    Unresolved {
        /// What ended the search.
        stopped_by: StopReason,
        /// There if only shuffled tables were not finished.
        unconfirmed_pass: Option<Pass>,
    },
    /// No rule does.
    DoesNotPass,
    /// Not one known trial could be used, so there was nothing to solve.
    NoUsableEvidence {
        /// The most frequent one.
        reason: String,
    },
}

/// What a pass is based on. There is no pass without an outsider that was really looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pass {
    /// Fewest outsiders that have to be named. None if only `at_most` was proved.
    pub minimum: Option<usize>,
    /// A rule is known that names this many outsiders.
    pub at_most: usize,
    /// Runs of outsiders that could be used.
    pub outsiders_usable: NonZeroUsize,
    /// All runs of outsiders.
    pub outsiders_assigned: usize,
    /// Keys that the rule names.
    pub keys: usize,
    /// Those that occur in more than one block. The others are only known by heart.
    pub repeated_keys: usize,
    /// None if no block has two agents in the same harness, so that there is nothing to shuffle.
    pub shuffle: Option<ShuffleCheck>,
}

/// What happened when the audit was repeated with shuffled names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShuffleCheck {
    /// How many shuffled tables were tried.
    pub shuffles: usize,
    /// Shuffled tables that meet the request too.
    pub passed: usize,
    /// Those that the solver did not finish, and what stopped it.
    pub undecided: usize,
    /// What ended the search in these.
    pub stopped_by: Option<StopReason>,
}

/// The most blocks that some rule completes within the budget. The two ends are equal once that is
/// proved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlocksInReach {
    /// A rule is known that completes this many blocks.
    pub at_least: usize,
    /// No rule completes more.
    pub at_most: usize,
}

impl BlocksInReach {
    pub(super) fn new(curve: &[FrontierPoint], budget: usize) -> Self {
        let last = |fits: &dyn Fn(usize, Option<usize>) -> bool| {
            let points = curve.iter().rev();
            let mut ranges = points.filter_map(|p| Some((p.target, p.range()?)));
            let found = ranges.find(|(_, (least, most))| fits(*least, *most));
            found.map_or(0, |(target, _)| target)
        };
        Self {
            at_least: last(&|_, most| most.is_some_and(|most| most <= budget)),
            at_most: last(&|least, _| least <= budget),
        }
    }
}

impl Answer {
    pub(super) fn new<'a>(
        frontier: &FrontierReport,
        request: Request,
        evidence: &Evidence<'a>,
        kind: InputKind,
        labels: &[Option<&'a str>],
        shuffle: impl FnOnce() -> EstelResult<Option<ShuffleCheck>>,
    ) -> EstelResult<Self> {
        if let Some(reason) = evidence.nothing_usable() {
            return Ok(Self::NoUsableEvidence { reason });
        }
        let point = &frontier.curve[request.target];
        let Some((at_least, at_most)) = point.range() else {
            return Ok(Self::DoesNotPass);
        };
        let at_most = match at_most.filter(|&most| most <= request.budget) {
            Some(at_most) => at_most,
            None if at_least > request.budget => return Ok(Self::DoesNotPass),
            None => {
                return Ok(Self::Unresolved {
                    stopped_by: frontier.reason.unwrap_or(StopReason::WorkLimit),
                    unconfirmed_pass: None,
                })
            }
        };
        let Some(outsiders_usable) = NonZeroUsize::new(evidence.outsiders_usable()) else {
            return Ok(Self::OutsidersNotAssessed {
                outsiders_assigned: evidence.outsiders_assigned(),
            });
        };
        let keys = point.witness.as_ref().map(|w| &w.required_keys);
        let keys: BTreeSet<&str> = keys.into_iter().flatten().map(String::as_str).collect();
        let mut blocks: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (block, key, _) in evidence.rows(kind, labels) {
            blocks.entry(key).or_default().insert(block);
        }
        Ok(Self::from_pass(Pass {
            minimum: point.minimum,
            at_most,
            outsiders_usable,
            outsiders_assigned: evidence.outsiders_assigned(),
            keys: keys.len(),
            repeated_keys: keys.iter().filter(|key| blocks[*key].len() > 1).count(),
            shuffle: shuffle()?,
        }))
    }

    /// What a pass is worth, going by the tables with shuffled names.
    fn from_pass(pass: Pass) -> Self {
        match pass.shuffle {
            Some(check) if check.passed > 0 => Self::BoundIsUninformative(pass),
            // An open table might pass, so nobody can say what this pass is worth.
            Some(ShuffleCheck {
                stopped_by: Some(stopped_by),
                ..
            }) => Self::Unresolved {
                stopped_by,
                unconfirmed_pass: Some(pass),
            },
            _ => Self::TestOnFreshData(pass),
        }
    }
}

/// What to do next, and what was asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recommendation {
    /// What to do next.
    #[serde(flatten)]
    pub decision: Decision,
    /// What a rule had to manage.
    #[serde(flatten)]
    pub request: Request,
    /// Views that the decision says nothing about, because they show no usable known trial.
    pub views_without_evidence: Vec<String>,
}

/// What to do next, judged over all views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Decision {
    /// Train a model that reads this view and test it on trials that nobody has looked at.
    TestOnFreshData(Choice),
    /// The table is too easy to say anything. Ask for more blocks or collect more trials.
    BoundIsUninformative(Choice),
    /// The known agents can be told apart, but no outsider could be used.
    OutsidersNotAssessed {
        /// The views that this is about.
        views: Vec<String>,
    },
    /// The search stopped before it could decide.
    Unresolved {
        /// The views that this is about.
        views: Vec<String>,
    },
    /// Every view with evidence was solved, and no rule meets the request with any of them.
    NoListedViewPasses,
    /// No view fits the way in which the trials were recorded.
    Unsupported,
}

/// The view that a pass is about, and the models that read it that way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// The view and cutoff, such as `order_v1@20`.
    pub view: String,
    /// What a model has to read.
    pub input: InputKind,
    /// The names of the models that read it.
    pub estimators: Vec<String>,
    /// What the pass is based on.
    #[serde(flatten)]
    pub pass: Pass,
}

impl Decision {
    /// The first view with the best answer, for a study of this many agents. Models that read
    /// numbers come before those that read the key, because the key may never occur again.
    pub(super) fn from_views(
        views: &[(String, ViewReport)],
        estimators: &BTreeMap<InputKind, Vec<String>>,
        agents: usize,
    ) -> Self {
        let answers = || {
            let kinds = [InputKind::FeatureVector, InputKind::ExactKey].into_iter();
            kinds.flat_map(|kind| {
                views.iter().filter_map(move |(name, view)| match view {
                    ViewReport::Assessed(found) => {
                        Some((name, kind, &found.for_input(kind).answer))
                    }
                    ViewReport::Unsupported { .. } => None,
                })
            })
        };
        let choice = |view: &String, input: InputKind, pass: &Pass| Choice {
            view: view.clone(),
            input,
            estimators: useful(estimators.get(&input), agents),
            pass: pass.clone(),
        };
        let informative = answers().find_map(|(view, kind, answer)| match answer {
            Answer::TestOnFreshData(pass) => Some(choice(view, kind, pass)),
            _ => None,
        });
        if let Some(choice) = informative {
            return Self::TestOnFreshData(choice);
        }
        let uninformative = answers().find_map(|(view, kind, answer)| match answer {
            Answer::BoundIsUninformative(pass) => Some(choice(view, kind, pass)),
            _ => None,
        });
        if let Some(choice) = uninformative {
            return Self::BoundIsUninformative(choice);
        }
        let not_assessed = named(views, |a| matches!(a, Answer::OutsidersNotAssessed { .. }));
        let unresolved = named(views, |a| matches!(a, Answer::Unresolved { .. }));
        if !not_assessed.is_empty() {
            Self::OutsidersNotAssessed {
                views: not_assessed,
            }
        } else if !unresolved.is_empty() {
            Self::Unresolved { views: unresolved }
        } else if answers().next().is_none() {
            Self::Unsupported
        } else {
            Self::NoListedViewPasses
        }
    }
}

/// The views with this kind of answer, whatever the model reads.
pub(super) fn named(views: &[(String, ViewReport)], wanted: fn(&Answer) -> bool) -> Vec<String> {
    let matching = views.iter().filter(|(_, view)| match view {
        ViewReport::Assessed(found) => {
            wanted(&found.feature_vector.answer) || wanted(&found.exact_key.answer)
        }
        ViewReport::Unsupported { .. } => false,
    });
    matching.map(|(name, _)| name.clone()).collect()
}

/// The models worth trying. `majority` gives every trial the same name, so with two agents it
/// never completes a block.
fn useful(estimators: Option<&Vec<String>>, agents: usize) -> Vec<String> {
    let names = estimators.into_iter().flatten();
    names
        .filter(|name| *name != "majority" || agents < 2)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_counts_only_if_every_shuffled_table_was_finished_and_fails() {
        for passed in 0..=19 {
            for undecided in 0..=19 - passed {
                let pass = Pass {
                    minimum: Some(0),
                    at_most: 0,
                    outsiders_usable: NonZeroUsize::MIN,
                    outsiders_assigned: 1,
                    keys: 2,
                    repeated_keys: 2,
                    shuffle: Some(ShuffleCheck {
                        shuffles: 19,
                        passed,
                        undecided,
                        stopped_by: (undecided > 0).then_some(StopReason::TimeLimit),
                    }),
                };
                let expected = match (passed, undecided) {
                    (0, 0) => Answer::TestOnFreshData(pass.clone()),
                    (0, _) => Answer::Unresolved {
                        stopped_by: StopReason::TimeLimit,
                        unconfirmed_pass: Some(pass.clone()),
                    },
                    _ => Answer::BoundIsUninformative(pass.clone()),
                };
                assert_eq!(Answer::from_pass(pass), expected);
            }
        }
    }
}
