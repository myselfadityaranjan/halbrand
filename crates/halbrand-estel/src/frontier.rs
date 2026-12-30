//! The fewest outsiders any rule must name to complete each number of groups.

use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use crate::enumerate::{self, Units, MAX_ENUM_WIDTH};
use crate::error::{invalid, EstelResult};
use crate::limits::{Limits, Meter, StopReason};
use crate::reduce::Reduced;
use crate::search;
use crate::table::{FrontierTable, Model};

/// What to solve, and which methods may be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolverConfig {
    /// Tables with at most this many groups, or this many keys, are enumerated. At most
    /// [`MAX_ENUM_WIDTH`].
    pub enum_width_limit: usize,
    /// Whether wider tables may be searched. Otherwise they are left unresolved.
    pub allow_branch_and_bound: bool,
    /// Known rows that a rule may give a wrong label.
    pub max_known_errors: usize,
    /// What to solve before the rest of the curve.
    pub first: Option<First>,
}

/// The point of the curve that matters most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct First {
    pub target: usize,
    /// Decide first whether this many outsiders are enough. That is easier than the minimum.
    pub budget: Option<usize>,
}

impl Default for SolverConfig {
    fn default() -> Self {
        Self {
            enum_width_limit: 16,
            allow_branch_and_bound: true,
            max_known_errors: 0,
            first: None,
        }
    }
}

impl SolverConfig {
    /// Enumeration up to width 16 and nothing else, as in the `halbrand-lab` companion.
    pub fn lab_strict() -> Self {
        Self {
            allow_branch_and_bound: false,
            ..Self::default()
        }
    }

    fn check(&self, groups: usize) -> EstelResult<()> {
        if self.enum_width_limit > MAX_ENUM_WIDTH {
            return invalid(format!(
                "enum_width_limit can be at most {MAX_ENUM_WIDTH} (got {}); wider tables are \
                 solved by branch and bound",
                self.enum_width_limit
            ));
        }
        match self.first {
            Some(First { target, .. }) if target > groups => invalid(format!(
                "the target is {target} groups, but the table has only {groups}"
            )),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontierStatus {
    Exact,
    Unresolved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontierPointStatus {
    Exact,
    Impossible,
    /// The solver stopped before proving this point; see `at_least` and `at_most`.
    Unresolved,
}

/// How a table was solved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontierMethod {
    /// Tried every set of groups.
    GroupUnions,
    /// Tried every set of keys.
    KeySubsets,
    ExactBranchAndBound,
    /// Too wide to enumerate, and nothing else was allowed.
    EnumerationLimit,
}

/// One rule that reaches a point of the curve.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Witness {
    pub groups_met: Vec<String>,
    pub outside_rows_named: Vec<String>,
    pub required_keys: Vec<String>,
}

/// The fewest outsiders that must be named to complete at least `target` groups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontierPoint {
    pub target: usize,
    pub status: FrontierPointStatus,
    pub minimum: Option<usize>,
    /// Known rows that the witness gets wrong.
    pub known_errors: Option<usize>,
    /// Proved bounds on `minimum` for an unresolved point.
    pub at_least: Option<usize>,
    pub at_most: Option<usize>,
    /// A rule that names `minimum` outsiders, or `at_most` if the minimum was not proved. Left out
    /// where a report only needs the numbers, and for most points of an enormous table.
    #[serde(flatten)]
    pub witness: Option<Witness>,
}

impl FrontierPoint {
    fn blank(target: usize, status: FrontierPointStatus) -> Self {
        Self {
            target,
            status,
            minimum: None,
            known_errors: None,
            at_least: None,
            at_most: None,
            witness: Some(Witness::default()),
        }
    }

    fn unresolved(target: usize, at_least: usize, at_most: Option<usize>) -> Self {
        Self {
            at_least: Some(at_least),
            at_most,
            ..Self::blank(target, FrontierPointStatus::Unresolved)
        }
    }

    /// Fewest and most outsiders that the minimum can be. None if the target is out of reach, and
    /// no upper end if none is known.
    pub fn range(&self) -> Option<(usize, Option<usize>)> {
        match self.status {
            FrontierPointStatus::Impossible => None,
            FrontierPointStatus::Exact => self.minimum.map(|m| (m, Some(m))),
            FrontierPointStatus::Unresolved => Some((self.at_least.unwrap_or(0), self.at_most)),
        }
    }
}

/// The whole curve for one table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontierReport {
    pub status: FrontierStatus,
    pub method: FrontierMethod,
    /// Why some points are unresolved.
    pub reason: Option<StopReason>,
    /// The number of completable groups or of their keys, whichever is smaller.
    pub width: usize,
    /// Subsets enumerated, or steps of the search.
    pub subsets_examined: usize,
    pub groups: usize,
    pub negative_rows: usize,
    pub max_known_errors: usize,
    pub conflicting_keys: Vec<String>,
    pub blocked_groups: Vec<String>,
    /// Groups with missing evidence: counted in `groups`, never completed.
    pub incomplete_groups: Vec<String>,
    pub curve: Vec<FrontierPoint>,
}

/// Solves the whole curve, as far as the limits allow.
///
/// A rule gives each key one label or none. It completes a group by labelling every row of it
/// correctly, and it names an outsider by labelling its key. The minimum over all rules is found
/// exactly; points that were not proved in time carry the range that was.
pub fn compute_frontier(
    table: &FrontierTable,
    config: &SolverConfig,
    limits: Limits<'_>,
) -> EstelResult<FrontierReport> {
    config.check(table.groups.len())?;
    let model = Model::new(table, config.max_known_errors);
    let mut meter = Meter::start(limits);
    let (units, enum_width) = enumerate::units(&model);
    let mut examples = Examples::new(table, &model, config.first, limits.cancel);
    let narrow = config.max_known_errors == 0 && enum_width <= config.enum_width_limit;
    let total = table.groups.len();

    let solved = if narrow && enumerate::work(&model, enum_width) <= limits.work {
        enumerated(&model, units, enum_width, &mut meter, &mut examples)
    } else if config.allow_branch_and_bound {
        searched(&model, config, &mut meter, &mut examples)
    } else {
        Solved {
            method: FrontierMethod::EnumerationLimit,
            reason: Some(StopReason::EnumerationLimit),
            examined: 0,
            curve: unsolved(&model),
        }
    };
    let mut curve = solved.curve;
    curve.extend(
        (curve.len()..=total).map(|t| FrontierPoint::blank(t, FrontierPointStatus::Impossible)),
    );
    let open = |p: &FrontierPoint| p.status == FrontierPointStatus::Unresolved;
    let unresolved = curve.iter().any(open);
    Ok(FrontierReport {
        status: if unresolved {
            FrontierStatus::Unresolved
        } else {
            FrontierStatus::Exact
        },
        method: solved.method,
        reason: solved.reason.filter(|_| unresolved),
        width: model.groups.len().min(model.distinct_keys()),
        subsets_examined: solved.examined,
        groups: total,
        negative_rows: table.outsiders.len(),
        max_known_errors: config.max_known_errors,
        incomplete_groups: table.incomplete.iter().cloned().collect(),
        conflicting_keys: model.conflicting_keys,
        blocked_groups: model.blocked_groups,
        curve,
    })
}

/// Whether some rule completes `target` groups and names at most `budget` outsiders, or what
/// stopped the search before it knew.
pub fn within_budget(
    table: &FrontierTable,
    max_known_errors: usize,
    target: usize,
    budget: usize,
    limits: Limits<'_>,
) -> Result<bool, StopReason> {
    let model = Model::new(table, max_known_errors);
    let mut meter = Meter::start(limits);
    let reduced = Reduced::new(&model, max_known_errors, &mut meter);
    let target = target.saturating_sub(reduced.free);
    search::within_budget(&reduced, target, budget, &mut meter).ok_or_else(|| meter.reason())
}

/// Fewest and most outsiders that `target` groups can take, as far as `meter` allows. Without a
/// lower end the target is out of reach, and without an upper end no way to reach it is known.
pub(crate) fn range_at(
    table: &FrontierTable,
    target: usize,
    meter: &mut Meter,
) -> (Option<usize>, Option<usize>) {
    let model = Model::new(table, 0);
    let reduced = Reduced::new(&model, 0, meter);
    let left = target.saturating_sub(reduced.free);
    let (at_least, at_most) = search::bounds_at(&reduced, left, meter);
    let known = |bound: i64| {
        usize::try_from(bound)
            .ok()
            .filter(|_| bound < reduced.never)
    };
    (known(at_least), known(at_most))
}

struct Solved {
    method: FrontierMethod,
    reason: Option<StopReason>,
    examined: usize,
    curve: Vec<FrontierPoint>,
}

fn enumerated(
    model: &Model,
    units: Units,
    width: usize,
    meter: &mut Meter,
    examples: &mut Examples,
) -> Solved {
    let best = enumerate::best_names(model, units, width, meter);
    Solved {
        method: match units {
            Units::Groups => FrontierMethod::GroupUnions,
            Units::Keys => FrontierMethod::KeySubsets,
        },
        reason: best.is_none().then(|| meter.reason()),
        examined: best.as_ref().map_or(0, |_| enumerate::subsets(width)),
        curve: best.map_or_else(
            || unsolved(model),
            |best| {
                let cheapest = |target: usize| {
                    let reaching = best.iter().enumerate().skip(target);
                    reaching
                        .filter_map(|(met, best)| Some((met, best.as_ref()?)))
                        .min_by_key(|(met, best)| (best.outsiders, usize::MAX - met))
                };
                (0..=model.groups.len())
                    .filter_map(|target| Some((target, cheapest(target)?.1)))
                    .map(|(target, best)| {
                        let names = || best.names.clone();
                        examples.point(target, best.outsiders, best.outsiders, names)
                    })
                    .collect()
            },
        ),
    }
}

fn searched(
    model: &Model,
    config: &SolverConfig,
    meter: &mut Meter,
    examples: &mut Examples,
) -> Solved {
    let reduced = Reduced::new(model, config.max_known_errors, meter);
    let first = config.first.map(|first| First {
        target: first.target.saturating_sub(reduced.free),
        ..first
    });
    let proof = search::prove_curve(&reduced, first, meter);
    let costly = |n: &usize| model.names[*n].outsiders > 0 || model.names[*n].errors > 0;
    let free: Vec<usize> = (0..model.names.len()).filter(|n| !costly(n)).collect();
    let curve = (0..=model.groups.len()).map(|target| {
        let left = target.saturating_sub(reduced.free);
        if left > reduced.groups() || proof.at_least[left] >= reduced.never {
            return FrontierPoint::blank(target, FrontierPointStatus::Impossible);
        }
        let (at_least, at_most) = (proof.at_least[left], proof.at_most[left]);
        if at_most >= reduced.never {
            return FrontierPoint::unresolved(target, at_least as usize, None);
        }
        examples.point(target, at_least as usize, at_most as usize, || {
            let mut names = reduced.names(&proof.rules[left], left);
            names.extend(&free);
            names
        })
    });
    Solved {
        method: FrontierMethod::ExactBranchAndBound,
        curve: curve.collect(),
        reason: Some(meter.reason()),
        examined: proof.steps,
    }
}

/// The curve when nothing is known but that no groups cost nothing.
fn unsolved(model: &Model) -> Vec<FrontierPoint> {
    let nothing = FrontierPoint {
        minimum: Some(0),
        known_errors: Some(0),
        ..FrontierPoint::blank(0, FrontierPointStatus::Exact)
    };
    let rest = (1..=model.groups.len()).map(|t| FrontierPoint::unresolved(t, 0, None));
    std::iter::once(nothing).chain(rest).collect()
}

/// Steps for writing examples, which can be far longer than the table when there is one for each
/// point. This is enough for about 2,000 groups.
const WRITING_LIMIT: u64 = 30_000_000;

/// Writes out rules as points of the curve.
struct Examples<'a> {
    table: &'a FrontierTable,
    model: &'a Model<'a>,
    /// The target that always gets an example.
    first: Option<usize>,
    size: usize,
    meter: Meter<'a>,
    /// Neighbouring points often share a rule.
    last: Option<(Vec<usize>, Example)>,
}

#[derive(Clone)]
struct Example {
    outsiders: usize,
    errors: usize,
    witness: Witness,
}

impl<'a> Examples<'a> {
    fn new(
        table: &'a FrontierTable,
        model: &'a Model<'a>,
        first: Option<First>,
        cancel: Option<&'a AtomicBool>,
    ) -> Self {
        let needs: usize = model.groups.iter().map(|group| group.needs.len()).sum();
        Self {
            table,
            model,
            first: first.map(|first| first.target),
            size: needs + model.names.len() + table.outsiders.len(),
            meter: Meter::start(Limits {
                work: WRITING_LIMIT,
                time: None,
                cancel,
            }),
            last: None,
        }
    }

    fn point(
        &mut self,
        target: usize,
        at_least: usize,
        at_most: usize,
        names: impl FnOnce() -> Vec<usize>,
    ) -> FrontierPoint {
        let wanted = self.first == Some(target) || self.meter.left() > 0;
        let example = wanted.then(|| self.example(names()));
        // What was counted on the table itself is what counts.
        let at_most = example.as_ref().map_or(at_most, |e| e.outsiders);
        let point = if at_least < at_most {
            FrontierPoint::unresolved(target, at_least, Some(at_most))
        } else {
            FrontierPoint {
                minimum: Some(at_most),
                known_errors: example.as_ref().map(|e| e.errors),
                ..FrontierPoint::blank(target, FrontierPointStatus::Exact)
            }
        };
        FrontierPoint {
            witness: example.map(|e| e.witness),
            ..point
        }
    }

    fn example(&mut self, names: Vec<usize>) -> Example {
        self.meter.spend(self.size);
        if let Some((_, example)) = self.last.as_ref().filter(|(last, _)| *last == names) {
            return example.clone();
        }
        let mut chosen = vec![false; self.model.names.len()];
        names.iter().for_each(|&n| chosen[n] = true);
        let outcome = self.model.outcome(&chosen);
        let keys: BTreeSet<&str> = (outcome.names.iter())
            .map(|&n| self.model.names[n].key)
            .collect();
        let named = |key: &Option<String>| key.as_ref().is_some_and(|k| keys.contains(k.as_str()));
        let example = Example {
            outsiders: outcome.outsiders,
            errors: outcome.errors,
            witness: Witness {
                groups_met: outcome.groups_met,
                outside_rows_named: (self.table.outsiders.iter())
                    .filter(|(_, key)| named(key))
                    .map(|(id, _)| id.clone())
                    .collect(),
                required_keys: keys.into_iter().map(String::from).collect(),
            },
        };
        self.last = Some((names, example.clone()));
        example
    }
}
