//! The threshold comparison against every rule and every threshold there is.

use std::collections::BTreeMap;

use halbrand_estel::{profile_threshold_gap, Limits, ProfileGapReport};
use proptest::prelude::*;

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
        genuine in prop::collection::vec(prop::collection::vec(-3i64..5, 1..4), 1..7),
        nonmates in prop::collection::vec(-3i64..5, 1..7),
    ) {
        let targets: Vec<usize> = (0..=genuine.len()).collect();
        let report = gap(&genuine, &nonmates, &targets, Limits::default()).unwrap();
        for (target, row) in report.comparison.iter().enumerate() {
            // A rule is any set of accepted distances.
            let rules = (0u32..1 << 8).map(|set| move |d: &i64| set >> (d + 3) & 1 == 1);
            let best = rules
                .filter(|accepts| {
                    genuine.iter().filter(|p| p.iter().all(accepts)).count() >= target
                })
                .map(|accepts| nonmates.iter().filter(|d| accepts(d)).count())
                .min();
            prop_assert_eq!(row.best_lookup, best);

            let matched = |cut: i64| genuine.iter().filter(|p| p.iter().all(|&d| d <= cut)).count();
            let cut = (-4i64..5).find(|&cut| matched(cut) >= target).unwrap();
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
fn too_many_profiles_are_refused_with_both_numbers() {
    let error = gap(&[vec![1], vec![2]], &[3], &[1, 3], Limits::default()).unwrap_err();
    assert_eq!(error, "the target is 3 profiles, but only 2 are enrolled");
    assert!(gap(&[], &[3], &[], Limits::default()).is_err());
    assert!(gap(&[vec![1]], &[], &[1], Limits::default()).is_err());
}
