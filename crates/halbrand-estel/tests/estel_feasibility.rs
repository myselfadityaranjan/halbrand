use std::collections::{BTreeMap, BTreeSet};

use halbrand_estel::{
    brier_calibration, clopper_pearson_ci, compute_frontier, compute_frontier_partial,
    empirical_ceiling, grouped_bootstrap_ci, profile_threshold_gap, zero_budget_intersection,
    zero_error_upper_bound, FrontierPointStatus, FrontierStatus, SolverConfig,
};

fn brute_force(
    groups: &BTreeMap<String, Vec<(String, String)>>,
    outsiders: &BTreeMap<String, String>,
) -> Vec<Option<usize>> {
    let mut key_set: BTreeSet<String> = BTreeSet::new();
    for rows in groups.values() {
        for (k, _) in rows {
            key_set.insert(k.clone());
        }
    }
    for k in outsiders.values() {
        key_set.insert(k.clone());
    }
    let keys: Vec<String> = key_set.into_iter().collect();
    let klen = keys.len();
    let mut minima: Vec<Option<usize>> = vec![None; groups.len() + 1];

    // Iterate over all 3^klen assignments (0=None, 1=A, 2=B)
    let total = 3usize.pow(klen as u32);
    for mut code in 0..total {
        let mut f: BTreeMap<&str, Option<&str>> = BTreeMap::new();
        for key in &keys {
            let v = match code % 3 {
                0 => None,
                1 => Some("A"),
                _ => Some("B"),
            };
            code /= 3;
            f.insert(key.as_str(), v);
        }
        let valid = groups.values().all(|rows| {
            rows.iter()
                .all(|(k, y)| f[k.as_str()].is_none_or(|a| a == y))
        });
        if !valid {
            continue;
        }
        let complete = groups
            .values()
            .filter(|rows| rows.iter().all(|(k, y)| f[k.as_str()] == Some(y.as_str())))
            .count();
        let loss = outsiders
            .values()
            .filter(|k| f[k.as_str()].is_some())
            .count();
        for slot in minima.iter_mut().take(complete + 1) {
            if slot.is_none_or(|prev| loss < prev) {
                *slot = Some(loss);
            }
        }
    }
    minima
}

#[test]
fn blueprint_east_west_synthetic_conflict_and_one_bit_resolution() {
    // At 450ms (first action only): East=(R,P on X; O,P on Y; C: W,O), West=(S,P on X; R,P on Y; C: S,W)
    let mut g450 = BTreeMap::new();
    g450.insert(
        "east".into(),
        vec![
            ("R".into(), "A".into()),
            ("P".into(), "B".into()),
            ("O".into(), "A".into()),
            ("P".into(), "B".into()),
        ],
    );
    g450.insert(
        "west".into(),
        vec![
            ("S".into(), "A".into()),
            ("P".into(), "B".into()),
            ("R".into(), "A".into()),
            ("P".into(), "B".into()),
        ],
    );
    let o450 = BTreeMap::from([
        ("east/C/X".into(), "W".into()),
        ("east/C/Y".into(), "O".into()),
        ("west/C/X".into(), "S".into()),
        ("west/C/Y".into(), "W".into()),
    ]);

    let res = compute_frontier(&g450, &o450, SolverConfig::lab_strict()).unwrap();
    assert_eq!(res.status, FrontierStatus::Exact);
    let mins: Vec<Option<usize>> = res.curve.iter().map(|p| p.minimum).collect();
    assert_eq!(mins, vec![Some(0), Some(1), Some(2)]);
    assert_eq!(
        res.curve[2].outside_rows_named,
        vec!["east/C/Y", "west/C/X"]
    );

    let zero = zero_budget_intersection(&g450, &o450).unwrap();
    assert!(zero.safe_groups.is_empty());
}

#[test]
fn cheapest_first_greedy_trap_and_shared_exposure_deduplication() {
    let groups = BTreeMap::from([
        ("u".into(), vec![("p".into(), "A".into())]),
        ("v".into(), vec![("q".into(), "A".into())]),
        ("w".into(), vec![("q".into(), "A".into())]),
    ]);
    let outsiders = BTreeMap::from([
        ("outside1".into(), "p".into()),
        ("outside2".into(), "q".into()),
        ("outside3".into(), "q".into()),
    ]);
    let res = compute_frontier(&groups, &outsiders, SolverConfig::default()).unwrap();
    assert_eq!(res.curve[1].minimum, Some(1));
    assert_eq!(res.curve[2].minimum, Some(2));
    assert_eq!(res.curve[2].groups_met, vec!["v", "w"]);
}

#[test]
fn exact_branch_and_bound_matches_enumeration_and_scales_past_16() {
    // 18 viable groups sharing 18 keys -> exceeds enum_width_limit=16
    let mut groups = BTreeMap::new();
    let mut outsiders = BTreeMap::new();
    for i in 0..18 {
        groups.insert(
            format!("g{i:02}"),
            vec![(format!("k{:02}", i / 2), "A".into())],
        );
    }
    for i in 0..9 {
        outsiders.insert(format!("o{i:02}"), format!("k{i:02}"));
    }
    // Note: distinct keys = 9 <= 16, so let's force 18 distinct keys too:
    let mut groups18 = BTreeMap::new();
    let mut outsiders18 = BTreeMap::new();
    for i in 0..18 {
        groups18.insert(format!("g{i:02}"), vec![(format!("k{i:02}"), "A".into())]);
        if i % 2 == 0 {
            outsiders18.insert(format!("o{i:02}"), format!("k{i:02}"));
        }
    }
    // Strict lab cap=16 must return Unresolved
    let strict = compute_frontier(&groups18, &outsiders18, SolverConfig::lab_strict()).unwrap();
    assert_eq!(strict.status, FrontierStatus::Unresolved);

    // Branch-and-bound with default config solves width=18 exactly:
    // 9 odd groups cost 0, then each even group costs 1 -> quota 9 costs 0, quota 10 costs 1, quota 18 costs 9
    let bnb = compute_frontier(&groups18, &outsiders18, SolverConfig::default()).unwrap();
    assert_eq!(bnb.status, FrontierStatus::Exact);
    assert_eq!(bnb.method, "exact_branch_and_bound");
    assert_eq!(bnb.curve[9].minimum, Some(0));
    assert_eq!(bnb.curve[10].minimum, Some(1));
    assert_eq!(bnb.curve[18].minimum, Some(9));

    // Also verify branch-and-bound agrees with brute force on a tricky 6-group panel
    let cfg_force_bnb = SolverConfig {
        enum_width_limit: 2,
        ..SolverConfig::default()
    };
    let bnb_small = compute_frontier(&groups, &outsiders, cfg_force_bnb).unwrap();
    let enum_small = compute_frontier(&groups, &outsiders, SolverConfig::default()).unwrap();
    assert_eq!(
        bnb_small
            .curve
            .iter()
            .map(|p| p.minimum)
            .collect::<Vec<_>>(),
        enum_small
            .curve
            .iter()
            .map(|p| p.minimum)
            .collect::<Vec<_>>()
    );
}

#[test]
fn verifies_frontier_against_exhaustive_brute_force_on_500_seeded_panels() {
    let mut state: u64 = 111;
    let mut next_u64 = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        state
    };

    for trial in 0..500 {
        let n_groups = (next_u64() % 5 + 1) as usize;
        let mut groups = BTreeMap::new();
        for g in 0..n_groups {
            let n_rows = (next_u64() % 4 + 1) as usize;
            let mut rows = Vec::with_capacity(n_rows);
            for _ in 0..n_rows {
                let k = format!("k{}", next_u64() % 5);
                let lbl = if next_u64() % 2 == 0 { "A" } else { "B" };
                rows.push((k, lbl.to_string()));
            }
            groups.insert(format!("g{g}"), rows);
        }
        let n_out = (next_u64() % 6 + 1) as usize;
        let mut outsiders = BTreeMap::new();
        for o in 0..n_out {
            outsiders.insert(format!("o{o}"), format!("k{}", next_u64() % 5));
        }

        let res = compute_frontier(&groups, &outsiders, SolverConfig::default()).unwrap();
        let got: Vec<Option<usize>> = res.curve.iter().map(|p| p.minimum).collect();
        let expected = brute_force(&groups, &outsiders);
        assert_eq!(got, expected, "mismatch on random panel {trial}");

        for pt in &res.curve {
            if pt.status == FrontierPointStatus::Exact {
                let req: BTreeSet<&str> = pt.required_keys.iter().map(String::as_str).collect();
                let count_exposed = outsiders
                    .values()
                    .filter(|k| req.contains(k.as_str()))
                    .count();
                assert_eq!(Some(count_exposed), pt.minimum);
            }
        }
    }
}

#[test]
fn blueprint_p17_ceiling_p22_profile_gap_and_p31_uncertainty_bounds() {
    // Blueprint p. 17: Key 1 (3 A, 1 B), Key 2 (2 B), Key 3 (1 A, 1 B) -> 6 of 8 right
    let rows = vec![
        ("k1".into(), "A".into()),
        ("k1".into(), "A".into()),
        ("k1".into(), "A".into()),
        ("k1".into(), "B".into()),
        ("k2".into(), "B".into()),
        ("k2".into(), "B".into()),
        ("k3".into(), "A".into()),
        ("k3".into(), "B".into()),
    ];
    let ceil = empirical_ceiling(&rows).unwrap();
    assert_eq!(ceil.best_forced_correct, 6);
    assert_eq!(ceil.unavoidable_errors, 2);

    // Blueprint p. 31 zero-error one-sided 95% upper limits
    let u27 = zero_error_upper_bound(27, 0.05).unwrap();
    let u300 = zero_error_upper_bound(300, 0.05).unwrap();
    let u3000 = zero_error_upper_bound(3000, 0.05).unwrap();
    assert!((u27 - 0.1050).abs() < 0.001);
    assert!((u300 - 0.00994).abs() < 0.0002);
    assert!((u3000 - 0.000998).abs() < 0.00005);

    // Clopper-Pearson + grouped bootstrap + Brier calibration
    let cp = clopper_pearson_ci(8, 10, 0.05).unwrap();
    assert!(cp.lower < 0.8 && cp.upper > 0.8);

    let clusters = vec![(4.0, 4.0), (3.0, 4.0), (4.0, 4.0), (2.0, 4.0), (4.0, 4.0)];
    let bs = grouped_bootstrap_ci(&clusters, 500, 0.05, 111).unwrap();
    assert!(bs.lower <= bs.mean && bs.mean <= bs.upper);

    let cal = brier_calibration(&[0.9, 0.8, 0.2, 0.1], &[true, true, false, false], 5).unwrap();
    assert!((cal.brier_loss - 0.025).abs() < 1e-9);

    // Profile threshold gap sanity check
    let genuine = BTreeMap::from([
        ("p1".into(), vec![1, 7]),
        ("p2".into(), vec![2, 8]),
        ("p3".into(), vec![0, 4]),
    ]);
    let nonmates = BTreeMap::from([("n1".into(), 3), ("n2".into(), 5), ("n3".into(), 6)]);
    let gap = profile_threshold_gap(
        &genuine,
        &nonmates,
        3,
        3,
        &[1, 2, 3],
        SolverConfig::default(),
    )
    .unwrap();
    assert_eq!(gap.comparison[0].best_lookup, 0);
    assert_eq!(gap.comparison[0].smallest_threshold, 4);
    assert_eq!(gap.comparison[0].threshold_false_matches, 1);
    assert_eq!(gap.comparison[0].threshold_penalty, 1);
}

/// Tries every set of names that is never wrong, straight from the problem definition.
fn brute_force_partial(
    groups: &BTreeMap<String, Vec<(String, String)>>,
    incomplete: &BTreeSet<String>,
    outsiders: &BTreeMap<String, Option<String>>,
) -> Vec<Option<usize>> {
    let mut labels: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (key, label) in groups.values().flatten() {
        labels.entry(key).or_default().insert(label);
    }
    let safe: Vec<&str> = labels
        .iter()
        .filter(|(_, l)| l.len() == 1)
        .map(|(k, _)| *k)
        .collect();
    let mut best = vec![None; groups.len() + 1];
    for mask in 0..(1usize << safe.len()) {
        let named: BTreeSet<&str> = (0..safe.len())
            .filter(|i| mask >> i & 1 == 1)
            .map(|i| safe[i])
            .collect();
        let done = groups
            .iter()
            .filter(|(g, rows)| {
                !incomplete.contains(*g) && rows.iter().all(|(k, _)| named.contains(k.as_str()))
            })
            .count();
        let cost = outsiders
            .values()
            .flatten()
            .filter(|k| named.contains(k.as_str()))
            .count();
        for slot in best.iter_mut().take(done + 1) {
            *slot = Some(slot.map_or(cost, |c: usize| c.min(cost)));
        }
    }
    best
}

#[test]
fn missing_evidence_matches_brute_force_for_both_solvers() {
    let mut state: u64 = 111;
    // The low bits of this generator repeat quickly, so draw from the high ones.
    let mut pick = |n: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 33) % n) as usize
    };
    for _ in 0..400 {
        let n_groups = pick(6) + 1;
        let mut groups = BTreeMap::new();
        let mut incomplete = BTreeSet::new();
        for g in 0..n_groups {
            let name = format!("g{g}");
            let rows: Vec<(String, String)> = (0..pick(4))
                .map(|_| {
                    let key = pick(7);
                    // Most keys keep one label; some rows disagree and create conflicts.
                    let label = (key + usize::from(pick(10) == 0)) % 2;
                    (format!("k{key}"), format!("a{label}"))
                })
                .collect();
            if rows.is_empty() || pick(4) == 0 {
                incomplete.insert(name.clone());
            }
            groups.insert(name, rows);
        }
        let outsiders: BTreeMap<String, Option<String>> = (0..pick(6) + 1)
            .map(|o| {
                let key = (pick(5) > 0).then(|| format!("k{}", pick(9)));
                (format!("o{o}"), key)
            })
            .collect();

        let expected = brute_force_partial(&groups, &incomplete, &outsiders);
        for enum_width_limit in [16, 0] {
            let cfg = SolverConfig {
                enum_width_limit,
                ..SolverConfig::default()
            };
            let report = compute_frontier_partial(&groups, &incomplete, &outsiders, cfg).unwrap();
            let got: Vec<Option<usize>> = report.curve.iter().map(|p| p.minimum).collect();
            assert_eq!(got, expected, "{groups:?} {incomplete:?} {outsiders:?}");
            assert_eq!(report.negative_rows, outsiders.len());
            assert_eq!(report.groups, groups.len());
        }
    }
}

#[test]
fn empty_group_must_be_marked_incomplete() {
    let groups = BTreeMap::from([("g".to_string(), Vec::new())]);
    let outsiders = BTreeMap::from([("o".to_string(), Some("k".to_string()))]);
    let cfg = SolverConfig::default();
    assert!(compute_frontier_partial(&groups, &BTreeSet::new(), &outsiders, cfg).is_err());

    let unknown = BTreeSet::from(["other".to_string()]);
    assert!(compute_frontier_partial(&groups, &unknown, &outsiders, cfg).is_err());

    let marked = BTreeSet::from(["g".to_string()]);
    let report = compute_frontier_partial(&groups, &marked, &outsiders, cfg).unwrap();
    assert_eq!(report.incomplete_groups, vec!["g".to_string()]);
    assert_eq!(report.curve[1].minimum, None);
}
