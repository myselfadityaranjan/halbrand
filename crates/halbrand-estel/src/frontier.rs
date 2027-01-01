//! The fewest outsiders any rule must name to complete each number of groups.

use std::collections::BTreeSet;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::enumerate::{self, Units, MAX_ENUM_WIDTH};
use crate::error::{invalid, EstelResult};
use crate::limits::{Limits, Meter, StopReason};
use crate::reduce::Reduced;
use crate::search;
use crate::table::{FrontierTable, Model, Outcome};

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
    /// Which points of the curve come with an example of a rule.
    pub examples: Examples,
}

/// The point of the curve that matters most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct First {
    /// The number of complete groups.
    pub target: usize,
    /// Decide first whether this many outsiders are enough. That is easier than the minimum.
    pub budget: Option<usize>,
}

/// Which points of the curve come with an example of a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Examples {
    /// All of them, until the examples together hold [`MAX_EXAMPLE_NAMES`]. The first target always
    /// has one.
    EveryTarget,
    /// Only the first target, for reports that need no more.
    FirstTarget,
}

/// Names of groups, keys and outsiders that examples may hold together. One for each target can be
/// far longer than the table.
pub const MAX_EXAMPLE_NAMES: usize = 1_000_000;

impl Default for SolverConfig {
    fn default() -> Self {
        Self {
            enum_width_limit: 16,
            allow_branch_and_bound: true,
            max_known_errors: 0,
            first: None,
            examples: Examples::EveryTarget,
        }
    }
}

impl SolverConfig {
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

/// Whether the whole curve was proved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontierStatus {
    /// Every number was proved.
    Exact,
    /// Some were not.
    Unresolved,
}

/// Whether one point of the curve was proved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontierPointStatus {
    /// The minimum was proved.
    Exact,
    /// No rule completes this many groups.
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
    /// A search that leaves out what cannot be better.
    ExactBranchAndBound,
    /// Too wide to enumerate, and nothing else was allowed.
    EnumerationLimit,
}

/// One rule that reaches a point of the curve.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Witness {
    /// The groups that the rule completes.
    pub groups_met: Vec<String>,
    /// The outsiders that it names.
    pub outside_rows_named: Vec<String>,
    /// The keys that it names.
    pub required_keys: Vec<String>,
}

/// The fewest outsiders that must be named to complete at least `target` groups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontierPoint {
    /// The number of complete groups.
    pub target: usize,
    /// Whether the minimum was proved.
    pub status: FrontierPointStatus,
    /// The fewest outsiders that must be named, if that was proved.
    pub minimum: Option<usize>,
    /// Known rows that the witness gets wrong.
    pub known_errors: Option<usize>,
    /// Proved bounds on `minimum` for an unresolved point.
    pub at_least: Option<usize>,
    /// `None` if no rule is known.
    pub at_most: Option<usize>,
    /// A rule that names `minimum` outsiders, or `at_most` if the minimum was not proved. Empty if
    /// no rule is known, and left out where [`Examples`] says so.
    #[serde(flatten)]
    pub witness: Option<Witness>,
}

impl FrontierPoint {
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
    /// Whether every number was proved.
    pub status: FrontierStatus,
    /// How the table was solved.
    pub method: FrontierMethod,
    /// Why some points are unresolved.
    pub reason: Option<StopReason>,
    /// The number of completable groups or of their keys, whichever is smaller.
    pub width: usize,
    /// Subsets enumerated, or steps of the search.
    pub subsets_examined: usize,
    /// How many groups there are.
    pub groups: usize,
    /// How many outsiders could be used.
    pub negative_rows: usize,
    /// Known rows that a rule may give a wrong label.
    pub max_known_errors: usize,
    /// Keys that rows with different labels share.
    pub conflicting_keys: Vec<String>,
    /// Groups that no rule can complete, because of shared keys.
    pub blocked_groups: Vec<String>,
    /// Groups with missing evidence: counted in `groups`, never completed.
    pub incomplete_groups: Vec<String>,
    /// One point for each number of groups, from 0.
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
    let mut writer = Writer::new(table, &model, config, limits);
    let narrow = config.max_known_errors == 0 && enum_width <= config.enum_width_limit;
    let total = table.groups.len();

    let solved = if narrow && enumerate::work(&model, enum_width) <= limits.work {
        enumerated(&model, units, enum_width, &mut meter, &mut writer)
    } else if config.allow_branch_and_bound {
        searched(&model, config, &mut meter, &mut writer)
    } else {
        Solved {
            method: FrontierMethod::EnumerationLimit,
            reason: Some(StopReason::EnumerationLimit),
            examined: 0,
            curve: writer.unsolved(),
        }
    };
    let mut curve = solved.curve;
    curve.extend((curve.len()..=total).map(|target| writer.impossible(target)));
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

/// Fewest and most outsiders that each target can take, as far as the limits allow. The table must
/// have a rule that completes all of its groups.
pub(crate) fn ranges_at(
    table: &FrontierTable,
    targets: &[usize],
    limits: Limits<'_>,
) -> Vec<(usize, usize)> {
    let model = Model::new(table, 0);
    let mut meter = Meter::start(limits);
    let reduced = Reduced::new(&model, 0, &mut meter);
    let left = || targets.iter().map(|t| t.saturating_sub(reduced.free));
    let proof = search::prove_targets(&reduced, left(), &mut meter);
    left()
        .map(|t| (proof.at_least[t] as usize, proof.at_most[t] as usize))
        .collect()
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
    writer: &mut Writer,
) -> Solved {
    let best = enumerate::best_names(model, units, width, meter);
    Solved {
        method: match units {
            Units::Groups => FrontierMethod::GroupUnions,
            Units::Keys => FrontierMethod::KeySubsets,
        },
        reason: best.is_none().then(|| meter.reason()),
        examined: best.as_ref().map_or(0, |_| enumerate::subsets(width)),
        curve: match best {
            None => writer.unsolved(),
            Some(best) => {
                let points = best.into_iter().enumerate();
                points
                    .map(|(target, best)| {
                        writer.point(target, best.outsiders, best.outsiders, || best.names)
                    })
                    .collect()
            }
        },
    }
}

fn searched(
    model: &Model,
    config: &SolverConfig,
    meter: &mut Meter,
    writer: &mut Writer,
) -> Solved {
    let reduced = Reduced::new(model, config.max_known_errors, meter);
    let first = config.first.map(|first| First {
        target: first.target.saturating_sub(reduced.free),
        ..first
    });
    let proof = search::prove_curve(&reduced, first, meter);
    let costly = |n: &usize| model.names[*n].outsiders > 0 || model.names[*n].errors > 0;
    let free: Vec<usize> = (0..model.names.len()).filter(|n| !costly(n)).collect();
    let top = reduced.groups();
    let curve = (0..=model.groups.len()).map(|target| {
        let left = target.saturating_sub(reduced.free);
        if left > top || proof.at_least[left] >= reduced.never {
            return writer.impossible(target);
        }
        let (at_least, at_most) = (proof.at_least[left], proof.at_most[left]);
        if at_most >= reduced.never {
            return writer.unreached(target, at_least as usize);
        }
        writer.point(target, at_least as usize, at_most as usize, || {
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

/// Steps for counting what rules achieve. This is enough for about 2,000 groups.
const COUNTING_LIMIT: u64 = 30_000_000;

/// Writes the points of the curve, with examples where they are wanted.
struct Writer<'a> {
    table: &'a FrontierTable,
    model: &'a Model<'a>,
    /// The target that always gets an example.
    first: Option<usize>,
    examples: Examples,
    size: usize,
    counting: Meter<'a>,
    /// Names that the examples hold so far.
    written: usize,
    /// Neighbouring points often share a rule.
    last: Option<(Vec<usize>, Rc<Outcome<'a>>)>,
}

impl<'a> Writer<'a> {
    fn new(
        table: &'a FrontierTable,
        model: &'a Model<'a>,
        config: &SolverConfig,
        limits: Limits<'a>,
    ) -> Self {
        let needs: usize = model.groups.iter().map(|group| group.needs.len()).sum();
        Self {
            table,
            model,
            first: config.first.map(|first| first.target),
            examples: config.examples,
            size: needs + model.names.len() + table.outsiders.len(),
            counting: Meter::start(Limits {
                work: COUNTING_LIMIT,
                time: None,
                ..limits
            }),
            written: 0,
            last: None,
        }
    }

    /// The curve when nothing is known but that no groups cost nothing.
    fn unsolved(&self) -> Vec<FrontierPoint> {
        let nothing = FrontierPoint {
            minimum: Some(0),
            known_errors: Some(0),
            ..self.without_rule(0, FrontierPointStatus::Exact)
        };
        let rest = (1..=self.model.groups.len()).map(|target| self.unreached(target, 0));
        std::iter::once(nothing).chain(rest).collect()
    }

    fn impossible(&self, target: usize) -> FrontierPoint {
        self.without_rule(target, FrontierPointStatus::Impossible)
    }

    /// A point that may be possible, though no rule for it is known.
    fn unreached(&self, target: usize, at_least: usize) -> FrontierPoint {
        FrontierPoint {
            at_least: Some(at_least),
            ..self.without_rule(target, FrontierPointStatus::Unresolved)
        }
    }

    fn without_rule(&self, target: usize, status: FrontierPointStatus) -> FrontierPoint {
        let shown = self.examples == Examples::EveryTarget || self.first == Some(target);
        FrontierPoint {
            target,
            status,
            minimum: None,
            known_errors: None,
            at_least: None,
            at_most: None,
            witness: shown.then(Witness::default),
        }
    }

    /// A point that the rule with these names reaches.
    fn point(
        &mut self,
        target: usize,
        at_least: usize,
        at_most: usize,
        names: impl FnOnce() -> Vec<usize>,
    ) -> FrontierPoint {
        let first = self.first == Some(target);
        let counted = first || self.counting.left() > 0;
        let rule = counted.then(|| self.count(names()));
        // What was counted on the table itself is what counts.
        let at_most = rule.as_ref().map_or(at_most, |rule| rule.outsiders);
        let exact = at_least >= at_most;
        let shown =
            first || self.examples == Examples::EveryTarget && self.written < MAX_EXAMPLE_NAMES;
        FrontierPoint {
            target,
            status: if exact {
                FrontierPointStatus::Exact
            } else {
                FrontierPointStatus::Unresolved
            },
            minimum: exact.then_some(at_most),
            known_errors: rule.as_ref().filter(|_| exact).map(|rule| rule.errors),
            at_least: (!exact).then_some(at_least),
            at_most: (!exact).then_some(at_most),
            witness: rule.filter(|_| shown).map(|rule| self.write(&rule)),
        }
    }

    fn count(&mut self, names: Vec<usize>) -> Rc<Outcome<'a>> {
        self.counting.spend(self.size);
        if let Some((_, outcome)) = self.last.as_ref().filter(|(last, _)| *last == names) {
            return Rc::clone(outcome);
        }
        let mut chosen = vec![false; self.model.names.len()];
        names.iter().for_each(|&n| chosen[n] = true);
        let outcome = Rc::new(self.model.outcome(&chosen));
        self.last = Some((names, Rc::clone(&outcome)));
        outcome
    }

    fn write(&mut self, rule: &Outcome) -> Witness {
        let keys = rule.names.iter().map(|&n| self.model.names[n].key);
        let keys: BTreeSet<&str> = keys.collect();
        let named = |key: &Option<String>| key.as_ref().is_some_and(|k| keys.contains(k.as_str()));
        let outsiders = self.table.outsiders.iter().filter(|(_, key)| named(key));
        let witness = Witness {
            groups_met: rule.groups_met.iter().map(|id| id.to_string()).collect(),
            outside_rows_named: outsiders.map(|(id, _)| id.clone()).collect(),
            required_keys: keys.iter().map(|key| key.to_string()).collect(),
        };
        self.written += witness.groups_met.len()
            + witness.outside_rows_named.len()
            + witness.required_keys.len();
        witness
    }
}
