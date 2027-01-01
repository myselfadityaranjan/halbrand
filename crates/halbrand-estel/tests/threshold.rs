//! The threshold comparison against every rule and every threshold there is.

#[path = "../../speed.rs"]
mod speed;

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use halbrand_estel::{profile_threshold_gap, Limits, ProfileGapReport};
use proptest::prelude::*;
use speed::assert_no_square;

fn gap(
    genuine: &[Vec<i64>],
    nonmates: &[i64],
    targets: &[usize],
    limits: Limits,
) -> Result<ProfileGapReport, String> {
    let genuine: BTreeMap<_, _> = (genuine.iter().enumerate())
        .map(|(i, d)| (format!("p{i:03}"), d.clone()))
        .collect();
    let nonmates: BTreeMap<_, _> = (nonmates.iter().enumerate())
        .map(|(i, d)| (format!("n{i:03}"), *d))
        .collect();
    profile_threshold_gap(
        &genuine,
        &nonmates,
        genuine.len(),
        nonmates.len(),
        targets,
        limits,
    )
    .map_err(|e| e.to_string())
}

proptest! {
    #[test]
    fn matches_every_rule_and_every_threshold(
        genuine in prop::collection::vec(prop::collection::vec(0i64..8, 1..4), 1..7),
        nonmates in prop::collection::vec(0i64..8, 1..7),
    ) {
        let targets: Vec<usize> = (0..=genuine.len()).collect();
        let report = gap(&genuine, &nonmates, &targets, Limits::default()).unwrap();
        for (target, row) in report.comparison.iter().enumerate() {
            // A rule is any set of accepted distances.
            let rules = (0u32..1 << 8).map(|set| move |d: &i64| set >> d & 1 == 1);
            let best = rules
                .filter(|accepts| {
                    genuine.iter().filter(|p| p.iter().all(accepts)).count() >= target
                })
                .map(|accepts| nonmates.iter().filter(|d| accepts(d)).count())
                .min();
            prop_assert_eq!(row.best_lookup, best);

            let matched = |cut: i64| genuine.iter().filter(|p| p.iter().all(|&d| d <= cut)).count();
            let cut = (-1i64..8).find(|&cut| matched(cut) >= target).unwrap();
            let wrong = nonmates.iter().filter(|&&d| d <= cut).count();
            prop_assert_eq!((row.threshold_pairs, row.threshold_false_matches), (matched(cut), wrong));
            prop_assert_eq!(row.threshold_penalty, Some(wrong - best.unwrap()));
        }
    }
}

#[test]
fn a_study_with_many_people_is_solved() {
    // Person `i` has the distances `i` and `i + 1`, and one stranger sits at each distance.
    let genuine: Vec<Vec<i64>> = (0..100).map(|i| vec![i, i + 1]).collect();
    let nonmates: Vec<i64> = (0..101).collect();
    let report = gap(&genuine, &nonmates, &[0, 1, 50, 100], Limits::default()).unwrap();
    let rows: Vec<_> = (report.comparison.iter())
        .map(|r| (r.best_lookup, r.smallest_threshold, r.threshold_penalty))
        .collect();
    let expected =
        [(0, -1, 0), (2, 1, 0), (51, 50, 0), (101, 100, 0)].map(|(b, t, p)| (Some(b), t, Some(p)));
    assert_eq!(rows, expected);
}

#[test]
fn every_target_is_solved_if_the_best_rule_is_not_a_threshold() {
    // Fewer strangers sit at each higher distance, so the best rule takes the people from the top.
    let genuine: Vec<Vec<i64>> = (0..60).map(|i| vec![i, i + 1]).collect();
    let nonmates: Vec<i64> = (0..=60).flat_map(|d| (d..=60).map(move |_| d)).collect();
    let targets: Vec<usize> = (0..=60).rev().collect();
    let report = gap(&genuine, &nonmates, &targets, Limits::default()).unwrap();
    for row in report.comparison {
        let distances = if row.target == 0 { 0 } else { row.target + 1 };
        let best = distances * (distances + 1) / 2;
        let threshold = distances * (123 - distances) / 2;
        assert_eq!(row.best_lookup, Some(best));
        assert_eq!(row.threshold_false_matches, threshold);
    }
}

/// Nothing but the clock shows how much is still done for each target after the caller stopped.
#[test]
fn a_stopped_comparison_does_not_look_at_everything_for_each_target() {
    let stop = AtomicBool::new(true);
    let stopped = Limits {
        cancel: Some(&stop),
        ..Limits::default()
    };
    let [few, many] = [250, 4_000].map(|count| {
        let genuine: Vec<Vec<i64>> = (0..count).map(|i| vec![i, i + 1]).collect();
        let targets: Vec<usize> = (1..=genuine.len()).collect();
        (genuine, Vec::from_iter(0..=count), targets)
    });
    assert_no_square("stopping", &few, &many, |(genuine, nonmates, targets)| {
        let rows = gap(genuine, nonmates, targets, stopped).unwrap().comparison;
        assert!(rows.iter().all(|row| row.best_lookup.is_none()));
    });
}

#[test]
fn an_unproved_rule_is_a_range() {
    let genuine: Vec<Vec<i64>> = (0..100).map(|i| vec![i, i + 1, i + 7]).collect();
    let nonmates: Vec<i64> = (0..110).flat_map(|i| [i, i]).collect();
    let limits = Limits {
        work: 1000,
        ..Limits::default()
    };
    let row = &gap(&genuine, &nonmates, &[50], limits).unwrap().comparison[0];
    assert_eq!((row.best_lookup, row.threshold_penalty), (None, None));
    assert!(row.best_lookup_at_least < row.best_lookup_at_most);
    assert!(row.best_lookup_at_most <= row.threshold_false_matches);
}

#[test]
fn numbers_that_make_no_sense_are_refused() {
    let refused = |genuine: &[Vec<i64>], nonmates: &[i64], target| {
        gap(genuine, nonmates, &[1, target], Limits::default()).unwrap_err()
    };
    assert_eq!(
        refused(&[vec![1], vec![2]], &[3], 3),
        "the target is 3 profiles, but only 2 are enrolled"
    );
    assert_eq!(
        refused(&[vec![1], vec![0, -1]], &[3], 1),
        "a distance cannot be negative (got -1 for 'p001')"
    );
    assert_eq!(
        refused(&[vec![0]], &[0, -2], 1),
        "a distance cannot be negative (got -2 for 'n001')"
    );
    assert_eq!(
        refused(&[vec![1], vec![]], &[3], 1),
        "profile 'p001' has no distance; leave it out"
    );
    for (distances, expected) in [
        (
            vec![-1],
            r"a distance cannot be negative (got -1 for 'a\u{1b}[2J')",
        ),
        (
            vec![],
            r"profile 'a\u{1b}[2J' has no distance; leave it out",
        ),
    ] {
        let genuine = BTreeMap::from([("a\u{1b}[2J".to_owned(), distances)]);
        let nonmates = BTreeMap::from([("b".to_owned(), 2)]);
        let found = profile_threshold_gap(&genuine, &nonmates, 1, 1, &[1], Limits::default());
        assert_eq!(found.unwrap_err().to_string(), expected);
    }
    let nothing = "nonempty genuine pairs and nonmates required";
    assert_eq!(refused(&[], &[3], 1), nothing);
    assert_eq!(refused(&[vec![1]], &[], 1), nothing);
}

/// A profile or a stranger may lack a distance, but none can have one that was never assigned.
#[test]
fn no_more_can_be_measured_than_were_assigned() {
    let genuine = BTreeMap::from([("a".to_owned(), vec![1]), ("b".to_owned(), vec![2])]);
    let nonmates = BTreeMap::from([("c".to_owned(), 1), ("d".to_owned(), 2)]);
    let gap = |pairs, strangers| {
        let limits = Limits::default();
        profile_threshold_gap(&genuine, &nonmates, pairs, strangers, &[1], limits)
    };
    let error = |pairs, strangers| gap(pairs, strangers).unwrap_err().to_string();
    assert_eq!(
        error(1, 2),
        "assigned_pairs is 1, but 2 of them have a distance"
    );
    assert_eq!(
        error(2, 1),
        "assigned_nonmates is 1, but 2 of them have a distance"
    );
    let report = gap(3, 5).unwrap();
    assert_eq!((report.eligible_pairs, report.assigned_pairs), (2, 3));
    assert_eq!((report.eligible_nonmates, report.assigned_nonmates), (2, 5));
    assert!(gap(2, 2).is_ok());
}
