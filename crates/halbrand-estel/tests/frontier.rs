//! The solver against every rule there is, on tables small enough to try them all, and against
//! answers known in advance on large ones.

#[path = "../../speed.rs"]
mod speed;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use halbrand_estel::{
    compute_frontier, within_budget, zero_budget_intersection, Examples, First, FrontierMethod,
    FrontierPoint, FrontierPointStatus, FrontierReport, FrontierStatus, FrontierTable, Groups,
    Limits, SolverConfig, StopReason, Witness, MAX_ENUM_WIDTH, MAX_EXAMPLE_NAMES,
};
use proptest::prelude::*;
use speed::assert_no_square;

const LABELS: [&str; 2] = ["A", "B"];

/// A table in numbers: rows of `(key, label)` for each group, and the key of each outsider.
#[derive(Debug, Clone)]
struct Small {
    groups: Vec<(Vec<(usize, usize)>, bool)>,
    outsiders: Vec<Option<usize>>,
}

impl Small {
    fn table(&self) -> FrontierTable {
        let row = |&(k, l): &(usize, usize)| (format!("k{k}"), LABELS[l].to_string());
        let id = |g: usize| format!("g{g:02}");
        FrontierTable::new(
            (self.groups.iter().enumerate())
                .map(|(g, (rows, _))| (id(g), rows.iter().map(row).collect()))
                .collect(),
            (self.groups.iter().enumerate())
                .filter(|(_, (rows, incomplete))| rows.is_empty() || *incomplete)
                .map(|(g, _)| id(g))
                .collect(),
            (self.outsiders.iter().enumerate())
                .map(|(o, key)| (format!("o{o:02}"), key.map(|k| format!("k{k}"))))
                .collect(),
        )
        .unwrap()
    }

    /// Tries every rule that answers each key with A, with B or not at all.
    fn try_every_rule(&self, keys: usize, max_errors: usize) -> Vec<Option<usize>> {
        let mut best = vec![None; self.groups.len() + 1];
        for mut code in 0..3usize.pow(keys as u32) {
            let mut rule = vec![2; keys];
            for answer in &mut rule {
                *answer = code % 3;
                code /= 3;
            }
            let known = self.groups.iter().flat_map(|(rows, _)| rows);
            let errors = known
                .filter(|(k, l)| rule[*k] < 2 && rule[*k] != *l)
                .count();
            if errors > max_errors {
                continue;
            }
            let done = (self.groups.iter())
                .filter(|(rows, incomplete)| {
                    !incomplete && !rows.is_empty() && rows.iter().all(|(k, l)| rule[*k] == *l)
                })
                .count();
            let named = self.outsiders.iter().flatten();
            let cost = named.filter(|&&k| k < keys && rule[k] < 2).count();
            for slot in &mut best[..=done] {
                *slot = Some(slot.map_or(cost, |c: usize| c.min(cost)));
            }
        }
        best
    }
}

/// Far more steps than any table of `small` or `contested` needs, and still less than a second. The
/// hardest one that a long search for hard ones found takes 5 million.
const PLENTY: u64 = 100_000_000;

/// Mostly one label for each key, so that some groups can be completed.
fn small(
    keys: usize,
    groups: usize,
    rows: usize,
    outsiders: usize,
) -> impl Strategy<Value = Small> {
    contested(keys, groups, rows, outsiders, 0.12)
}

/// Rows have the usual label of their key, except for a share of `odd`.
fn contested(
    keys: usize,
    groups: usize,
    rows: usize,
    outsiders: usize,
    odd: f64,
) -> impl Strategy<Value = Small> {
    let row =
        (0..keys, prop::bool::weighted(odd)).prop_map(|(k, odd)| (k, (k + usize::from(odd)) % 2));
    let group = (
        prop::collection::vec(row, 0..=rows),
        prop::bool::weighted(0.1),
    );
    let outsider = prop::option::weighted(0.85, 0..keys + 2);
    (
        prop::collection::vec(group, 1..=groups),
        prop::collection::vec(outsider, 0..=outsiders),
    )
        .prop_map(|(groups, outsiders)| Small { groups, outsiders })
}

/// The minimum for each number of groups, or None if no rule completes that many.
fn minima(report: &FrontierReport) -> Vec<Option<usize>> {
    // An unproved point has no minimum either, but that does not make it impossible.
    assert_eq!(report.status, FrontierStatus::Exact);
    report.curve.iter().map(|p| p.minimum).collect()
}

/// Every exact point must come with a rule that really does what the point says.
fn check_witnesses(small: &Small, report: &FrontierReport, max_errors: usize) {
    for point in report.curve.iter().filter(|p| p.minimum.is_some()) {
        let witness = point.witness.as_ref().unwrap();
        assert!(witness.groups_met.len() >= point.target);
        let mut rule: BTreeMap<String, usize> = BTreeMap::new();
        for id in &witness.groups_met {
            let (rows, incomplete) = &small.groups[id[1..].parse::<usize>().unwrap()];
            assert!(!incomplete);
            for &(key, label) in rows {
                assert_eq!(*rule.entry(format!("k{key}")).or_insert(label), label);
            }
        }
        assert!(rule.keys().eq(&witness.required_keys));
        let known = small.groups.iter().flat_map(|(rows, _)| rows);
        let wrong = known.filter(|(k, l)| rule.get(&format!("k{k}")).is_some_and(|r| r != l));
        assert_eq!(Some(wrong.count()), point.known_errors);
        assert!(point.known_errors <= Some(max_errors));
        let outsiders = small.outsiders.iter().enumerate();
        let named: Vec<String> = outsiders
            .filter(|(_, key)| key.is_some_and(|k| rule.contains_key(&format!("k{k}"))))
            .map(|(o, _)| format!("o{o:02}"))
            .collect();
        assert_eq!(named, witness.outside_rows_named);
        assert_eq!(Some(named.len()), point.minimum);
    }
}

fn enumeration_only() -> SolverConfig {
    SolverConfig {
        allow_branch_and_bound: false,
        ..SolverConfig::default()
    }
}

fn search_only(max_known_errors: usize) -> SolverConfig {
    SolverConfig {
        enum_width_limit: 0,
        max_known_errors,
        ..SolverConfig::default()
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn small_tables_match_every_rule(small in small(6, 7, 4, 8), errors in 0usize..5) {
        let expected = small.try_every_rule(6, errors);
        let mut configs = vec![search_only(errors)];
        if errors == 0 {
            configs.push(SolverConfig::default());
        }
        for config in configs {
            let report = compute_frontier(&small.table(), &config, steps(PLENTY)).unwrap();
            prop_assert_eq!(minima(&report), expected.clone());
            prop_assert_eq!(report.reason, None);
            prop_assert_eq!(report.negative_rows, small.outsiders.len());
            check_witnesses(&small, &report, errors);
        }
    }

    #[test]
    fn a_budget_question_agrees_with_the_curve(
        small in small(6, 7, 4, 8), errors in 0usize..4, budget in 0usize..9
    ) {
        let table = small.table();
        let curve = small.try_every_rule(6, errors);
        for (target, minimum) in curve.iter().enumerate() {
            let answer = within_budget(&table, errors, target, budget, steps(PLENTY));
            prop_assert_eq!(answer, Ok(minimum.is_some_and(|m| m <= budget)));
        }
    }

    #[test]
    fn safe_groups_are_the_ones_that_cost_nothing(small in small(8, 12, 4, 6)) {
        let table = small.table();
        let safe = zero_budget_intersection(&table).safe_groups;
        let report = compute_frontier(&table, &SolverConfig::default(), steps(PLENTY)).unwrap();
        let free = minima(&report).iter().filter(|&&minimum| minimum == Some(0)).count() - 1;
        prop_assert_eq!(safe.len(), free);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(60))]

    /// Ten keys in one tangle are too many to fold away, so these reach the search itself.
    #[test]
    fn tangled_tables_match_every_rule(small in small(10, 24, 3, 40), errors in 0usize..12) {
        let expected = small.try_every_rule(10, errors);
        let report =
            compute_frontier(&small.table(), &search_only(errors), steps(PLENTY)).unwrap();
        prop_assert_eq!(minima(&report), expected);
        check_witnesses(&small, &report, errors);
    }

    #[test]
    fn a_table_with_forty_copies_of_each_row_costs_the_same(
        small in small(10, 24, 3, 40), errors in 0usize..6
    ) {
        let mut copied = small.clone();
        for (rows, _) in &mut copied.groups {
            *rows = rows.repeat(40);
        }
        let [once, often] = [(small, errors), (copied, 40 * errors)].map(|(small, errors)| {
            let config = search_only(errors);
            compute_frontier(&small.table(), &config, steps(PLENTY)).unwrap()
        });
        prop_assert_eq!(minima(&once), minima(&often));
    }

    /// With hardly any outsiders, a rule can cost just as much as it may.
    #[test]
    fn mistakes_and_labels_are_limits_too(
        small in contested(8, 30, 4, 1, 0.3), errors in 2usize..22
    ) {
        let table = small.table();
        for (target, minimum) in small.try_every_rule(8, errors).into_iter().enumerate() {
            for budget in [0, 1] {
                let answer = within_budget(&table, errors, target, budget, steps(PLENTY));
                prop_assert_eq!(answer, Ok(minimum.is_some_and(|m| m <= budget)));
            }
        }
    }

    /// Four keys that no other group needs are solved on their own, but share the mistakes.
    #[test]
    fn examples_keep_to_the_limits(
        mut small in contested(14, 40, 3, 20, 0.2),
        apart in contested(4, 12, 1, 6, 0.4),
        errors in 1usize..8,
    ) {
        for (rows, incomplete) in apart.groups {
            let shifted = rows.into_iter().map(|(key, label)| (key + 14, label));
            small.groups.push((shifted.collect(), incomplete));
        }
        small.outsiders.extend(apart.outsiders.into_iter().map(|key| key.map(|k| k + 14)));
        let report =
            compute_frontier(&small.table(), &search_only(errors), steps(PLENTY)).unwrap();
        prop_assert_eq!(report.status, FrontierStatus::Exact);
        check_witnesses(&small, &report, errors);
    }

    /// Two independent methods, on tables too large to try every rule.
    #[test]
    fn search_matches_enumeration(
        small in small(14, 60, 4, 60), target in 0usize..60, budget in 0usize..20
    ) {
        let table = small.table();
        let target = target.min(small.groups.len());
        let first = Some(First { target, budget: Some(budget) });
        let [searched, enumerated] = [0, 16].map(|enum_width_limit| {
            let config = SolverConfig { enum_width_limit, first, ..SolverConfig::default() };
            compute_frontier(&table, &config, steps(PLENTY)).unwrap()
        });
        if searched.width > 0 {
            prop_assert_eq!(searched.method, FrontierMethod::ExactBranchAndBound);
        }
        prop_assert_ne!(enumerated.method, FrontierMethod::ExactBranchAndBound);
        prop_assert_eq!(minima(&searched), minima(&enumerated));
    }

    /// A report that shows one example says the same as one that shows them all.
    #[test]
    fn leaving_out_examples_changes_nothing_else(
        small in small(10, 24, 3, 20), errors in 0usize..4, target in 0usize..24,
        started in any::<bool>(), work in prop::sample::select(vec![0u64, 5_000, PLENTY]),
    ) {
        let target = target.min(small.groups.len());
        let first = started.then_some(First { target, budget: None });
        let [every, one] = [Examples::EveryTarget, Examples::FirstTarget].map(|examples| {
            let config = SolverConfig {
                first, examples, max_known_errors: errors, ..SolverConfig::default()
            };
            compute_frontier(&small.table(), &config, steps(work)).unwrap()
        });
        prop_assert!(every.curve.iter().all(|point| point.witness.is_some()));
        let mut expected = every;
        for point in &mut expected.curve {
            point.witness = point.witness.take().filter(|_| started && point.target == target);
        }
        prop_assert_eq!(one, expected);
    }

    /// Whatever a stopped search reports must still be true.
    #[test]
    fn stopping_early_leaves_true_ranges(
        small in small(10, 24, 3, 40), errors in 0usize..6, work in 0u64..60_000
    ) {
        let table = small.table();
        let [stopped, again] = [(); 2]
            .map(|()| compute_frontier(&table, &search_only(errors), steps(work)).unwrap());
        prop_assert_eq!(&stopped, &again);
        for (point, truth) in stopped.curve.iter().zip(small.try_every_rule(10, errors)) {
            if point.status != FrontierPointStatus::Unresolved {
                prop_assert_eq!(point.minimum, truth);
                prop_assert_eq!((point.at_least, point.at_most), (None, None));
                continue;
            }
            prop_assert_eq!(stopped.reason, Some(StopReason::WorkLimit));
            prop_assert_eq!((point.minimum, point.known_errors), (None, None));
            // The example shows how `at_most` is reached.
            let named = point.witness.as_ref().unwrap().outside_rows_named.len();
            prop_assert_eq!(point.at_most.unwrap_or(0), named);
            prop_assert!(point.at_most.is_none_or(|most| point.at_least < Some(most)));
            match truth {
                Some(minimum) => {
                    prop_assert!(point.at_least <= Some(minimum));
                    prop_assert!(point.at_most.is_none_or(|most| minimum <= most));
                }
                None => prop_assert_eq!(point.at_most, None),
            }
        }
    }
}

fn row(key: impl Into<String>, label: &str) -> (String, String) {
    (key.into(), label.to_string())
}

fn table(groups: Groups, outsiders: &[(&str, &str)]) -> FrontierTable {
    let outsiders = outsiders
        .iter()
        .map(|(id, key)| (id.to_string(), Some(key.to_string())));
    FrontierTable::new(groups, BTreeSet::new(), outsiders.collect()).unwrap()
}

/// Each group has a key of its own, and the first `burdened` keys have an outsider each.
fn separate(groups: usize, burdened: usize) -> FrontierTable {
    FrontierTable::new(
        (0..groups)
            .map(|i| (format!("g{i:03}"), vec![row(format!("k{i:03}"), "A")]))
            .collect(),
        BTreeSet::new(),
        (0..burdened)
            .map(|i| (format!("o{i:03}"), Some(format!("k{i:03}"))))
            .collect(),
    )
    .unwrap()
}

/// Neighbours on a ring share a key, and every key has an outsider. Completing `t` groups in a row
/// takes `t + 1` keys, and nothing is cheaper.
fn ring(groups: usize) -> FrontierTable {
    ring_and_free(groups, 0)
}

/// A ring, and groups that cost nothing.
fn ring_and_free(groups: usize, free: usize) -> FrontierTable {
    let key = |i: usize| format!("k{:03}", i % groups);
    let free = (0..free).map(|i| (format!("free{i:03}"), vec![row(format!("f{i:03}"), "A")]));
    FrontierTable::new(
        (0..groups)
            .map(|i| {
                (
                    format!("g{i:03}"),
                    vec![row(key(i), "A"), row(key(i + 1), "A")],
                )
            })
            .chain(free)
            .collect(),
        BTreeSet::new(),
        (0..groups)
            .map(|i| (format!("o{i:03}"), Some(key(i))))
            .collect(),
    )
    .unwrap()
}

/// Names of groups can come from someone else's files, and an error is often shown in a terminal.
#[test]
fn a_table_that_contradicts_itself_is_refused_with_a_name_that_is_safe_to_show() {
    let refused = |name: &str, rows: Vec<(String, String)>, incomplete: &str| {
        let groups = BTreeMap::from([(name.to_owned(), rows)]);
        let incomplete = BTreeSet::from([incomplete.to_owned()]);
        let table = FrontierTable::new(groups, incomplete, BTreeMap::new());
        table.unwrap_err().to_string()
    };
    assert_eq!(
        refused("a", vec![row("k", "A")], "\u{1b}[2J"),
        r"incomplete group '\u{1b}[2J' is not in the table"
    );
    assert_eq!(
        refused("\u{1b}[2J", vec![], "a"),
        r"group '\u{1b}[2J' has no rows and is not marked incomplete"
    );
}

#[test]
fn width_never_changes_the_answer() {
    for groups in [1, 16, 17, 20, 21, 30, 63, 64, 65, 70, 128, 130] {
        for enum_width_limit in [0, 16, MAX_ENUM_WIDTH] {
            if groups.min(enum_width_limit) > 17 && cfg!(debug_assertions) {
                continue; // A million subsets are slow without optimisation.
            }
            let table = separate(groups, 5);
            let config = SolverConfig {
                enum_width_limit,
                ..SolverConfig::default()
            };
            let report = compute_frontier(&table, &config, Limits::default()).unwrap();
            let free = groups.saturating_sub(5);
            let expected: Vec<_> = (0..=groups).map(|t| Some(t.saturating_sub(free))).collect();
            assert_eq!(
                minima(&report),
                expected,
                "width {groups}, cap {enum_width_limit}"
            );
            assert_eq!(report.width, groups);
        }
    }
}

#[test]
fn a_table_is_enumerated_only_if_the_work_limit_allows_all_of_it() {
    use FrontierMethod::{ExactBranchAndBound, GroupUnions, KeySubsets};
    let method = |groups: usize, keys: usize, work: u64| {
        let mut rows = Groups::new();
        for key in 0..keys {
            let group = rows.entry(format!("g{}", key % groups)).or_default();
            group.push(row(format!("k{key}"), "A"));
        }
        let config = SolverConfig::default();
        let table = table(rows, &[]);
        let report = compute_frontier(&table, &config, steps(work)).unwrap();
        let enumerated = report.method != ExactBranchAndBound;
        assert!(!enumerated || report.status == FrontierStatus::Exact);
        report.method
    };
    // There are 2^3 sets of groups. Each takes 3 + 3 steps for every 64 keys that there are.
    assert_eq!(method(3, 70, 96), GroupUnions);
    assert_eq!(method(3, 70, 95), ExactBranchAndBound);
    // With as many keys as groups, it tries the keys.
    assert_eq!(method(3, 4, 1000), GroupUnions);
    assert_eq!(method(3, 3, 1000), KeySubsets);
}

#[test]
fn groups_may_need_many_keys() {
    // Each group needs 30 keys, and each outsider looks like the last key of a group.
    let group = |g: usize| (g * 30..(g + 1) * 30).map(|k| row(format!("k{k:03}"), "A"));
    let groups: Groups = (0..5)
        .map(|g| (format!("g{g}"), group(g).collect()))
        .collect();
    let outsiders = [("o1", "k029"), ("o2", "k149"), ("o3", "k149")];
    let enumerated = SolverConfig {
        allow_branch_and_bound: false,
        ..SolverConfig::default()
    };
    for config in [enumerated, search_only(0)] {
        let table = table(groups.clone(), &outsiders);
        let report = compute_frontier(&table, &config, Limits::default()).unwrap();
        let expected = [0, 0, 0, 0, 1, 3].map(Some);
        assert_eq!(minima(&report), expected);
    }
}

#[test]
fn a_width_limit_that_could_run_for_ever_is_refused() {
    for enum_width_limit in [MAX_ENUM_WIDTH + 1, 64, 100, usize::MAX] {
        let config = SolverConfig {
            enum_width_limit,
            ..SolverConfig::default()
        };
        let error = compute_frontier(&separate(3, 1), &config, Limits::default()).unwrap_err();
        assert!(error.to_string().contains("can be at most 20"), "{error}");
    }
}

#[test]
fn large_connected_tables_are_solved() {
    for groups in [10, 40, 150] {
        let report = compute_frontier(&ring(groups), &search_only(0), Limits::default()).unwrap();
        assert_eq!(report.status, FrontierStatus::Exact);
        assert_eq!(report.method, FrontierMethod::ExactBranchAndBound);
        assert!(report.subsets_examined > 0);
        let expected = |t: usize| if t == 0 || t == groups { t } else { t + 1 };
        let expected: Vec<_> = (0..=groups).map(|t| Some(expected(t))).collect();
        assert_eq!(minima(&report), expected);
    }
}

/// Groups of random keys, as many outsiders as groups, and one row in `odd` with the wrong label
/// for its key.
fn random_table(
    seed: u64,
    groups: usize,
    rows: usize,
    keys: u64,
    odd: Option<u64>,
) -> FrontierTable {
    let mut state = seed;
    let mut below = move |n: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % n
    };
    let mut any_row = || {
        let (key, odd) = (below(keys), odd.is_some_and(|odd| below(odd) == 0));
        row(
            format!("k{key:03}"),
            LABELS[(key % 2) as usize ^ usize::from(odd)],
        )
    };
    let rows = (0..groups).map(|g| (format!("g{g:03}"), (0..rows).map(|_| any_row()).collect()));
    let rows = rows.collect();
    let outsiders = (0..groups)
        .map(|o| (format!("o{o:03}"), Some(any_row().0)))
        .collect();
    FrontierTable::new(rows, BTreeSet::new(), outsiders).unwrap()
}

#[test]
fn contradicting_names_do_not_take_long() {
    for seed in 1..4 {
        // This is a twentieth of a second. Without good prices it takes far longer.
        let limits = steps(20_000_000);
        let report = compute_frontier(
            &random_table(seed, 80, 3, 80, Some(12)),
            &search_only(10),
            limits,
        )
        .unwrap();
        assert_eq!(report.status, FrontierStatus::Exact, "seed {seed}");
    }
}

#[test]
fn allowed_mistakes_are_spent_where_they_help_most() {
    let mut groups = Groups::new();
    for key in 0..12 {
        for copy in 0..=key % 3 + 1 {
            let label = if copy == 0 { "B" } else { "A" };
            groups.insert(
                format!("g{key:02}-{copy}"),
                vec![row(format!("k{key:02}"), label)],
            );
        }
    }
    let table = table(groups, &[]);
    // One mistake buys 3, 2 or 1 groups, four keys of each kind.
    for (errors, most) in [
        (0, 0),
        (1, 3),
        (4, 12),
        (5, 14),
        (8, 20),
        (9, 21),
        (12, 24),
        (99, 24),
    ] {
        let report = compute_frontier(&table, &search_only(errors), Limits::default()).unwrap();
        let reached = report.curve.iter().filter(|p| p.minimum == Some(0)).count() - 1;
        assert_eq!(reached, most, "{errors} mistakes");
        assert!(report.curve[most + 1..]
            .iter()
            .all(|p| p.status == FrontierPointStatus::Impossible));
    }
}

#[test]
fn the_cheapest_group_first_is_not_always_best() {
    let groups = Groups::from([
        ("u".into(), vec![row("p", "A")]),
        ("v".into(), vec![row("q", "A")]),
        ("w".into(), vec![row("q", "A")]),
    ]);
    let table = table(groups, &[("o1", "p"), ("o2", "q"), ("o3", "q")]);
    for enum_width_limit in [0, 16] {
        let config = SolverConfig {
            enum_width_limit,
            ..SolverConfig::default()
        };
        let report = compute_frontier(&table, &config, Limits::default()).unwrap();
        assert_eq!(minima(&report), [Some(0), Some(1), Some(2), Some(3)]);
        let witness = report.curve[2].witness.as_ref().unwrap();
        assert_eq!(witness.groups_met, ["v", "w"]);
        assert_eq!(witness.outside_rows_named, ["o2", "o3"]);
        assert_eq!(witness.required_keys, ["q"]);
    }
}

#[test]
fn a_key_is_safe_if_one_agent_and_no_outsider_has_it() {
    let groups = Groups::from([
        ("1".into(), vec![row("a", "A"), row("both", "B")]),
        ("2".into(), vec![row("a", "A"), row("b", "B")]),
        ("3".into(), vec![row("both", "A"), row("seen", "B")]),
    ]);
    let found = zero_budget_intersection(&table(groups, &[("o", "seen")]));
    assert_eq!(found.safe_keys, ["a", "b"]);
    assert_eq!(found.conflicting_keys, ["both"]);
    assert_eq!(
        (found.safe_groups, found.total_groups),
        (vec!["2".into()], 3)
    );
}

/// The East/West example: each harness alone can be named, but never both in one block.
#[test]
fn east_west_costs_one_outsider_for_each_block() {
    let groups = Groups::from([
        (
            "east".into(),
            vec![row("R", "A"), row("P", "B"), row("O", "A"), row("P", "B")],
        ),
        (
            "west".into(),
            vec![row("S", "A"), row("P", "B"), row("R", "A"), row("P", "B")],
        ),
    ]);
    let outsiders = [
        ("east/X", "W"),
        ("east/Y", "O"),
        ("west/X", "S"),
        ("west/Y", "W"),
    ];
    let table = table(groups, &outsiders);
    let report = compute_frontier(&table, &enumeration_only(), Limits::default()).unwrap();
    assert_eq!(minima(&report), [Some(0), Some(1), Some(2)]);
    let witness = report.curve[2].witness.as_ref().unwrap();
    assert_eq!(witness.outside_rows_named, ["east/Y", "west/X"]);
    assert!(zero_budget_intersection(&table).safe_groups.is_empty());
}

#[test]
fn without_outsiders_everything_that_is_possible_is_free() {
    let groups = Groups::from([
        ("a".into(), vec![row("k1", "A")]),
        ("b".into(), vec![row("k1", "B"), row("k2", "B")]),
        ("c".into(), vec![row("k3", "A")]),
    ]);
    let table = table(groups, &[]);
    for (errors, expected) in [
        (0, [Some(0), Some(0), None, None]),
        (1, [Some(0), Some(0), Some(0), None]),
    ] {
        let report = compute_frontier(&table, &search_only(errors), Limits::default()).unwrap();
        assert_eq!(minima(&report), expected);
        assert_eq!(report.negative_rows, 0);
    }
}

#[test]
fn a_table_too_wide_to_enumerate_is_left_open_if_nothing_else_is_allowed() {
    let report =
        compute_frontier(&separate(17, 3), &enumeration_only(), Limits::default()).unwrap();
    assert_eq!(report.status, FrontierStatus::Unresolved);
    assert_eq!(report.method, FrontierMethod::EnumerationLimit);
    assert_eq!(report.reason, Some(StopReason::EnumerationLimit));
    let nothing = &report.curve[0];
    assert_eq!((nothing.minimum, nothing.known_errors), (Some(0), Some(0)));
    assert!(report.curve[1..]
        .iter()
        .all(|p| p.range() == Some((0, None))));
}

/// With fewer steps left than open targets, each must still get one, or they are never used up.
#[test]
fn a_solve_ends_whatever_its_limit_is() {
    let (ended, wait) = mpsc::channel();
    thread::spawn(move || {
        let table = ring(30);
        for work in 0..3000 {
            compute_frontier(&table, &search_only(0), steps(work)).unwrap();
        }
        ended.send(()).unwrap();
    });
    // Together they take a fraction of a second.
    let is_done = wait.recv_timeout(Duration::from_secs(60));
    assert!(is_done.is_ok(), "one of them does not end");
}

#[test]
fn time_and_the_caller_can_stop_a_solve() {
    let stop = AtomicBool::new(true);
    let no_time = Limits {
        time: Some(Duration::ZERO),
        ..Limits::default()
    };
    let cancelled = Limits {
        cancel: Some(&stop),
        ..Limits::default()
    };
    for limits in [no_time, cancelled] {
        for (table, config) in [
            (ring(60), search_only(0)),
            (ring(12), SolverConfig::default()),
        ] {
            let report = compute_frontier(&table, &config, limits).unwrap();
            assert_eq!(report.status, FrontierStatus::Unresolved);
            assert_eq!(report.reason, Some(StopReason::TimeLimit));
            let answer = within_budget(&table, 0, 6, 3, limits);
            assert_eq!(answer, Err(StopReason::TimeLimit));
        }
    }
}

/// Every group needs another label for the same key. If the errors of each group are counted anew,
/// the time grows with the square of the number of groups, and nothing can stop it.
#[test]
fn many_groups_that_disagree_about_one_key_are_blocked_quickly() {
    let [few, many] = [2_500, 40_000].map(|count| {
        let group = |g| (format!("g{g}"), vec![row("k", &format!("label {g}"))]);
        table((0..count).map(group).collect(), &[])
    });
    assert_no_square("blocking groups", &few, &many, |table| {
        let report = compute_frontier(table, &search_only(0), Limits::default()).unwrap();
        assert_eq!(report.status, FrontierStatus::Exact);
        assert_eq!(report.blocked_groups.len(), report.groups);
    });
}

/// Blocks with two trials of each agent. Low key numbers are common and high ones rare. Of 10
/// trials, 7 show a key of their agent and 3 one that all agents share.
fn long_tailed(seed: u64, blocks: usize, agents: usize) -> (Groups, Vec<String>) {
    let mut state = seed;
    let mut below = move |n: usize| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as usize % n
    };
    let mut key = |agent: usize| {
        let wide = below(100) + 1;
        let number = below(wide);
        if below(10) < 7 {
            format!("{agent}-{number}")
        } else {
            format!("x{number}")
        }
    };
    let group = |b: usize| {
        let trials = (0..2 * agents).map(|t| row(key(t / 2), &format!("L{}", t / 2)));
        (format!("g{b:03}"), trials.collect())
    };
    let groups = (0..blocks).map(group).collect();
    (
        groups,
        (0..2 * blocks).map(|i| key(i % (agents + 1))).collect(),
    )
}

/// An integer program gives the same answers. The last target is one more than any rule completes.
#[test]
fn contested_keys_and_many_allowed_mistakes_are_no_obstacle() {
    for (seed, blocks, errors, answers) in [
        (1, 120, 48, [(80, Some(119)), (89, Some(155)), (90, None)]),
        (
            2,
            200,
            80,
            [(126, Some(221)), (141, Some(263)), (142, None)],
        ),
    ] {
        let (groups, outsiders) = long_tailed(seed, blocks, 2);
        let outsiders = outsiders.into_iter().enumerate();
        let outsiders = outsiders.map(|(i, key)| (format!("o{i:03}"), Some(key)));
        let table = FrontierTable::new(groups, BTreeSet::new(), outsiders.collect()).unwrap();
        for (target, minimum) in answers {
            let first = Some(First {
                target,
                budget: None,
            });
            let config = SolverConfig {
                first,
                ..search_only(errors)
            };
            let report = compute_frontier(&table, &config, steps(30_000_000)).unwrap();
            let range = minimum.map(|minimum| (minimum, Some(minimum)));
            assert_eq!(report.curve[target].range(), range, "{target} of {blocks}");
        }
    }
}

/// Without outsiders the only question is how many groups are possible.
#[test]
fn contested_keys_limit_what_is_possible_without_outsiders_too() {
    let (groups, _) = long_tailed(1, 120, 2);
    let table = FrontierTable::new(groups, BTreeSet::new(), BTreeMap::new()).unwrap();
    let report = compute_frontier(&table, &search_only(48), steps(30_000_000)).unwrap();
    let expected: Vec<_> = (0..=120).map(|t| (t <= 89).then_some(0)).collect();
    assert_eq!(minima(&report), expected);
}

fn start_with(target: usize, budget: Option<usize>) -> SolverConfig {
    SolverConfig {
        first: Some(First { target, budget }),
        ..search_only(0)
    }
}

fn steps(work: u64) -> Limits<'static> {
    Limits {
        work,
        ..Limits::default()
    }
}

#[test]
fn the_first_target_is_solved_before_the_rest() {
    let limits = steps(3_000_000);
    let report = compute_frontier(&ring(150), &start_with(70, None), limits).unwrap();
    assert_eq!(report.status, FrontierStatus::Unresolved);
    assert_eq!(report.curve[70].minimum, Some(71));

    // With 40 groups that cost nothing, 110 are as hard as 70 are without them.
    let table = ring_and_free(150, 40);
    let report = compute_frontier(&table, &start_with(110, None), limits).unwrap();
    assert_eq!(report.curve[110].minimum, Some(71));
}

#[test]
fn the_first_target_leaves_half_of_the_work_to_the_rest() {
    let table = random_table(1, 60, 4, 30, None);
    // This is enough for the first target alone, but not half of it.
    for (work, solved) in [(5_000_000, None), (8_000_000, Some(26))] {
        let report = compute_frontier(&table, &start_with(20, None), steps(work)).unwrap();
        assert_eq!(report.curve[20].minimum, solved);
        let exact = |p: &&FrontierPoint| p.status == FrontierPointStatus::Exact;
        assert!(report.curve[21..].iter().filter(exact).count() > 1);
    }
}

#[test]
fn a_budget_is_decided_before_the_minimum() {
    let table = random_table(3, 100, 4, 40, None);
    let range = |budget| {
        let config = start_with(33, budget);
        let report = compute_frontier(&table, &config, steps(10_000_000)).unwrap();
        report.curve[33].range().unwrap()
    };
    // The minimum is 47. Without the question, nobody knows yet whether 40 or 49 are enough.
    let (at_least, at_most) = range(None);
    assert!(at_least <= 40 && at_most > Some(49));
    assert!(range(Some(49)).1 <= Some(49));
    assert!(range(Some(40)).0 > 40);
}

#[test]
fn an_enormous_table_has_examples_only_where_they_fit() {
    // The names of the first 40 keys are free, and 250 groups share each of the other 8.
    let group = |g: usize| {
        let free = (0..40).map(|k| row(format!("free{k}"), "A"));
        let own = row(format!("k{}", g % 8), "A");
        (format!("g{g:04}"), free.chain([own]).collect())
    };
    let outsiders = (0..8).map(|k| (format!("o{k}"), Some(format!("k{k}"))));
    let table = FrontierTable::new(
        (0..2000).map(group).collect(),
        BTreeSet::new(),
        outsiders.collect(),
    )
    .unwrap();
    let report = compute_frontier(&table, &start_with(1999, None), Limits::default()).unwrap();
    assert_eq!(report.status, FrontierStatus::Exact);
    let expected: Vec<_> = (0..=2000usize).map(|t| Some(t.div_ceil(250))).collect();
    assert_eq!(minima(&report), expected);
    let examples = report.curve.iter().filter(|p| p.witness.is_some()).count();
    assert!((100..1000).contains(&examples), "{examples}");
    let first = report.curve[1999].witness.as_ref().unwrap();
    assert_eq!(first.groups_met.len(), 2000);
}

#[test]
fn examples_together_stay_short() {
    // The example for `t` groups holds `t` groups, `t` keys and `t` outsiders.
    let table = separate(1000, 1000);
    let report = compute_frontier(&table, &start_with(999, None), Limits::default()).unwrap();
    let expected: Vec<_> = (0..=1000).map(Some).collect();
    assert_eq!(minima(&report), expected);
    let length =
        |w: &Witness| w.groups_met.len() + w.outside_rows_named.len() + w.required_keys.len();
    let mut written = 0;
    for point in &report.curve {
        let example = point.witness.as_ref().map(length);
        let fits = written < MAX_EXAMPLE_NAMES || point.target == 999;
        assert_eq!(example, fits.then_some(3 * point.target));
        // Every point still says what its rule achieves.
        assert_eq!(point.known_errors, Some(0));
        written += example.unwrap_or(0);
    }
    assert!(report.curve[900].witness.is_none());
}

/// With far more points than anything else to solve, writing them must not take long either.
#[test]
fn an_enormous_curve_does_not_take_long() {
    let one_key = [12_500, 200_000].map(|count| {
        let groups = (0..count).map(|g| (format!("g{g}"), vec![row("k", "A")]));
        table(groups.collect(), &[("o", "k")])
    });
    let own_keys = [6_250, 100_000].map(|count| separate(count, count));
    let stop = AtomicBool::new(true);
    let stopped = Limits {
        cancel: Some(&stop),
        ..Limits::default()
    };
    for (what, [few, many], config, limits, minimum) in [
        (
            "enumerating one key",
            &one_key,
            SolverConfig::default(),
            Limits::default(),
            Some(1),
        ),
        (
            "searching one key",
            &one_key,
            search_only(0),
            Limits::default(),
            Some(1),
        ),
        ("stopping at once", &own_keys, search_only(0), stopped, None),
    ] {
        // Looking at the whole table again for each point takes far longer.
        assert_no_square(what, few, many, |table| {
            let report = compute_frontier(table, &config, limits).unwrap();
            assert_eq!(report.curve[0].minimum, Some(0));
            assert!(report.curve[1..].iter().all(|p| p.minimum == minimum));
        });
    }
}

#[test]
fn a_narrow_table_is_searched_if_trying_everything_takes_too_much_work() {
    let limits = steps(400_000);
    let report = compute_frontier(&ring(14), &SolverConfig::default(), limits).unwrap();
    assert_eq!(report.method, FrontierMethod::ExactBranchAndBound);
    let cost = |t| if t % 14 == 0 { t } else { t + 1 };
    let expected: Vec<_> = (0..=14).map(|t| Some(cost(t))).collect();
    assert_eq!(minima(&report), expected);
}

#[test]
fn of_equally_cheap_rules_the_example_completes_the_most_groups() {
    let report =
        compute_frontier(&separate(5, 2), &SolverConfig::default(), Limits::default()).unwrap();
    let met = |p: &FrontierPoint| p.witness.as_ref().unwrap().groups_met.len();
    let met: Vec<usize> = report.curve.iter().map(met).collect();
    assert_eq!(met, [3, 3, 3, 3, 4, 5]);
}

#[test]
fn the_width_counts_a_key_once_whatever_its_labels() {
    let group = |label| vec![row("k", label), row(format!("own {label}"), label)];
    let groups = ["A", "B"].map(|label| [1, 2].map(|i| (format!("{label}{i}"), group(label))));
    let table = table(groups.concat().into_iter().collect(), &[]);
    let report = compute_frontier(&table, &search_only(2), Limits::default()).unwrap();
    assert_eq!(report.conflicting_keys, ["k"]);
    assert_eq!(report.width, 3);
    let expected = [Some(0), Some(0), Some(0), None, None];
    assert_eq!(minima(&report), expected);
}

#[test]
fn tables_that_make_no_sense_are_refused() {
    let one = || Groups::from([("g".to_string(), vec![row("k", "A")])]);
    let none = BTreeMap::new;
    let refused = |groups, incomplete: &[&str]| {
        let incomplete = incomplete.iter().map(|s| s.to_string()).collect();
        FrontierTable::new(groups, incomplete, none())
            .unwrap_err()
            .to_string()
    };
    assert!(refused(Groups::new(), &[]).contains("at least one group"));
    assert!(refused(Groups::from([("g".into(), vec![])]), &[]).contains("group 'g' has no rows"));
    assert!(refused(one(), &["h"]).contains("'h' is not in the table"));

    let table = FrontierTable::new(one(), BTreeSet::new(), none()).unwrap();
    let config = SolverConfig {
        first: Some(First {
            target: 2,
            budget: None,
        }),
        ..SolverConfig::default()
    };
    let error = compute_frontier(&table, &config, Limits::default())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("target is 2 groups, but the table has only 1"),
        "{error}"
    );
}

#[test]
fn an_incomplete_group_counts_but_is_never_completed() {
    let groups = Groups::from([("g".into(), vec![]), ("h".into(), vec![row("k", "A")])]);
    let table =
        FrontierTable::new(groups, BTreeSet::from(["g".to_string()]), BTreeMap::new()).unwrap();
    let report = compute_frontier(&table, &SolverConfig::default(), Limits::default()).unwrap();
    assert_eq!(report.incomplete_groups, ["g"]);
    assert_eq!(minima(&report), [Some(0), Some(0), None]);
}
