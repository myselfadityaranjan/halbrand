use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type EstelResult<T> = Result<T, EstelError>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EstelError {
    #[error("empty input: {detail}")]
    EmptyInput { detail: String },

    #[error("invalid solver parameter: {detail}")]
    InvalidParameter { detail: String },
}

/// Configuration for the exact Minimum p-Union feasibility solver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolverConfig {
    /// Maximum width (min(|viable_groups|, |distinct_keys|)) for direct bitmask enumeration.
    pub enum_width_limit: usize,
    /// Whether to invoke exact branch-and-bound when width exceeds `enum_width_limit`.
    pub allow_branch_and_bound: bool,
    /// Maximum viable-group count attempted by branch-and-bound before returning `unresolved`.
    pub bnb_width_limit: usize,
    /// Maximum search-tree nodes explored by branch-and-bound per quota before returning `unresolved`.
    pub bnb_node_budget: usize,
}

impl Default for SolverConfig {
    fn default() -> Self {
        Self {
            enum_width_limit: 16,
            allow_branch_and_bound: true,
            bnb_width_limit: 64,
            bnb_node_budget: 500_000,
        }
    }
}

impl SolverConfig {
    /// Strict `halbrand-lab` compatibility mode (direct enumeration up to width 16 only).
    pub fn lab_strict() -> Self {
        Self {
            enum_width_limit: 16,
            allow_branch_and_bound: false,
            bnb_width_limit: 16,
            bnb_node_budget: 0,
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
    /// The search stopped before proving this point; see `at_least` and `at_most`.
    Unresolved,
}

/// Exact lower-bound curve point for completing at least `target` matched groups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontierPoint {
    pub target: usize,
    pub status: FrontierPointStatus,
    pub minimum: Option<usize>,
    #[serde(default)]
    pub groups_met: Vec<String>,
    #[serde(default)]
    pub outside_rows_named: Vec<String>,
    #[serde(default)]
    pub required_keys: Vec<String>,
    /// Proven bounds on `minimum` for an unresolved point.
    #[serde(default)]
    pub at_least: Option<usize>,
    #[serde(default)]
    pub at_most: Option<usize>,
}

impl FrontierPoint {
    fn blank(target: usize, status: FrontierPointStatus) -> Self {
        Self {
            target,
            status,
            minimum: None,
            groups_met: Vec::new(),
            outside_rows_named: Vec::new(),
            required_keys: Vec::new(),
            at_least: None,
            at_most: None,
        }
    }

    fn zero() -> Self {
        Self {
            minimum: Some(0),
            ..Self::blank(0, FrontierPointStatus::Exact)
        }
    }
}

/// Complete Minimum p-Union feasibility audit output for one development table and view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontierReport {
    pub status: FrontierStatus,
    pub method: String,
    #[serde(default)]
    pub reason: Option<String>,
    pub width: usize,
    pub subsets_examined: usize,
    pub groups: usize,
    pub negative_rows: usize,
    pub conflicting_keys: Vec<String>,
    pub blocked_groups: Vec<String>,
    /// Groups with missing evidence: counted in `groups`, never credited.
    #[serde(default)]
    pub incomplete_groups: Vec<String>,
    #[serde(default)]
    pub curve: Vec<FrontierPoint>,
}

/// Fast O(N) baseline for zero allowed outsider names (Blueprint p. 23).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZeroBudgetReport {
    pub total_groups: usize,
    pub safe_keys: Vec<String>,
    pub safe_groups: Vec<String>,
    pub conflicting_keys: Vec<String>,
}

/// Computes the exact zero-budget baseline: discards any key with conflicting known labels
/// or any outsider collision and counts surviving complete groups.
pub fn zero_budget_intersection(
    groups: &BTreeMap<String, Vec<(String, String)>>,
    outsiders: &BTreeMap<String, String>,
) -> EstelResult<ZeroBudgetReport> {
    zero_budget_intersection_partial(groups, &BTreeSet::new(), outsiders)
}

/// [`zero_budget_intersection`] for tables where some groups are missing evidence.
///
/// Rows of an `incomplete` group still create conflicts, but the group is never safe.
pub fn zero_budget_intersection_partial(
    groups: &BTreeMap<String, Vec<(String, String)>>,
    incomplete: &BTreeSet<String>,
    outsiders: &BTreeMap<String, String>,
) -> EstelResult<ZeroBudgetReport> {
    check_groups(groups, incomplete)?;
    let mut wanted: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for rows in groups.values() {
        for (k, lbl) in rows {
            wanted.entry(k.as_str()).or_default().insert(lbl.as_str());
        }
    }
    let outside_keys: BTreeSet<&str> = outsiders.values().map(String::as_str).collect();
    let conflicting_keys: Vec<String> = wanted
        .iter()
        .filter(|(_, ls)| ls.len() > 1)
        .map(|(k, _)| (*k).to_string())
        .collect();
    let safe_keys_set: BTreeSet<&str> = wanted
        .iter()
        .filter(|(k, ls)| ls.len() == 1 && !outside_keys.contains(*k))
        .map(|(k, _)| *k)
        .collect();

    let safe_groups: Vec<String> = groups
        .iter()
        .filter(|(g, rows)| {
            !incomplete.contains(*g) && rows.iter().all(|(k, _)| safe_keys_set.contains(k.as_str()))
        })
        .map(|(g, _)| g.clone())
        .collect();

    Ok(ZeroBudgetReport {
        total_groups: groups.len(),
        safe_keys: safe_keys_set.into_iter().map(String::from).collect(),
        safe_groups,
        conflicting_keys,
    })
}

/// Dynamic compact bitset backed by `Vec<u64>` for exact subset union arithmetic.
#[derive(Clone, PartialEq, Eq)]
struct BitSet {
    words: Vec<u64>,
}

impl BitSet {
    fn new(bits: usize) -> Self {
        Self {
            words: vec![0u64; bits.div_ceil(64).max(1)],
        }
    }

    fn set(&mut self, idx: usize) {
        self.words[idx / 64] |= 1u64 << (idx % 64);
    }

    fn contains(&self, idx: usize) -> bool {
        (self.words[idx / 64] & (1u64 << (idx % 64))) != 0
    }

    fn union_with(&mut self, other: &Self) {
        for (a, b) in self.words.iter_mut().zip(other.words.iter()) {
            *a |= *b;
        }
    }

    fn is_subset_of(&self, superset: &Self) -> bool {
        self.words
            .iter()
            .zip(superset.words.iter())
            .all(|(&a, &b)| (a & !b) == 0)
    }

    fn count_ones(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    fn clear(&mut self) {
        self.words.fill(0);
    }
}

/// Computes the exact Minimum p-Union feasibility frontier for a fixed development table.
///
/// `groups` maps group IDs (e.g. task blocks or enrolled profile IDs) to nonempty lists of
/// `(exact_visible_key, desired_label)`. `outsiders` maps distinct negative row IDs to their
/// exact visible keys. Equal keys must receive the same deterministic answer; wrong known
/// names are forbidden; abstention is allowed.
pub fn compute_frontier(
    groups: &BTreeMap<String, Vec<(String, String)>>,
    outsiders: &BTreeMap<String, String>,
    config: SolverConfig,
) -> EstelResult<FrontierReport> {
    let outsiders = outsiders
        .iter()
        .map(|(id, key)| (id.clone(), Some(key.clone())))
        .collect();
    compute_frontier_partial(groups, &BTreeSet::new(), &outsiders, config)
}

/// [`compute_frontier`] for tables with missing evidence.
///
/// An `incomplete` group counts toward the total and its rows still create conflicts, but it can
/// never be completed. An outsider with no key can never be named, so it costs nothing and stays
/// in `negative_rows`.
pub fn compute_frontier_partial(
    groups: &BTreeMap<String, Vec<(String, String)>>,
    incomplete: &BTreeSet<String>,
    outsiders: &BTreeMap<String, Option<String>>,
    config: SolverConfig,
) -> EstelResult<FrontierReport> {
    check_groups(groups, incomplete)?;
    if outsiders.is_empty() {
        return Err(EstelError::EmptyInput {
            detail: "at least one outsider row required".to_string(),
        });
    }
    let usable: BTreeMap<String, String> = outsiders
        .iter()
        .filter_map(|(id, key)| key.as_ref().map(|k| (id.clone(), k.clone())))
        .collect();
    let mut report = solve_table(groups, incomplete, &usable, config)?;
    report.negative_rows = outsiders.len();
    report.incomplete_groups = incomplete.iter().cloned().collect();
    Ok(report)
}

fn check_groups(
    groups: &BTreeMap<String, Vec<(String, String)>>,
    incomplete: &BTreeSet<String>,
) -> EstelResult<()> {
    if groups.is_empty() {
        return Err(EstelError::EmptyInput {
            detail: "at least one group required".to_string(),
        });
    }
    if let Some((name, _)) = groups
        .iter()
        .find(|(name, rows)| rows.is_empty() && !incomplete.contains(*name))
    {
        return Err(EstelError::EmptyInput {
            detail: format!("group '{name}' has no rows and is not marked incomplete"),
        });
    }
    if let Some(name) = incomplete.iter().find(|name| !groups.contains_key(*name)) {
        return Err(EstelError::InvalidParameter {
            detail: format!("incomplete group '{name}' is not in the table"),
        });
    }
    Ok(())
}

fn solve_table(
    groups: &BTreeMap<String, Vec<(String, String)>>,
    incomplete: &BTreeSet<String>,
    outsiders: &BTreeMap<String, String>,
    config: SolverConfig,
) -> EstelResult<FrontierReport> {
    // Step 1: Identify conflicting known keys and filter to viable groups.
    let mut wanted: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for rows in groups.values() {
        for (key, label) in rows {
            wanted.entry(key.clone()).or_default().insert(label.clone());
        }
    }
    let blocked_set: BTreeSet<String> = wanted
        .iter()
        .filter(|(_, labels)| labels.len() > 1)
        .map(|(k, _)| k.clone())
        .collect();
    let conflicting_keys: Vec<String> = blocked_set.iter().cloned().collect();

    let mut viable_names: Vec<String> = Vec::new();
    let mut blocked_groups: Vec<String> = Vec::new();
    let mut viable_key_sets: Vec<BTreeSet<String>> = Vec::new();
    let mut distinct_keys_set: BTreeSet<String> = BTreeSet::new();

    for (name, rows) in groups {
        if incomplete.contains(name) {
            continue;
        }
        let ks: BTreeSet<String> = rows.iter().map(|(k, _)| k.clone()).collect();
        if ks.iter().any(|k| blocked_set.contains(k)) {
            blocked_groups.push(name.clone());
        } else {
            for k in &ks {
                distinct_keys_set.insert(k.clone());
            }
            viable_names.push(name.clone());
            viable_key_sets.push(ks);
        }
    }

    let keys: Vec<String> = distinct_keys_set.into_iter().collect();
    let key_to_idx: BTreeMap<&str, usize> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();

    let num_keys = keys.len();
    let mut burden = vec![0usize; num_keys];
    for key in outsiders.values() {
        if let Some(&idx) = key_to_idx.get(key.as_str()) {
            burden[idx] += 1;
        }
    }

    let viable_masks: Vec<BitSet> = viable_key_sets
        .iter()
        .map(|ks| {
            let mut bs = BitSet::new(num_keys);
            for k in ks {
                bs.set(key_to_idx[k.as_str()]);
            }
            bs
        })
        .collect();

    let use_groups = viable_names.len() < num_keys;
    let width = if use_groups {
        viable_names.len()
    } else {
        num_keys
    };

    if width <= config.enum_width_limit {
        let (mode, units): (&str, Vec<BitSet>) = if use_groups {
            ("group_unions", viable_masks.clone())
        } else {
            let key_units = (0..num_keys)
                .map(|i| {
                    let mut bs = BitSet::new(num_keys);
                    bs.set(i);
                    bs
                })
                .collect();
            ("key_subsets", key_units)
        };

        let subsets = 1usize << width;
        let mut best: BTreeMap<usize, (usize, usize, Vec<usize>)> = BTreeMap::new();
        let mut selected = BitSet::new(num_keys);

        for mask in 0..subsets {
            selected.clear();
            let mut m = mask;
            while m != 0 {
                let bit = m.trailing_zeros() as usize;
                selected.union_with(&units[bit]);
                m &= m - 1;
            }
            let achieved = viable_masks
                .iter()
                .filter(|vm| vm.is_subset_of(&selected))
                .count();
            let mut cost = 0usize;
            let mut key_indices = Vec::with_capacity(selected.count_ones());
            for (k_idx, &b) in burden.iter().enumerate() {
                if selected.contains(k_idx) {
                    cost += b;
                    key_indices.push(k_idx);
                }
            }
            let candidate_rank = (cost, key_indices.len(), key_indices);
            match best.get(&achieved) {
                None => {
                    best.insert(achieved, candidate_rank);
                }
                Some(prev) if candidate_rank < *prev => {
                    best.insert(achieved, candidate_rank);
                }
                _ => {}
            }
        }

        let curve = build_curve(
            groups.len(),
            &best,
            &keys,
            &viable_names,
            &viable_masks,
            outsiders,
        );
        return Ok(FrontierReport {
            status: FrontierStatus::Exact,
            method: mode.to_string(),
            reason: None,
            width,
            subsets_examined: subsets,
            groups: groups.len(),
            negative_rows: outsiders.len(),
            conflicting_keys,
            blocked_groups,
            incomplete_groups: Vec::new(),
            curve,
        });
    }

    // Exact Branch-and-Bound path for larger panels when permitted
    if !config.allow_branch_and_bound || viable_names.len() > config.bnb_width_limit {
        return Ok(FrontierReport {
            status: FrontierStatus::Unresolved,
            method: "enumeration_limit".to_string(),
            reason: Some("enumeration_limit".to_string()),
            width,
            subsets_examined: 0,
            groups: groups.len(),
            negative_rows: outsiders.len(),
            conflicting_keys,
            blocked_groups,
            incomplete_groups: Vec::new(),
            curve: std::iter::once(FrontierPoint::zero())
                .chain((1..=groups.len()).map(|quota| {
                    if quota > viable_names.len() {
                        FrontierPoint::blank(quota, FrontierPointStatus::Impossible)
                    } else {
                        FrontierPoint {
                            at_least: Some(0),
                            ..FrontierPoint::blank(quota, FrontierPointStatus::Unresolved)
                        }
                    }
                }))
                .collect(),
        });
    }

    solve_exact_branch_and_bound(
        groups.len(),
        &keys,
        &burden,
        &viable_names,
        &viable_masks,
        outsiders,
        conflicting_keys,
        blocked_groups,
        config.bnb_node_budget,
    )
}

fn bitset_cost(bs: &BitSet, burden: &[usize]) -> (usize, Vec<usize>) {
    let mut cost = 0usize;
    let mut idxs = Vec::new();
    for (i, &b) in burden.iter().enumerate() {
        if bs.contains(i) {
            cost += b;
            idxs.push(i);
        }
    }
    (cost, idxs)
}

#[allow(clippy::too_many_arguments)]
fn solve_exact_branch_and_bound(
    total_groups: usize,
    keys: &[String],
    burden: &[usize],
    viable_names: &[String],
    viable_masks: &[BitSet],
    outsiders: &BTreeMap<String, String>,
    conflicting_keys: Vec<String>,
    blocked_groups: Vec<String>,
    node_budget: usize,
) -> EstelResult<FrontierReport> {
    let m = viable_names.len();
    let num_keys = keys.len();

    // Order viable groups by ascending standalone outsider cost to find tight upper bounds early.
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by_key(|&g| {
        let (c, idxs) = bitset_cost(&viable_masks[g], burden);
        (c, idxs.len(), g)
    });
    let ordered_masks: Vec<BitSet> = order.iter().map(|&g| viable_masks[g].clone()).collect();

    let mut total_nodes = 0usize;
    let mut curve = Vec::with_capacity(total_groups + 1);

    // Quota 0 is always 0 cost with empty key set.
    curve.push(FrontierPoint::zero());
    // Once one quota runs out of budget, later ones only get the bounds already proved.
    let mut proved_minimum = 0usize;
    let mut out_of_budget = false;

    for quota in 1..=total_groups {
        if quota > m {
            curve.push(FrontierPoint::blank(quota, FrontierPointStatus::Impossible));
            continue;
        }

        // Greedy initial upper bound for quota
        let mut init_bs = BitSet::new(num_keys);
        for mask in ordered_masks.iter().take(quota) {
            init_bs.union_with(mask);
        }
        let (init_cost, init_idxs) = bitset_cost(&init_bs, burden);
        let init_complete = viable_masks
            .iter()
            .filter(|vm| vm.is_subset_of(&init_bs))
            .count();
        let unresolved = |at_most: usize| FrontierPoint {
            at_least: Some(proved_minimum),
            at_most: Some(at_most),
            ..FrontierPoint::blank(quota, FrontierPointStatus::Unresolved)
        };
        if out_of_budget {
            curve.push(unresolved(init_cost));
            continue;
        }

        struct State<'a> {
            ordered_masks: &'a [BitSet],
            viable_masks: &'a [BitSet],
            burden: &'a [usize],
            quota: usize,
            budget: usize,
            nodes: usize,
            exhausted: bool,
            // (cost, -(completed as isize), key_count, key_indices)
            best: (usize, isize, usize, Vec<usize>),
        }

        fn dfs(
            st: &mut State<'_>,
            pos: usize,
            chosen: usize,
            current: &BitSet,
            current_cost: usize,
        ) {
            if st.exhausted {
                return;
            }
            st.nodes += 1;
            if st.nodes > st.budget {
                st.exhausted = true;
                return;
            }

            // Monotone lower bound: adding more groups can never reduce outsider cost.
            if current_cost > st.best.0 {
                return;
            }

            // Count all viable groups satisfied by current key union (may exceed `chosen`).
            let completed = st
                .viable_masks
                .iter()
                .filter(|vm| vm.is_subset_of(current))
                .count();
            if completed >= st.quota {
                let (c, idxs) = bitset_cost(current, st.burden);
                let cand = (c, -(completed as isize), idxs.len(), idxs);
                if cand < st.best {
                    st.best = cand;
                }
                // Including additional groups can only increase cost or keep it equal if zero-cost;
                // if current_cost == st.best.0 we might still want zero-cost completions, otherwise prune.
                if current_cost > st.best.0 {
                    return;
                }
            }

            let remaining = st.ordered_masks.len() - pos;
            if completed + remaining < st.quota {
                return;
            }
            if pos == st.ordered_masks.len() {
                return;
            }

            // Branch 1: Include group `pos` (skip if already satisfied by `current`)
            if !st.ordered_masks[pos].is_subset_of(current) {
                let mut next = current.clone();
                next.union_with(&st.ordered_masks[pos]);
                let (next_cost, _) = bitset_cost(&next, st.burden);
                if next_cost <= st.best.0 {
                    dfs(st, pos + 1, chosen + 1, &next, next_cost);
                }
            }

            // Branch 2: Exclude group `pos`
            dfs(st, pos + 1, chosen, current, current_cost);
        }

        let mut st = State {
            ordered_masks: &ordered_masks,
            viable_masks,
            burden,
            quota,
            budget: node_budget,
            nodes: 0,
            exhausted: false,
            best: (
                init_cost,
                -(init_complete as isize),
                init_idxs.len(),
                init_idxs,
            ),
        };

        let empty = BitSet::new(num_keys);
        dfs(&mut st, 0, 0, &empty, 0);
        total_nodes += st.nodes;

        if st.exhausted {
            curve.push(unresolved(st.best.0));
            out_of_budget = true;
            continue;
        }

        let (cost, _, _, key_idxs) = st.best;
        let required_keys: Vec<String> = key_idxs.iter().map(|&i| keys[i].clone()).collect();
        let named_set: BTreeSet<&str> = required_keys.iter().map(String::as_str).collect();
        let mut named_bs = BitSet::new(num_keys);
        for &i in &key_idxs {
            named_bs.set(i);
        }
        let groups_met: Vec<String> = viable_names
            .iter()
            .zip(viable_masks.iter())
            .filter(|(_, vm)| vm.is_subset_of(&named_bs))
            .map(|(n, _)| n.clone())
            .collect();
        let outside_rows_named: Vec<String> = outsiders
            .iter()
            .filter(|(_, k)| named_set.contains(k.as_str()))
            .map(|(id, _)| id.clone())
            .collect();
        debug_assert_eq!(cost, outside_rows_named.len());

        proved_minimum = cost;
        curve.push(FrontierPoint {
            minimum: Some(cost),
            groups_met,
            outside_rows_named,
            required_keys,
            ..FrontierPoint::blank(quota, FrontierPointStatus::Exact)
        });
    }

    let (status, reason) = if out_of_budget {
        let reason = "branch_and_bound_budget_exhausted".to_string();
        (FrontierStatus::Unresolved, Some(reason))
    } else {
        (FrontierStatus::Exact, None)
    };
    Ok(FrontierReport {
        status,
        method: "exact_branch_and_bound".to_string(),
        reason,
        width: m,
        subsets_examined: total_nodes,
        groups: total_groups,
        negative_rows: outsiders.len(),
        conflicting_keys,
        blocked_groups,
        incomplete_groups: Vec::new(),
        curve,
    })
}

fn build_curve(
    total_groups: usize,
    best: &BTreeMap<usize, (usize, usize, Vec<usize>)>,
    keys: &[String],
    viable_names: &[String],
    viable_masks: &[BitSet],
    outsiders: &BTreeMap<String, String>,
) -> Vec<FrontierPoint> {
    let mut curve = Vec::with_capacity(total_groups + 1);
    for quota in 0..=total_groups {
        let chosen = best
            .iter()
            .filter(|(&n, _)| n >= quota)
            .map(|(&n, (cost, size, idxs))| (*cost, -(n as isize), *size, idxs.clone()))
            .min();
        match chosen {
            None => curve.push(FrontierPoint::blank(quota, FrontierPointStatus::Impossible)),
            Some((cost, neg_complete, _, key_idxs)) => {
                let required_keys: Vec<String> =
                    key_idxs.iter().map(|&i| keys[i].clone()).collect();
                let named_set: BTreeSet<&str> = required_keys.iter().map(String::as_str).collect();
                let mut named_bs = BitSet::new(keys.len());
                for &i in &key_idxs {
                    named_bs.set(i);
                }
                let groups_met: Vec<String> = viable_names
                    .iter()
                    .zip(viable_masks.iter())
                    .filter(|(_, vm)| vm.is_subset_of(&named_bs))
                    .map(|(name, _)| name.clone())
                    .collect();
                let outside_rows_named: Vec<String> = outsiders
                    .iter()
                    .filter(|(_, k)| named_set.contains(k.as_str()))
                    .map(|(id, _)| id.clone())
                    .collect();
                debug_assert_eq!(cost, outside_rows_named.len());
                debug_assert_eq!(groups_met.len(), (-neg_complete) as usize);
                curve.push(FrontierPoint {
                    minimum: Some(cost),
                    groups_met,
                    outside_rows_named,
                    required_keys,
                    ..FrontierPoint::blank(quota, FrontierPointStatus::Exact)
                });
            }
        }
    }
    curve
}

/// One row of the 1-to-1 verification lookup-vs-threshold gap table (Blueprint p. 22).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileGapRow {
    pub target: usize,
    pub best_lookup: usize,
    pub smallest_threshold: i64,
    pub threshold_pairs: usize,
    pub threshold_false_matches: usize,
    pub threshold_penalty: usize,
}

/// Comparison separating representation limits (`best_lookup`) from monotone threshold limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileGapReport {
    pub development_only: bool,
    pub eligible_pairs: usize,
    pub assigned_pairs: usize,
    pub eligible_nonmates: usize,
    pub assigned_nonmates: usize,
    pub comparison: Vec<ProfileGapRow>,
}

/// Computes the 1-to-1 enrolled profile lookup-vs-threshold gap (Blueprint p. 22).
///
/// `genuine_groups` maps each eligible profile ID to its integer/discretized distances across
/// conditions (e.g. familiar and shifted). `nonmates` maps each eligible nonmatch comparison ID
/// to its distance.
pub fn profile_threshold_gap(
    genuine_groups: &BTreeMap<String, Vec<i64>>,
    nonmates: &BTreeMap<String, i64>,
    assigned_pairs: usize,
    assigned_nonmates: usize,
    targets: &[usize],
    solver_config: SolverConfig,
) -> EstelResult<ProfileGapReport> {
    if genuine_groups.is_empty() || nonmates.is_empty() {
        return Err(EstelError::EmptyInput {
            detail: "nonempty genuine pairs and nonmates required".to_string(),
        });
    }

    let groups_str: BTreeMap<String, Vec<(String, String)>> = genuine_groups
        .iter()
        .map(|(id, ds)| {
            (
                id.clone(),
                ds.iter()
                    .map(|d| (format!("{d:012}"), "match".to_string()))
                    .collect(),
            )
        })
        .collect();
    let nonmates_str: BTreeMap<String, String> = nonmates
        .iter()
        .map(|(id, d)| (id.clone(), format!("{d:012}")))
        .collect();

    let frontier = compute_frontier(&groups_str, &nonmates_str, solver_config)?;
    if frontier.status != FrontierStatus::Exact {
        return Err(EstelError::InvalidParameter {
            detail: "profile threshold gap frontier was unresolved under solver cap".to_string(),
        });
    }

    let mut cuts: Vec<i64> = genuine_groups
        .values()
        .flat_map(|ds| ds.iter().copied())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    cuts.insert(0, -1);

    let count_at = |t: i64| -> usize {
        genuine_groups
            .values()
            .filter(|ds| ds.iter().all(|&d| d <= t))
            .count()
    };

    let mut comparison = Vec::new();
    for &k in targets {
        if k > genuine_groups.len() {
            continue;
        }
        let t = cuts
            .iter()
            .copied()
            .find(|&c| count_at(c) >= k)
            .ok_or_else(|| EstelError::InvalidParameter {
                detail: format!("no threshold achieves {k} genuine pairs"),
            })?;
        let best_lookup = frontier.curve[k].minimum.unwrap_or(nonmates.len());
        let thresh_fm = nonmates.values().filter(|&&d| d <= t).count();
        comparison.push(ProfileGapRow {
            target: k,
            best_lookup,
            smallest_threshold: t,
            threshold_pairs: count_at(t),
            threshold_false_matches: thresh_fm,
            threshold_penalty: thresh_fm.saturating_sub(best_lookup),
        });
    }

    Ok(ProfileGapReport {
        development_only: true,
        eligible_pairs: genuine_groups.len(),
        assigned_pairs,
        eligible_nonmates: nonmates.len(),
        assigned_nonmates,
        comparison,
    })
}
