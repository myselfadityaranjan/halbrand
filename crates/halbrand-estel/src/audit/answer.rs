//! The answer for one view, and the one for the whole study.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use serde::{Deserialize, Serialize};

use super::evidence::Evidence;
use super::{InputKind, Request, ViewReport};
use crate::error::EstelResult;
use crate::frontier::FrontierPoint;

/// Whether some rule meets the request on the development trials of one view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Answer {
    /// Some rule does, and rules for shuffled names do not.
    TestOnFreshData(Pass),
    /// Some rule does, but so do rules for shuffled names.
    BoundIsUninformative(Pass),
    /// The known agents can be told apart, but no outsider could be used.
    OutsidersNotAssessed { outsiders_assigned: usize },
    /// The solver stopped before it could decide.
    Unresolved,
    /// No rule does.
    DoesNotPass,
}

/// What a pass is based on. There is no pass without an outsider that was really looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pass {
    /// Fewest outsiders that have to be named. None if only `at_most` was proved.
    pub minimum: Option<usize>,
    pub at_most: usize,
    pub outsiders_usable: NonZeroUsize,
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
    pub shuffles: usize,
    /// Shuffled tables that meet the request too.
    pub passed: usize,
    pub undecided: usize,
}

/// The most blocks that some rule completes within the budget. The two ends are equal once that is
/// proved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlocksInReach {
    pub at_least: usize,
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
        point: &FrontierPoint,
        request: Request,
        evidence: &Evidence<'a>,
        kind: InputKind,
        labels: &[Option<&'a str>],
        shuffle: impl FnOnce() -> EstelResult<Option<ShuffleCheck>>,
    ) -> EstelResult<Self> {
        let Some((at_least, at_most)) = point.range() else {
            return Ok(Self::DoesNotPass);
        };
        let at_most = match at_most.filter(|&most| most <= request.budget) {
            Some(at_most) => at_most,
            None if at_least > request.budget => return Ok(Self::DoesNotPass),
            None => return Ok(Self::Unresolved),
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
        let shuffle = shuffle()?;
        let pass = Pass {
            minimum: point.minimum,
            at_most,
            outsiders_usable,
            outsiders_assigned: evidence.outsiders_assigned(),
            keys: keys.len(),
            repeated_keys: keys.iter().filter(|key| blocks[*key].len() > 1).count(),
            shuffle,
        };
        Ok(match shuffle {
            Some(check) if check.passed > 0 => Self::BoundIsUninformative(pass),
            // One of these might pass, so nobody can say what the pass is worth.
            Some(check) if check.undecided > 0 => Self::Unresolved,
            _ => Self::TestOnFreshData(pass),
        })
    }
}

/// What to do next, and what was asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recommendation {
    #[serde(flatten)]
    pub decision: Decision,
    #[serde(flatten)]
    pub request: Request,
}

/// What to do next, judged over all views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Decision {
    /// Train a model that reads this view and test it on trials that nobody has looked at.
    TestOnFreshData(Choice),
    /// The table is too easy to say anything. Ask for more blocks or collect more trials.
    BoundIsUninformative(Choice),
    OutsidersNotAssessed {
        views: Vec<String>,
    },
    Unresolved {
        views: Vec<String>,
    },
    /// Every view was solved, and no rule meets the request with any of them.
    NoListedViewPasses,
    /// No view fits the way in which the trials were recorded.
    Unsupported,
}

/// The view that a pass is about, and the models that read it that way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub view: String,
    pub input: InputKind,
    pub estimators: Vec<String>,
    #[serde(flatten)]
    pub pass: Pass,
}

impl Decision {
    /// The first view with the best answer, for a study of this many agents. Models that read numbers come before those that read
    /// the key, because the key may never occur again.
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
        let named = |wanted: fn(&Answer) -> bool| -> Vec<String> {
            let matching = views.iter().filter(|(_, view)| match view {
                ViewReport::Assessed(found) => {
                    wanted(&found.feature_vector.answer) || wanted(&found.exact_key.answer)
                }
                ViewReport::Unsupported { .. } => false,
            });
            matching.map(|(name, _)| name.clone()).collect()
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
        let not_assessed = named(|a| matches!(a, Answer::OutsidersNotAssessed { .. }));
        let unresolved = named(|a| matches!(a, Answer::Unresolved));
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

/// The models worth trying. `majority` gives every trial the same name, so with two agents it
/// never completes a block.
fn useful(estimators: Option<&Vec<String>>, agents: usize) -> Vec<String> {
    let names = estimators.into_iter().flatten();
    names
        .filter(|name| *name != "majority" || agents < 2)
        .cloned()
        .collect()
}
