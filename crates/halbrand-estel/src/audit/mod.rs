//! The audit of a study's development trials: for every view, whether some rule could name the
//! known agents well enough without naming too many outsiders, and whether that means anything.

mod answer;
mod evidence;
mod shuffle;
mod text;

use std::collections::BTreeMap;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

pub use answer::{Answer, BlocksInReach, Choice, Decision, Pass, Recommendation, ShuffleCheck};
// Only the tests of this crate use it.
#[doc(hidden)]
pub use evidence::why_unusable;
pub use evidence::{PlannedTrial, TrialView};

use crate::ceiling::{empirical_ceiling, CeilingReport};
use crate::error::{EstelError, EstelResult};
use crate::frontier::{compute_frontier, Examples, First, FrontierReport, SolverConfig};
use crate::limits::Limits;
use crate::table::{zero_budget_intersection, ZeroBudgetReport};
use evidence::{Design, Evidence};
use shuffle::Shuffles;

/// What a rule has to manage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// Blocks in which every known trial gets its right name.
    pub target: usize,
    /// Outsiders that may be given a name.
    pub budget: usize,
    /// Known trials that may be given a wrong name.
    pub max_known_errors: usize,
}

/// The development trials of a study and what each view shows of them.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditInput {
    /// The listed agents.
    pub candidates: Vec<String>,
    /// The runs of listed agents.
    pub known: Vec<PlannedTrial>,
    /// The runs of outsiders.
    pub outsiders: Vec<PlannedTrial>,
    /// The views to look at.
    pub views: Vec<ViewInput>,
    /// The models that read each kind of input.
    pub estimators: BTreeMap<InputKind, Vec<String>>,
    /// The view and cutoff that the study is about.
    pub primary: String,
    /// What cutoffs count, such as "ms" or "steps".
    pub cutoff_unit: String,
    /// Decides how the names are shuffled.
    pub seed: u64,
    /// What is known to be wrong with the study, for the reader of the report.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// One view at one cutoff.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewInput {
    /// The view and cutoff, such as `order_v1@20`.
    pub name: String,
    /// What it shows of the runs.
    pub shows: Shows,
}

/// What a view shows of the runs.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shows {
    /// The trials were not recorded in enough detail for this view.
    Nothing {
        /// Why the view does not fit.
        reason: String,
    },
    /// Something of each run.
    Trials {
        /// By trial ID, for every known trial and outsider.
        trials: BTreeMap<String, TrialView>,
        /// Only for views that count listed actions.
        vocabulary: Option<VocabularyCoverage>,
    },
}

/// How many recorded events the study's vocabulary lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VocabularyCoverage {
    /// Events whose name is in the vocabulary.
    pub listed_events: usize,
    /// Events whose name is not.
    pub unlisted_events: usize,
    /// The names that are not in it.
    pub unlisted_kinds: Vec<String>,
}

/// What a model reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputKind {
    /// The numbers of the view.
    FeatureVector,
    /// The readable key of the view itself.
    ExactKey,
}

/// Whether a rule could tell the agents apart, for every view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReport {
    /// Always `development_table_only`.
    pub scope: String,
    /// The view and cutoff that the study is about.
    pub primary: String,
    /// What the cutoffs count: `steps` or `ms`.
    pub cutoff_unit: String,
    /// Tasks that were looked at.
    pub dev_blocks: usize,
    /// Runs of listed agents that were looked at.
    pub dev_known_trials: usize,
    /// Runs of outsiders that were looked at.
    pub dev_outsider_trials: usize,
    /// What a rule had to manage.
    pub request: Request,
    /// By view and cutoff, in the order of the study.
    #[serde(with = "in_order")]
    pub views: Vec<(String, ViewReport)>,
    /// What to do next.
    pub recommendation: Recommendation,
    /// What is known to be wrong with the study.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// What one view allows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ViewReport {
    /// The view does not fit these recordings.
    Unsupported {
        /// Why not.
        reason: String,
    },
    /// The answers for this view.
    Assessed(Box<Assessment>),
}

/// The answers for one view. It is solved for models that read its key, and for models that read
/// its numbers, because trials with different keys can have the same numbers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assessment {
    /// What is possible for models that read the key of a run.
    #[serde(flatten)]
    pub exact_key: KeyReport,
    /// What is possible for models that read the numbers of the view.
    pub feature_vector: KeyReport,
    /// The runs that the answers rest on.
    pub evidence: EvidenceReport,
}

impl Assessment {
    pub(crate) fn for_input(&self, input: InputKind) -> &KeyReport {
        match input {
            InputKind::FeatureVector => &self.feature_vector,
            InputKind::ExactKey => &self.exact_key,
        }
    }
}

/// Everything that was found out about one kind of key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyReport {
    /// Whether a rule can do what was asked.
    pub answer: Answer,
    /// How many blocks some rule completes with the outsiders that were allowed.
    pub blocks_in_reach: BlocksInReach,
    /// None if no known trial can be used.
    pub ceiling: Option<CeilingReport>,
    /// How many outsiders must be named for each number of blocks.
    pub frontier: FrontierReport,
    /// What is possible without naming any outsider.
    pub zero_budget_intersection: ZeroBudgetReport,
    /// For each harness, the blocks whose trials in it can be named without any risk.
    pub safe_by_runner: BTreeMap<String, Vec<String>>,
}

/// How many of the planned trials could be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceReport {
    /// All blocks.
    pub blocks: usize,
    /// Blocks that no rule can complete, and why.
    pub incomplete_blocks: BTreeMap<String, Vec<String>>,
    /// Trials that could not be used and are not missed, because a repeat of the same run could.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_repeats: Vec<String>,
    /// All known runs.
    pub known_assigned: usize,
    /// Known runs that could be used.
    pub known_usable: usize,
    /// All runs of outsiders.
    pub outsiders_assigned: usize,
    /// Runs of outsiders that could be used.
    pub outsiders_usable: usize,
    /// How well the vocabulary of the study covers the recorded actions. Only for views that count
    /// listed actions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocabulary: Option<VocabularyCoverage>,
}

/// How the tables are solved. The limits hold for each table.
#[derive(Debug, Clone, Copy)]
pub struct SolverSettings<'a> {
    /// Tables with at most this many blocks, or this many keys, are solved by trying everything.
    pub width_cap: usize,
    /// When to stop and report what is proved.
    pub limits: Limits<'a>,
}

/// Audits every view of a study.
pub fn audit(
    input: &AuditInput,
    request: Request,
    solver: SolverSettings<'_>,
) -> EstelResult<AuditReport> {
    let design = Design::new(&input.known, &input.candidates)?;
    if request.target > design.blocks.len() {
        return Err(EstelError::TargetAboveBlocks {
            target: request.target,
            blocks: design.blocks.len(),
        });
    }
    let mut seen: Vec<(&str, Result<Evidence, &str>)> = Vec::with_capacity(input.views.len());
    for view in &input.views {
        let evidence = match &view.shows {
            Shows::Nothing { reason } => Err(reason.as_str()),
            Shows::Trials { trials, vocabulary } => {
                let vocabulary = vocabulary.as_ref();
                Ok(Evidence::new(
                    &design,
                    &input.outsiders,
                    trials,
                    vocabulary,
                )?)
            }
        };
        seen.push((&view.name, evidence));
    }
    evidence::require_some(
        seen.iter()
            .filter_map(|(_, evidence)| evidence.as_ref().ok()),
    )?;

    let shuffles = Shuffles::new(&input.known, input.seed);
    let views = seen.par_iter().map(|(name, evidence)| {
        let report = match evidence {
            Ok(evidence) => {
                ViewReport::Assessed(Box::new(assess(evidence, &shuffles, request, solver)?))
            }
            Err(reason) => ViewReport::Unsupported {
                reason: (*reason).to_string(),
            },
        };
        Ok(((*name).to_string(), report))
    });
    let views: Vec<(String, ViewReport)> = views.collect::<EstelResult<_>>()?;
    Ok(AuditReport {
        scope: "development_table_only".to_string(),
        primary: input.primary.clone(),
        cutoff_unit: input.cutoff_unit.clone(),
        dev_blocks: design.blocks.len(),
        dev_known_trials: input.known.len(),
        dev_outsider_trials: input.outsiders.len(),
        request,
        recommendation: Recommendation {
            decision: Decision::from_views(&views, &input.estimators, input.candidates.len()),
            request,
            views_without_evidence: answer::named(&views, |a| {
                matches!(a, Answer::NoUsableEvidence { .. })
            }),
        },
        views,
        warnings: input.warnings.clone(),
    })
}

fn assess<'a>(
    evidence: &Evidence<'a>,
    shuffles: &Shuffles<'a>,
    request: Request,
    solver: SolverSettings<'_>,
) -> EstelResult<Assessment> {
    let solve = |kind| solve(evidence, kind, shuffles, request, solver);
    let exact_key = solve(InputKind::ExactKey)?;
    let feature_vector = match evidence.same_split() {
        // The same problem, so only the names of the keys in the answer change.
        Some(names) => exact_key.renamed(&names),
        None => solve(InputKind::FeatureVector)?,
    };
    Ok(Assessment {
        exact_key,
        feature_vector,
        evidence: EvidenceReport {
            blocks: evidence.design.blocks.len(),
            incomplete_blocks: evidence.incomplete.clone(),
            failed_repeats: evidence.failed_repeats.values().cloned().collect(),
            known_assigned: evidence.design.known.len(),
            known_usable: evidence.known_usable(),
            outsiders_assigned: evidence.outsiders_assigned(),
            outsiders_usable: evidence.outsiders_usable(),
            vocabulary: evidence.vocabulary.cloned(),
        },
    })
}

fn solve<'a>(
    evidence: &Evidence<'a>,
    kind: InputKind,
    shuffles: &Shuffles<'a>,
    request: Request,
    solver: SolverSettings<'_>,
) -> EstelResult<KeyReport> {
    let labels = evidence.design.labels();
    let table = evidence.table(kind, &labels)?;
    let config = SolverConfig {
        enum_width_limit: solver.width_cap,
        max_known_errors: request.max_known_errors,
        first: Some(First {
            target: request.target,
            budget: Some(request.budget),
        }),
        // One for each target would swamp the report.
        examples: Examples::FirstTarget,
        ..SolverConfig::default()
    };
    let frontier = compute_frontier(&table, &config, solver.limits)?;
    let shuffle = || shuffles.check(evidence, kind, request, solver.limits);
    let answer = Answer::new(&frontier, request, evidence, kind, &labels, shuffle)?;
    let rows = evidence.rows(kind, &labels);
    let rows: Vec<_> = rows
        .map(|(_, key, label)| (key.to_string(), label.to_string()))
        .collect();
    let safe = zero_budget_intersection(&table);
    let safe_keys = safe.safe_keys.iter().map(String::as_str).collect();
    Ok(KeyReport {
        answer,
        blocks_in_reach: BlocksInReach::new(&frontier.curve, request.budget),
        ceiling: (!rows.is_empty())
            .then(|| empirical_ceiling(&rows))
            .transpose()?,
        frontier,
        safe_by_runner: evidence.blocks_by_runner(kind, &safe_keys),
        zero_budget_intersection: safe,
    })
}

impl KeyReport {
    /// The same report with other names for the keys.
    fn renamed(&self, names: &BTreeMap<&str, &str>) -> Self {
        let mut report = self.clone();
        let safe = &mut report.zero_budget_intersection;
        let mut lists = vec![
            &mut report.frontier.conflicting_keys,
            &mut safe.safe_keys,
            &mut safe.conflicting_keys,
        ];
        lists.extend(report.ceiling.iter_mut().map(|c| &mut c.conflicting_keys));
        let witnesses = report.frontier.curve.iter_mut();
        lists.extend(
            witnesses
                .flat_map(|p| p.witness.as_mut())
                .map(|w| &mut w.required_keys),
        );
        for keys in lists {
            for key in keys.iter_mut() {
                *key = names[key.as_str()].to_string();
            }
            keys.sort_unstable();
        }
        report
    }
}

/// A list of named things as a JSON object that keeps its order.
mod in_order {
    use std::fmt;
    use std::marker::PhantomData;

    use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
    use serde::ser::{Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(
        items: &[(String, T)],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_map(items.iter().map(|(name, item)| (name, item)))
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<(String, T)>, D::Error> {
        struct Items<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Items<T> {
            type Value = Vec<(String, T)>;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = map.next_entry()? {
                    items.push(item);
                }
                Ok(items)
            }
        }
        deserializer.deserialize_map(Items(PhantomData))
    }
}
