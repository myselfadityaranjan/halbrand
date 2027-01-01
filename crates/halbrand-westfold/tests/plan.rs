//! What a plan says about a study, and which mistakes it catches.

mod common;
#[path = "../../speed.rs"]
mod speed;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;

use common::{add, add_task, crossed, parts, plan_and_store, record, study};
use halbrand_anor::{LabelSource, TerminalStatus};
use halbrand_westfold::{
    check_factor, check_splits, check_tables, plan, plan_until, setup_shortcut, CoverageStatus,
    FactorStatus, LeftOut, MissingSlot, PlanReport, SetupShortcut, SplitRole, Step, StudyTables,
    TrialSplitRow, WarningCode, WestfoldError,
};
use proptest::prelude::*;
use speed::assert_no_square;

fn report(tables: &StudyTables) -> PlanReport {
    plan(tables).unwrap().report
}

const ALL: [Step; 3] = [Step::Audit, Step::Fit, Step::Evaluation];

fn problems(report: &PlanReport) -> Vec<WarningCode> {
    report.design_problems.iter().map(|p| p.code).collect()
}

/// Puts every trial in one part, as splits from elsewhere.
fn all_in(tables: &mut StudyTables, role: SplitRole) {
    let row = |trial_id: &String| TrialSplitRow {
        trial_id: trial_id.clone(),
        group_id: trial_id.clone(),
        role,
        excluded_reason: None,
    };
    tables.splits = tables.trials.iter().map(|t| row(&t.trial_id)).collect();
}

/// Loses an event in every run of agent and runner pairs for which `lost` is true.
fn lose_events(tables: &mut StudyTables, lost: impl Fn(&str) -> bool) {
    for trial in &mut tables.trials {
        if lost(&trial.trial_id) {
            trial.dropped_events = Some(3);
        }
    }
}

#[test]
fn a_crossed_study_has_nothing_to_warn_about() {
    let report = report(&crossed(30));
    assert_eq!(report.status, CoverageStatus::Crossed);
    assert!(report.complete);
    assert_eq!(report.warnings, Vec::<String>::new());
    assert_eq!(report.training_refused, None);
    assert_eq!(report.context_shortcut_accuracy, Some(0.5));
    assert_eq!(report.context_shortcut_chance, Some(0.5));
    let part = |role| {
        let part = &report.parts[&role];
        (
            part.groups,
            part.tasks,
            part.agents,
            part.trials,
            part.usable_trials,
        )
    };
    assert_eq!(part(SplitRole::Fit), (16, 16, 2, 64, 64));
    assert_eq!(part(SplitRole::Selection), (4, 4, 2, 16, 16));
    assert_eq!(part(SplitRole::Calibration), (4, 4, 2, 16, 16));
    assert_eq!(part(SplitRole::Test), (6, 6, 2, 24, 24));
}

// --- Only runs that can be used count ----------------------------------------------------------

/// Every run was planned and completed, but the ones that link the agents lost events.
#[test]
fn runs_without_all_their_events_do_not_link_agents() {
    let mut tables = crossed(30);
    lose_events(&mut tables, |id| id.contains("A/Y") || id.contains("B/X"));
    let report = report(&tables);
    assert_eq!(report.status, CoverageStatus::ConfoundedNoOverlap);
    assert_eq!(report.coverage.missing_count, 40);
    assert_eq!(report.parts[&SplitRole::Fit].usable_trials, 32);
    assert_eq!(
        problems(&report),
        [WarningCode::NoSharedRunner, WarningCode::SetupNamesAgent]
    );
}

/// Old tables do not say how many events were lost.
#[test]
fn runs_that_do_not_mention_lost_events_count() {
    let mut tables = crossed(12);
    let expected = report(&tables);
    for trial in &mut tables.trials {
        trial.dropped_events = None;
    }
    assert_eq!(report(&tables), expected);
}

#[test]
fn a_failed_run_is_missing() {
    let mut tables = crossed(30);
    for trial in &mut tables.trials {
        if trial.trial_id.contains("B/Y") {
            trial.terminal_status = TerminalStatus::TimedOut;
        }
    }
    let report = report(&tables);
    assert_eq!(report.status, CoverageStatus::Collect);
    assert_eq!(
        (report.coverage.blocks, report.coverage.missing_count),
        (20, 20)
    );
}

#[test]
fn a_lost_run_that_was_repeated_is_not_missing() {
    let mut tables = crossed(6);
    lose_events(&mut tables, |id| {
        id.contains("t00/B/Y") || id.contains("t03/B/Y")
    });
    let lost = report(&tables).coverage.missing_count;
    for task in ["t00", "t03"] {
        add(&mut tables, task, "B", "Y");
    }
    assert_eq!(report(&tables).coverage.missing_count, 0);
    assert!(lost > 0);
}

/// The selection tasks are crossed, but a model only learns from the fit tasks.
#[test]
fn shared_runners_in_the_selection_part_do_not_hide_a_confounded_fit() {
    let mut tables = study();
    for task in 0..12 {
        let name = format!("t{task:02}");
        add(&mut tables, &name, "A", "X");
        add(&mut tables, &name, "B", "Y");
        if task > 7 {
            add(&mut tables, &name, "A", "Y");
            add(&mut tables, &name, "B", "X");
        }
    }
    all_in(&mut tables, SplitRole::Fit);
    for row in &mut tables.splits {
        row.group_id.truncate(3);
        if row.group_id.as_str() > "t07" {
            row.role = SplitRole::Selection;
        }
    }
    let report = report(&tables);
    assert_eq!(report.status, CoverageStatus::Collect);
    assert_eq!(report.design_problems[0].code, WarningCode::NoSharedRunner);
    assert!(report.design_problems[0]
        .text
        .starts_with("in the fit tasks alone, A and B share no runner, so"));
}

/// Every agent is expected in every harness, whichever part shows the harness first.
#[test]
fn a_harness_or_condition_of_one_sealed_task_is_missing_everywhere_else() {
    let mut tables = crossed(12);
    plan_and_store(&mut tables).unwrap();
    for part in [SplitRole::Calibration, SplitRole::Test] {
        for (runner, condition) in [("Z", "default"), ("X", "hard")] {
            let mut tables = tables.clone();
            let mut tasks = parts(&tables).into_iter();
            let (task, _) = tasks.find(|(_, role)| *role == part).unwrap();
            for agent in ["A", "B"] {
                let id = add(&mut tables, &task, agent, runner);
                let context = tables.context.get_mut(&id).unwrap();
                context.insert("condition".into(), Some(condition.into()));
            }
            let report = plan_and_store(&mut tables).unwrap().report;
            assert_eq!(report.runners.len() * report.conditions.len(), {
                if runner == "Z" {
                    3
                } else {
                    4
                }
            });
            // In a new condition, harness Y is missing too, also from the task itself.
            let [per_task, in_task] = if runner == "Z" { [2, 0] } else { [4, 2] };
            assert_eq!(report.status, CoverageStatus::Collect);
            assert!(!report.complete);
            assert_eq!(report.coverage.missing_count, 8 * per_task);
            assert_eq!(report.sealed_missing_slots.len(), 3 * per_task + in_task);
            let screen = report.to_string();
            let answer = format!("NOT YET. {} runs missing, from 8 of 8 fit", 8 * per_task);
            assert!(screen.contains(&answer), "{screen}");
        }
    }
}

/// `group_by` can put the runs of one task into several parts. No part has them all.
#[test]
fn runs_of_a_task_may_be_spread_over_the_parts() {
    let mut tables = study();
    for task in 0..6 {
        for agent in ["A", "B"] {
            for runner in ["X", "Y", "Z"] {
                add(&mut tables, &format!("t{task}"), agent, runner);
            }
        }
    }
    tables.settings.group_by = vec!["runner".into()];
    let whole = plan_and_store(&mut tables).unwrap().report;
    let tasks = |part| whole.parts[&part].tasks;
    assert_eq!(SplitRole::PARTS.map(tasks), [6, 0, 6, 6]);
    assert!(whole.complete);

    // A missing run belongs to the part that has the other runs of its harness.
    for (runner, part) in ["X", "Y", "Z"].map(|r| (r, parts(&tables)[r])) {
        let mut tables = tables.clone();
        lose_events(&mut tables, |id| id.starts_with(&format!("t3/A/{runner}")));
        let report = report(&tables);
        assert!(!report.complete);
        let missing = |role| report.parts[&role].missing_trials;
        let expected = SplitRole::PARTS.map(|role| Some(usize::from(role == part)));
        assert_eq!(SplitRole::PARTS.map(missing), expected);
    }
}

type RandomRun = (usize, usize, usize, usize, usize, usize);

fn random_study(runs: &[RandomRun], group_by: usize) -> StudyTables {
    let mut tables = study();
    let fields = [
        &[][..],
        &["day"],
        &["runner"],
        &["task_lineage", "runner"],
        &["day", "runner"],
    ];
    tables.settings.group_by = fields[group_by].iter().map(|f| (*f).to_owned()).collect();
    for (task, agent, runner, condition, day, state) in runs {
        let (agent, runner) = (["A", "B", "O"][*agent], ["X", "Y", "Z"][*runner]);
        let id = add(&mut tables, &format!("t{task}"), agent, runner);
        let context = tables.context.get_mut(&id).unwrap();
        context.insert("condition".into(), Some(["c", "d"][*condition].into()));
        context.insert("day".into(), Some(format!("day{day}")));
        match state {
            0 => tables.trials.last_mut().unwrap().terminal_status = TerminalStatus::Failed,
            1 => tables.trials.last_mut().unwrap().dropped_events = Some(1),
            2 => drop(tables.labels.pop()),
            3 => drop(context.insert("runner".into(), None)),
            _ => {}
        }
    }
    tables
}

/// Gives every group of known trials a random part, or none, as splits from elsewhere.
fn supply_splits(tables: &mut StudyTables, chosen: &[usize]) {
    let groups: Vec<String> = parts(tables).into_keys().collect();
    for row in &mut tables.splits {
        let group = groups.iter().position(|g| *g == row.group_id);
        let part = group.map(|i| chosen[i % chosen.len()]);
        match part.and_then(|part| SplitRole::PARTS.get(part)) {
            Some(role) => row.role = *role,
            None => row.excluded_reason = Some("not used".into()),
        }
    }
    tables.splits_made_with = None;
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    /// Looks for every run of the design in the whole study, one after the other.
    #[test]
    fn missing_runs_agree_with_looking_for_each_one(
        runs in prop::collection::vec((0..6usize, 0..3usize, 0..3usize, 0..2usize, 0..4usize, 0..12usize), 1..60),
        group_by in 0..5usize,
        supplied in prop::option::of(prop::collection::vec(0..5usize, 1..12)),
    ) {
        let mut tables = random_study(&runs, group_by);
        if plan_and_store(&mut tables).is_err() {
            return Ok(()); // Nothing to compare, or nothing to group by.
        }
        if let Some(chosen) = supplied {
            supply_splits(&mut tables, &chosen);
        }

        let role_of = |id: &str| {
            let row = tables.splits.iter().find(|row| row.trial_id == id).unwrap();
            row.excluded_reason.is_none().then_some(row.role)
        };
        let label_of = |id: &str| tables.labels.iter().find(|l| l.trial_id == id);
        let value = |id: &str, field: &str| tables.context[id].get(field).cloned().flatten();
        // Part, task, agent, runner, condition, and whether the run can be used.
        let known: Vec<_> = tables
            .trials
            .iter()
            .filter(|t| t.trial_id.as_bytes()[3] != b'O')
            .filter_map(|t| Some((
                role_of(&t.trial_id)?,
                t.block_id.clone(),
                label_of(&t.trial_id).map(|l| l.target.clone()),
                value(&t.trial_id, "runner"),
                value(&t.trial_id, "condition").unwrap(),
                t.terminal_status == TerminalStatus::Completed && t.dropped_events == Some(0),
            )))
            .collect();
        let dev = |part: SplitRole| part <= SplitRole::Selection;
        let recorded = |r: &&(SplitRole, String, Option<String>, Option<String>, String, bool)| {
            r.2.is_some() && r.3.is_some()
        };
        let planned = plan(&tables);
        if !known.iter().any(|r| recorded(&r)) {
            let expected = match known.is_empty() {
                true => WestfoldError::NoKnownTrials,
                false => WestfoldError::NothingToCompare,
            };
            prop_assert_eq!(planned.unwrap_err(), expected);
            return Ok(());
        }
        let report = planned.unwrap().report;

        let tasks: BTreeSet<&String> = known.iter().map(|r| &r.1).collect();
        let runners: BTreeSet<&String> = known.iter().filter_map(|r| r.3.as_ref()).collect();
        let named = known.iter().filter(|r| r.3.is_some());
        let conditions: BTreeSet<&String> = named.map(|r| &r.4).collect();
        let mut missing: BTreeMap<SplitRole, Vec<[&str; 4]>> = BTreeMap::new();
        for task in &tasks {
            for agent in ["A", "B"] {
                for runner in &runners {
                    for condition in &conditions {
                        let of_task = known.iter().filter(|r| r.1 == **task);
                        let like_it = of_task.clone().filter(|r| {
                            r.3.as_ref() == Some(*runner) && r.4 == **condition
                        });
                        if like_it.clone().any(|r| r.2.as_deref() == Some(agent) && r.5) {
                            continue;
                        }
                        let part = like_it.map(|r| r.0).min();
                        let part = part.or(of_task.map(|r| r.0).min()).unwrap();
                        missing.entry(part).or_default().push([task, agent, runner, condition]);
                    }
                }
            }
        }
        let expected = |parts: &[SplitRole]| {
            let runs = parts.iter().filter_map(|part| missing.get(part)).flatten();
            runs.copied().collect::<BTreeSet<_>>()
        };
        let slots = |slots: &[MissingSlot]| -> Vec<[String; 4]> {
            let texts = |s: &MissingSlot| {
                [&s.block_id, &s.candidate, &s.runner, &s.condition].map(String::clone)
            };
            slots.iter().map(texts).collect()
        };
        prop_assert_eq!(&report.runners.iter().collect::<BTreeSet<_>>(), &runners);
        prop_assert_eq!(&report.conditions.iter().collect::<BTreeSet<_>>(), &conditions);
        prop_assert_eq!(
            slots(&report.coverage.missing_slots),
            Vec::from_iter(expected(&SplitRole::PARTS[..2]))
        );
        prop_assert_eq!(
            slots(&report.sealed_missing_slots),
            Vec::from_iter(expected(&SplitRole::PARTS[2..]))
        );
        for part in SplitRole::PARTS {
            let lacks = missing.get(&part).map_or(0, Vec::len);
            prop_assert_eq!(report.parts[&part].missing_trials, Some(lacks));
        }
        let dev_tasks: BTreeSet<&String> =
            known.iter().filter(|r| dev(r.0)).map(|r| &r.1).collect();
        prop_assert_eq!(report.coverage.blocks, dev_tasks.len());

        let runners_of = |agent: &str| -> BTreeSet<&String> {
            let runs = known.iter().filter(|r| dev(r.0) && r.5 && r.2.as_deref() == Some(agent));
            runs.filter_map(|r| r.3.as_ref()).collect()
        };
        let [a, b] = ["A", "B"].map(runners_of);
        // An agent that never ran is missing. It is not confounded.
        let status = if !a.is_empty() && !b.is_empty() && a.is_disjoint(&b) {
            CoverageStatus::ConfoundedNoOverlap
        } else if !dev_tasks.is_empty() && expected(&SplitRole::PARTS[..2]).is_empty() {
            CoverageStatus::Crossed
        } else {
            CoverageStatus::Collect
        };
        prop_assert_eq!(report.status, status);
        let unrecorded = known.iter().filter(|r| !recorded(r)).count();
        prop_assert_eq!(report.unrecorded_trials, unrecorded);
        let complete = status == CoverageStatus::Crossed && missing.is_empty() && unrecorded == 0;
        prop_assert_eq!(report.complete, complete);
        prop_assert_eq!(report.to_string().contains("\n\nYES, in "), complete);
        prop_assert_eq!(check_splits(&tables).unwrap().report, report);
    }
}

/// Tasks can be done, while nothing says what some other runs were.
#[test]
fn a_run_without_records_keeps_the_plan_incomplete() {
    for (label, context) in [(true, false), (false, true)] {
        let mut tables = crossed(12);
        let again = add(&mut tables, "t00", "A", "X");
        assert!(report(&tables).complete);
        forget(&mut tables, label, context, |id| id == again);
        let unfinished = report(&tables);
        assert_eq!(unfinished.status, CoverageStatus::Crossed);
        assert_eq!(unfinished.unrecorded_trials, 1);
        assert!(!unfinished.complete);
        let screen = unfinished.to_string();
        let answer = "\n\nNOT YET. No run is missing from the 8 fit and selection tasks. Records \
                      are missing for 1 planned\nrun.\n\n";
        assert!(screen.contains(answer), "{screen}");

        tables.withdrawn.insert(again);
        assert!(report(&tables).complete);
    }
}

#[test]
fn a_runner_or_condition_that_describes_the_task_is_noticed() {
    for field in ["runner", "condition"] {
        let warned = |tasks: usize, value: &dyn Fn(usize) -> String| {
            let mut tables = crossed(tasks);
            record(&mut tables, field, |_, _, i| Some(value(i / 4)));
            // Nothing says in which harness this run was.
            let lost = add(&mut tables, "t00", "A", "X");
            let context = [("condition".to_owned(), Some("other".to_owned()))];
            tables.context.insert(lost, context.into());
            let warnings = report(&tables).warnings.into_iter();
            let about = warnings.filter(|w| w.contains("used in one task only"));
            about.collect::<Vec<_>>()
        };
        let expected = |once, all| {
            format!(
                "{once} of {all} {field}s were used in one task only, but every agent is expected \
                 to run every task under each of them; if `{field}` describes the task or a \
                 single run, record it in another context field"
            )
        };
        assert_eq!(warned(6, &|task| format!("{task}")), [expected(6, 6)]);
        // Tasks 0 to 3 share a value.
        let shared = |task: usize| format!("{}", task.max(3));
        assert_eq!(warned(6, &shared), [expected(2, 3)]);
        assert_eq!(warned(5, &shared), Vec::<String>::new());
        assert_eq!(warned(1, &|task| format!("{task}")), Vec::<String>::new());
    }
}

/// Two harnesses and a condition per run would ask for 2,880,000 runs.
#[test]
fn a_design_that_nobody_can_collect_is_refused() {
    let mut tables = crossed(300);
    record(&mut tables, "condition", |_, _, i| Some(format!("run {i}")));
    assert_eq!(
        plan(&tables).unwrap_err().to_string(),
        "this study lacks 1438800 runs, because every agent is expected to run its 300 tasks \
         under 2 runners and 1200 conditions; if the runner or the condition differs from run to \
         run, record that in another context field; otherwise study fewer agents, runners or \
         tasks at once"
    );
}

#[test]
fn a_known_run_without_a_label_is_not_usable() {
    let mut tables = crossed(12);
    plan_and_store(&mut tables).unwrap();
    let test = tables.splits.iter().find(|s| s.role == SplitRole::Test);
    let trial = test.unwrap().trial_id.clone();
    tables.labels.retain(|l| l.trial_id != trial);
    let part = &report(&tables).parts[&SplitRole::Test];
    assert_eq!(part.usable_trials, part.trials - 1);
    assert_eq!(part.missing_trials, Some(1));
}

#[test]
fn supplied_splits_may_leave_out_the_selection_part() {
    let mut tables = crossed(12);
    plan_and_store(&mut tables).unwrap();
    tables.splits_made_with = None;
    for row in &mut tables.splits {
        if row.role == SplitRole::Selection {
            row.role = SplitRole::Fit;
        }
    }
    assert_eq!(report(&tables).warnings, Vec::<String>::new());
}

#[test]
fn an_agent_without_a_usable_run_is_named() {
    let mut tables = crossed(30);
    tables.settings.candidates.push("C".into());
    let report = report(&tables);
    assert_eq!(report.status, CoverageStatus::Collect);
    assert_eq!(problems(&report), [WarningCode::AgentNeverRan; 3]);
    assert_eq!(
        report.warnings,
        [
            "there is no usable fit trial of C, and a model cannot name what it never saw; collect \
             complete trials with a label and a context record, or make a study without it",
            "no usable run of C in the calibration tasks, so the calibration says nothing about C",
            "no usable run of C in the test tasks, so the test says nothing about C",
        ]
    );
}

/// Each step has its own warning, and a run without a context record cannot be compared.
#[test]
fn the_step_that_lacks_an_agent_is_named() {
    let mut tables = crossed(24);
    plan_and_store(&mut tables).unwrap();
    for (part, warning, limits) in [
        (
            SplitRole::Calibration,
            "no usable run of B in the calibration tasks, so the calibration says nothing about B",
            &[Step::Fit, Step::Evaluation][..],
        ),
        (
            SplitRole::Test,
            "no usable run of B in the test tasks, so the test says nothing about B",
            &[Step::Evaluation],
        ),
    ] {
        let mut tables = tables.clone();
        let parts = parts(&tables);
        forget(&mut tables, false, true, |id| {
            id.contains("/B/") && parts[&id[..3]] == part
        });
        let report = report(&tables);
        assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
        assert_eq!(report.warnings[0], warning);
        assert!(report.warnings[1].contains("without a context record"));
        assert_eq!(report.design_problems.len(), 1);
        assert_eq!(report.design_problems[0].limits, limits);
    }
}

/// The selection tasks only compare models that have learned from the fit tasks.
#[test]
fn an_agent_that_only_ran_selection_tasks_cannot_be_learned() {
    let mut tables = crossed(24);
    plan_and_store(&mut tables).unwrap();
    let parts = parts(&tables);
    let in_fit = |id: &str| parts[&id[..3]] == SplitRole::Fit;
    let mut without_b = tables.clone();
    lose_events(&mut without_b, |id| id.contains("/B/") && in_fit(id));
    let report = report(&without_b);
    let refused = "there is no usable fit trial of B, and a model cannot name what it never saw; \
                   collect complete trials with a label and a context record, or make a study \
                   without it";
    assert_eq!(report.training_refused.as_deref(), Some(refused));
    assert_eq!(report.warnings, [refused]);
    assert_eq!(report.design_problems[0].limits, ALL);
    assert_eq!(report.status, CoverageStatus::Collect);
    let screen = report.to_string().replace('\n', " ");
    assert!(screen.contains(&format!("Warning: {refused}")), "{screen}");

    // One run is enough to go on.
    let kept = tables.splits.iter().map(|row| row.trial_id.clone());
    let kept = kept.into_iter().find(|id| id.contains("/B/") && in_fit(id));
    lose_events(&mut tables, |id| {
        id.contains("/B/") && in_fit(id) && Some(id) != kept.as_deref()
    });
    assert_eq!(plan(&tables).unwrap().report.training_refused, None);
}

/// The runs of a study may still be going on when a model is trained. Four tasks leave none for
/// the selection, which is no reason to refuse either.
#[test]
fn a_test_part_without_a_usable_run_can_still_get_one() {
    let mut tables = crossed(4);
    plan_and_store(&mut tables).unwrap();
    let parts = parts(&tables);
    lose_events(&mut tables, |id| parts[&id[..3]] == SplitRole::Test);
    let report = report(&tables);
    assert_eq!(report.parts[&SplitRole::Test].usable_trials, 0);
    assert_eq!(report.training_refused, None);
    let warnings = &report.warnings;
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert_eq!(
        warnings[0],
        "no usable run of A and B in the test tasks, so the test says nothing about A and B"
    );
    assert!(warnings[1].starts_with("no task is left for selection"));
}

/// Forgets the label, the context record or both of every run for which `lost` is true.
fn forget(tables: &mut StudyTables, label: bool, context: bool, lost: impl Fn(&str) -> bool) {
    if label {
        tables.labels.retain(|l| !lost(&l.trial_id));
    }
    if context {
        tables.context.retain(|id, _| !lost(id));
    }
}

/// Runs that are planned but did not happen yet have no records. Their tasks used to drop out of
/// the count, so the plan called the study complete.
#[test]
fn tasks_without_any_record_are_missing() {
    for (label, context) in [(true, true), (true, false), (false, true)] {
        let mut tables = crossed(24);
        plan_and_store(&mut tables).unwrap();
        let expected = |part: &[SplitRole]| {
            let parts = parts(&tables).into_iter();
            4 * parts
                .filter(|(task, role)| task.as_str() < "t12" && part.contains(role))
                .count()
        };
        let [fit, selection, calibration, test] = SplitRole::PARTS.map(|part| expected(&[part]));
        forget(&mut tables, label, context, |id| id < "t12");
        let report = report(&tables);
        assert_eq!(report.status, CoverageStatus::Collect);
        assert!(!report.complete);
        assert_eq!(report.coverage.blocks, 16);
        assert_eq!(report.coverage.missing_count, fit + selection);
        assert_eq!(report.sealed_missing_slots.len(), calibration + test);
        let missing = |part| report.parts[&part].missing_trials.unwrap();
        assert_eq!(
            SplitRole::PARTS.map(missing),
            [fit, selection, calibration, test]
        );
    }
}

/// The fit and selection tasks are complete, but nothing tests agent B.
#[test]
fn runs_that_only_the_sealed_parts_lack_are_missing_too() {
    let mut tables = crossed(24);
    plan_and_store(&mut tables).unwrap();
    let parts = parts(&tables);
    let sealed = |id: &str| matches!(parts[&id[..3]], SplitRole::Calibration | SplitRole::Test);
    lose_events(&mut tables, |id| id.contains("/B/") && sealed(id));
    let report = report(&tables);
    assert_eq!(report.status, CoverageStatus::Crossed);
    assert!(!report.complete);
    assert_eq!(report.sealed_missing_slots.len(), 16);
    assert!(report
        .sealed_missing_slots
        .iter()
        .all(|slot| slot.candidate == "B"));
    assert_eq!(problems(&report), [WarningCode::AgentNeverRan; 2]);
    let screen = report.to_string();
    assert!(
        screen.contains(
            "NOT YET. No run is missing from the 16 fit and selection tasks. The calibration and \
             test tasks\nlack 16 runs."
        ),
        "{screen}"
    );
    assert!(
        screen.contains("\n  B      X        8 tasks (t"),
        "{screen}"
    );
    assert!(screen.contains("\n  -> Start with B in X on t"), "{screen}");
}

#[test]
fn runs_without_a_label_or_context_are_counted() {
    let mut tables = crossed(30);
    let ids: Vec<String> = tables.trials.iter().map(|t| t.trial_id.clone()).collect();
    tables.labels.retain(|l| l.trial_id != ids[0]);
    for id in &ids[1..6] {
        tables.context.remove(id);
    }
    let report = report(&tables);
    assert_eq!(
        report.warnings,
        [
            format!(
                "1 known trial ({}) without a label: this plan cannot count them",
                ids[0]
            ),
            format!(
                "5 known trials ({}, {}, {}, ...) without a context record that names the runner: \
                 this plan cannot count them",
                ids[1], ids[2], ids[3]
            ),
        ]
    );

    let mut tables = crossed(30);
    tables.labels.drain(..3);
    let three = format!(
        "3 known trials ({}, {}, {}) without",
        ids[0], ids[1], ids[2]
    );
    assert!(self::report(&tables).warnings[0].starts_with(&three));
}

// --- The recording setup -----------------------------------------------------------------------

#[test]
fn a_field_that_names_the_agent_is_a_design_problem() {
    let mut tables = crossed(30);
    let platform = |agent: &str| if agent == "A" { "mac" } else { "linux" };
    record(&mut tables, "platform", |agent, _, _| {
        Some(platform(agent).into())
    });
    record(&mut tables, "machine", |_, _, i| Some(format!("m{i}")));
    let report = report(&tables);
    assert_eq!(report.status, CoverageStatus::Crossed);
    assert_eq!(report.context_shortcut_accuracy, Some(1.0));
    assert_eq!(report.context_shortcut_fields, ["platform"]);
    assert_eq!(problems(&report), [WarningCode::SetupNamesAgent]);
    assert_eq!(
        report.warnings,
        [
            "the recording setup alone (platform) names the right agent in 100% of runs, and \
             chance is 50%: a model could learn the setup instead of the agent"
        ]
    );
}

/// A version that only one agent's runs record gives that agent away.
#[test]
fn a_field_recorded_for_one_agent_only_is_noticed() {
    let mut tables = crossed(30);
    for label in &tables.labels {
        if label.target == "A" {
            let context = tables.context.get_mut(&label.trial_id).unwrap();
            context.insert("version".into(), Some("1.0".into()));
        }
    }
    assert_eq!(report(&tables).context_shortcut_fields, ["version"]);
}

#[test]
fn a_setup_that_says_little_is_not_a_problem() {
    let mut tables = crossed(30);
    // Right in 11 of 20 runs of a kind: above chance, but by less than 10 points.
    record(&mut tables, "platform", |agent, _, i| {
        Some(if i % 10 == 0 {
            agent.into()
        } else {
            "same".into()
        })
    });
    let report = report(&tables);
    assert!(report.context_shortcut_accuracy.unwrap() > 0.5);
    assert_eq!(report.warnings, Vec::<String>::new());
}

/// Marks agent B under runner Y in tasks for which `marked` holds, so that nothing else says more.
fn mark(tables: &mut StudyTables, marked: impl Fn(usize) -> bool) {
    record(tables, "platform", |agent, runner, i| {
        let named = (agent, runner) == ("B", "Y") && marked(i / 4);
        Some(if named { "special" } else { "common" }.into())
    });
}

fn shortcut(tables: &StudyTables) -> SetupShortcut {
    let trials = tables.join().unwrap();
    setup_shortcut(&trials.iter().collect::<Vec<_>>(), &AtomicBool::new(false))
}

fn shortcut_fields(tables: &StudyTables) -> Vec<String> {
    let fields = shortcut(tables).fields.into_iter();
    fields.map(|f| f.field).collect()
}

#[test]
fn a_certain_but_small_advantage_is_not_a_problem() {
    let mut tables = crossed(60);
    mark(&mut tables, |task| task % 3 == 0);
    let small = report(&tables);
    let accuracy = small.context_shortcut_accuracy.unwrap();
    assert!((0.55..0.60).contains(&accuracy), "{accuracy}");
    assert_eq!(small.warnings, Vec::<String>::new());

    mark(&mut tables, |_| true);
    let large = report(&tables);
    assert_eq!(large.context_shortcut_accuracy, Some(0.75));
    assert_eq!(large.context_shortcut_fields, ["platform"]);
}

/// Naming B in 24 of 60 tasks is right in 60% of runs, which is 10 points above chance.
#[test]
fn ten_points_above_chance_are_worth_a_warning() {
    for (tasks, fields) in [(23, &[][..]), (24, &["platform"][..])] {
        let mut tables = crossed(60);
        mark(&mut tables, |task| task < tasks);
        assert_eq!(shortcut_fields(&tables), fields, "{tasks} tasks");
    }

    // From 20% to 30% are ten points too, although 0.2 + 0.1 is a little more than 0.3 in a computer.
    let mut tables = crossed_by(&["A", "B", "C", "D", "E"], 10);
    mark(&mut tables, |_| true);
    let found = shortcut(&tables);
    assert_eq!(found.chance, Some(0.2));
    assert_eq!(found.fields.len(), 1, "{found:?}");
    assert_eq!(found.fields[0].accuracy, 0.3);
}

/// If the agents of 6 tasks are swapped at random, B alone or A alone has the special platform in 2 of
/// 2^6 cases, which is less than 0.05. With 5 tasks it is more. The runner is not a second field that
/// could look guilty by luck, because every agent ran every task in both.
#[test]
fn a_field_that_says_more_than_luck_is_named() {
    for (tasks, fields) in [(5, &[][..]), (6, &["platform"][..])] {
        let mut tables = crossed(8);
        for constant in ["network", "region"] {
            record(&mut tables, constant, |_, _, _| Some("same".into()));
        }
        mark(&mut tables, |task| task < tasks);
        assert_eq!(shortcut_fields(&tables), fields, "{tasks} tasks");
        // The runner adds nothing to it, so it is not a pair either.
        assert_eq!(shortcut(&tables).pairs, []);
    }
}

/// With a second field that differs between agents, luck gets two chances: 2 * 2 / 2^6 is more than
/// 0.05, and 2 * 2 / 2^7 is less.
#[test]
fn luck_is_counted_for_every_field_that_differs_between_agents() {
    for (tasks, fields) in [(6, &[][..]), (7, &["platform"][..])] {
        let mut tables = crossed(8);
        mark(&mut tables, |task| task < tasks);
        record(&mut tables, "noise", |_, _, i| {
            Some((i * i % 7 % 2).to_string())
        });
        assert_eq!(shortcut_fields(&tables), fields, "{tasks} tasks");
    }
}

/// B ran each task three times and A twice. In the first task no value of the platform was seen
/// before, so the guess is B, as without the platform. The first task then counts for nothing, and
/// the other five are enough. If the guess were A, it would count against the pair.
#[test]
fn a_new_value_stands_for_the_most_common_agent() {
    for (tasks, named) in [(5, false), (6, true)] {
        let mut tables = study();
        for task in 0..tasks {
            for (agent, runner) in ["AX", "AY", "BX", "BY", "BY"].map(|run| run.split_at(1)) {
                add(&mut tables, &format!("t{task:02}"), agent, runner);
            }
        }
        swap_sides(&mut tables, "platform");
        assert_eq!(!shortcut(&tables).pairs.is_empty(), named, "{tasks} tasks");
    }
}

/// One field knows agent B under runner X, and the other one under Y. Together they know it always.
#[test]
fn the_warning_quotes_what_works_best() {
    let quoted = |tables: &StudyTables| {
        let report = report(tables);
        let text = report.warnings[0].clone();
        let percent = text.split("agent in ").nth(1).unwrap().split(' ').next();
        (
            report.context_shortcut_accuracy.unwrap(),
            percent.unwrap().to_owned(),
        )
    };
    let mut tables = crossed(30);
    for (field, at) in [("platform", "X"), ("network", "Y")] {
        record(&mut tables, field, |agent, runner, _| {
            Some(format!("{}", (agent, runner) == ("B", at)))
        });
    }
    assert_eq!(quoted(&tables), (1.0, "100%".to_owned()));

    // Fields that say nothing can also mislead the classifier that sees them all.
    let mut tables = crossed(30);
    mark(&mut tables, |_| true);
    for noise in 2..9 {
        record(&mut tables, &format!("noise{noise}"), |_, _, i| {
            Some(format!("{}", i * i * noise % 23))
        });
    }
    let together = shortcut(&tables).accuracy;
    assert!(together.unwrap() < 0.70, "{together:?}");
    assert_eq!(quoted(&tables), (0.75, "75%".to_owned()));
}

/// Nine fields that each say next to nothing: one agent has five of them switched on, the other
/// four.
#[test]
fn fields_can_give_the_agent_away_together() {
    let mut tables = crossed(36);
    for field in 0..9 {
        record(&mut tables, &format!("switch{field}"), |agent, _, i| {
            let on = if agent == "A" { 5 } else { 4 };
            Some(format!("{}", (field + i / 2) % 9 < on))
        });
    }
    let report = report(&tables);
    assert_eq!(report.context_shortcut_fields, Vec::<String>::new());
    assert_eq!(
        report.warnings,
        [
            "the recording setup alone names the right agent in 96% of runs, and chance is 50%: a \
          model could learn the setup instead of the agent"
        ]
    );
}

/// Agent A ran on a Mac under runner X and on Linux under Y, and agent B the other way round.
fn swap_sides(tables: &mut StudyTables, field: &str) {
    record(tables, field, |agent, runner, _| {
        let mac = (agent == "A") == (runner == "X");
        Some(if mac { "mac" } else { "linux" }.into())
    });
}

#[test]
fn two_fields_can_give_the_agent_away_that_say_nothing_alone() {
    let mut tables = crossed(30);
    swap_sides(&mut tables, "platform");
    let found = report(&tables);
    assert_eq!(found.status, CoverageStatus::Crossed);
    assert_eq!(found.context_shortcut_accuracy, Some(1.0));
    assert_eq!(found.context_shortcut_fields, Vec::<String>::new());
    assert_eq!(found.context_shortcut_pairs, [["platform", "runner"]]);
    assert_eq!(problems(&found), [WarningCode::SetupNamesAgent]);
    assert_eq!(
        found.warnings,
        [
            "the recording setup alone (platform with runner) names the right agent in 100% of \
             runs, and chance is 50%: a model could learn the setup instead of the agent"
        ]
    );

    // A field that tells everything on its own needs no partner.
    record(&mut tables, "version", |agent, _, _| Some(agent.into()));
    let found = report(&tables);
    assert_eq!(found.context_shortcut_fields, ["version"]);
    assert_eq!(found.context_shortcut_pairs, [["platform", "runner"]]);
    let expected = "the recording setup alone (version, platform with runner) names";
    assert!(
        found.warnings[0].starts_with(expected),
        "{}",
        found.warnings[0]
    );
}

/// Every one of `agents` on every task in runners X and Y.
fn crossed_by(agents: &[&str], tasks: usize) -> StudyTables {
    let mut tables = study();
    tables.settings.candidates = agents.iter().map(|a| (*a).to_owned()).collect();
    for task in 0..tasks {
        for agent in agents {
            for runner in ["X", "Y"] {
                add(&mut tables, &format!("t{task:02}"), agent, runner);
            }
        }
    }
    tables
}

/// Adds fields that have nothing to do with the agent.
fn add_noise(tables: &mut StudyTables, fields: usize, seed: u64) {
    let mut rng = halbrand_math::Rng::new(seed, 0);
    for field in 0..fields {
        let values: Vec<usize> = (0..tables.trials.len())
            .map(|_| rng.below(2 + field % 3))
            .collect();
        record(tables, &format!("noise{field}"), |_, _, i| {
            Some(values[i].to_string())
        });
    }
}

/// Two of four agents always ran on a Mac and two on Linux. So the platform is right about half of
/// the runs, and one in four would be chance. Both agents of a platform have it equally often.
#[test]
fn a_platform_that_agents_share_is_named_and_random_fields_are_not() {
    let mac = |agent: &str| Some(if agent < "C" { "mac" } else { "linux" }.to_owned());
    for (tasks, noise) in [(3, 0), (9, 15), (30, 0), (30, 6)] {
        for seed in 0..10 {
            let mut tables = crossed_by(&["A", "B", "C", "D"], tasks);
            add_noise(&mut tables, noise, seed);
            record(&mut tables, "platform", |agent, _, _| mac(agent));
            let found = shortcut(&tables);
            let case = format!("{tasks} tasks, {noise} random fields: {found:?}");
            assert_eq!(found.chance, Some(0.25), "{case}");
            assert_eq!(found.fields.len(), 1, "{case}");
            assert_eq!(found.fields[0].field, "platform", "{case}");
            assert_eq!(found.fields[0].accuracy, 0.5, "{case}");
            assert_eq!(found.pairs, [], "{case}");
        }
    }

    // One run elsewhere, and only the number of tasks can say that it is no luck.
    for (tasks, named) in [(2, false), (3, true)] {
        let mut tables = crossed_by(&["A", "B", "C", "D"], tasks);
        record(&mut tables, "platform", |agent, _, i| {
            mac(if i == 0 { "C" } else { agent })
        });
        assert_eq!(!shortcut_fields(&tables).is_empty(), named, "{tasks} tasks");
    }
}

/// The table in docs/plan.md is about a field that is recorded under runner X only, so it is not right
/// in every run. The page also says that a field that is recorded everywhere, but is wrong in some runs,
/// can need one task fewer. Here it is wrong for A under Y. The random fields differ between agents,
/// and the runner does not.
#[test]
fn the_fewest_tasks_that_can_show_a_field() {
    for (agents, recorded_under_y, fewest) in [
        (2, false, [6, 8, 10]),
        (4, false, [3, 4, 5]),
        (2, true, [6, 8, 10]),
        (4, true, [3, 3, 4]),
    ] {
        for (noise, fewest) in [0, 4, 14].into_iter().zip(fewest) {
            for (tasks, named) in [(fewest - 1, false), (fewest, true)] {
                let mut tables = crossed_by(&["A", "B", "C", "D"][..agents], tasks);
                add_noise(&mut tables, noise, 7);
                // The first half of the agents has one platform, and the others have another.
                let platform = |run: usize| {
                    let half = run / 2 % agents * 2 / agents;
                    match (run % 2, run / 2 % agents) {
                        (0, _) => Some(half),
                        (_, 0) if recorded_under_y => Some(1),
                        _ => recorded_under_y.then_some(half),
                    }
                };
                let values = Vec::from_iter((0..tables.trials.len()).map(platform));
                record_some(&mut tables, "platform", &values);
                let found = shortcut_fields(&tables);
                let case = format!("{agents} agents, {noise} random fields, {tasks} tasks");
                assert_eq!(
                    found.contains(&"platform".into()),
                    named,
                    "{case}, recorded under Y: {recorded_under_y}: {found:?}"
                );
            }
        }
    }
}

/// Each agent has machines of its own, so the machine names the agent wherever it is recorded. Most
/// machines ran only a few of the tasks.
#[test]
fn a_pool_of_machines_for_each_agent_is_named() {
    for (agents, machines, percent, noise, tasks) in [
        (2, 4, 100, 5, 10),
        (3, 8, 100, 15, 10),
        (4, 8, 100, 10, 10),
        (4, 8, 50, 5, 10),
        (2, 4, 50, 5, 25),
        (3, 8, 50, 10, 25),
    ] {
        let mut named = 0;
        for seed in 0..10 {
            let mut tables = crossed_by(&["A", "B", "C", "D"][..agents], tasks);
            add_noise(&mut tables, noise, seed);
            let mut rng = halbrand_math::Rng::new(seed, 1);
            let machine = |run: usize| {
                let recorded = rng.below(100) < percent;
                recorded.then_some(run / 2 % agents * machines + rng.below(machines))
            };
            let values = Vec::from_iter((0..tables.trials.len()).map(machine));
            record_some(&mut tables, "machine", &values);
            named += usize::from(shortcut_fields(&tables).contains(&"machine".to_owned()));
        }
        let case = format!("{agents} agents, {machines} machines in {percent}%, {tasks} tasks");
        assert!(named >= 9, "{named} of 10: {case}, {noise} other fields");
    }
}

/// In so few tasks, a field with two values is often the same in all runs of each agent.
#[test]
fn a_random_field_is_not_blamed_in_a_tiny_study() {
    for (agents, tasks) in [(3, 2), (3, 3), (3, 4), (4, 2), (4, 3), (4, 4)] {
        let mut named = 0;
        for seed in 0..100 {
            let mut tables = crossed_by(&["A", "B", "C", "D"][..agents], tasks);
            let mut rng = halbrand_math::Rng::new(seed, 2);
            for field in 0..5 {
                // Both runs of an agent in a task share the value.
                let values = Vec::from_iter((0..agents * tasks).map(|_| rng.below(2)));
                record(&mut tables, &format!("noise{field}"), |_, _, i| {
                    Some(values[i / 2].to_string())
                });
            }
            named += usize::from(!shortcut_fields(&tables).is_empty());
        }
        assert!(named <= 5, "{named} of 100: {agents} agents, {tasks} tasks");
    }
}

/// The image goes round with the agent and the runner, so that two of three agents share each one.
/// It names half of the runs on its own, and all of them together with the runner.
#[test]
fn a_named_field_can_say_more_with_another_one() {
    for (tasks, noise) in [(9, 0), (11, 6), (13, 15)] {
        for seed in 0..5 {
            let mut tables = crossed_by(&["A", "B", "C"], tasks);
            add_noise(&mut tables, noise, seed);
            record(&mut tables, "image", |agent, runner, _| {
                let number = usize::from(agent.as_bytes()[0]) + usize::from(runner.as_bytes()[0]);
                Some(format!("v{}", number % 3))
            });
            let found = shortcut(&tables);
            let case = format!("{tasks} tasks, {noise} random fields: {found:?}");
            assert_eq!(shortcut_fields(&tables), ["image"], "{case}");
            assert_eq!(found.fields[0].accuracy, 0.5, "{case}");
            assert_eq!(found.pairs.len(), 1, "{case}");
            assert_eq!(found.pairs[0].fields, ["image", "runner"], "{case}");
            assert_eq!(found.pairs[0].accuracy, 1.0, "{case}");
        }
    }
}

/// Fields that say "special" for agent B under X in the first `x` of 100 tasks, and under Y in the
/// first `y`. Each such run is one of four in its task, so 40 of them add 10 points.
fn special(fields: [(&str, usize, usize); 2]) -> SetupShortcut {
    let mut tables = crossed(100);
    for (field, x, y) in fields {
        record(&mut tables, field, |agent, runner, i| {
            let tasks = if runner == "X" { x } else { y };
            let named = agent == "B" && i / 4 < tasks;
            Some(if named { "special" } else { "common" }.into())
        });
    }
    shortcut(&tables)
}

#[test]
fn a_pair_has_to_add_ten_points_to_the_best_field_that_is_named() {
    // The platform is right in 75% of the runs.
    let found = special([("network", 39, 0), ("platform", 0, 100)]);
    assert_eq!(found.fields.len(), 1, "{found:?}");
    assert_eq!(found.pairs, []);
    let found = special([("network", 40, 0), ("platform", 0, 100)]);
    assert_eq!(found.pairs[0].fields, ["network", "platform"]);
    assert_eq!(found.pairs[0].accuracy, 0.85);
    // The network is right in 63%, and both together in 83%.
    let found = special([("network", 30, 20), ("platform", 0, 100)]);
    assert_eq!(found.fields.len(), 2, "{found:?}");
    assert_eq!(found.pairs, []);
}

/// 59% and 58% are too little for a warning, and 67% together are not.
#[test]
fn two_fields_that_are_too_weak_alone_are_named_together() {
    let found = special([("network", 30, 0), ("platform", 0, 36)]);
    assert_eq!(found.fields, []);
    assert_eq!(found.pairs[0].fields, ["network", "platform"]);
    assert_eq!(found.pairs[0].accuracy, 0.665);
}

/// Two of eight agents are named by a platform that is wrong in some runs, which is not quite 10
/// points above chance. A random field beside it can lift that over the limit, but adds nothing.
#[test]
fn a_random_field_is_not_blamed_for_what_its_partner_says() {
    let agents = ["A", "B", "C", "D", "E", "F", "G", "H"];
    let (mut clear, mut pairs) = (0, 0);
    for seed in 0..30 {
        let mut tables = crossed_by(&agents, 15);
        add_noise(&mut tables, 5, seed);
        record(&mut tables, "platform", |agent, _, i| {
            let mac = (agent < "E") == (i % 7 != 0);
            Some(if mac { "mac" } else { "linux" }.into())
        });
        let found = shortcut(&tables);
        clear += usize::from(found.clear || !found.fields.is_empty());
        pairs += usize::from(!found.pairs.is_empty());
    }
    assert!(clear >= 5 && pairs <= 2, "{clear} {pairs}");
}

/// The pair is right in 9 of 10 runs. Some of 15 random fields are right a few times too, which is
/// no reason to doubt it.
#[test]
fn a_pair_that_is_sometimes_wrong_is_found_among_random_fields() {
    let mut named = 0;
    for seed in 0..20 {
        let mut tables = crossed(15);
        add_noise(&mut tables, 15, seed);
        let mut rng = halbrand_math::Rng::new(seed, 1);
        let wrong: Vec<bool> = (0..60).map(|_| rng.below(10) == 0).collect();
        record(&mut tables, "platform", |agent, runner, i| {
            let mac = ((agent == "A") == (runner == "X")) != wrong[i];
            Some(if mac { "mac" } else { "linux" }.into())
        });
        let found = shortcut(&tables).pairs;
        named += usize::from(found.iter().any(|p| p.fields == ["platform", "runner"]));
    }
    assert!(named >= 15, "{named}");
}

/// The warning names all fields, but only the first three pairs.
#[test]
fn what_gives_the_agent_away_is_listed_best_first() {
    let mut tables = crossed(100);
    // Each field is wrong about both agents in some tasks: `a` in 30, `b` in 10 and `c` in 20.
    for (field, wrong) in [("a", 30), ("b", 10), ("c", 20)] {
        record(&mut tables, field, |agent, _, i| {
            let right = i / 4 % 100 >= wrong;
            Some(((agent == "A") == right).to_string())
        });
    }
    let found = shortcut(&tables);
    let fields = found.fields.iter().map(|f| (&*f.field, f.accuracy));
    let fields: Vec<(&str, f64)> = fields.collect();
    assert_eq!(fields, [("b", 0.9), ("c", 0.8), ("a", 0.7)]);

    let mut tables = crossed(100);
    for (field, wrong) in [("a", 30), ("b", 10), ("c", 20), ("d", 0)] {
        record(&mut tables, field, |agent, runner, i| {
            let right = i / 4 % 100 >= wrong;
            Some((((agent == "A") == (runner == "X")) == right).to_string())
        });
    }
    let found = shortcut(&tables);
    let pairs = found.pairs.iter().map(|p| (p.fields.join(" "), p.accuracy));
    let expected = [("d", 1.0), ("b", 0.9), ("c", 0.8), ("a", 0.7)];
    assert_eq!(
        Vec::from_iter(pairs),
        expected.map(|(field, accuracy)| (format!("{field} runner"), accuracy))
    );
    let warning = &report(&tables).warnings[0];
    let named = "(d with runner, b with runner, c with runner, 1 more pair)";
    assert!(warning.contains(named), "{warning}");
}

#[test]
fn a_warning_names_three_pairs_and_counts_the_rest() {
    for (fields, expected) in [
        (3, "(f0 with runner, f1 with runner, f2 with runner)"),
        (
            4,
            "(f0 with runner, f1 with runner, f2 with runner, 1 more pair)",
        ),
        (
            5,
            "(f0 with runner, f1 with runner, f2 with runner, 2 more pairs)",
        ),
    ] {
        let mut tables = crossed(30);
        for field in 0..fields {
            swap_sides(&mut tables, &format!("f{field}"));
        }
        let report = report(&tables);
        assert_eq!(report.context_shortcut_pairs.len(), fields);
        let warning = &report.warnings[0];
        assert!(
            warning.contains(&format!("alone {expected} names")),
            "{warning}"
        );
    }
}

/// One pair is right in all of 5 tasks after the first by luck once in 32 times. With a third field
/// there are three pairs, so that 3 / 2^5 is more than 0.05, and 3 / 2^6 is less.
#[test]
fn luck_is_counted_for_every_pair() {
    for (noise, tasks, clear) in [
        (false, 5, false),
        (false, 6, true),
        (true, 6, false),
        (true, 7, true),
    ] {
        let mut tables = crossed(tasks);
        swap_sides(&mut tables, "platform");
        // It never changes, so it makes no pair.
        record(&mut tables, "region", |_, _, _| Some("same".into()));
        if noise {
            record(&mut tables, "noise", |_, _, i| {
                Some((i * i % 7 % 2).to_string())
            });
        }
        let found = shortcut(&tables);
        assert_eq!(!found.pairs.is_empty(), clear, "{noise} {tasks}");
        let needed = if noise { 7 } else { 6 };
        let expected = (!clear).then_some(needed);
        assert_eq!(found.pairs_need_tasks, expected, "{noise} {tasks}");
    }
}

/// Eight fields that vary make 28 pairs, and 28 / 2^10 is the first that is less than 0.05.
#[test]
fn the_plan_says_if_it_has_too_few_tasks_to_judge_pairs() {
    let says = |tasks: usize| {
        let mut tables = crossed(tasks);
        add_noise(&mut tables, 7, 1);
        let report = report(&tables);
        let independent = [SplitRole::Fit, SplitRole::Selection].map(|p| report.parts[&p].groups);
        let text = report.to_string().replace('\n', " ");
        let note = "It takes 11 independent fit and selection tasks to tell whether two fields of \
                    the recording setup give the agent away together, and there are fewer.";
        assert_eq!(
            text.contains(note),
            report.context_shortcut_pairs_need_tasks.is_some()
        );
        (
            independent.iter().sum::<usize>(),
            report.context_shortcut_pairs_need_tasks,
        )
    };
    assert_eq!(says(15), (10, Some(11)));
    assert_eq!(says(17), (11, None));
    // The runner alone makes no pair.
    assert_eq!(report(&crossed(2)).context_shortcut_pairs_need_tasks, None);
}

/// In 10 of 100 tasks, the pair names every agent. That is no luck, but it matters little.
#[test]
fn a_pair_has_to_be_ten_points_above_chance_too() {
    let sides = |tasks: usize| {
        let mut tables = crossed(100);
        record(&mut tables, "platform", |agent, runner, i| {
            let mac = (agent == "A") == (runner == "X");
            let known = i / 4 % 10 < tasks;
            Some(
                if !known {
                    "other"
                } else if mac {
                    "mac"
                } else {
                    "linux"
                }
                .into(),
            )
        });
        shortcut(&tables).pairs
    };
    assert_eq!(sides(1), []);
    assert_eq!(sides(2).len(), 1);
}

/// Six fields that have nothing to do with the agent make 21 pairs with the runner.
#[test]
fn noise_is_rarely_taken_for_a_shortcut() {
    let mut rng = halbrand_math::Rng::new(5, 0);
    let (mut fields, mut pairs) = (0, 0);
    for _ in 0..200 {
        let mut tables = crossed(12);
        for field in 0..6 {
            let values: Vec<usize> = (0..48).map(|_| rng.below(2 + field % 3)).collect();
            record(&mut tables, &format!("f{field}"), |_, _, i| {
                Some(values[i].to_string())
            });
        }
        let found = shortcut(&tables);
        fields += usize::from(!found.fields.is_empty());
        pairs += usize::from(!found.pairs.is_empty());
    }
    // Luck may do either in 1 of 20 studies, so in 10 of these.
    assert!(fields <= 10 && pairs <= 10, "{fields} {pairs}");
}

/// The same if only some runs record the fields. A few runs of one agent can then share a value by
/// luck, so that the field is right wherever it is recorded.
#[test]
fn fields_that_few_runs_record_are_rarely_taken_for_a_shortcut() {
    let mut rng = halbrand_math::Rng::new(6, 0);
    for percent in [10, 30] {
        for tasks in 5..=10 {
            let mut named = 0;
            for _ in 0..100 {
                let mut tables = crossed(tasks);
                for field in 0..15 {
                    let mut value = || (rng.below(100) < percent).then(|| rng.below(2 + field % 3));
                    let values: Vec<Option<usize>> = (0..4 * tasks).map(|_| value()).collect();
                    record_some(&mut tables, &format!("f{field}"), &values);
                }
                let found = shortcut(&tables);
                named += usize::from(!found.fields.is_empty() || !found.pairs.is_empty());
            }
            assert!(named <= 5, "{named} of 100: {percent}% of {tasks} tasks");
        }
    }
}

/// Records a field only for the runs that have a value.
fn record_some(tables: &mut StudyTables, field: &str, values: &[Option<usize>]) {
    for (label, value) in tables.labels.iter().zip(values) {
        if let Some(value) = value {
            let context = tables.context.get_mut(&label.trial_id).unwrap();
            context.insert(field.to_owned(), Some(value.to_string()));
        }
    }
}

/// Under runner X, agent A has proxy 1 and agent B has proxy 2, but only the first tasks say so. If the
/// agents of 6 tasks are swapped at random, the proxy is as good in 2 of 2^6 cases. A task that records
/// both proxies counts once, because one agent follows from the other.
#[test]
fn a_field_that_is_right_wherever_it_is_recorded_needs_enough_tasks() {
    for (tasks_of_a, tasks_of_b, fields) in [
        (5, 0, &[][..]),
        (6, 0, &["proxy"][..]),
        (5, 5, &[][..]),
        (6, 3, &["proxy"][..]),
    ] {
        let mut tables = crossed(8);
        // The runs of a task are A in X, A in Y, B in X and B in Y.
        let proxy = |run: usize| match run % 4 {
            0 if run / 4 < tasks_of_a => Some(1),
            2 if run / 4 < tasks_of_b => Some(2),
            _ => None,
        };
        record_some(&mut tables, "proxy", &Vec::from_iter((0..32).map(proxy)));
        let case = format!("{tasks_of_a} and {tasks_of_b} tasks");
        assert_eq!(shortcut_fields(&tables), fields, "{case}");
    }
}

/// Both runs of an agent in a task can share a value because they ran one after the other.
#[test]
fn runs_of_one_agent_in_one_task_count_once() {
    for (tasks, fields) in [(5, &[][..]), (6, &["proxy"][..])] {
        let mut tables = crossed(8);
        let proxy = |run: usize| (run % 4 < 2 && run / 4 < tasks).then_some(1);
        record_some(&mut tables, "proxy", &Vec::from_iter((0..32).map(proxy)));
        assert_eq!(shortcut_fields(&tables), fields, "{tasks} tasks");
    }
}

#[test]
fn a_setup_that_is_always_right_needs_no_statistics() {
    let mut tables = crossed(3);
    record(&mut tables, "platform", |agent, _, _| Some(agent.into()));
    assert_eq!(shortcut_fields(&tables), ["platform"]);
    assert!(shortcut(&tables).clear);

    // Every agent has a machine of its own for each runner.
    let mut tables = crossed(2);
    record(&mut tables, "machine", |agent, runner, _| {
        Some(format!("{agent}-{runner}"))
    });
    assert_eq!(shortcut_fields(&tables), ["machine"]);
}

/// Almost always right in 4 tasks could be luck, and in 8 tasks it could not.
#[test]
fn a_setup_that_is_wrong_once_needs_enough_tasks() {
    for (tasks, clear) in [(4, false), (8, true)] {
        let mut tables = crossed(tasks);
        record(&mut tables, "platform", |agent, _, i| {
            Some(if i == 0 { "B" } else { agent }.into())
        });
        let found = shortcut(&tables);
        assert!(found.accuracy.unwrap() > 0.9, "{found:?}");
        assert_eq!(found.clear, clear, "{tasks} tasks");
    }
}

/// Naming the most common agent is right for one of three agents, and the platform for two.
#[test]
fn a_field_that_knows_one_of_three_agents_is_a_shortcut() {
    let mut tables = study();
    tables.settings.candidates.push("C".into());
    for task in 0..12 {
        for agent in ["A", "B", "C"] {
            for runner in ["X", "Y"] {
                add(&mut tables, &format!("t{task:02}"), agent, runner);
            }
        }
    }
    record(&mut tables, "platform", |agent, _, _| {
        Some(if agent == "C" { "mac" } else { "linux" }.into())
    });
    let found = shortcut(&tables);
    assert_eq!(
        (found.accuracy, found.chance),
        (Some(2.0 / 3.0), Some(1.0 / 3.0))
    );
    assert!(found.clear);
    assert_eq!(found.fields[0].field, "platform");
}

/// B did not run in Y, and C has three runs of six on each task.
#[test]
fn chance_is_the_share_of_the_most_common_agent() {
    let mut tables = study();
    tables.settings.candidates.push("C".into());
    for task in 0..10 {
        for (agent, runner) in ["AX", "AY", "BX", "CX", "CY", "CZ"].map(|run| run.split_at(1)) {
            add(&mut tables, &format!("t{task:02}"), agent, runner);
        }
    }
    let found = shortcut(&tables);
    assert_eq!(found.chance, Some(0.5));
    assert_eq!((found.clear, found.fields), (false, vec![]));
}

#[test]
fn a_single_agent_cannot_be_given_away() {
    let mut tables = crossed(8);
    tables.labels.retain(|label| label.target == "A");
    let found = shortcut(&tables);
    assert_eq!((found.accuracy, found.chance), (None, Some(1.0)));
    assert!(!found.clear);
}

#[test]
fn names_of_tasks_are_not_part_of_the_setup() {
    let mut tables = crossed(12);
    tables.settings.group_by = vec!["application_family".into()];
    record(&mut tables, "application_family", |_, _, i| {
        Some(format!("f{}", i / 4))
    });
    record(&mut tables, "task_lineage", |agent, _, _| {
        Some(agent.into())
    });
    assert_eq!(shortcut_fields(&tables), Vec::<String>::new());
}

/// Expected hits come from version 0.2, with scikit-learn 1.10 fitting to a tolerance of 1e-10.
#[test]
fn the_shortcut_is_what_scikit_learn_measures() {
    for (agents, hits, chance) in [(2, 49.0 / 80.0, 0.5), (3, 64.0 / 120.0, 1.0 / 3.0)] {
        let mut tables = study();
        tables.settings.candidates = ["A", "B", "C"][..agents]
            .iter()
            .map(|a| (*a).into())
            .collect();
        for task in 0..20 {
            for agent in 0..agents {
                for runner in ["X", "Y"] {
                    add(
                        &mut tables,
                        &format!("t{task:02}"),
                        ["A", "B", "C"][agent],
                        runner,
                    );
                }
            }
        }
        let number = |agent: &str| usize::from(agent.as_bytes()[0] - b'A');
        record(&mut tables, "platform", |agent, _, i| {
            let n = if i % 3 == 0 {
                number(agent)
            } else {
                (i * i + i / 5) % 3
            };
            Some(["mac", "linux", "win"][n].into())
        });
        record(&mut tables, "speed", |agent, _, i| {
            Some(((i * 7 + number(agent)) % 5).to_string())
        });
        let runs = agents * 2;
        record(&mut tables, "task_lineage", |_, _, i| {
            Some(format!("t{:02}", i / runs % 9))
        });
        let found = shortcut(&tables);
        assert_eq!((found.accuracy, found.chance), (Some(hits), Some(chance)));
    }
}

#[test]
fn a_start_time_for_every_trial_does_not_slow_planning_down() {
    let [few, many] = [200, 3200].map(|tasks| {
        let mut tables = crossed(tasks);
        for (trial, context) in &mut tables.context {
            context.insert("started".to_owned(), Some(trial.clone()));
        }
        tables
    });
    // It takes far longer if every trial holds a row of zeros.
    assert_no_square("planning", &few, &many, |tables| {
        assert_eq!(report(tables).context_shortcut_accuracy, Some(0.5));
    });
}

/// Stops a plan after a quarter of its time, and asks whether it then ends in less than another one.
fn ends_soon(tables: &StudyTables) -> bool {
    let clock = Instant::now();
    plan(tables).unwrap();
    let whole = clock.elapsed();
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let planning = scope.spawn(|| plan_until(tables, &stop));
        thread::sleep(whole / 4);
        stop.store(true, Ordering::Relaxed);
        let clock = Instant::now();
        let is_stopped = planning.join().unwrap() == Err(WestfoldError::Stopped);
        is_stopped && clock.elapsed() < whole / 4
    })
}

#[test]
fn a_plan_can_be_stopped_long_before_it_is_done() {
    let study = |fields: usize, tells: bool| {
        let mut tables = crossed(500);
        for field in 2..fields + 2 {
            record(&mut tables, &format!("field {field}"), |agent, _, i| {
                let names_it = tells && i % 5 == 0;
                Some(if names_it {
                    agent.into()
                } else {
                    (i / field % 3).to_string()
                })
            });
        }
        tables
    };
    // It takes many shuffles to judge a field that often names the agent.
    for (longest, tables) in [("fields", study(10, true)), ("pairs", study(40, false))] {
        // Another program can slow down one of the two plans, so one good try is enough.
        assert!((0..5).any(|_| ends_soon(&tables)), "{longest}");
    }
}

#[test]
fn a_plan_that_is_stopped_learns_nothing_any_more() {
    let mut tables = crossed(30);
    record(&mut tables, "platform", |agent, _, _| Some(agent.into()));
    let trials = tables.join().unwrap();
    let trials = Vec::from_iter(&trials);
    let accuracy = |stop| setup_shortcut(&trials, &AtomicBool::new(stop)).accuracy;
    assert_eq!([false, true].map(accuracy), [Some(1.0), Some(0.5)]);
}

#[test]
fn two_tasks_can_show_a_shortcut() {
    let mut tables = crossed(2);
    record(&mut tables, "platform", |agent, _, _| Some(agent.into()));
    assert_eq!(shortcut(&tables).accuracy, Some(1.0));
}

#[test]
fn one_task_cannot_show_a_shortcut() {
    let report = report(&crossed(1));
    assert_eq!(report.context_shortcut_accuracy, None);
    assert_eq!(report.context_shortcut_chance, Some(0.5));
}

// --- Factors -----------------------------------------------------------------------------------

#[test]
fn declared_factors_are_checked() {
    let mut tables = crossed(30);
    tables.settings.vary = ["runner", "platform", "network", "gpu"]
        .map(str::to_owned)
        .into();
    record(&mut tables, "network", |_, _, _| Some("fast".into()));
    record(&mut tables, "gpu", |_, _, i| (i % 2 == 0).then(String::new));
    record(&mut tables, "platform", |agent, runner, _| {
        Some(
            if agent == "B" && runner == "Y" {
                "mac"
            } else {
                "linux"
            }
            .into(),
        )
    });
    let report = report(&tables);
    let status = |name: &str| report.factors[name].status;
    assert_eq!(status("runner"), FactorStatus::Crossed);
    assert_eq!(status("platform"), FactorStatus::NotCrossed);
    assert_eq!(status("network"), FactorStatus::Constant);
    assert_eq!(status("gpu"), FactorStatus::NotRecorded);
    let missing = BTreeMap::from([("mac".to_owned(), vec!["A".to_owned()])]);
    assert_eq!(report.factors["platform"].missing, missing);
    let texts = [
        "platform is mixed up with the agent: for example, A never ran with platform = mac",
        "vary lists network, but it had one value throughout",
        "vary lists gpu, but no context record says what it was",
    ];
    assert!(texts
        .iter()
        .all(|text| report.warnings.contains(&(*text).to_owned())));
    assert!(problems(&report).contains(&WarningCode::FactorNotCrossed));
}

/// Later steps repeat the problems that limit their own result.
#[test]
fn every_design_problem_says_which_results_it_limits() {
    let mut confounded = crossed(24);
    let mut declared = confounded.clone();
    let apart = |id: &str| id.contains("/A/X") || id.contains("/B/Y");
    confounded.trials.retain(|t| apart(&t.trial_id));
    declared.settings.vary = vec!["platform".into()];
    record(&mut declared, "platform", |agent, _, _| Some(agent.into()));
    let limits = |tables: &StudyTables| {
        let problems = report(tables).design_problems.into_iter();
        problems.map(|p| (p.code, p.limits)).collect::<Vec<_>>()
    };
    let everywhere = |codes: [WarningCode; 2]| codes.map(|code| (code, ALL.to_vec()));
    assert_eq!(
        limits(&confounded),
        everywhere([WarningCode::NoSharedRunner, WarningCode::SetupNamesAgent])
    );
    assert_eq!(
        limits(&declared),
        everywhere([WarningCode::SetupNamesAgent, WarningCode::FactorNotCrossed])
    );
}

proptest! {
    #[test]
    fn factors_agree_with_looking_at_every_pair(
        runs in prop::collection::vec((0..3usize, prop::option::of(0..3usize)), 1..15),
    ) {
        let mut tables = study();
        tables.settings.candidates = ["A", "B", "C"].map(str::to_owned).into();
        for (agent, _) in &runs {
            add(&mut tables, "t", ["A", "B", "C"][*agent], "X");
        }
        record(&mut tables, "f", |_, _, i| runs[i].1.map(|v| format!("v{v}")));
        let trials = tables.join().unwrap();
        let found = check_factor("f", &trials.iter().collect::<Vec<_>>());

        let agents: BTreeSet<usize> = runs.iter().map(|r| r.0).collect();
        let values: BTreeSet<usize> = runs.iter().filter_map(|r| r.1).collect();
        let mut missing = BTreeMap::new();
        for value in &values {
            let never = agents.iter().filter(|a| !runs.contains(&(**a, Some(*value))));
            let never: Vec<String> = never.map(|a| ["A", "B", "C"][*a].to_owned()).collect();
            if !never.is_empty() {
                missing.insert(format!("v{value}"), never);
            }
        }
        let expected = match (values.len(), missing.is_empty()) {
            (0, _) => FactorStatus::NotRecorded,
            (1, _) => FactorStatus::Constant,
            (_, true) => FactorStatus::Crossed,
            (_, false) => FactorStatus::NotCrossed,
        };
        prop_assert_eq!((found.status, found.values), (expected, values.len()));
        prop_assert_eq!(found.missing, missing);
    }
}

// --- Groups ------------------------------------------------------------------------------------

#[test]
fn groups_can_be_made_from_several_fields() {
    let mut tables = crossed(12);
    tables.settings.group_by = vec!["app".into(), "team".into()];
    record(&mut tables, "app", |_, _, i| {
        Some(format!("a{}", i / 4 % 4))
    });
    record(&mut tables, "team", |_, _, i| {
        Some(format!("b{}", i / 4 % 3))
    });
    plan_and_store(&mut tables).unwrap();
    assert_eq!(tables.splits[0].group_id, r#"["a0", "b0"]"#);
    let groups: BTreeSet<&str> = tables.splits.iter().map(|s| &*s.group_id).collect();
    assert_eq!(groups.len(), 12);
}

/// A run that was registered before it happened has no context record yet.
#[test]
fn a_run_takes_the_group_of_the_other_runs_of_its_task() {
    let mut tables = crossed(12);
    tables.settings.group_by = vec!["team".into(), "task_lineage".into()];
    record(&mut tables, "team", |_, _, i| {
        Some(format!("team {}", i / 16))
    });
    let mut unfinished = tables.clone();
    unfinished
        .context
        .retain(|id, _| !id.contains("/B/") && !id.starts_with("t11"));
    let error = plan(&unfinished).unwrap_err().to_string();
    let expected = "group_by uses team, but trial t11/A/X/44 does not record it, and the other \
                    runs of task t11 record no value or several; record it for this trial, then \
                    plan again";
    assert_eq!(error, expected);

    for id in ["t11/A/X/44", "t11/A/Y/45"] {
        let of_trial = tables.context[id].clone();
        unfinished.context.insert(id.into(), of_trial);
    }
    plan_and_store(&mut unfinished).unwrap();
    plan_and_store(&mut tables).unwrap();
    assert_eq!(unfinished.splits, tables.splits);

    // With two teams in one task, nothing says which one a third run is from.
    let run = tables.context.get_mut("t11/A/X/44").unwrap();
    run.insert("team".into(), Some("another".into()));
    let run = tables.context.get_mut("t11/B/X/46").unwrap();
    run.insert("team".into(), Some(String::new()));
    let error = plan(&tables).unwrap_err().to_string();
    assert_eq!(error, expected.replace("t11/A/X/44", "t11/B/X/46"));
}

proptest! {
    #[test]
    fn grouping_by_the_task_lineage_is_the_default(
        runs in prop::collection::vec((0..4usize, prop::option::of(0..3usize)), 1..12),
    ) {
        let mut tables = study();
        for (task, _) in &runs {
            add(&mut tables, &format!("t{task}"), "A", "X");
        }
        record(&mut tables, "task_lineage", |_, _, i| runs[i].1.map(|v| format!("family {v}")));
        let groups = |group_by: &[String]| -> Vec<String> {
            let mut tables = tables.clone();
            tables.settings.group_by = group_by.to_vec();
            let groups = tables.groups().unwrap();
            let ids = tables.trials.iter().map(|t| &*t.trial_id);
            ids.map(|id| groups[id].clone()).collect()
        };
        let by_default = groups(&[]);
        prop_assert_eq!(&groups(&["task_lineage".into()]), &by_default);
        for ((task, lineage), group) in runs.iter().zip(by_default) {
            let of_task = runs.iter().filter(|run| run.0 == *task);
            let expected = match lineage.or(of_task.filter_map(|run| run.1).max()) {
                Some(family) => format!("family {family}"),
                None => format!("t{task}"),
            };
            prop_assert_eq!(group, expected);
        }
    }
}

/// Related tasks count as one piece of evidence, however many there are.
#[test]
fn five_related_groups_still_leave_a_test_part() {
    let mut tables = crossed(60);
    tables.settings.group_by = vec!["family".into()];
    record(&mut tables, "family", |_, _, i| {
        Some(format!("f{}", i / 4 % 5))
    });
    let report = report(&tables);
    let groups = |role| report.parts[&role].groups;
    assert_eq!(SplitRole::PARTS.map(groups), [3, 0, 1, 1]);
    assert_eq!(report.parts[&SplitRole::Test].tasks, 12);
    assert_eq!(report.training_refused, None);
    assert_eq!(
        report.warnings,
        [
            "no task is left for selection, so nothing shows which of several models is better. \
             This study has 5 independent tasks. Fit, calibration and test need 3, and all four \
             parts need 6"
        ]
    );
}

#[test]
fn related_trials_in_two_parts_are_refused() {
    let mut tables = crossed(12);
    plan_and_store(&mut tables).unwrap();
    tables.splits_made_with = None;
    let first = tables.splits[0].clone();
    let other = tables
        .splits
        .iter()
        .find(|s| s.role != first.role)
        .unwrap()
        .role;
    tables.splits[0].group_id = "elsewhere".into();
    tables.splits[0].role = other;
    let error = plan(&tables).unwrap_err();
    assert!(
        matches!(error, WestfoldError::SplitLeakage { .. }),
        "{error}"
    );
    assert_eq!(check_tables(&tables).unwrap_err(), error);

    // The table must also make sense on its own.
    let mut twice = crossed(3);
    plan_and_store(&mut twice).unwrap();
    twice.splits.push(twice.splits[0].clone());
    let error = plan(&twice).unwrap_err();
    assert!(matches!(error, WestfoldError::TwoSplits { .. }), "{error}");
}

#[test]
fn listed_agents_are_not_expected_on_a_task_that_only_outsiders_ran() {
    let mut tables = crossed(3);
    add(&mut tables, "t50", "O", "X");
    all_in(&mut tables, SplitRole::Fit);
    let report = report(&tables);
    let fit = &report.parts[&SplitRole::Fit];
    assert_eq!((fit.tasks, fit.missing_trials), (4, Some(0)));
    assert!(report.complete);
}

/// They may hold only test tasks, and call their groups as they like.
#[test]
fn splits_from_elsewhere_need_no_fit_part() {
    let mut tables = crossed(3);
    for context in tables.context.values_mut() {
        context.remove("task_lineage");
    }
    all_in(&mut tables, SplitRole::Test);
    let plan = plan(&tables).unwrap();
    assert_eq!(plan.report.training_refused, None);
    assert!(!problems(&plan.report).contains(&WarningCode::AgentNeverRan));
    let groups: BTreeSet<&str> = plan.groups.values().map(String::as_str).collect();
    assert_eq!(groups, ["t00", "t01", "t02"].into());
}

#[test]
fn an_outsider_run_of_a_task_belongs_to_the_same_stage() {
    let mut tables = crossed(3);
    add(&mut tables, "t00", "O", "X");
    all_in(&mut tables, SplitRole::Fit);
    plan(&tables).unwrap();
    tables.splits.last_mut().unwrap().role = SplitRole::OutsiderTest;
    let error = plan(&tables).unwrap_err();
    let WestfoldError::SplitLeakage { trials, roles } = error else {
        panic!("{error}");
    };
    assert_eq!(roles, [SplitRole::Fit, SplitRole::OutsiderTest]);
    assert!(trials.iter().all(|t| t.starts_with("t00/")), "{trials:?}");
}

// --- Too little to train on --------------------------------------------------------------------

#[test]
fn two_tasks_are_too_few_to_train() {
    let refused = report(&crossed(2)).training_refused.unwrap();
    assert_eq!(
        refused,
        "no task is left for calibration, so a trained model may never name an agent; no task is \
         left for selection, so nothing shows which of several models is better. This study has 2 \
         independent tasks. Fit, calibration and test need 3, and all four parts need 6"
    );
    assert_eq!(report(&crossed(3)).training_refused, None);

    // Tasks that only outsiders ran do not help.
    let mut tables = crossed(2);
    for task in ["t50", "t51"] {
        add(&mut tables, task, "O", "X");
    }
    assert_eq!(report(&tables).training_refused.unwrap(), refused);
}

/// The first rule left 4 tasks without a test part. The next task goes there.
#[test]
fn a_part_that_an_old_rule_left_empty_gets_the_next_task() {
    let mut tables = crossed(4);
    plan_and_store(&mut tables).unwrap();
    for row in &mut tables.splits {
        if row.role == SplitRole::Test {
            row.role = SplitRole::Selection;
        }
    }
    tables.splits_made_with.as_mut().unwrap().rule = 1;
    assert_eq!(
        report(&tables).training_refused.unwrap(),
        "no task is left for test, so a trained model cannot be tested. This study has 4 \
         independent tasks, but they keep the parts they already have. Let a listed agent run a \
         new task, which becomes a test task, or make a new study"
    );
    let supplied = StudyTables {
        splits_made_with: None,
        ..tables.clone()
    };
    // Whoever supplies splits may test somewhere else.
    assert_eq!(report(&supplied).training_refused, None);

    add_task(&mut tables, 4);
    assert_eq!(
        plan_and_store(&mut tables).unwrap().report.training_refused,
        None
    );
    assert_eq!(parts(&tables)["t04"], SplitRole::Test);
}

/// Three tasks are enough, but the only calibration task was withdrawn.
#[test]
fn a_part_that_was_withdrawn_is_not_blamed_on_the_number_of_tasks() {
    let withdraw = |tables: &mut StudyTables, part| {
        let rows = tables.splits.iter().filter(|row| row.role == part);
        let rows = rows.map(|row| row.trial_id.clone());
        tables.withdrawn.extend(rows);
    };
    let mut tables = crossed(4);
    plan_and_store(&mut tables).unwrap();
    withdraw(&mut tables, SplitRole::Calibration);
    let refused = |tables: &StudyTables| report(tables).training_refused.unwrap();
    // The empty part has one warning, and none for each agent that did not run there.
    assert_eq!(report(&tables).warnings.len(), 1);
    let advice = "This study has 3 independent tasks, but they keep the parts they already have. ";
    let new_task = "Let a listed agent run a new task, which becomes a calibration task, or make";
    assert!(refused(&tables).contains(&format!("{advice}{new_task}")));
    // Nothing can join any more.
    tables.test_opened = true;
    assert!(refused(&tables).ends_with(&format!("{advice}Make a new study")));

    let mut tables = crossed(6);
    plan_and_store(&mut tables).unwrap();
    withdraw(&mut tables, SplitRole::Fit);
    let nothing = "no task is left for fit, so there is nothing to learn from. This study has 3 \
                   independent tasks, but";
    assert!(refused(&tables).starts_with(nothing));

    // Nothing is left to learn from or to choose with.
    let mut tables = crossed(12);
    plan_and_store(&mut tables).unwrap();
    withdraw(&mut tables, SplitRole::Fit);
    withdraw(&mut tables, SplitRole::Selection);
    let sealed = report(&tables);
    assert_eq!(
        (sealed.status, sealed.complete),
        (CoverageStatus::Collect, false)
    );
    let screen = sealed.to_string();
    let answer = "\n\nNOT YET. No fit or selection task is left.\n\nHow the runs are used:";
    assert!(screen.contains(answer), "{screen}");
    assert!(refused(&tables).ends_with(
        "Let a listed agent run a new task, which becomes a fit task, or make a new study"
    ));
    add_task(&mut tables, 12);
    assert_eq!(plan(&tables).unwrap().report.training_refused, None);

    let mut tables = crossed(8);
    plan_and_store(&mut tables).unwrap();
    withdraw(&mut tables, SplitRole::Selection);
    let report = report(&tables);
    assert_eq!(report.training_refused, None);
    let advice = "This study has 7 independent tasks, but they keep the parts they already have. \
                  Add more tasks, or make a new study";
    assert!(
        report.warnings[0].ends_with(advice),
        "{:?}",
        report.warnings
    );
}

// --- Labels, outsiders and age -----------------------------------------------------------------

#[test]
fn labels_must_fit_the_candidates() {
    let mut tables = crossed(3);
    let id = tables.trials[0].trial_id.clone();
    tables.labels[0].target = "Z\u{202e}".into();
    let error = plan(&tables).unwrap_err().to_string();
    let expected = format!(
        "known trial {id} is labelled 'Z\\u{{202e}}', which is not in candidates; list it there or \
         plan the trial as an outsider"
    );
    assert_eq!(error, expected);

    let mut tables = crossed(3);
    let id = add(&mut tables, "t00", "O", "X");
    tables.labels.last_mut().unwrap().target = "B".into();
    let error = plan(&tables).unwrap_err().to_string();
    let expected = format!("outsider trial {id} is labelled 'B', which is in candidates");
    assert_eq!(error, expected);
}

#[test]
fn without_labels_the_error_says_what_to_write() {
    let mut tables = crossed(12);
    tables.labels.clear();
    let error = plan(&tables).unwrap_err();
    assert_eq!(error, WestfoldError::NothingToCompare);
    assert_eq!(
        error.to_string(),
        "no run of a listed agent has both a label and a context record yet, so nothing says which \
         harnesses to compare; write both for at least one run, even if it has not happened yet, \
         then plan again"
    );
}

/// Every trial can be registered at the start. The first finished task may well be a sealed one.
#[test]
fn a_plan_needs_the_records_of_one_run_in_any_part() {
    let mut first_parts = BTreeSet::new();
    for seed in 0..40 {
        let mut tables = crossed(20);
        tables.settings.seed = seed;
        let mut registered = tables.clone();
        for trial in &mut registered.trials {
            trial.terminal_status = TerminalStatus::Interrupted;
        }
        for done in [0, 1] {
            // First the records of a run that did not happen yet, then those of a finished task.
            let mut tables = registered.clone();
            let known = |id: &str| id.starts_with(["t00/A/X", "t00"][done]);
            forget(&mut tables, true, true, |id| !known(id));
            for trial in tables.trials.iter_mut().filter(|t| t.block_id == "t00") {
                if done == 1 {
                    trial.terminal_status = TerminalStatus::Completed;
                }
            }
            let report = plan_and_store(&mut tables).unwrap().report;
            let part = parts(&tables)["t00"];
            first_parts.insert(part);
            assert_eq!(report.status, CoverageStatus::Collect);
            assert_eq!(report.runners, [&["X"][..], &["X", "Y"]][done]);
            let missing = report.coverage.missing_count + report.sealed_missing_slots.len();
            assert_eq!(missing, [20 * 2, 19 * 4][done], "{seed}");
            assert!(report.to_string().contains("\n\nNOT YET. "));
        }
    }
    assert_eq!(first_parts.len(), 4);
}

fn with_outsiders(agents: &[&str]) -> StudyTables {
    let mut tables = crossed(12);
    tables.settings.outside_candidate_test = true;
    for task in 0..12 {
        for agent in agents {
            add(&mut tables, &format!("t{task:02}"), agent, "X");
        }
    }
    tables
}

#[test]
fn missing_outsiders_are_explained() {
    let warnings = |agents: &[&str]| report(&with_outsiders(agents)).warnings;
    assert_eq!(
        warnings(&[]),
        [
            "no outsider trials: nothing here shows what happens with an unlisted agent; collect \
             some, or set outside_candidate_test = false to study only the listed agents"
        ]
    );
    let one = "1 outsider agent: none is left for the test; use at least 3";
    assert_eq!(warnings(&["O1"]), [one]);
    let two = "2 outsider agents: the test says little about other unlisted agents; use at least 3";
    assert_eq!(warnings(&["O1", "O2"]), [two]);
    assert_eq!(warnings(&["O1", "O2", "O3"]), Vec::<String>::new());
}

/// This study looked complete, although no outsider could ever be used.
#[test]
fn outsiders_that_nobody_expected_are_not_missed() {
    let mut tables = with_outsiders(&["O1", "O2", "O3"]);
    all_in(&mut tables, SplitRole::Fit);
    for (row, label) in tables.splits.iter_mut().zip(&tables.labels) {
        if label.target.starts_with('O') {
            row.role = SplitRole::OutsiderDev;
        }
    }
    let missed = |tables: &StudyTables| {
        let warnings = report(tables).warnings;
        let missed = warnings.iter().filter(|w| w.starts_with("no outsider"));
        missed.count()
    };
    assert_eq!(missed(&tables), 2);
    tables.settings.outside_candidate_test = false;
    assert_eq!(missed(&tables), 0);
}

#[test]
fn outsiders_that_nothing_can_use_are_reported() {
    let mut tables = with_outsiders(&["O1", "O2", "O3"]);
    tables.labels.retain(|l| !l.target.starts_with('O'));
    let report = report(&tables);
    assert_eq!(report.outsiders.excluded_trials, 36);
    assert_eq!(report.warnings.len(), 3);
    assert!(report.warnings[0].starts_with("36 outsider trials have no label"));
    let calibration = report.warnings[1].as_str();
    assert!(
        calibration.starts_with(
            "no outsider trial can be used for calibration, so a trained model may never name an \
             agent. Left out: 6 trials (t"
        ),
        "{calibration}"
    );
    assert!(calibration.ends_with(", ...), because no label names their agent"));
    let screen = report.to_string();
    let note = "\n36 of 36 outsider runs are left out, because no label names their agent.\n";
    assert!(screen.contains(note), "{screen}");
    assert!(report.warnings[2].starts_with("no outsider trial can be used for test, so nothing"));
}

/// Until the test set is opened, a label can still give an outsider its part.
#[test]
fn an_outsider_that_was_labelled_too_late_is_told_so() {
    let mut tables = with_outsiders(&["O1", "O2", "O3"]);
    let labels = tables.labels.clone();
    tables.labels.retain(|l| !l.target.starts_with('O'));
    plan_and_store(&mut tables).unwrap();
    tables.labels = labels;
    let left_out = |tables: &StudyTables| report(tables).outsiders.excluded;
    let in_time = BTreeMap::from([(LeftOut::AgentInOtherPart, 24)]);
    assert_eq!(left_out(&tables), in_time);

    tables.test_opened = true;
    let late = report(&tables);
    assert_eq!(
        late.outsiders.excluded,
        BTreeMap::from([(LeftOut::LabelledAfterTest, 36)])
    );
    let why = "because the test set was already open when a plan first saw their label";
    assert!(late.warnings[0].ends_with(why), "{:?}", late.warnings);
    let note = format!("\n36 of 36 outsider runs are left out, {why}.");
    assert!(late.to_string().replace('\n', " ").contains(&note[1..]));
}

/// Three outsider agents, but only on fit tasks: nothing was left out.
#[test]
fn outsiders_that_never_ran_a_part_are_not_called_left_out() {
    let mut tables = crossed(12);
    tables.settings.outside_candidate_test = true;
    plan_and_store(&mut tables).unwrap();
    let parts = parts(&tables);
    let fit = parts.iter().filter(|(_, part)| **part == SplitRole::Fit);
    for (task, _) in fit {
        for agent in ["O1", "O2", "O3"] {
            add(&mut tables, task, agent, "X");
        }
    }
    assert_eq!(
        report(&tables).warnings,
        [
            "no outsider ran a calibration task, so a trained model may never name an agent",
            "no outsider ran a test task, so nothing shows what happens with a new agent",
        ]
    );
}

#[test]
fn test_outsiders_seen_before_are_named() {
    let mut tables = with_outsiders(&["O1", "O2", "O3"]);
    plan_and_store(&mut tables).unwrap();
    tables.splits_made_with = None;
    for row in &mut tables.splits {
        row.excluded_reason = None;
    }
    let expected = "test outsiders are not new: O1, O2, O3 also used before the test";
    assert_eq!(report(&tables).warnings, [expected]);

    tables.splits.last_mut().unwrap().excluded_reason = Some("broken".into());
    assert_eq!(
        report(&tables).outsiders.excluded,
        BTreeMap::from([(LeftOut::BySplitTable, 1)])
    );
}

#[test]
fn labels_that_nobody_verified_are_counted() {
    let mut tables = crossed(12);
    tables.labels[0].source = LabelSource::SelfDeclared;
    tables.labels[1].source = LabelSource::Inferred;
    tables.labels[2].source = LabelSource::Inferred;
    let text = |n, source| {
        format!("{n} labels are {source}, not verified: results are only as good as those labels")
    };
    let expected = [text(2, "inferred"), text(1, "self_declared")];
    assert_eq!(report(&tables).warnings, expected);
}

#[test]
fn labels_that_may_be_wrong_are_counted() {
    let mut tables = crossed(12);
    let all = tables.labels.len();
    tables.labels[3].is_sure = false;
    assert_eq!(
        report(&tables).warnings,
        [format!(
            "1 of {all} labels have a confidence below 1, and count as much as the others"
        )]
    );
}

#[test]
fn a_study_can_be_too_old_to_keep() {
    let mut tables = crossed(12);
    let mut warnings = |age_s| {
        tables.retention.age_s = age_s;
        report(&tables).warnings
    };
    assert_eq!(warnings(Some(30.0 * 86_400.0)), Vec::<String>::new());
    assert_eq!(
        warnings(Some(31.5 * 86_400.0)),
        [
            "this study was created 31 days ago and its retention period of 30 days has ended: \
             delete it, or set a longer retention_days if you may keep it"
        ]
    );
    assert_eq!(
        warnings(None),
        [
            "this study does not say when it was created, so its retention period of 30 days \
             cannot be checked"
        ]
    );
}

// --- The screen --------------------------------------------------------------------------------

#[test]
fn the_screen_of_a_complete_study() {
    let mut tables = with_outsiders(&["O1", "O2", "O3"]);
    let screen = plan_and_store(&mut tables).unwrap().report.to_string();
    assert_eq!(screen, include_str!("screens/crossed.txt").trim_end());
}

#[test]
fn the_screen_of_an_unfinished_study() {
    let mut tables = crossed(20);
    tables
        .trials
        .retain(|t| !(t.trial_id.contains("B/Y") && t.block_id.as_str() < "t10"));
    record(&mut tables, "task_lineage", |_, _, i| {
        Some(format!("g{:02}", i / 8))
    });
    record(&mut tables, "platform", |agent, _, _| Some(agent.into()));
    plan_and_store(&mut tables).unwrap();
    add_task(&mut tables, 20);
    tables.withdrawn.insert(tables.trials[0].trial_id.clone());
    let screen = report(&tables).to_string();
    assert_eq!(screen, include_str!("screens/collect.txt").trim_end());
}

#[test]
fn the_screen_of_a_confounded_study() {
    let mut tables = study();
    tables.settings.candidates = (0..12).map(|i| format!("agent-{i:02}")).collect();
    for task in 0..6 {
        for agent in 0..12 {
            let runner = if agent < 6 { "X" } else { "Y\u{1b}[2J" };
            add(
                &mut tables,
                &format!("t{task}"),
                &format!("agent-{agent:02}"),
                runner,
            );
        }
    }
    let screen = report(&tables).to_string();
    assert_eq!(screen, include_str!("screens/confounded.txt").trim_end());
}

/// In a study with several conditions, a missing run is one of a condition.
#[test]
fn the_screen_names_the_condition_of_a_missing_run() {
    let mut tables = study();
    for task in 0..12 {
        for condition in ["easy", "hard"] {
            for (agent, runner) in [("A", "X"), ("A", "Y"), ("B", "X"), ("B", "Y")] {
                let id = add(&mut tables, &format!("t{task:02}"), agent, runner);
                let context = tables.context.get_mut(&id).unwrap();
                context.insert("condition".into(), Some(condition.into()));
            }
        }
    }
    tables.trials.remove(3);
    let screen = report(&tables).to_string();
    let rows =
        "\n  Agent  Harness  Condition  Missing from\n  B      Y        easy       1 task (t00)";
    assert!(screen.contains(rows), "{screen}");
}

/// Eleven kinds of missing runs do not fit on the screen, and ten do.
#[test]
fn the_screen_says_how_many_kinds_of_missing_runs_it_left_out() {
    let missing = |agents: usize| {
        let mut tables = study();
        tables.settings.candidates = (0..agents).map(|i| format!("agent-{i:02}")).collect();
        for task in 0..12 {
            for agent in 0..agents {
                add(
                    &mut tables,
                    &format!("t{task:02}"),
                    &format!("agent-{agent:02}"),
                    "X",
                );
            }
        }
        add(&mut tables, "t00", "agent-00", "Y");
        report(&tables).to_string()
    };
    let more = "\n  ... and 1 more, listed in the JSON report (--json on the command line)\n";
    assert!(missing(11).contains(more));
    let ten = missing(10);
    assert!(
        ten.contains("agent-09") && !ten.contains("more, listed"),
        "{ten}"
    );
}

#[test]
fn the_plan_repeats_what_is_known_about_the_recordings_and_earlier_checks() {
    let mut tables = crossed(8);
    let quiet = plan(&tables).unwrap().report.warnings;
    tables.incomplete = vec!["3 completed trials have no events".into()];
    tables.checked_before_split = true;
    let report = plan(&tables).unwrap().report;
    let new: Vec<&String> = report
        .warnings
        .iter()
        .filter(|w| !quiet.contains(w))
        .collect();
    assert_eq!(new.len(), 2);
    assert_eq!(new[0], "3 completed trials have no events");
    assert!(new[1].contains("already used the test tasks"), "{}", new[1]);
    // An audit does not look at the test tasks.
    let [problem] = &report.design_problems[..] else {
        panic!("{:?}", report.design_problems)
    };
    assert_eq!(problem.code, WarningCode::TestTasksSeen);
    assert_eq!(problem.limits, [Step::Fit, Step::Evaluation]);
}

#[test]
fn one_harness_shows_nothing_about_others() {
    let mut tables = crossed(6);
    tables.trials.retain(|t| t.trial_id.contains("/X/"));
    let answer = "\n\nYES, in 4 fit and selection tasks. There is only one harness, X, so nothing \
                  shows whether the\nagents differ in another one.\n\n";
    let screen = report(&tables).to_string();
    assert!(screen.contains(answer), "{screen}");
}

/// Agents that met in no harness, although every planned run happened.
#[test]
fn a_study_can_lack_links_without_lacking_runs() {
    let mut tables = study();
    for task in ["t0", "t1", "t2", "t3"] {
        add(&mut tables, task, "A", "X");
        add(&mut tables, task, "B", "Y");
        add(&mut tables, task, "A", "Y");
        add(&mut tables, task, "B", "X");
    }
    tables.settings.group_by = vec!["part".into()];
    record(&mut tables, "part", |_, _, i| {
        Some(if i % 4 < 2 { "apart" } else { "together" }.into())
    });
    plan_and_store(&mut tables).unwrap();
    supply_splits(&mut tables, &[0, 3]);
    let report = report(&tables);
    assert_eq!(report.status, CoverageStatus::ConfoundedNoOverlap);
    assert_eq!(report.coverage.missing_count, 0);
    let screen = report.to_string();
    let answer =
        "\n\nNO: A and B share no runner, so a difference between them could come from the \
                  runner. No run is\nmissing, but the runs that link these agents are in other \
                  parts.\n\n";
    assert!(screen.contains(answer), "{screen}");
}

/// Long names take several lines, so fewer of the missing runs are listed.
#[test]
fn many_long_names_fit_on_one_screen() {
    let long = |kind: &str, i| format!("{kind}-{i}-of-the-{}evaluation", "very-long-".repeat(5));
    let screen = |agents: usize| {
        let mut tables = study();
        tables.settings.candidates = (0..agents).map(|i| long("agent", i)).collect();
        for task in 0..8 {
            for agent in 0..agents {
                for harness in 0..4 {
                    // Every agent lacks runs in every harness.
                    if (task + agent + harness) % 4 > 0 {
                        let (agent, harness) = (long("agent", agent), long("harness", harness));
                        add(&mut tables, &format!("t{task}"), &agent, &harness);
                    }
                }
            }
        }
        report(&tables).to_string()
    };
    for (agents, more) in [(2, 2), (6, 18)] {
        let screen = screen(agents);
        // Each row takes 3 lines, and there is no room for another one.
        assert!((38..=40).contains(&screen.lines().count()), "{screen}");
        assert!(screen.lines().all(|line| line.chars().count() <= 100));
        let more = format!(
            "\n  ... and {more} more, listed in the JSON report (--json on the command line)\n"
        );
        assert!(screen.contains(&more), "{screen}");
    }
}

/// Names come from the study, so they could try to change what the terminal shows.
#[test]
fn a_name_cannot_hide_or_move_text() {
    let shown = |name: &str| {
        let mut tables = crossed(6);
        for agent in ["A", "B"] {
            add(&mut tables, "t00", agent, name);
        }
        report(&tables).to_string()
    };
    for hidden in [
        '\u{7}',
        '\n',
        '\t',
        '\u{7f}',
        '\u{9b}',
        '\u{ad}',
        '\u{61c}',
        '\u{180e}',
        '\u{200b}',
        '\u{200f}',
        '\u{2028}',
        '\u{202a}',
        '\u{202e}',
        '\u{2060}',
        '\u{2066}',
        '\u{2069}',
        '\u{feff}',
        '\u{fff9}',
        '\u{e0041}',
    ] {
        let screen = shown(&format!("a{hidden}b"));
        let escaped = format!("  A      a{}b", hidden.escape_default());
        assert!(screen.contains(&escaped), "{hidden:?}: {screen}");
        assert!(!screen.contains(&format!("a{hidden}b")), "{hidden:?}");
    }
    // In sentences too, where a plain line break would only be a space.
    let mut tables = study();
    tables.settings.candidates = vec!["A\u{1b}[2J".into(), "B\nYES".into()];
    for task in 0..3 {
        add(&mut tables, &format!("t{task}"), "A\u{1b}[2J", "X");
        add(&mut tables, &format!("t{task}"), "B\nYES", "Y");
    }
    let screen = report(&tables).to_string();
    let answer = "\n\nNO: A\\u{1b}[2J and B\\nYES share no runner, so a difference";
    assert!(screen.contains(answer), "{screen}");
    assert!(!screen.contains('\u{1b}'));

    for visible in ["é", "模型", "a b", "😀", "x\u{301}"] {
        assert!(shown(visible).contains(&format!("  A      {visible}  ")));
    }
}
