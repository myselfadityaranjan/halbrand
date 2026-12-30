//! The solver against every rule there is, on tables small enough to try them all, and against
//! answers known in advance on large ones.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use halbrand_estel::{
    compute_frontier, within_budget, zero_budget_intersection, FrontierMethod, FrontierPointStatus,
    FrontierReport, FrontierStatus, FrontierTable, Groups, Limits, SolverConfig, StopReason,
    MAX_ENUM_WIDTH,
};
use proptest::prelude::*;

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

/// Mostly one label for each key, so that some groups can be completed.
fn small(
    keys: usize,
    groups: usize,
    rows: usize,
    outsiders: usize,
) -> impl Strategy<Value = Small> {
    let row =
        (0..keys, prop::bool::weighted(0.12)).prop_map(|(k, odd)| (k, (k + usize::from(odd)) % 2));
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

fn minima(report: &FrontierReport) -> Vec<Option<usize>> {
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
            let report = compute_frontier(&small.table(), &config, Limits::default()).unwrap();
            prop_assert_eq!(minima(&report), expected.clone());
            prop_assert_eq!(report.status, FrontierStatus::Exact);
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
            let answer = within_budget(&table, errors, target, budget, Limits::default());
            prop_assert_eq!(answer, Some(minimum.is_some_and(|m| m <= budget)));
        }
    }

    #[test]
    fn safe_groups_are_the_ones_that_cost_nothing(small in small(8, 12, 4, 6)) {
        let table = small.table();
        let safe = zero_budget_intersection(&table).safe_groups;
        let report = compute_frontier(&table, &SolverConfig::default(), Limits::default()).unwrap();
        let free = report.curve.iter().filter(|p| p.minimum == Some(0)).count() - 1;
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
            compute_frontier(&small.table(), &search_only(errors), Limits::default()).unwrap();
        prop_assert_eq!(minima(&report), expected);
        check_witnesses(&small, &report, errors);
    }

    /// Two independent methods, on tables too large to try every rule.
    #[test]
    fn search_matches_enumeration(small in small(14, 60, 4, 60)) {
        let table = small.table();
        let [searched, enumerated] = [0, 16].map(|enum_width_limit| {
            let config = SolverConfig { enum_width_limit, ..SolverConfig::default() };
            compute_frontier(&table, &config, Limits::default()).unwrap()
        });
        if searched.width > 0 {
            prop_assert_eq!(searched.method, FrontierMethod::ExactBranchAndBound);
        }
        prop_assert_ne!(enumerated.method, FrontierMethod::ExactBranchAndBound);
        prop_assert_eq!(minima(&searched), minima(&enumerated));
    }

    /// Whatever a stopped search reports must still be true.
    #[test]
    fn stopping_early_leaves_true_ranges(
        small in small(10, 24, 3, 40), errors in 0usize..6, work in 0u64..60_000
    ) {
        let table = small.table();
        let full = compute_frontier(&table, &search_only(errors), Limits::default()).unwrap();
        let limits = Limits { work, ..Limits::default() };
        let stopped = compute_frontier(&table, &search_only(errors), limits).unwrap();
        let again = compute_frontier(&table, &search_only(errors), limits).unwrap();
        prop_assert_eq!(&stopped, &again);
        for (point, truth) in stopped.curve.iter().zip(&full.curve) {
            if point.status != FrontierPointStatus::Unresolved {
                prop_assert_eq!(point.minimum, truth.minimum);
                continue;
            }
            prop_assert_eq!(stopped.reason, Some(StopReason::WorkLimit));
            prop_assert!(point.at_most.is_none_or(|most| point.at_least < Some(most)));
            match truth.minimum {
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
    let key = |i: usize| format!("k{:03}", i % groups);
    FrontierTable::new(
        (0..groups)
            .map(|i| {
                (
                    format!("g{i:03}"),
                    vec![row(key(i), "A"), row(key(i + 1), "A")],
                )
            })
            .collect(),
        BTreeSet::new(),
        (0..groups)
            .map(|i| (format!("o{i:03}"), Some(key(i))))
            .collect(),
    )
    .unwrap()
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
        let expected = |t: usize| if t == 0 || t == groups { t } else { t + 1 };
        let expected: Vec<_> = (0..=groups).map(|t| Some(expected(t))).collect();
        assert_eq!(minima(&report), expected);
    }
}

/// Each key is read as A by `common` groups and as B by one, and one budget covers all mistakes.
/// 80 groups of three rows. One row in twelve has the wrong label for its key.
fn contradicting(mut state: u64) -> FrontierTable {
    let mut below = move |n: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % n
    };
    let mut groups = Groups::new();
    for g in 0..80 {
        let mut any_row = || {
            let (key, odd) = (below(80), below(12) == 0);
            row(
                format!("k{key:02}"),
                LABELS[usize::from((key % 2 == 0) == odd)],
            )
        };
        groups.insert(format!("g{g:02}"), vec![any_row(), any_row(), any_row()]);
    }
    let outsider = |o| (format!("o{o:02}"), Some(format!("k{:02}", below(80))));
    let outsiders = (0..40).map(outsider).collect();
    FrontierTable::new(groups, BTreeSet::new(), outsiders).unwrap()
}

#[test]
fn contradicting_names_do_not_take_long() {
    for seed in 1..4 {
        // This is a tenth of a second. Without good prices it takes ten to a thousand times more.
        let limits = Limits {
            work: 20_000_000,
            time: None,
            ..Limits::default()
        };
        let report = compute_frontier(&contradicting(seed), &search_only(10), limits).unwrap();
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
    let report = compute_frontier(&table, &SolverConfig::lab_strict(), Limits::default()).unwrap();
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
    let report = compute_frontier(
        &separate(17, 3),
        &SolverConfig::lab_strict(),
        Limits::default(),
    )
    .unwrap();
    assert_eq!(report.status, FrontierStatus::Unresolved);
    assert_eq!(report.method, FrontierMethod::EnumerationLimit);
    assert_eq!(report.reason, Some(StopReason::EnumerationLimit));
    assert_eq!(report.curve[0].minimum, Some(0));
    assert!(report.curve[1..]
        .iter()
        .all(|p| p.range() == Some((0, None))));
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
            assert_eq!(within_budget(&table, 0, 6, 3, limits), None);
        }
    }
}

/// Every group needs another label for the same key. Counting the errors of each group anew took
/// time that grew with the square of the number of groups, and nothing could stop it.
#[test]
fn many_groups_that_disagree_about_one_key_are_blocked_quickly() {
    let count = 40_000;
    let groups = (0..count).map(|g| {
        let row = ("k".to_string(), format!("label {g}"));
        (format!("g{g}"), vec![row])
    });
    let table = table(groups.collect(), &[]);
    let started = Instant::now();
    let report = compute_frontier(&table, &search_only(0), Limits::default()).unwrap();
    assert_eq!(report.status, FrontierStatus::Exact);
    assert_eq!(report.blocked_groups.len(), count);
    let took = started.elapsed();
    assert!(took < Duration::from_secs(2), "{took:?}");
}

#[test]
fn the_first_target_is_solved_before_the_rest() {
    let table = ring(150);
    let full = compute_frontier(&table, &search_only(0), Limits::default()).unwrap();
    let config = SolverConfig {
        first_target: Some(70),
        ..search_only(0)
    };
    let limits = Limits {
        work: 3_000_000,
        ..Limits::default()
    };
    let report = compute_frontier(&table, &config, limits).unwrap();
    assert_eq!(report.status, FrontierStatus::Unresolved);
    assert_eq!(report.curve[70], full.curve[70]);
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
        first_target: Some(2),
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
