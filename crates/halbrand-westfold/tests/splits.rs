//! Which part of a study each trial lands in, at first and when trials are added.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{add, add_task, crossed, parts, plan_and_store, record, study};
use halbrand_anor::LabelSource;
use halbrand_westfold::{
    assign_grouped_splits, check_splits, check_tables, plan, verify_disjoint_splits, Label,
    SplitFraction, SplitRole, StudySplits, StudyTables, TrialSplitRow, WestfoldError,
    AGENT_RESERVED, AGENT_UNKNOWN,
};
use proptest::prelude::*;

fn split(groups: usize, seed: u64) -> Vec<SplitRole> {
    let trials: Vec<(String, String)> = (0..groups)
        .map(|i| (format!("t{i}"), format!("g{i}")))
        .collect();
    let rows = assign_grouped_splits(&trials, SplitFraction::default(), seed).unwrap();
    rows.into_iter().map(|row| row.role).collect()
}

/// Names can come from someone else's files, and an error is often shown in a terminal.
#[test]
fn errors_show_hidden_characters_of_names_as_codes() {
    use WestfoldError as E;
    let odd = || "\u{1b}[2J\u{202e}".to_owned();
    let errors = [
        E::InvalidConfig { detail: odd() },
        E::InvalidDesign { detail: odd() },
        E::NotACandidate {
            trial_id: odd(),
            label: odd(),
        },
        E::OutsiderIsCandidate {
            trial_id: odd(),
            label: odd(),
        },
        E::GroupNotRecorded {
            field: odd(),
            trial_id: odd(),
            block_id: odd(),
        },
        E::TwoSplits { trial_id: odd() },
        E::SplitLeakage {
            trials: [odd(), odd()],
            roles: [SplitRole::Fit, SplitRole::Test],
        },
        E::SettingsChanged {
            made_with: odd(),
            now: odd(),
        },
        E::TablesChanged { what: odd() },
        E::NoSuppliedSplit { trials: odd() },
        E::NotPlaced { trials: odd() },
        E::AddedAfterTest { trials: odd() },
    ];
    for error in errors {
        let text = error.to_string();
        assert!(!text.contains(['\u{1b}', '\u{202e}']), "{text:?}");
        assert!(text.contains(r"\u{1b}[2J\u{202e}"), "{text}");
    }

    let twice = [
        ("a\u{1b}[2J".to_owned(), "g".to_owned()),
        ("a\u{1b}[2J".to_owned(), "h".to_owned()),
    ];
    let error = assign_grouped_splits(&twice, SplitFraction::default(), 1).unwrap_err();
    assert_eq!(
        error.to_string(),
        r"trial a\u{1b}[2J has more than one row in the split table"
    );
}

fn sizes(parts: impl IntoIterator<Item = SplitRole>) -> [usize; 4] {
    let mut sizes = [0; 4];
    for part in parts {
        let i = SplitRole::PARTS.iter().position(|p| *p == part).unwrap();
        sizes[i] += 1;
    }
    sizes
}

fn letters(parts: impl IntoIterator<Item = SplitRole>) -> String {
    let letter = |part| match part {
        SplitRole::Fit => 'F',
        SplitRole::Selection => 'S',
        SplitRole::Calibration => 'C',
        _ => 'T',
    };
    parts.into_iter().map(letter).collect()
}

/// Recorded with version 0.2, whose splits must stay the same for the same seed.
#[test]
fn earlier_splits_are_reproduced() {
    assert_eq!(letters(split(12, 7)), "SFCFSFCFTTFF");
    assert_eq!(letters(split(30, 111)), "FTSFFFTTFTSSCCFCFFFTFFFFTFSFFC");
    assert_eq!(letters(split(6, u64::MAX)), "SFFTCF");
}

/// The second rule must not change either. A separate program that follows its description gave the
/// same letters.
#[test]
fn small_splits_and_added_tasks_stay_the_same() {
    for (seed, small, grown) in [
        (1, ["TCF", "TFFC", "TFFCF"], "FTFFSCSFFTCFFTFCFFFS"),
        (7, ["CFT", "TFCF", "TFCFF"], "FFSTFCFSFFTCFFSFCTFF"),
        (111, ["FTC", "FCTF", "FCTFF"], "CFTSFFCTFSFFFFTFCSFF"),
    ] {
        assert_eq!([3, 4, 5].map(|n| letters(split(n, seed))), small, "{seed}");

        let mut tables = study();
        tables.settings.seed = seed;
        let mut tasks = 0..;
        for n in [6, 12, 20] {
            for task in tasks.by_ref().take_while(|task| task + 1 < n) {
                add_task(&mut tables, task);
            }
            add_task(&mut tables, n - 1);
            plan_and_store(&mut tables).unwrap();
            assert_eq!(letters(parts(&tables).into_values()), grown[..n], "{seed}");
        }
    }
}

#[test]
fn small_studies_keep_a_task_for_calibration_and_test() {
    let expected = [
        [1, 0, 0, 0],
        [1, 0, 0, 1],
        [1, 0, 1, 1],
        [2, 0, 1, 1],
        [3, 0, 1, 1],
        [3, 1, 1, 1],
    ];
    for (n, expected) in (1..).zip(expected) {
        assert_eq!(sizes(split(n, 111)), expected, "{n} groups");
    }
}

#[test]
fn six_groups_or_more_get_the_rounded_shares() {
    for n in 6..600 {
        let share = |parts: f64| (n as f64 * parts / 30.0).round() as usize;
        let [fit, selection] = [share(16.0), share(4.0)];
        let rest = n - fit - 2 * selection;
        assert_eq!(sizes(split(n, 5)), [fit, selection, selection, rest], "{n}");
        assert!(rest > 0, "{n} groups have no test part");
    }
}

#[test]
fn a_part_without_a_share_stays_empty() {
    let trials = vec![("t0".into(), "g0".into()), ("t1".into(), "g1".into())];
    let only_fit = SplitFraction {
        fit: 1.0,
        selection: 0.0,
        calibration: 0.0,
        test: 0.0,
    };
    let rows = assign_grouped_splits(&trials, only_fit, 1).unwrap();
    assert!(rows.iter().all(|r| r.role == SplitRole::Fit));
    for (fit, test) in [(f64::NAN, 0.0), (0.9, 0.0), (1.5, -0.5)] {
        let wrong = SplitFraction {
            fit,
            test,
            ..only_fit
        };
        let error = assign_grouped_splits(&trials, wrong, 1).unwrap_err();
        assert!(
            error.to_string().contains("nonnegative and sum to 1.0"),
            "{error}"
        );
    }
}

/// Rounding alone would leave a part with a small share empty, or hand out more than there is.
#[test]
fn every_part_that_a_study_needs_gets_a_group_if_it_has_a_share() {
    use SplitRole::{Calibration, Fit, Selection, Test};
    let sizes = |groups: usize, [fit, selection, calibration, test]: [f64; 4]| {
        let trials: Vec<_> = (0..groups)
            .map(|i| (format!("t{i}"), format!("g{i}")))
            .collect();
        let shares = SplitFraction {
            fit,
            selection,
            calibration,
            test,
        };
        let rows = assign_grouped_splits(&trials, shares, 1).unwrap();
        [Fit, Selection, Calibration, Test]
            .map(|part| rows.iter().filter(|r| r.role == part).count())
    };
    assert_eq!(sizes(4, [0.1, 0.0, 0.9, 0.0]), [1, 0, 3, 0]);
    assert_eq!(sizes(4, [0.9, 0.0, 0.1, 0.0]), [3, 0, 1, 0]);
    assert_eq!(sizes(4, [0.9, 0.0, 0.0, 0.1]), [3, 0, 0, 1]);
    assert_eq!(sizes(4, [0.9, 0.1, 0.0, 0.0]), [4, 0, 0, 0]);
    assert_eq!(sizes(3, [0.5, 0.0, 0.5, 0.0]), [2, 0, 1, 0]);
    assert_eq!(sizes(10, [0.5, 0.2, 0.1, 0.2]), [5, 2, 1, 2]);
}

#[test]
fn trials_and_groups_need_names() {
    let refused = |trials: &[(&str, &str)]| {
        let trials: Vec<_> = (trials.iter().map(|(t, g)| (t.to_string(), g.to_string()))).collect();
        let error = assign_grouped_splits(&trials, SplitFraction::default(), 1).unwrap_err();
        error.to_string()
    };
    let unnamed = "invalid split configuration: a trial or its group has an empty name";
    assert_eq!(refused(&[("t0", "g0"), ("", "g1")]), unnamed);
    assert_eq!(refused(&[("t0", "g0"), ("t1", "")]), unnamed);
    let nothing = "invalid split configuration: cannot partition empty trial list";
    assert_eq!(refused(&[]), nothing);
}

/// Tasks that only outsiders ran cannot train, calibrate or test anything on their own.
#[test]
fn needed_parts_get_tasks_that_listed_agents_ran() {
    for seed in 0..50 {
        let mut tables = crossed(3);
        for task in 10..30 {
            add(&mut tables, &format!("t{task}"), "O", "X");
        }
        tables.settings.seed = seed;
        plan_and_store(&mut tables).unwrap();
        assert_eq!(sizes(parts(&tables).into_values()), [1, 0, 1, 1], "{seed}");
    }
}

/// All tasks of listed agents start in the fit part here. The test gets the last of them, and then
/// the calibration the next, if one is left. The letters come from the separate program as well.
#[test]
fn the_test_part_is_filled_before_calibration() {
    for (tasks, seed, expected) in [
        (2, 0, "TF"),
        (2, 3, "FT"),
        (4, 4, "FCFT"),
        (4, 5, "TFCF"),
        (5, 30, "FTFFC"),
        (5, 49, "FTFFC"),
    ] {
        let mut tables = crossed(tasks);
        for task in 10..38 {
            add(&mut tables, &format!("t{task}"), "O", "X");
        }
        tables.settings.seed = seed;
        plan_and_store(&mut tables).unwrap();
        let found = parts(&tables).into_values();
        assert_eq!(letters(found), expected, "{tasks} tasks, seed {seed}");
    }
}

/// A new task that only outsiders ran cannot fill a part that needs a listed agent.
#[test]
fn a_new_task_of_outsiders_takes_no_needed_part() {
    for seed in 0..50 {
        let mut tables = crossed(1);
        tables.settings.seed = seed;
        plan_and_store(&mut tables).unwrap();
        add(&mut tables, "t50", "O", "X");
        add_task(&mut tables, 1);
        add_task(&mut tables, 2);
        plan_and_store(&mut tables).unwrap();
        assert_eq!(sizes(parts(&tables).into_values()), [1, 0, 1, 1], "{seed}");
    }
}

#[test]
fn needed_parts_without_a_listed_agent_get_the_next_tasks() {
    for seed in 0..50 {
        let mut tables = crossed(1);
        for task in 10..38 {
            add(&mut tables, &format!("t{task}"), "O", "X");
        }
        tables.settings.seed = seed;
        plan_and_store(&mut tables).unwrap();
        assert_eq!(sizes(parts(&tables).into_values()), [1, 0, 0, 0], "{seed}");
        add_task(&mut tables, 1);
        add_task(&mut tables, 2);
        plan_and_store(&mut tables).unwrap();
        assert_eq!(sizes(parts(&tables).into_values()), [1, 0, 1, 1], "{seed}");
    }
}

#[test]
fn a_trial_cannot_be_in_two_splits() {
    let row = |group: &str| TrialSplitRow {
        trial_id: "t".into(),
        group_id: group.into(),
        role: SplitRole::Fit,
        excluded_reason: None,
    };
    let error = verify_disjoint_splits(&[row("g"), row("g")]).unwrap_err();
    assert_eq!(
        error,
        WestfoldError::TwoSplits {
            trial_id: "t".into()
        }
    );
}

#[test]
fn a_group_cannot_be_in_two_splits() {
    let mut rows = Vec::new();
    for (i, role) in [SplitRole::Fit, SplitRole::Test].into_iter().enumerate() {
        rows.push(TrialSplitRow {
            trial_id: format!("t{i}"),
            group_id: "private words".into(),
            role,
            excluded_reason: None,
        });
    }
    let error = verify_disjoint_splits(&rows).unwrap_err().to_string();
    assert_eq!(
        error,
        "split leakage detected: trials 't0' (fit) and 't1' (test) belong to one group, so they \
         need the same part of the study; correct the splits if you made them yourself, or make a \
         new study"
    );
    rows[1].excluded_reason = Some("left out".into());
    verify_disjoint_splits(&rows).unwrap();
}

// --- Outsider agents ---------------------------------------------------------------------------

fn with_outsiders(tasks: usize, agents: &[&str], seed: u64) -> StudyTables {
    let mut tables = crossed(tasks);
    tables.settings.seed = seed;
    for task in 0..tasks {
        for agent in agents {
            add(&mut tables, &format!("t{task:02}"), agent, "X");
        }
    }
    tables
}

fn agent_roles(tables: &StudyTables) -> BTreeMap<String, BTreeSet<SplitRole>> {
    let made_with = tables.splits_made_with.clone().unwrap();
    made_with.outsider_agents.unwrap()
}

/// Recorded with version 0.2.
#[test]
fn outsider_agents_keep_their_earlier_roles() {
    use SplitRole::{OutsiderCalibration as C, OutsiderDev as D, OutsiderTest as T};
    let roles = |agents: &[&str], seed| -> Vec<Vec<SplitRole>> {
        let mut tables = with_outsiders(6, agents, seed);
        plan_and_store(&mut tables).unwrap();
        let roles = agent_roles(&tables).into_values();
        roles.map(|r| r.into_iter().collect()).collect()
    };
    let all = ["O1", "O2", "O3", "O4", "O5"];
    assert_eq!(roles(&all[..1], 7), [vec![D, C]]);
    assert_eq!(roles(&all[..2], 7), [vec![T], vec![D, C]]);
    assert_eq!(roles(&all[..2], 111), [vec![D, C], vec![T]]);
    assert_eq!(roles(&all[..3], 111), [[C], [D], [T]]);
    assert_eq!(roles(&all, 7), [[T], [T], [C], [D], [D]]);
    assert_eq!(roles(&all, 111), [[T], [C], [T], [D], [D]]);
}

#[test]
fn outsiders_are_used_only_where_their_agent_and_task_meet() {
    let mut tables = with_outsiders(30, &["O1", "O2", "O3"], 111);
    plan_and_store(&mut tables).unwrap();
    let (parts, roles) = (parts(&tables), agent_roles(&tables));
    let agents: BTreeMap<&str, &str> = tables
        .labels
        .iter()
        .map(|l| (l.trial_id.as_str(), l.target.as_str()))
        .collect();
    let mut used = 0;
    for row in &tables.splits {
        let Some(task) = row.group_id.strip_suffix("::outsider") else {
            assert_eq!(row.excluded_reason, None);
            continue;
        };
        let expected = match parts[task] {
            SplitRole::Fit | SplitRole::Selection => SplitRole::OutsiderDev,
            SplitRole::Calibration => SplitRole::OutsiderCalibration,
            _ => SplitRole::OutsiderTest,
        };
        assert_eq!(row.role, expected);
        let allowed = roles[agents[row.trial_id.as_str()]].contains(&row.role);
        used += usize::from(allowed);
        let reason = (!allowed).then_some(AGENT_RESERVED);
        assert_eq!(row.excluded_reason.as_deref(), reason);
    }
    assert_eq!(used, 30);
}

/// Planning before the labels exist used to leave out every outsider for good.
#[test]
fn outsiders_labelled_after_the_plan_are_placed_then() {
    let mut in_order = with_outsiders(12, &["O1", "O2", "O3"], 3);
    let mut late = in_order.clone();
    late.labels.retain(|l| !l.target.starts_with('O'));
    let first = plan_and_store(&mut late).unwrap().report;
    assert_eq!(first.outsiders.excluded_trials, 36);
    let unknown = |t: &StudyTables| {
        let reasons = t.splits.iter().filter_map(|s| s.excluded_reason.as_deref());
        reasons.filter(|r| *r == AGENT_UNKNOWN).count()
    };
    assert_eq!(unknown(&late), 36);

    late.labels = in_order.labels.clone();
    // Version 0.2 did not store the roles of the agents.
    let mut old = late.clone();
    old.splits_made_with.as_mut().unwrap().outsider_agents = None;
    // The test must not start without them.
    for tables in [&late, &old] {
        assert_eq!(
            check_splits(tables).unwrap_err().to_string(),
            "no plan has placed 36 trials (t00/O1/X/48, t00/O2/X/49, t00/O3/X/50, ...) yet, \
             because they were added or labelled after the last one; run plan again"
        );
    }
    plan_and_store(&mut old).unwrap();
    let second = plan_and_store(&mut late).unwrap().report;
    assert_eq!(old.splits, late.splits);
    plan_and_store(&mut in_order).unwrap();
    assert_eq!(late.splits, in_order.splits);
    check_splits(&late).unwrap();
    assert_eq!(second.outsiders.excluded_trials, 24);
    assert_eq!(second.splits.added_trials, 0);
}

/// One or two outsider agents serve twice, but their first runs may show only one of these roles,
/// or none.
#[test]
fn agents_from_older_splits_get_all_their_roles_back() {
    for agents in [&["O1"][..], &["O1", "O2"], &["O1", "O2", "O3", "O4"]] {
        for seed in 0..20 {
            for first in 0..12 {
                let mut tables = with_outsiders(12, agents, seed);
                let other_task = format!("t{first:02}/O");
                let id = |t: &str| t.contains("/O") && !t.starts_with(&other_task);
                let later: Vec<_> = tables.trials.extract_if(.., |t| id(&t.trial_id)).collect();
                plan_and_store(&mut tables).unwrap();
                let mut old = tables.clone();
                old.splits_made_with.as_mut().unwrap().outsider_agents = None;
                for study in [&mut tables, &mut old] {
                    study.trials.extend(later.clone());
                    plan_and_store(study).unwrap();
                }
                assert_eq!(old.splits, tables.splits);
                assert_eq!(agent_roles(&old), agent_roles(&tables));
            }
        }
    }
}

/// Without the withdrawn agent, the others would get other roles.
#[test]
fn an_agent_from_older_splits_never_gets_a_role_that_its_runs_contradict() {
    for seed in 0..20 {
        let mut tables = with_outsiders(12, &["O1", "O2", "O3", "O4"], seed);
        plan_and_store(&mut tables).unwrap();
        let before = agent_roles(&tables);
        let gone = tables.trials.iter().filter(|t| t.trial_id.contains("/O1"));
        tables.withdrawn = gone.map(|t| t.trial_id.clone()).collect();
        tables.splits_made_with.as_mut().unwrap().outsider_agents = None;
        add(&mut tables, "t12", "O2", "X");
        plan_and_store(&mut tables).unwrap();
        let after = agent_roles(&tables);
        for agent in ["O2", "O3", "O4"] {
            assert_eq!(after[agent], before[agent], "seed {seed}");
        }
    }
}

/// Nothing has used an outsider that was left out, so its label can still be corrected. The next
/// plan used to refuse some of these labels, after the first one had taken them.
#[test]
fn an_outsider_that_was_left_out_can_get_another_label() {
    let mut tables = with_outsiders(12, &["O1", "O2", "O3"], 111);
    plan_and_store(&mut tables).unwrap();
    let excluded = |t: &StudyTables| -> Vec<usize> {
        let rows = t.splits.iter().enumerate();
        let left_out = rows.filter(|(_, row)| row.excluded_reason.is_some());
        left_out.map(|(i, _)| i).collect()
    };
    let before = excluded(&tables);
    let mut placed = 0;
    for i in &before {
        for agent in ["O1", "O2", "O3", "O4"] {
            let mut tables = tables.clone();
            tables.labels[*i].target = agent.into();
            let role = tables.splits[*i].role;
            plan_and_store(&mut tables).unwrap();
            assert!(!plan(&tables).unwrap().splits.changed);
            check_splits(&tables).unwrap();
            let used = !excluded(&tables).contains(i);
            if agent != "O4" {
                assert_eq!(used, agent_roles(&tables)[agent].contains(&role));
            }
            placed += usize::from(used);
        }
    }
    assert!(placed >= before.len(), "{placed}");

    // The test is over, so it stays where it is.
    tables.test_opened = true;
    tables.labels[before[0]].target = "O4".into();
    assert!(!plan(&tables).unwrap().splits.changed);
    check_splits(&tables).unwrap();
}

#[test]
fn an_agent_that_comes_later_serves_in_one_part_only() {
    let mut tables = with_outsiders(12, &["O1", "O2", "O3"], 111);
    plan_and_store(&mut tables).unwrap();
    add(&mut tables, "t00", "O4", "X");
    plan_and_store(&mut tables).unwrap();
    assert_eq!(agent_roles(&tables)["O4"].len(), 1);
}

#[test]
fn the_test_agents_stay_unseen_when_outsiders_are_added() {
    let mut tables = with_outsiders(12, &["O1", "O2"], 111);
    plan_and_store(&mut tables).unwrap();
    let before = agent_roles(&tables);
    for task in 0..12 {
        for agent in ["O3", "O4", "O5", "O6"] {
            add(&mut tables, &format!("t{task:02}"), agent, "X");
        }
    }
    plan_and_store(&mut tables).unwrap();
    let after = agent_roles(&tables);
    for (agent, roles) in &before {
        assert_eq!(&after[agent], roles);
    }
    let count = |role| after.values().filter(|r| r.contains(&role)).count();
    let counts = [
        SplitRole::OutsiderTest,
        SplitRole::OutsiderDev,
        SplitRole::OutsiderCalibration,
    ];
    // O1 serves twice, so it counts as half an agent before the test.
    assert_eq!(counts.map(count), [2, 3, 2]);
    let tested = after.values().filter(|r| r.contains(&counts[0]));
    assert!(tested.into_iter().all(|roles| roles.len() == 1));
}

// --- Trials that come later --------------------------------------------------------------------

/// Tasks added after the first plan used to be ignored for ever.
#[test]
fn added_tasks_join_the_study() {
    let mut tables = crossed(20);
    let first = plan_and_store(&mut tables).unwrap().report;
    let before = parts(&tables);
    assert_eq!(first.coverage.blocks, 14);
    for task in 20..200 {
        add_task(&mut tables, task);
    }
    let error = check_tables(&tables).unwrap_err().to_string();
    assert!(
        error.starts_with("no plan has placed 720 trials (t20/A/X/80, "),
        "{error} should count them"
    );

    let second = plan_and_store(&mut tables).unwrap().report;
    check_tables(&tables).unwrap();
    let after = parts(&tables);
    assert!(before.iter().all(|(group, part)| after[group] == *part));
    assert_eq!(sizes(after.into_values()), sizes(split(200, 0)));
    assert_eq!(second.coverage.blocks, 134);
    assert_eq!(second.splits.added_trials, 720);

    let third = plan(&tables).unwrap();
    assert!(!third.splits.changed);
    assert_eq!(third.report, second);

    add_task(&mut tables, 200);
    let fourth = plan_and_store(&mut tables).unwrap().report;
    assert_eq!(fourth.splits.added_trials, 724);
}

#[test]
fn a_missing_run_that_was_collected_completes_its_task() {
    let mut tables = crossed(12);
    let late: Vec<_> = tables.trials.split_off(45);
    let first = plan_and_store(&mut tables).unwrap().report;
    tables.trials.extend(late);
    let second = plan_and_store(&mut tables).unwrap().report;
    assert_eq!((first.assigned_trials, second.assigned_trials), (45, 48));
    assert_eq!(second.coverage.missing_count, 0);
    assert_eq!(tables.splits.len(), 48);
}

#[test]
fn a_small_study_grows_the_parts_it_lacks_first() {
    let mut tables = crossed(1);
    plan_and_store(&mut tables).unwrap();
    for (task, expected) in [(1, [1, 0, 0, 1]), (2, [1, 0, 1, 1]), (3, [2, 0, 1, 1])] {
        add_task(&mut tables, task);
        plan_and_store(&mut tables).unwrap();
        assert_eq!(sizes(parts(&tables).into_values()), expected);
    }
}

#[test]
fn nothing_joins_after_the_test_set_was_opened() {
    let mut tables = with_outsiders(12, &["O1", "O2", "O3"], 111);
    plan_and_store(&mut tables).unwrap();
    tables.test_opened = true;
    assert!(!plan(&tables).unwrap().splits.changed);
    check_tables(&tables).unwrap();
    // Planning again would not help, so no step may ask for it.
    add(&mut tables, "t00", "A", "X");
    assert!(refused(&tables)
        .starts_with("1 trial (t00/A/X/84) were added after the test set was opened, so they can"));
    add_task(&mut tables, 12);
    assert!(refused(&tables).starts_with(
        "5 trials (t00/A/X/84, t12/A/X/85, t12/A/Y/86, ...) were added after the test set was opened"
    ));
}

#[test]
fn nobody_places_trials_in_splits_that_came_from_elsewhere() {
    let mut tables = crossed(12);
    plan_and_store(&mut tables).unwrap();
    tables.splits_made_with = None;
    check_tables(&tables).unwrap();
    assert!(!plan(&tables).unwrap().splits.changed);
    add(&mut tables, "t00", "A", "X");
    let error = plan(&tables).unwrap_err();
    assert_eq!(error, check_tables(&tables).unwrap_err());
    let error = error.to_string();
    assert!(
        error.starts_with("1 trial (t00/A/X/48) have no row in the split table"),
        "{error}"
    );
}

#[test]
fn withdrawn_trials_keep_their_part() {
    let mut tables = crossed(12);
    plan_and_store(&mut tables).unwrap();
    tables.withdrawn = tables.trials[..4]
        .iter()
        .map(|t| t.trial_id.clone())
        .collect();
    let after = plan(&tables).unwrap();
    assert!(!after.splits.changed);
    assert_eq!(after.report.assigned_trials, 44);
    assert_eq!(after.report.withdrawn_trials, 4);
}

// --- Tables that no longer fit -----------------------------------------------------------------

/// Checks that both ways to use stored splits refuse the study.
fn refused(tables: &StudyTables) -> String {
    let error = plan(tables).unwrap_err();
    assert_eq!(check_tables(tables).unwrap_err(), error);
    error.to_string()
}

/// Records a lineage for every task that differs from the name of its block.
fn name_lineages(tables: &mut StudyTables, name: impl Fn(&str) -> String) {
    for trial in &tables.trials {
        if let Some(context) = tables.context.get_mut(&trial.trial_id) {
            context.insert("task_lineage".into(), Some(name(&trial.block_id)));
        }
    }
}

/// Two tasks each belong to one repository. A run without a context record does not say which, but
/// the other runs of its task do. It used to become a task of its own, often in another part.
#[test]
fn a_run_without_a_record_stays_with_its_task() {
    for seed in 0..50 {
        let mut tables = with_outsiders(20, &["O1", "O2", "O3"], seed);
        name_lineages(&mut tables, |task| {
            format!("repo-{}", task[1..].parse::<usize>().unwrap() / 2)
        });
        let complete = tables.clone();
        let mut i = seed as usize;
        tables.context.retain(|_, _| {
            i += 1;
            !i.is_multiple_of(4)
        });
        let report = plan_and_store(&mut tables).unwrap().report;

        let mut found: BTreeMap<&str, BTreeSet<SplitRole>> = BTreeMap::new();
        let known = |row: &&TrialSplitRow| !row.group_id.ends_with("::outsider");
        for row in tables.splits.iter().filter(known) {
            let task = &row.trial_id[..3];
            found.entry(task).or_default().insert(row.role);
        }
        assert!(found.values().all(|parts| parts.len() == 1), "{found:?}");
        let missing = |parts: [SplitRole; 2]| -> usize {
            let parts = parts.iter().map(|part| report.parts[part].missing_trials);
            parts.map(Option::unwrap).sum()
        };
        assert_eq!(
            report.coverage.missing_count,
            missing([SplitRole::Fit, SplitRole::Selection])
        );
        assert_eq!(
            report.sealed_missing_slots.len(),
            missing([SplitRole::Calibration, SplitRole::Test])
        );

        // The other records arrive later, and nothing moves.
        let before = tables.splits.clone();
        tables.context = complete.context;
        assert!(plan_and_store(&mut tables).unwrap().report.complete);
        assert_eq!(tables.splits, before);
    }
}

/// If no run of a task has a record yet, its block stands for it.
#[test]
fn a_lineage_can_be_recorded_after_the_first_plan() {
    let mut tables = crossed(12);
    let late = |id: &str| id.starts_with("t00") || id.starts_with("t01");
    let records = tables.context.clone();
    tables.context.retain(|id, _| !late(id));
    plan_and_store(&mut tables).unwrap();
    let parts = parts(&tables);
    tables.context = records;

    let mut one_each = tables.clone();
    name_lineages(&mut one_each, |task| format!("repo-{task}"));
    check_tables(&one_each).unwrap();
    // A new task of the same repository joins it.
    add_task(&mut one_each, 12);
    name_lineages(&mut one_each, |task| match task {
        "t12" => "repo-t00".into(),
        _ => format!("repo-{task}"),
    });
    plan_and_store(&mut one_each).unwrap();
    let part = |task: &str| {
        let mut rows = one_each.splits.iter();
        rows.find(|row| row.trial_id.starts_with(task))
            .unwrap()
            .role
    };
    assert_eq!((part("t00"), part("t12")), (parts["t00"], parts["t00"]));

    // Even if the records of its first task are lost by then.
    for seed in 0..20 {
        let mut lost = crossed(12);
        lost.settings.seed = seed;
        name_lineages(&mut lost, |task| format!("repo-{task}"));
        plan_and_store(&mut lost).unwrap();
        lost.context.retain(|id, _| !id.starts_with("t00"));
        let id = add(&mut lost, "t12", "A", "X");
        let context = lost.context.get_mut(&id).unwrap();
        context.insert("task_lineage".into(), Some("repo-t00".into()));
        plan_and_store(&mut lost).unwrap();
        let joined = lost.splits.iter().find(|row| row.trial_id == id);
        assert_eq!(joined.unwrap().role, lost.splits[0].role, "{seed}");
    }

    // The records can also show that related tasks were split already.
    let other = parts.iter().find(|(_, part)| **part != parts["t00"]);
    let other = other.unwrap().0.as_str();
    name_lineages(&mut tables, |task| match task {
        task if task == other => "repo-t00".into(),
        _ => format!("repo-{task}"),
    });
    assert!(refused(&tables).starts_with("split leakage detected: trials 't"));
}

#[test]
fn changed_tables_are_noticed() {
    let mut tables = with_outsiders(12, &["O1", "O2", "O3"], 111);
    name_lineages(&mut tables, |task| format!("repo-{task}"));
    plan_and_store(&mut tables).unwrap();
    let known = tables.trials[0].trial_id.clone();
    let row = |t: &StudyTables, reason: Option<&str>| {
        let outsiders = t.splits.iter().filter(|s| s.group_id.contains("::"));
        let mut found = outsiders.filter(|s| s.excluded_reason.as_deref() == reason);
        found.next().unwrap().trial_id.clone()
    };
    let used = row(&tables, None);

    let mut moved = tables.clone();
    let context = moved.context.get_mut(&known).unwrap();
    context.insert("task_lineage".into(), Some("other".into()));
    assert!(
        refused(&moved).contains("was split with the group 'repo-t00' and now belongs to 'other'")
    );

    let mut relabelled = tables.clone();
    let label = relabelled.labels.iter_mut().find(|l| l.trial_id == used);
    let label = label.unwrap();
    label.target = if label.target == "O1" { "O2" } else { "O1" }.into();
    assert!(refused(&relabelled).contains(&format!("the label of outsider trial {used} is not")));

    // A block only ever stands for a lineage. In other fields its name is a value like any other.
    let mut family = crossed(6);
    family.settings.group_by = vec!["family".into()];
    record(&mut family, "family", |_, _, i| {
        Some(format!("t{:02}", i / 4))
    });
    plan_and_store(&mut family).unwrap();
    record(&mut family, "family", |_, _, i| Some(format!("f{}", i / 4)));
    assert!(refused(&family).contains("the group 't00' and now belongs to 'f0'"));

    let mut unlisted = tables.clone();
    unlisted.trials[0].planned_role = halbrand_anor::PlannedRole::Outsider;
    unlisted.labels[0].target = "O1".into();
    assert!(refused(&unlisted).contains("was split as a known trial and is now planned as an out"));

    // This names the same groups, but the next task could get another one.
    let mut regrouped = tables.clone();
    regrouped.settings.group_by = vec!["task_lineage".into()];
    assert!(refused(&regrouped).contains("group_by = [], but study.toml now says seed = 111 and"));

    let mut replanned = tables.clone();
    replanned.settings.candidates.push("O1".into());
    for trial in &mut replanned.trials {
        if trial.trial_id.contains("/O1/") {
            trial.planned_role = halbrand_anor::PlannedRole::Known;
        }
    }
    assert!(refused(&replanned).contains("was split as an outsider and is now planned as a known"));

    let mut reseeded = tables.clone();
    reseeded.settings.seed = 5;
    assert_eq!(
        refused(&reseeded),
        "the splits were made with seed = 111 and group_by = [], but study.toml now says seed = 5 \
         and group_by = []; make a new study to split the trials differently"
    );
}

/// The lineage may be one of several fields. The others may not change.
#[test]
fn a_lineage_can_come_late_among_other_fields() {
    let mut tables = crossed(12);
    tables.settings.group_by = vec!["family".into(), "task_lineage".into()];
    let family = |_: &str, _: &str, i: usize| Some(format!("f{}", i / 8));
    record(&mut tables, "family", family);
    let recorded = tables.context.clone();
    for context in tables.context.values_mut() {
        context.remove("task_lineage");
    }
    plan_and_store(&mut tables).unwrap();
    assert_eq!(tables.splits[0].group_id, r#"["f0", "t00"]"#);

    tables.context = recorded;
    name_lineages(&mut tables, |task| format!("repo-{task}"));
    check_splits(&tables).unwrap();
    assert!(!plan(&tables).unwrap().splits.changed);
    // New runs find their task under its new name.
    let mut grown = tables.clone();
    for i in 0..12 {
        let id = add(&mut grown, &format!("t{i:02}"), "A", "X");
        let context = grown.context[&tables.trials[i * 4].trial_id].clone();
        grown.context.insert(id, context);
    }
    plan_and_store(&mut grown).unwrap();
    for (i, joined) in grown.splits[48..].iter().enumerate() {
        let first = &grown.splits[i * 4];
        assert_eq!(
            (joined.role, &joined.group_id),
            (first.role, &first.group_id)
        );
    }

    record(&mut tables, "family", |_, _, i| {
        Some(format!("f{}", i / 8 + 1))
    });
    assert!(refused(&tables).contains(
        r#"was split with the group '["f0", "t00"]' and now belongs to '["f1", "repo-t00"]'"#
    ));
}

/// Whoever withdraws takes their records along. The task keeps the group that it was split with.
#[test]
fn a_task_keeps_its_group_without_its_only_record() {
    for fields in [&[][..], &["task_lineage"], &["family", "task_lineage"]] {
        for seed in 0..30 {
            let mut tables = crossed(20);
            tables.settings.seed = seed;
            tables.settings.group_by = fields.iter().map(|f| (*f).to_owned()).collect();
            record(&mut tables, "family", |_, _, i| Some(format!("f{}", i / 4)));
            name_lineages(&mut tables, |task| format!("repo-{task}"));
            let only = tables.trials[0].trial_id.clone();
            let record = tables.context[&only].clone();
            tables
                .context
                .retain(|id, _| !id.starts_with("t00") || *id == only);
            plan_and_store(&mut tables).unwrap();
            let before = tables.splits.clone();

            tables.withdrawn = [only.clone()].into();
            tables.context.remove(&only);
            let again = add(&mut tables, "t00", "A", "X");
            tables.context.remove(&again);
            plan_and_store(&mut tables).unwrap();
            check_splits(&tables).unwrap();
            assert_eq!(tables.splits[..before.len()], before[..]);
            let joined = tables.splits.last().unwrap();
            assert_eq!(joined.role, before[0].role, "{seed} {fields:?}");
            assert_eq!(joined.group_id, before[0].group_id);

            tables.context.insert(again, record);
            assert!(!plan(&tables).unwrap().splits.changed);
        }
    }
}

/// Studies made before agents' roles were stored can still be used and extended.
#[test]
fn roles_of_outsider_agents_are_read_from_old_splits() {
    for agents in [&["O1"][..], &["O1", "O2"], &["O1", "O2", "O3", "O4"]] {
        let mut tables = with_outsiders(30, agents, 111);
        plan_and_store(&mut tables).unwrap();
        let mut old = tables.clone();
        // The first version wrote neither the rule nor the roles.
        let mut made_with = serde_json::to_value(&tables.splits_made_with).unwrap();
        let fields = made_with.as_object_mut().unwrap();
        fields.retain(|field, _| field == "seed" || field == "group_by");
        old.splits_made_with = serde_json::from_value(made_with).unwrap();
        check_tables(&old).unwrap();
        assert!(!plan(&old).unwrap().splits.changed);
        for t in [&mut tables, &mut old] {
            add_task(t, 30);
            add(t, "t30", "O1", "X");
            plan_and_store(t).unwrap();
        }
        assert_eq!(old.splits, tables.splits);
        assert_eq!(agent_roles(&old), agent_roles(&tables));
        assert_eq!(old.splits_made_with.unwrap().rule, 1);
    }
}

#[test]
fn a_task_that_only_outsiders_ran_keeps_its_part() {
    let expected = [
        (SplitRole::OutsiderDev, SplitRole::Fit),
        (SplitRole::OutsiderCalibration, SplitRole::Calibration),
        (SplitRole::OutsiderTest, SplitRole::Test),
    ];
    let mut seen = BTreeSet::new();
    for seed in 0..40 {
        let mut tables = crossed(20);
        tables.settings.seed = seed;
        add(&mut tables, "late", "O", "X");
        plan_and_store(&mut tables).unwrap();
        let role = tables.splits.last().unwrap().role;
        add(&mut tables, "late", "A", "X");
        add_task(&mut tables, 50);
        plan_and_store(&mut tables).unwrap();
        let (_, part) = expected.into_iter().find(|(r, _)| *r == role).unwrap();
        assert_eq!(parts(&tables)["late"], part, "{seed}");
        seen.insert(role);
    }
    assert_eq!(seen.len(), 3);
}

#[test]
fn a_study_without_splits_must_be_planned_first() {
    let tables = crossed(3);
    let error = StudySplits::in_force(&tables, &tables.join().unwrap()).unwrap_err();
    assert_eq!(error, WestfoldError::NotSplit);
    check_tables(&tables).unwrap();
}

#[test]
fn a_study_without_runs_is_not_one_whose_runs_were_withdrawn() {
    let mut tables = study();
    assert_eq!(plan(&tables).unwrap_err(), WestfoldError::NoTrials);
    let id = add(&mut tables, "t00", "A", "X");
    tables.withdrawn = [id].into();
    assert_eq!(plan(&tables).unwrap_err(), WestfoldError::AllWithdrawn);
}

// --- Random studies ----------------------------------------------------------------------------

/// Runs as (task, agent, runner). The first two agents are listed, the others are outsiders.
fn runs(tasks: usize) -> impl Strategy<Value = Vec<(usize, usize, usize)>> {
    prop::collection::vec((0..tasks, 0..6usize, 0..2usize), 1..60)
}

fn add_runs(tables: &mut StudyTables, runs: &[(usize, usize, usize)]) {
    for (task, agent, runner) in runs {
        let agent = ["A", "B", "O1", "O2", "O3", "O4"][*agent];
        add(tables, &format!("t{task:02}"), agent, ["X", "Y"][*runner]);
    }
}

/// The task behind the group of a known or an outsider trial.
fn task_of(group: &str) -> &str {
    group.strip_suffix("::outsider").unwrap_or(group)
}

/// Checks the rules of a split one trial at a time, without the code under test.
fn check_rules(tables: &StudyTables) {
    let agent_of: BTreeMap<&str, &str> = tables
        .labels
        .iter()
        .map(|l| (l.trial_id.as_str(), l.target.as_str()))
        .collect();
    assert_eq!(tables.splits.len(), tables.trials.len());
    let mut agents: BTreeMap<&str, BTreeSet<SplitRole>> = BTreeMap::new();
    for a in &tables.splits {
        if a.excluded_reason.is_none() && a.group_id.ends_with("::outsider") {
            let agent = agent_of[a.trial_id.as_str()];
            agents.entry(agent).or_default().insert(a.role);
        }
        for b in &tables.splits {
            let task = |row: &TrialSplitRow| row.trial_id.split('/').next().unwrap().to_owned();
            if task(a) == task(b) && a.role != b.role {
                let pair = BTreeSet::from([a.role, b.role]);
                let allowed = [
                    [SplitRole::Fit, SplitRole::OutsiderDev],
                    [SplitRole::Selection, SplitRole::OutsiderDev],
                    [SplitRole::Calibration, SplitRole::OutsiderCalibration],
                    [SplitRole::Test, SplitRole::OutsiderTest],
                ];
                assert!(
                    allowed.iter().any(|a| pair == BTreeSet::from(*a)),
                    "{a:?} {b:?}"
                );
            }
        }
    }
    for roles in agents.values() {
        assert!(!roles.contains(&SplitRole::OutsiderTest) || roles.len() == 1);
    }
}

/// Something that happens to a study between two plans.
#[derive(Debug, Clone)]
enum Event {
    /// A run of this task and agent, with or without a context record.
    Run(usize, usize, bool),
    /// The records of a planned run are lost.
    Lose(prop::sample::Index),
    /// Somebody withdraws a planned run.
    Withdraw(prop::sample::Index),
    /// A left-out outsider gets the label of this agent, or loses its label.
    Relabel(prop::sample::Index, Option<usize>),
}

fn event() -> impl Strategy<Value = Event> {
    let run = || any::<prop::sample::Index>();
    prop_oneof![
        6 => (0..12usize, 0..5usize, any::<bool>()).prop_map(|(t, a, r)| Event::Run(t, a, r)),
        1 => run().prop_map(Event::Lose),
        1 => run().prop_map(Event::Withdraw),
        2 => (run(), prop::option::of(0..6usize)).prop_map(|(i, a)| Event::Relabel(i, a)),
    ]
}

fn happen(tables: &mut StudyTables, event: &Event) {
    let planned = |i: &prop::sample::Index| {
        let rows = &tables.splits;
        (!rows.is_empty()).then(|| i.get(rows).clone())
    };
    match event {
        Event::Run(task, agent, recorded) => {
            let block = format!("t{task:02}");
            // Only the first run of a task has to say what the task is.
            let first = tables.trials.iter().all(|t| t.block_id != block);
            let id = add(tables, &block, ["A", "B", "O1", "O2", "O3"][*agent], "X");
            match *recorded || first {
                true => {
                    let context = tables.context.get_mut(&id).unwrap();
                    context.insert("task_lineage".into(), Some(format!("repo-{}", task / 2)));
                    context.insert("family".into(), Some(format!("f{}", task / 4)));
                }
                false => drop(tables.context.remove(&id)),
            }
        }
        Event::Lose(i) => {
            planned(i).map(|row| tables.context.remove(&row.trial_id));
        }
        Event::Withdraw(i) => {
            planned(i).map(|row| tables.withdrawn.insert(row.trial_id));
        }
        Event::Relabel(i, agent) => {
            if let Some(row) = planned(i).filter(|row| row.excluded_reason.is_some()) {
                tables.labels.retain(|l| l.trial_id != row.trial_id);
                tables.labels.extend(agent.map(|agent| Label {
                    trial_id: row.trial_id,
                    target: format!("O{agent}"),
                    source: LabelSource::VerifiedLab,
                    is_sure: true,
                }));
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// None of these events is a reason to refuse a plan, and a plan never takes what the next
    /// one refuses.
    #[test]
    fn a_plan_survives_whatever_happens_to_a_study(
        seed: u64,
        group_by in 0..4usize,
        steps in prop::collection::vec(prop::collection::vec(event(), 1..12), 1..6),
    ) {
        let mut tables = study();
        tables.settings.seed = seed;
        let fields = [&[][..], &["task_lineage"], &["family"], &["family", "task_lineage"]];
        tables.settings.group_by = fields[group_by].iter().map(|f| (*f).to_owned()).collect();
        for step in &steps {
            happen(&mut tables, &Event::Run(0, 0, true));
            for event in step {
                happen(&mut tables, event);
            }
            let before = tables.splits.clone();
            let planned = match plan_and_store(&mut tables) {
                Err(WestfoldError::NothingToCompare | WestfoldError::AllWithdrawn) => continue,
                planned => planned.unwrap().report,
            };
            for (old, new) in before.iter().zip(&tables.splits) {
                prop_assert_eq!((&old.trial_id, &old.group_id), (&new.trial_id, &new.group_id));
                prop_assert_eq!(old.role, new.role);
                prop_assert!(old.excluded_reason.is_some() || new.excluded_reason.is_none());
            }
            // Two tasks each belong to one repository, and four to one family.
            let related = if group_by == 2 { 4 } else { 2 };
            let mut found: BTreeMap<usize, BTreeSet<SplitRole>> = BTreeMap::new();
            for row in tables.splits.iter().filter(|r| !r.group_id.ends_with("::outsider")) {
                let task: usize = row.trial_id[1..3].parse().unwrap();
                found.entry(task / related).or_default().insert(row.role);
            }
            prop_assert!(found.values().all(|parts| parts.len() == 1), "{found:?}");

            let again = plan(&tables).unwrap();
            prop_assert!(!again.splits.changed);
            prop_assert_eq!(&again.report, &planned);
            prop_assert_eq!(check_splits(&tables).unwrap().report, planned);
        }
    }

    #[test]
    fn a_study_can_grow_without_moving_a_trial(
        seed: u64,
        steps in prop::collection::vec(runs(40), 1..4),
    ) {
        let mut tables = study();
        tables.settings.seed = seed;
        // Something to compare must come first.
        add_task(&mut tables, 0);
        for step in &steps {
            let before = tables.splits.clone();
            let old_parts = parts(&tables);
            add_runs(&mut tables, step);
            match plan_and_store(&mut tables) {
                Err(WestfoldError::NothingToCompare) => return Ok(()),
                planned => { planned.unwrap(); }
            }
            check_rules(&tables);
            prop_assert_eq!(&tables.splits[..before.len()], &before[..]);
            prop_assert!(!plan(&tables).unwrap().splits.changed);

            // A part takes new tasks only up to its share, unless it had none.
            let all: BTreeSet<&str> = tables.trials.iter().map(|t| t.block_id.as_str()).collect();
            let share = sizes(split(all.len(), seed));
            let (now, had) = (parts(&tables), sizes(old_parts.values().copied()));
            // A task that only outsiders ran has a part too.
            let old: BTreeSet<&str> = before.iter().map(|row| task_of(&row.group_id)).collect();
            let placed = now.iter().filter(|(task, _)| !old.contains(task.as_str()));
            let got: BTreeSet<SplitRole> = placed.map(|(_, part)| *part).collect();
            let sizes = sizes(now.into_values());
            for (i, part) in SplitRole::PARTS.iter().enumerate() {
                let fits = sizes[i] <= share[i].max(1);
                prop_assert!(fits || !got.contains(part) || had[i] == 0, "{part:?} {sizes:?}");
            }
        }
    }
}
