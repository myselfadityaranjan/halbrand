//! The check gives the right answer for agents whose true differences are known.

mod made_up;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use halbrand_check::{
    check, check_watched, Answer, CheckError, Effort, NotCompared, Report, Run, ScoreVerdict,
    Study, Verdict, Watch,
};
use made_up::*;

const QUICK: Effort = Effort {
    divisions: 6,
    resamples: 40,
    if_clear: 40,
};

/// How many made-up studies each of these tests looks at.
const STUDIES: u64 = 8;

fn ask(study: Study) -> Report {
    check(study, QUICK).unwrap()
}

/// The verdicts on the only comparison in several fresh studies.
fn verdicts(tasks: usize, cells: &[Cell]) -> Vec<Verdict> {
    let studies = (1..=STUDIES).map(|seed| ask(study(tasks, cells, seed)));
    studies.map(|r| r.comparisons[0].verdict).collect()
}

fn count(verdicts: &[Verdict], verdict: Verdict) -> usize {
    verdicts.iter().filter(|v| **v == verdict).count()
}

#[test]
fn a_difference_that_is_the_same_in_both_harnesses_holds() {
    let found = verdicts(200, &two_by_two([READS, EDITS], [READS, EDITS]));
    assert!(count(&found, Verdict::Holds) >= 7, "{found:?}");
}

#[test]
fn a_harness_that_changes_both_agents_alike_is_no_reason_to_worry() {
    let shifted = [plus(READS, SHIFT), plus(EDITS, SHIFT)];
    let found = verdicts(200, &two_by_two([READS, EDITS], shifted));
    assert_eq!(count(&found, Verdict::DependsOnHarness), 0, "{found:?}");
    assert!(count(&found, Verdict::Holds) >= 6, "{found:?}");
}

#[test]
fn a_difference_that_turns_around_depends_on_the_harness() {
    let found = verdicts(40, &two_by_two([READS, EDITS], [EDITS, READS]));
    assert_eq!(count(&found, Verdict::DependsOnHarness), 8, "{found:?}");
}

#[test]
fn a_difference_in_only_one_harness_is_never_called_fine() {
    let found = verdicts(200, &two_by_two([READS, EDITS], [NONE, NONE]));
    assert!(count(&found, Verdict::DependsOnHarness) >= 5, "{found:?}");
    assert_eq!(count(&found, Verdict::Holds), 0, "{found:?}");
    assert_eq!(count(&found, Verdict::NoDifference), 0, "{found:?}");
}

#[test]
fn agents_that_act_alike_are_not_told_apart() {
    let found = verdicts(300, &two_by_two([NONE, NONE], [SHIFT, SHIFT]));
    // One study in 40 may raise a false alarm. See `studies/harness_check` for the measured rate.
    assert!(count(&found, Verdict::DependsOnHarness) <= 1, "{found:?}");
    assert!(count(&found, Verdict::NoDifference) >= 6, "{found:?}");
}

#[test]
fn a_difference_that_starts_late_is_found() {
    let late = |x: [Habits; 2], y: [Habits; 2]| {
        let mut cells = two_by_two(x, y);
        for cell in &mut cells {
            cell.early = NONE;
        }
        cells
    };
    let found = verdicts(80, &late([READS, EDITS], [EDITS, READS]));
    assert_eq!(count(&found, Verdict::DependsOnHarness), 8, "{found:?}");
    let found = verdicts(200, &late([READS, EDITS], [READS, EDITS]));
    assert_eq!(count(&found, Verdict::NoDifference), 0, "{found:?}");
    assert_eq!(count(&found, Verdict::DependsOnHarness), 0, "{found:?}");
}

#[test]
fn a_fixed_opening_is_said_with_the_steps_that_it_hides() {
    // The harness Y starts every run with five reads. After that, both agents act as in X.
    let cells = two_by_two([READS, EDITS], [READS, EDITS]);
    let opened = study_where(200, &cells, 1, |cell, actions| {
        if cell.harness == "Y" {
            actions.splice(0..0, [0; 5]);
        }
    });
    let report = ask(opened);
    let found = &report.comparisons[0];
    assert_eq!(found.verdict, Verdict::DependsOnHarness);
    assert_eq!(found.steps[0].within[1].value, 0.5);
    let carried: Vec<_> = found.steps.iter().map(|step| step.carries_over).collect();
    assert_eq!(carried[0], Some(false));
    assert_eq!(carried[3], Some(true));
    let text = report.to_string();
    let text: Vec<&str> = text.split_whitespace().collect();
    let text = text.join(" ");
    assert!(
        text.contains("At 5 steps, their runs in Y are alike."),
        "{text}"
    );
    assert!(
        text.contains("A vs B: lost at 5 steps; ") && text.contains("holds at"),
        "{text}"
    );
}

#[test]
fn what_happens_after_the_last_cutoff_can_take_a_no_away() {
    let whole_runs = |median: fn(&Cell) -> f64| {
        let alike = two_by_two([NONE; 2], [NONE; 2]);
        ask(study_with_lengths(400, &alike, 9, median))
            .comparisons
            .remove(0)
    };
    let equal = whole_runs(|_| 120.0);
    assert_eq!(equal.verdict, Verdict::NoDifference);
    let equal = equal.whole_runs.unwrap();
    for mean in equal.mean_actions.as_flattened() {
        assert!((120.0..150.0).contains(mean), "{mean}");
    }

    let found = whole_runs(|cell| if cell.agent == "B" { 360.0 } else { 120.0 });
    assert_eq!(found.verdict, Verdict::RunsGoOn);
    let long = found.whole_runs.unwrap();
    assert!(long.length_alone.within.iter().all(|w| w.value > 0.85));
    assert!(long.length_alone.drop.high < 0.1);
    assert!(long.mean_actions.iter().all(|[a, b]| 2.5 * a < *b));
}

#[test]
fn a_few_runs_after_the_last_cutoff_do_not_matter() {
    // All runs end after 40 steps, except for some of agent B.
    let study = |go_on: usize| {
        let mut study = study_where(100, &two_by_two([NONE; 2], [NONE; 2]), 1, |_, actions| {
            actions.truncate(40);
        });
        let of_b = study.runs.iter_mut().filter(|run| run.agent == "B");
        for run in of_b.take(go_on) {
            *run.actions.entry("read".into()).or_default() += 100;
        }
        study
    };
    // Each run of B is compared with one of A, so 20 make a tenth of the 200 comparisons.
    let whole_runs = |study| ask(study).comparisons.remove(0).whole_runs;
    assert!(whole_runs(study(20)).is_none());
    assert_eq!(whole_runs(study(21)).unwrap().nine_in_ten, 40);
}

#[test]
fn a_few_runs_of_another_agent_in_each_harness_can_take_a_no_away() {
    // On every sixth task, B goes on for long in X, and A does in Y. All other runs are short.
    let study = |goes_on: fn(&Run) -> bool| {
        let mut study = study_where(300, &two_by_two([NONE; 2], [NONE; 2]), 1, |_, actions| {
            actions.truncate(40);
        });
        study.measures.retain(|measure| measure.view == "counts");
        for (i, run) in study.runs.iter_mut().enumerate() {
            run.features.truncate(4);
            run.lengths.truncate(4);
            if i / 4 % 6 == 0 && goes_on(run) {
                *run.actions.entry("read".into()).or_default() += 100;
            }
        }
        ask(study).comparisons.remove(0)
    };
    let crossed = study(|run| (run.agent == "B") == (run.harness == "X"));
    assert_eq!(crossed.verdict, Verdict::RunsGoOn);
    let length = crossed.whole_runs.unwrap().length_alone;
    assert!(length.within.iter().all(|w| w.value < 0.6));
    assert!(length.drop.value > 0.1);
    // Runs of the same agent in both harnesses are no such reason.
    let same = study(|run| run.agent == "B");
    assert_eq!(same.verdict, Verdict::NoDifference);
}

#[test]
fn a_few_runs_of_unknown_length_do_not_hide_what_the_others_do() {
    let median = |cell: &Cell| {
        let is_slow = (cell.agent == "B") == (cell.harness == "X");
        if is_slow {
            360.0
        } else {
            120.0
        }
    };
    let alike = two_by_two([NONE; 2], [NONE; 2]);
    let found = |unknown: usize, median: fn(&Cell) -> f64| {
        let mut study = study_with_lengths(200, &alike, 9, median);
        // Nothing but the last cutoff could tell them apart.
        study.measures.retain(|measure| measure.view == "counts");
        for run in &mut study.runs {
            run.features.truncate(4);
            run.lengths.truncate(4);
        }
        for task in 0..unknown {
            study.runs[4 * task].actions.clear();
        }
        ask(study)
    };
    let all = found(0, median).comparisons.remove(0).whole_runs.unwrap();
    // A tenth of the tasks.
    for unknown in [1, 20] {
        let report = found(unknown, median);
        let some = &report.comparisons[0];
        assert!(some.lengths_known && report.warnings().is_empty());
        let runs = some.whole_runs.as_ref().unwrap();
        for (some, all) in runs
            .mean_actions
            .iter()
            .flatten()
            .zip(all.mean_actions.as_flattened())
        {
            assert!((some / all - 1.0).abs() < 0.05, "{some} {all}");
        }
        assert!(runs.length_alone.drop.low > 0.5);
    }
    // All others end before the last cutoff. Those that say nothing may go on.
    let is_known = |unknown| found(unknown, |_| 10.0).comparisons[0].lengths_known;
    assert_eq!([0, 30, 100].map(is_known), [true, true, false]);
    let report = found(21, median);
    let too_many = &report.comparisons[0];
    assert!(!too_many.lengths_known && too_many.whole_runs.is_none());
    assert_eq!(
        report.warnings(),
        [
            "Many runs do not say how long they were, so nothing is known about what they did \
             after 40 steps: A vs B in X and Y."
        ]
    );
}

#[test]
fn a_run_of_unknown_length_counts_as_no_shorter_than_the_other() {
    let mut study = study(100, &two_by_two([NONE; 2], [NONE; 2]), 1);
    for (i, run) in study.runs.iter_mut().enumerate() {
        run.actions = BTreeMap::from([("read".into(), 100)]);
        if i % 40 == 0 {
            run.actions.clear();
        }
    }
    let runs = ask(study).comparisons.remove(0).whole_runs.unwrap();
    assert_eq!(runs.length_alone.within.map(|w| w.value), [0.5; 2]);
}

#[test]
fn a_step_limit_in_one_harness_is_said_to_be_a_matter_of_length() {
    // Both act alike, but B stops early in X. In Y, a step limit ends all runs before that.
    let cells = two_by_two([NONE, NONE], [NONE, NONE]);
    let study = |stops_early_in: &'static [&'static str], limit_in_y| {
        study_where(100, &cells, 1, move |cell, actions| {
            if cell.agent == "B" && stops_early_in.contains(&cell.harness) {
                actions.truncate(25);
            }
            if cell.harness == "Y" {
                actions.truncate(limit_in_y);
            }
        })
    };
    let limited = ask(study(&["X", "Y"], 20));
    let found = &limited.comparisons[0];
    assert_eq!(found.verdict, Verdict::DependsOnHarness);
    let last = found.steps[3].length_alone.as_ref().unwrap();
    assert_eq!(last.within.map(|w| w.value), [1.0, 0.5]);
    assert_eq!(last.across.map(|a| a.value), [0.5, 0.5]);
    let text = limited.to_string();
    assert!(
        text.contains("number of actions alone shows this for A vs B."),
        "{text}"
    );
    // The same difference in both harnesses is none of the harness.
    let free = ask(study(&["X", "Y"], 45));
    assert_ne!(free.comparisons[0].verdict, Verdict::DependsOnHarness);
    assert!(!free.to_string().contains("number of actions alone"));
}

#[test]
fn the_length_of_runs_is_left_out_if_one_of_them_does_not_say_it() {
    let mut some = study(20, &two_by_two([READS, EDITS], [READS, EDITS]), 1);
    let all = ask(some.clone());
    assert!(all.comparisons[0]
        .steps
        .iter()
        .all(|s| s.length_alone.is_some()));
    some.runs[9].lengths.clear();
    let mut without = ask(some);
    assert!(without.comparisons[0]
        .steps
        .iter()
        .all(|s| s.length_alone.is_none()));
    // Nothing else depends on it.
    for (step, other) in without.comparisons[0]
        .steps
        .iter_mut()
        .zip(&all.comparisons[0].steps)
    {
        step.length_alone.clone_from(&other.length_alone);
    }
    let whole_runs = &all.comparisons[0].whole_runs;
    without.comparisons[0].whole_runs.clone_from(whole_runs);
    assert_eq!(without.comparisons, all.comparisons);
}

#[test]
fn many_comparisons_do_not_add_up_to_a_false_alarm() {
    let agents = ["a", "b", "c", "d", "e", "f"];
    let cells: Vec<Cell> = agents
        .iter()
        .flat_map(|a| ["X", "Y", "Z"].map(|h| cell(a, h, NONE)))
        .collect();
    let reports: Vec<Report> = (1..=3).map(|seed| ask(study(20, &cells, seed))).collect();
    let alarms = reports.iter().filter(|r| r.answer() == Answer::Yes);
    assert_eq!(alarms.count(), 0);
    let sizes = (reports[0].comparisons.len(), reports[0].tests);
    assert_eq!(sizes, (45, 180));
}

#[test]
fn the_order_of_runs_and_agents_changes_nothing() {
    let first = study(40, &two_by_two([READS, EDITS], [READS, NONE]), 5);
    let mut turned = first.clone();
    turned.runs.reverse();
    let (first, turned) = (ask(first), ask(turned));
    assert_eq!(first, turned);

    let mut swapped = study(40, &two_by_two([READS, EDITS], [READS, NONE]), 5);
    swapped.agents.reverse();
    let swapped = ask(swapped);
    for (a, b) in first.comparisons[0]
        .steps
        .iter()
        .zip(&swapped.comparisons[0].steps)
    {
        assert_eq!((a.within, a.across), (b.within, b.across));
    }
}

#[test]
fn a_harness_that_stretches_or_moves_every_number_changes_nothing() {
    let plain = study(40, &two_by_two([READS, EDITS], [READS, NONE]), 5);
    let mut stretched = plain.clone();
    for run in stretched.runs.iter_mut().filter(|r| r.harness == "Y") {
        for value in run.features.iter_mut().flatten().flatten() {
            *value = 4.0 * *value + 32.0;
        }
    }
    assert_eq!(ask(plain).comparisons, ask(stretched).comparisons);
}

#[test]
fn repeated_runs_are_all_used_but_do_not_count_as_more_tasks() {
    let once = study(40, &two_by_two([READS, EDITS], [READS, EDITS]), 3);
    let mut twice = once.clone();
    twice.runs.extend(once.runs.iter().cloned());
    let (once, twice) = (ask(once), ask(twice));
    let (a, b) = (&once.comparisons[0], &twice.comparisons[0]);
    assert_eq!((a.tasks, a.runs, b.tasks, b.runs), (40, 160, 40, 320));
    // Each task was copied exactly, so nothing new was learned.
    for (a, b) in a.steps.iter().zip(&b.steps) {
        assert!((a.drop.value - b.drop.value).abs() < 1e-9);
        assert!((a.drop.error - b.drop.error).abs() < 1e-9);
    }
}

#[test]
fn a_report_says_which_repeated_runs_had_no_counterpart() {
    let mut study = study(20, &two_by_two([READS, EDITS], [READS, EDITS]), 3);
    let once = std::mem::take(&mut study.runs);
    for run in once {
        let repeats = if run.agent == "A" { 5 } else { 1 };
        study.runs.extend((1..=repeats).map(|repeat| Run {
            task: format!("{} run {repeat}", run.task),
            ..run.clone()
        }));
    }
    let report = ask(study.clone());
    let found = &report.comparisons[0];
    assert_eq!((found.tasks, found.runs), (20, 80));
    assert_eq!(found.runs_left_out, [160, 0]);
    let text = report.to_string();
    let note = "repeated or related runs were left out: 160 of A in A vs B (X, Y).";
    let sentences = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(sentences.ends_with(note), "{text}");

    // B has a second run of one task, but only in one of the harnesses.
    let first = |r: &&Run| r.agent == "B" && r.harness == "X";
    let mut second = study.runs.iter().find(first).unwrap().clone();
    second.task = second.task.replace("run 1", "run 2");
    study.runs.push(second);
    // A task that B never ran is not among those that are compared.
    study.runs.retain(|r| r.agent == "A" || r.group != "t7");
    let report = ask(study);
    let found = &report.comparisons[0];
    assert_eq!((found.tasks, found.runs), (19, 76));
    assert_eq!(found.runs_left_out, [152, 1]);
    let read: Report = serde_json::from_str(&serde_json::to_string(&report).unwrap()).unwrap();
    assert_eq!(read.comparisons[0].runs_left_out, [152, 1]);
}

#[test]
fn repeated_runs_without_a_counterpart_are_counted_with_their_version() {
    let mut study = study(40, &two_by_two([READS, EDITS], [READS, EDITS]), 3);
    let once = std::mem::take(&mut study.runs);
    for run in once {
        let is_first_half = run.group[1..].parse::<usize>().unwrap() < 20;
        let version = if is_first_half { "1.0" } else { "1.1" };
        let repeats = if run.agent == "A" { 3 } else { 1 };
        study.runs.extend((1..=repeats).map(|repeat| Run {
            task: format!("{} run {repeat}", run.task),
            harness_version: (run.harness == "X").then(|| version.into()),
            ..run.clone()
        }));
    }
    let report = ask(study);
    let found = report.comparisons.iter().map(|c| {
        let places = c.harnesses.join(" and ");
        (places, c.tasks, c.runs_left_out)
    });
    let expected = [
        ("X 1.0 and Y".to_string(), 20, [80, 0]),
        ("X 1.1 and Y".to_string(), 20, [80, 0]),
    ];
    assert_eq!(found.collect::<Vec<_>>()[..2], expected);
}

#[test]
fn related_tasks_count_once() {
    let mut families = study(200, &two_by_two([READS, EDITS], [READS, EDITS]), 3);
    for (i, run) in families.runs.iter_mut().enumerate() {
        run.group = format!("family {}", i / 4 % 8);
    }
    let report = ask(families);
    assert_eq!(report.comparisons[0].tasks, 8);
    assert_eq!(report.comparisons[0].verdict, Verdict::TooFewTasks);
}

#[test]
fn what_agents_do_in_one_group_of_tasks_only_is_no_reason_to_worry() {
    let groups = [46, 15, 9, 7, 6, 4, 4, 4, 2, 2, 1, 1];
    let verdicts = |cells: &[Cell], named: bool| {
        let studies = (1..=STUDIES).map(|seed| {
            let mut study = study_in_groups(&groups, cells, 0.3, seed);
            if !named {
                study
                    .runs
                    .iter_mut()
                    .for_each(|r| r.group.clone_from(&r.task));
            }
            ask(study).comparisons[0].verdict
        });
        count(&studies.collect::<Vec<_>>(), Verdict::DependsOnHarness)
    };
    let alike = two_by_two([NONE, NONE], [NONE, NONE]);
    assert_eq!(verdicts(&alike, true), 0);
    // This is what happens if nobody says that the tasks are related.
    assert!(verdicts(&alike, false) >= 3);
    let reversed = two_by_two([READS, EDITS], [EDITS, READS]);
    assert_eq!(verdicts(&reversed, true), 8);
}

#[test]
fn tasks_that_one_of_them_did_not_run_are_left_out() {
    let mut some = study(50, &two_by_two([READS, EDITS], [READS, EDITS]), 3);
    some.runs
        .retain(|r| !(r.agent == "B" && r.harness == "Y" && r.task.ends_with('7')));
    some.runs[0].completed = false;
    some.runs[5].features.fill(None);
    let report = ask(some);
    assert_eq!(report.comparisons[0].tasks, 50 - 5 - 2);
    assert_eq!(report.without_actions, 1);
}

#[test]
fn agents_that_never_met_cannot_be_compared() {
    let of = |cells: &[Cell]| ask(study(20, cells, 1)).comparisons[0].verdict;
    let (a, b) = (cell("A", "X", READS), cell("B", "Y", EDITS));
    assert_eq!(of(&[a.clone(), b.clone()]), Verdict::Confounded);
    assert_eq!(
        of(&[a.clone(), b, cell("B", "X", NONE)]),
        Verdict::OneHarness
    );

    let mut absent = study(20, &[a], 1);
    absent.agents.push("B".into());
    let report = ask(absent);
    assert_eq!(report.comparisons[0].verdict, Verdict::NoRuns);
    assert_eq!(report.answer(), Answer::CannotTell);
}

fn with_versions(mut study: Study, version: impl Fn(&str, &str, usize) -> Option<String>) -> Study {
    for (i, run) in study.runs.iter_mut().enumerate() {
        run.harness_version = version(&run.agent, &run.harness, i);
    }
    study
}

#[test]
fn versions_that_differ_between_agents_are_never_called_fine() {
    let same = two_by_two([READS, EDITS], [READS, EDITS]);
    let verdict = |study| ask(study).comparisons[0].verdict;
    let by_agent = |agent: &str, _: &str, _| Some(if agent == "A" { "1.0" } else { "2.0" }.into());
    assert_eq!(
        verdict(with_versions(study(300, &same, 1), by_agent)),
        Verdict::VersionsDiffer
    );
    assert_eq!(
        verdict(with_versions(study(20, &same[..2], 1), by_agent)),
        Verdict::ConfoundedByVersion
    );
    // In one harness both used the same version, so the version cannot explain what holds there.
    let only_in_y = |agent: &str, harness: &str, i| match harness {
        "Y" => by_agent(agent, harness, i),
        _ => Some("1.0".into()),
    };
    assert_eq!(
        verdict(with_versions(study(300, &same, 1), only_in_y)),
        Verdict::Holds
    );
    // An unknown version is said, but it is not known to differ.
    let report = ask(with_versions(study(20, &same[..2], 1), |agent, _, _| {
        (agent == "A").then(|| "1.0".into())
    }));
    assert_eq!(report.comparisons[0].verdict, Verdict::OneHarness);
    let text: Vec<String> = report
        .to_string()
        .split_whitespace()
        .map(String::from)
        .collect();
    assert!(text.join(" ").contains("A 1.0, B not recorded"));
}

/// Says for a trial in which version it ran: from the agent, the harness and the task.
fn in_versions(
    tasks: usize,
    version: impl Fn(&str, &str, usize) -> Option<&'static str>,
) -> Report {
    let mut study = study(tasks, &two_by_two([READS, EDITS], [READS, EDITS]), 1);
    for run in &mut study.runs {
        let task = run.task[1..].parse().unwrap();
        run.harness_version = version(&run.agent, &run.harness, task).map(String::from);
    }
    ask(study)
}

#[test]
fn a_few_odd_versions_do_not_hide_that_the_others_differ() {
    let by_agent = |agent: &str| Some(if agent == "A" { "1.0" } else { "2.0" });
    let verdict = |report: Report| report.comparisons[0].verdict;
    let stray = in_versions(300, |agent, harness, task| match (harness, task) {
        ("X", 0) => Some("2.0"),
        _ => by_agent(agent),
    });
    assert_eq!(
        stray.comparisons[0].versions_apart,
        [Some(299.0 / 300.0), Some(1.0)]
    );
    assert_eq!(verdict(stray), Verdict::VersionsDiffer);
    let missing = in_versions(300, |agent, harness, task| match (harness, task) {
        ("X", 0) => None,
        _ => by_agent(agent),
    });
    assert_eq!(missing.comparisons[0].versions_apart, [Some(1.0); 2]);
    assert_eq!(verdict(missing), Verdict::VersionsDiffer);
    let several = in_versions(300, |agent, _, task| match task < 3 {
        true => Some("2.0"),
        false => by_agent(agent),
    });
    assert_eq!(verdict(several), Verdict::VersionsDiffer);
    // Even if only one task says anything about the versions.
    let one_known = in_versions(300, |agent, _, task| by_agent(agent).filter(|_| task == 7));
    assert_eq!(verdict(one_known), Verdict::VersionsDiffer);
}

#[test]
fn versions_that_are_not_recorded_do_not_clear_versions_that_differ() {
    // A ran in one version of X and B in another. In Y, nobody says it, or only A, or A once.
    for known_in_y in [0, 300, 1] {
        let found = in_versions(300, |agent, harness, task| {
            let version = if agent == "A" { "1.0" } else { "2.0" };
            let is_known = harness == "X" || agent == "A" && task < known_in_y;
            is_known.then_some(version)
        });
        assert_eq!(found.comparisons[0].versions_apart, [Some(1.0), None]);
        assert_eq!(found.comparisons[0].verdict, Verdict::VersionsDiffer);
    }
    // Without any version, there is no reason to doubt.
    let unknown = in_versions(300, |_, _, _| None);
    assert_eq!(unknown.comparisons[0].versions_apart, [None, None]);
    assert_eq!(unknown.comparisons[0].verdict, Verdict::Holds);
}

#[test]
fn a_group_of_related_tasks_counts_once_for_the_versions_too() {
    let mut study = study(20, &two_by_two([READS, EDITS], [READS, EDITS]), 1);
    for run in &mut study.runs {
        // The first 9 tasks belong to one group, and the others to 11 more.
        let task = run.task[1..].parse::<usize>().unwrap().max(8);
        run.group = task.to_string();
        let is_apart = task == 8 && run.agent == "B";
        run.harness_version = Some(if is_apart { "2.0" } else { "1.0" }.into());
    }
    let found = &ask(study).comparisons[0];
    assert_eq!(found.tasks, 12);
    for apart in &found.versions_apart {
        assert!((apart.unwrap() - 1.0 / 12.0).abs() < 1e-12, "{apart:?}");
    }
}

/// X was updated before the last tasks of 120, and that turned the difference around.
fn turned_by_an_update(late: usize, [a, b]: [Habits; 2], seed: u64) -> Study {
    let (before, after) = (two_by_two([a, b], [a, b]), two_by_two([b, a], [a, b]));
    study_with_update(120, late, &before, &after, seed)
}

fn rows(report: &Report) -> Vec<(String, usize, Answer)> {
    let row = |c: &halbrand_check::Comparison| {
        let places = c.harnesses.join(" and ");
        (places, c.tasks, c.verdict.answer())
    };
    report.comparisons.iter().map(row).collect()
}

#[test]
fn a_version_that_turns_the_difference_around_is_not_lost_among_the_others() {
    let clear = [ONLY_READS, ONLY_EDITS];
    let row = |places: &str, tasks, answer| (places.to_string(), tasks, answer);
    for late in [20, 30, 50] {
        let report = ask(turned_by_an_update(late, clear, 1));
        let expected = [
            row("X 1 and Y", 120 - late, Answer::No),
            row("X 2 and Y", late, Answer::Yes),
            row("X and Y", 120, Answer::Yes),
        ];
        let found = rows(&report);
        assert_eq!(found[..2], expected[..2]);
        // All tasks together only have a row if they show it too.
        assert!(found == expected || found.len() == 2, "{found:?}");
        assert_eq!(report.tests, 12);
        assert_eq!(report.answer(), Answer::Yes);
        assert_eq!(report.not_compared, []);
    }
    // With so few tasks, the version is only worth a row if it changes something.
    for late in [10, 12] {
        let report = ask(turned_by_an_update(late, clear, 1));
        let expected = [
            row("X and Y", 120, Answer::No),
            row("X 2 and Y", late, Answer::Yes),
        ];
        assert_eq!(rows(&report), expected);
        assert_eq!(report.tests, 8);
    }
    for late in [1, 9] {
        let report = ask(turned_by_an_update(late, clear, 1));
        assert_eq!(rows(&report), [row("X and Y", 120, Answer::No)]);
    }
    // If the agents are harder to tell apart, it takes more tasks for a yes, but it is never a no.
    for (late, seed) in [20, 30, 40].into_iter().flat_map(|l| [(l, 1), (l, 2)]) {
        let report = ask(turned_by_an_update(late, [READS, EDITS], seed));
        assert_ne!(report.answer(), Answer::No, "{late} {seed}");
    }
}

/// X hides what sets the agents apart in the last `late` tasks. `version` names the version of X for
/// an agent and a task.
fn lost_in_the_end(
    tasks: usize,
    late: usize,
    version: impl Fn(&str, usize) -> Option<String>,
) -> Report {
    let habits = [ONLY_READS, ONLY_EDITS];
    let (before, after) = (two_by_two(habits, habits), two_by_two([NONE, NONE], habits));
    let mut study = study_with_update(tasks, late, &before, &after, 1);
    for run in &mut study.runs {
        run.harness_version = match run.harness.as_str() {
            "X" => version(&run.agent, run.task[1..].parse().unwrap()),
            _ => Some("7".into()),
        };
    }
    ask(study)
}

#[test]
fn many_small_versions_never_hide_that_a_difference_is_lost() {
    // Together, both harnesses seem to agree. So does this study if nobody names the versions.
    let unnamed = lost_in_the_end(120, 56, |_, _| None);
    assert_eq!(rows(&unnamed), [("X and Y".into(), 120, Answer::No)]);

    // 15 versions with 8 tasks each. B may also be three versions ahead of A.
    for ahead in [0, 3] {
        let version = |agent: &str, task| {
            let ahead = if agent == "B" { ahead } else { 0 };
            Some(format!("1.{}", task / 8 + ahead))
        };
        let report = lost_in_the_end(120, 56, version);
        assert_eq!(rows(&report), [("X and Y".into(), 120, Answer::CannotTell)]);
        assert_eq!(report.comparisons[0].verdict, Verdict::MixedVersions);
        assert_eq!(report.answer(), Answer::CannotTell);
        // Even if nothing is lost, nobody can say so.
        let same = lost_in_the_end(120, 0, version);
        assert_eq!(same.comparisons[0].verdict, Verdict::MixedVersions);
    }

    // The first version is large enough, and the others together only seem to be.
    let version = |_: &str, task: usize| Some(format!("1.{}", (task / 8).max(8)));
    let report = lost_in_the_end(120, 24, version);
    let expected = [
        ("X 1.8 and Y".into(), 72, Answer::No),
        ("X (other versions) and Y".into(), 48, Answer::CannotTell),
    ];
    assert_eq!(rows(&report), expected);
    assert_eq!(report.comparisons[1].verdict, Verdict::MixedVersions);
}

#[test]
fn a_few_small_versions_are_no_reason_to_doubt() {
    // 12 of 120 tasks are spread over six versions, and the 13th is one too many.
    let verdict = |small: usize| {
        let version = |_: &str, task: usize| match task < small {
            true => Some(format!("0.{}", task / 2)),
            false => Some("1".into()),
        };
        rows(&lost_in_the_end(120, 0, version))
    };
    assert_eq!(verdict(12), [("X and Y".into(), 120, Answer::No)]);
    let expected = [
        ("X 1 and Y".into(), 107, Answer::No),
        ("X (other versions) and Y".into(), 13, Answer::CannotTell),
    ];
    assert_eq!(verdict(13), expected);
}

#[test]
fn versions_that_two_agents_do_not_share_are_looked_at_one_by_one_too() {
    // X was updated before the last 56 tasks, but the agents never ran in the same version of it.
    let update = |agent: &str, task| {
        let major = if agent == "A" { "1" } else { "2" };
        let minor = usize::from(task >= 64);
        Some(format!("{major}.{minor}"))
    };
    let report = lost_in_the_end(120, 56, update);
    let expected = [
        ("X 1.0 vs 2.0 and Y".to_string(), 64, Answer::No),
        ("X 1.1 vs 2.1 and Y".into(), 56, Answer::Yes),
    ];
    assert_eq!(rows(&report)[..2], expected);
    // The same if B does not say its version.
    let report = lost_in_the_end(120, 56, |agent, task| {
        update(agent, task).filter(|_| agent == "A")
    });
    let expected = [
        ("X 1.0 vs not recorded and Y".to_string(), 64, Answer::No),
        ("X 1.1 vs not recorded and Y".into(), 56, Answer::Yes),
    ];
    assert_eq!(rows(&report)[..2], expected);
}

#[test]
fn runs_without_a_version_count_as_the_only_one_that_is_known() {
    // The agents differ in the same way everywhere. Some runs do not say that they ran in 1.0.
    let missing = |agents: &'static [&'static str], tasks: usize| {
        lost_in_the_end(100, 0, move |agent, task| {
            let is_missing = agents.contains(&agent) && task < tasks;
            (!is_missing).then(|| "1.0".into())
        })
    };
    for (agents, tasks) in [
        (&["B"][..], 15),
        (&["A"], 20),
        (&["B"], 25),
        (&["A", "B"], 25),
    ] {
        let report = missing(agents, tasks);
        assert_eq!(rows(&report), [("X and Y".into(), 100, Answer::No)]);
        assert_eq!(report.comparisons[0].versions_apart[0], Some(0.0));
        assert_eq!(report.not_compared, []);
        let text = report.to_string();
        let words: Vec<&str> = text.split_whitespace().collect();
        assert!(words.join(" ").contains(
            "Some runs in X do not say their version, and count like the others: 1.0. \
             - Record the version of every run."
        ));
    }
}

#[test]
fn runs_without_a_version_are_looked_at_on_their_own_for_a_yes() {
    // Perhaps the harness only says its version since the update that turned the difference around.
    for (late, unknown) in [(30, "1"), (90, "2"), (60, "1")] {
        let mut study = turned_by_an_update(late, [ONLY_READS, ONLY_EDITS], 1);
        for run in &mut study.runs {
            run.harness_version = run.harness_version.take().filter(|v| v != unknown);
        }
        let report = ask(study);
        assert_eq!(report.answer(), Answer::Yes, "{late}");
        let places = if unknown == "1" {
            "X 2 and Y"
        } else {
            "X (version not recorded) and Y"
        };
        assert!(
            rows(&report).contains(&(places.into(), late, Answer::Yes)),
            "{late}"
        );
    }
}

#[test]
fn runs_without_a_version_are_a_part_of_their_own_if_several_are_known() {
    let version = |_: &str, task: usize| match task {
        0..40 => None,
        40..80 => Some("1".into()),
        _ => Some("2".into()),
    };
    let expected = [
        ("X 1 and Y".to_string(), 40, Answer::No),
        ("X 2 and Y".into(), 40, Answer::No),
        ("X (version not recorded) and Y".into(), 40, Answer::No),
    ];
    assert_eq!(rows(&lost_in_the_end(120, 0, version)), expected);
}

#[test]
fn a_new_version_that_changes_nothing_does_not_hide_a_clear_answer() {
    let update = |tasks, upgraded_at| {
        in_versions(tasks, |_, harness, task| {
            Some(match (harness, task < upgraded_at) {
                ("Y", _) => "7",
                (_, true) => "1.0",
                (_, false) => "1.1",
            })
        })
    };
    let row = |places: &str, tasks| (places.to_string(), tasks, Answer::No);
    assert_eq!(rows(&update(300, 1)), [row("X and Y", 300)]);
    let small = update(300, 30);
    assert_eq!(rows(&small), [row("X and Y", 300)]);
    // The answers allow for what was asked about the small version too.
    assert_eq!(small.tests, 2 * small.comparisons[0].steps.len());
    let halves = update(600, 300);
    let expected = [row("X 1.0 and Y", 300), row("X 1.1 and Y", 300)];
    assert_eq!(rows(&halves), expected);
    let text = halves.to_string();
    let words: Vec<&str> = text.split_whitespace().collect();
    assert!(
        words.join(" ").contains(
            "The runs in X are not all from one version: 1.0 and 1.1. - Versions with more than a \
             tenth of the tasks are looked at one by one."
        ),
        "{text}"
    );
}

/// The first 60 tasks ran in versions 1 and 2 of X, and the next `later` only in version 3, where
/// the agents have swapped their habits.
fn three_versions(later: usize, harnesses: &[&str]) -> Study {
    let habits = [ONLY_READS, ONLY_EDITS];
    let [cells, again] = [("X", "Y"), ("X again", "Y again")].map(|(x, y)| {
        let cells = two_by_two(habits, habits).into_iter();
        let rename = move |c: Cell| Cell {
            harness: if c.harness == "X" { x } else { y },
            ..c
        };
        cells.map(rename).collect::<Vec<_>>()
    });
    let mut study = study(60 + later, &[cells, again].concat(), 1);
    study.runs.retain(|run| match run.harness.as_str() {
        "X again" => run.task[1..].parse::<usize>().unwrap() < 60,
        harness => harnesses.contains(&harness),
    });
    for run in study.runs.iter_mut().filter(|run| run.harness != "Y") {
        let is_later = run.task[1..].parse::<usize>().unwrap() >= 60;
        if is_later {
            run.agent = if run.agent == "A" { "B" } else { "A" }.into();
        }
        let version = match run.harness.as_str() {
            "X again" => "2",
            _ if is_later => "3",
            _ => "1",
        };
        run.harness = "X".into();
        run.harness_version = Some(version.into());
    }
    study
}

#[test]
fn a_version_that_has_other_tasks_than_the_rest_is_compared_as_well() {
    let row = |places: &str, tasks, answer| (places.to_string(), tasks, answer);
    let report = ask(three_versions(60, &["X", "Y"]));
    let expected = [
        row("X 1 and X 2", 60, Answer::No),
        row("X 1 and Y", 60, Answer::No),
        row("X 2 and Y", 60, Answer::No),
        row("X 3 and Y", 60, Answer::Yes),
        row("X and Y", 120, Answer::Yes),
    ];
    assert_eq!(rows(&report), expected);
    // If there is nothing to compare it with, that is no reason for a no.
    let report = ask(three_versions(60, &["X"]));
    let expected = [
        row("X 1 and X 2", 60, Answer::No),
        row("X 3", 0, Answer::CannotTell),
    ];
    assert_eq!(rows(&report), expected);
    assert_eq!(report.comparisons[1].verdict, Verdict::OneHarness);
    assert_eq!(report.answer(), Answer::CannotTell);
}

#[test]
fn runs_that_are_not_compared_are_listed() {
    let listed = |later, harnesses: &[&str]| ask(three_versions(later, harnesses)).not_compared;
    let expected = |harnesses: &[&str], runs: &[(&str, usize)]| NotCompared {
        agents: ["A", "B"].map(String::from),
        harnesses: harnesses.iter().map(|x| x.to_string()).collect(),
        runs: runs
            .iter()
            .map(|(x, runs)| (x.to_string(), *runs))
            .collect(),
    };
    // Both agents ran each of the later tasks once in version 3 of X and once in Y.
    let runs = [("X 3", 12), ("Y (version not recorded)", 12)];
    assert_eq!(listed(6, &["X", "Y"]), [expected(&["X", "Y"], &runs)]);
    assert_eq!(listed(6, &["X"]), [expected(&["X"], &runs[..1])]);
    // From a tenth on they have a row of their own.
    assert_eq!(listed(7, &["X", "Y"]), []);
    assert_eq!(listed(7, &["X"]), []);

    // A run without actions has only a score to compare, which is left out as well.
    let mut study = three_versions(6, &["X", "Y"]);
    for run in &mut study.runs {
        run.score = Some(1.0);
        if (run.agent.as_str(), run.task.as_str()) == ("A", "t60") {
            run.features.fill(None);
        }
    }
    let report = ask(study);
    assert_eq!(report.not_compared, [expected(&["X", "Y"], &runs)]);
}

#[test]
fn versions_in_one_harness_are_compared_even_without_a_common_task() {
    let mut apart = with_versions(
        study(20, &two_by_two([READS, EDITS], [READS, EDITS])[..2], 1),
        |agent, _, _| Some(if agent == "A" { "1.0" } else { "2.0" }.into()),
    );
    for run in apart.runs.iter_mut().filter(|run| run.agent == "B") {
        run.task.push_str(" of B");
    }
    let report = ask(apart);
    assert_eq!(report.comparisons[0].versions_apart, [Some(1.0)]);
    assert_eq!(report.comparisons[0].verdict, Verdict::ConfoundedByVersion);
}

/// The first `again` of 40 tasks ran in both versions of one harness, the others only in the first.
#[test]
fn versions_are_compared_with_each_other_if_most_tasks_ran_in_both() {
    let harnesses = |again: usize| {
        let mut both = study(40, &two_by_two([READS, EDITS], [READS, EDITS]), 1);
        both.runs
            .retain(|run| run.harness == "X" || run.task[1..].parse::<usize>().unwrap() < again);
        for run in &mut both.runs {
            run.harness_version = Some(if run.harness == "X" { "1.0" } else { "2.0" }.into());
            run.harness = "H".into();
        }
        let report = ask(both);
        let effects = report
            .harness_effects
            .iter()
            .map(|e| e.harnesses.join(" and "));
        (
            report.comparisons[0].harnesses.clone(),
            effects.collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        harnesses(20),
        (
            vec!["H 1.0".to_string(), "H 2.0".into()],
            vec!["H 1.0 and H 2.0".to_string(); 2],
        )
    );
    assert_eq!(harnesses(19), (vec!["H".to_string()], vec![]));
}

#[test]
fn runs_in_no_row_beside_two_versions_are_counted_once() {
    let mut both = study(40, &two_by_two([READS, EDITS], [READS, EDITS]), 1);
    both.runs
        .retain(|run| run.harness == "X" || run.task[1..].parse::<usize>().unwrap() < 37);
    for run in &mut both.runs {
        let is_last = run.task[1..].parse::<usize>().unwrap() >= 37;
        let version = match &*run.harness {
            _ if is_last => "3",
            "X" => "1",
            _ => "2",
        };
        run.harness_version = Some(version.into());
        run.harness = "H".into();
    }
    let report = ask(both);
    assert_eq!(report.comparisons[0].harnesses, ["H 1", "H 2"]);
    let left: Vec<_> = report.not_compared.iter().map(|left| &left.runs).collect();
    assert_eq!(left, [&BTreeMap::from([("H 3".to_string(), 6)])]);
}

#[test]
fn versions_that_one_agent_hardly_used_for_the_same_tasks_are_not_compared() {
    // B ran each task in both versions. A did so with five tasks, and ran the others in any one.
    let mut both = scored(100, ALIKE, 1);
    both.runs.retain(|run| {
        let task: usize = run.task[1..].parse().unwrap();
        run.agent == "B" || task < 5 || (run.harness == "X") == task.is_multiple_of(2)
    });
    let report = ask(as_versions(both));
    assert_eq!(report.too_few_scores, []);
    assert!(!report.scores.iter().any(|s| s.harnesses == ["H 1", "H 2"]));
}

#[test]
fn two_versions_that_both_agents_used_are_compared_like_two_harnesses() {
    let cells = two_by_two([READS, EDITS], [EDITS, READS]);
    let mut upgrade = with_versions(study(60, &cells, 1), |_, harness, _| {
        Some(if harness == "X" { "1.0" } else { "2.0" }.into())
    });
    for run in &mut upgrade.runs {
        run.harness = "H".into();
    }
    // A version that only one agent used cannot be compared, so it does not count.
    let mut one_shared = upgrade.clone();
    for run in &mut one_shared.runs {
        if run.agent == "B" {
            run.harness_version = Some("1.0".into());
        }
    }
    let report = ask(upgrade);
    assert_eq!(report.comparisons[0].harnesses, ["H 1.0", "H 2.0"]);
    assert_eq!(report.comparisons[0].verdict, Verdict::DependsOnHarness);
    assert_eq!(ask(one_shared).comparisons[0].harnesses, ["H"]);
}

/// Scores of 0 or 1 with a chance of success for each agent and harness: AX, BX, AY, BY.
fn with_scores(tasks: usize, chances: [f64; 4], seed: u64) -> Report {
    ask(scored(tasks, chances, seed))
}

fn scored(tasks: usize, chances: [f64; 4], seed: u64) -> Study {
    let mut study = study(tasks, &two_by_two([NONE, NONE], [NONE, NONE]), seed);
    let mut dice = Dice::new(seed + 1000);
    // Only the scores matter here, and comparing actions would take most of the time.
    study.measures.truncate(1);
    for (i, run) in study.runs.iter_mut().enumerate() {
        run.score = Some(f64::from(dice.roll() < chances[i % 4]));
        run.features = vec![Some(vec![0.0])];
        run.lengths.clear();
    }
    study
}

/// Loses a run in `every` of each of these cells, on different tasks in each harness if the numbers
/// of the cells differ. `lose` says what is left of it.
fn losing(mut study: Study, cells: &[usize], every: usize, lose: impl Fn(&mut Run)) -> Study {
    for (i, run) in study.runs.iter_mut().enumerate() {
        if cells.contains(&(i % 4)) && i / 4 % every == 0 {
            lose(run);
        }
    }
    study
}

fn fail(run: &mut Run) {
    run.completed = false;
    run.score = None;
}

const ALIKE: [f64; 4] = [0.8, 0.6, 0.8, 0.6];

fn score_verdict(study: Study) -> ScoreVerdict {
    ask(study).scores[0].verdict
}

#[test]
fn runs_without_a_score_can_take_a_no_about_scores_away() {
    let all = || scored(3000, ALIKE, 1);
    assert_eq!(score_verdict(all()), ScoreVerdict::Holds);
    let no_score = |run: &mut Run| run.score = None;
    let failed = |cells: &[usize]| losing(all(), cells, 10, fail);
    let unscored = |cells: &[usize]| losing(all(), cells, 10, no_score);
    let gone = |cells: &[usize]| {
        let mut study = losing(all(), cells, 10, no_score);
        study.runs.retain(|run| run.score.is_some());
        study
    };
    // Nothing says that both agents or both harnesses lost runs for the same reason.
    for cells in [&[0][..], &[0, 1], &[0, 2]] {
        for lost in [failed(cells), unscored(cells)] {
            let verdict = score_verdict(lost);
            assert_eq!(verdict, ScoreVerdict::MissingScores, "{cells:?}");
        }
    }
    assert_eq!(score_verdict(gone(&[0])), ScoreVerdict::MissingScores);
    // Nobody ran these tasks in X, or only B ran them at all. So they were not meant for A there.
    for cells in [[0, 1], [0, 2]] {
        assert_eq!(score_verdict(gone(&cells)), ScoreVerdict::Holds);
    }
    // Nothing is assumed about a failed run whose score is known.
    let known = losing(all(), &[0], 10, |run| run.completed = false);
    assert_eq!(score_verdict(known), ScoreVerdict::Holds);
    // Nobody has a score on most tasks. So those do not hide what is lost on the others.
    let mut few_scored = failed(&[0]);
    let nobody = few_scored.runs.clone().into_iter().map(|run| Run {
        task: format!("{} again", run.task),
        group: format!("{} again", run.group),
        score: None,
        ..run
    });
    let nobody: Vec<Run> = nobody.collect();
    few_scored.runs.extend(nobody);
    assert_eq!(score_verdict(few_scored), ScoreVerdict::MissingScores);
    // One lost run in 100 for each agent in each harness: the shares add up to 4 points.
    let mut few = all();
    for cell in 0..4 {
        let of_cell = few.runs.iter_mut().skip(cell).step_by(4);
        of_cell.skip(cell).step_by(100).for_each(fail);
    }
    let found = &ask(few.clone()).scores[0];
    assert_eq!(found.verdict, ScoreVerdict::Holds);
    let [low, high] = found.change_with_lost_runs.map(|change| change.value);
    assert!((0.039..0.041).contains(&(high - low)), "{low} {high}");
    // The same is true if no score is near 0.
    for run in &mut few.runs {
        run.score = run.score.map(|score| score + 5.0);
    }
    let shifted = ask(few).scores[0].change_with_lost_runs;
    let shifted = shifted.map(|change| change.value);
    assert!((shifted[0] - low).abs() < 1e-9 && (shifted[1] - high).abs() < 1e-9);
    // They never make a yes, even if they would change the gap by a lot.
    let of_a = |tasks| losing(scored(tasks, [1.0; 4], 1), &[0], 10, fail);
    assert_eq!(score_verdict(of_a(3000)), ScoreVerdict::MissingScores);
    assert_eq!(score_verdict(of_a(20)), ScoreVerdict::Unclear);
}

#[test]
fn a_no_about_scores_allows_for_lost_runs_that_were_good_or_bad() {
    // Only runs with this score are lost, each time a run of one agent in one harness.
    let lost = |chances: [f64; 4], cell: usize, score: f64| {
        let mut study = scored(3000, chances, 1);
        let of_cell = study.runs.iter_mut().skip(cell).step_by(4);
        for run in of_cell.filter(|run| run.score == Some(score)) {
            run.score = None;
        }
        ask(study).scores.remove(0)
    };
    for cell in 0..4 {
        // An agent that solves more in one harness, and one that solves less there.
        for (usual, here, score) in [(0.0, 0.4, 1.0), (1.0, 0.6, 0.0)] {
            let mut chances = [usual; 4];
            chances[cell] = here;
            let found = lost(chances, cell, score);
            assert_eq!(found.change.value, 0.0);
            assert_eq!(found.verdict, ScoreVerdict::MissingScores, "{cell} {score}");
            let [low, high] = found.change_with_lost_runs.map(|change| change.value);
            let far = if low.abs() > high.abs() { low } else { high };
            let raises = (cell == 0 || cell == 3) == (score == 1.0);
            assert!((far.abs() - 0.4).abs() < 0.03, "{far}");
            assert_eq!(far > 0.0, raises, "{far}");
        }
    }
}

#[test]
fn failed_attempts_count_for_a_no_even_if_another_one_ended() {
    // On every so many tasks, the first run of A in X was lost, and the second one has a score.
    let tried_again = |every: usize, lose: fn(&mut Run)| {
        let mut study = scored(3000, ALIKE, 1);
        let of_a = study.runs.iter().step_by(4 * every).cloned();
        let mut lost: Vec<Run> = of_a.collect();
        lost.iter_mut().for_each(lose);
        study.runs.extend(lost);
        score_verdict(study)
    };
    for lose in [fail, |run: &mut Run| run.score = None] {
        assert_eq!(tried_again(10, lose), ScoreVerdict::Holds);
        assert_eq!(tried_again(2, lose), ScoreVerdict::MissingScores);
    }
}

#[test]
fn a_repeat_that_only_one_agent_lacks_in_one_harness_is_missing() {
    // Each run three times. Then only one is left of A in X on every second task.
    let mut study = scored(3000, ALIKE, 1);
    let once = study.runs.clone();
    study.runs.extend(once.iter().chain(&once).cloned());
    assert_eq!(ask(study.clone()).lost_runs, []);
    let lost = |study: &Study, is_lost: fn(&Run) -> bool| {
        let mut study = study.clone();
        let mut i = 0;
        study.runs.retain(|run| {
            i += 1;
            i <= once.len() || run.task.ends_with(['1', '3', '5', '7', '9']) || !is_lost(run)
        });
        let report = ask(study);
        let missing = report.lost_runs.iter().map(|lost| lost.missing).sum();
        (report.scores[0].verdict, missing)
    };
    use ScoreVerdict::{Holds, MissingScores};
    let in_one = lost(&study, |run| run.agent == "A" && run.harness == "X");
    assert_eq!(in_one, (MissingScores, 3000));
    // A harness or an agent that was used less often lacks nothing.
    assert_eq!(lost(&study, |run| run.harness == "X"), (Holds, 0));
    assert_eq!(lost(&study, |run| run.agent == "A"), (Holds, 0));

    // Nor do the others lack anything if one of them failed at first.
    let mut tried_again = scored(40, ALIKE, 1);
    for i in [1, 2] {
        let mut failed = tried_again.runs[i].clone();
        fail(&mut failed);
        tried_again.runs.push(failed);
    }
    assert!(ask(tried_again)
        .lost_runs
        .iter()
        .all(|lost| lost.missing == 0));
}

/// The same runs in two versions of one harness. Each agent ran each task first in one version, and
/// then again in the other.
fn as_versions(mut study: Study) -> Study {
    for run in &mut study.runs {
        run.harness_version = Some(if run.harness == "X" { "1" } else { "2" }.into());
        if run.harness == "Y" {
            run.repeat_of = Some(run.task.clone());
            run.task += " again";
        }
        run.harness = "H".into();
    }
    study
}

#[test]
fn runs_lost_in_one_version_count_like_those_lost_in_one_harness() {
    let found = |study: Study| {
        let mut report = ask(study);
        for scores in &mut report.scores {
            scores.harnesses = Default::default();
        }
        let too_few: Vec<usize> = report.too_few_scores.iter().map(|few| few.tasks).collect();
        let lost = report.lost_runs.iter();
        let lost = lost.map(|lost| [lost.failed, lost.unscored, lost.missing]);
        let lost: Vec<[usize; 3]> = lost.collect();
        (report.answer(), report.scores, too_few, lost)
    };
    let no_score = |run: &mut Run| run.score = None;
    let remove = |run: &mut Run| run.agent.clear();
    // Of 200 tasks, this many keep the run that the others lose. With 5, there are too few.
    for (cell, kept) in (0..4).flat_map(|cell| [180, 60, 5, 0].map(|kept| (cell, kept))) {
        for lose in [fail, no_score, remove] {
            let mut study = scored(200, ALIKE, 1);
            let of_cell = study.runs.iter_mut().skip(cell).step_by(4);
            of_cell.skip(kept).for_each(lose);
            study.runs.retain(|run| !run.agent.is_empty());
            let is_too_few_to_compare = kept == 5 && study.runs.len() < 800;
            if study.runs.len() == 600 {
                // Without any run there, nobody knows that some are missing.
                continue;
            }
            let harnesses = found(study.clone());
            assert_eq!(harnesses.0, Answer::CannotTell);
            let lost: usize = harnesses.3.iter().flatten().sum();
            assert_eq!(lost, 200 - kept);
            let versions = found(as_versions(study));
            match is_too_few_to_compare {
                true => assert_eq!(versions.0, Answer::CannotTell),
                false => assert_eq!(versions, harnesses, "{cell} {kept}"),
            }
        }
    }
}

#[test]
fn nothing_is_missing_if_each_run_was_in_any_version() {
    // Three agents ran each task four times in each harness. X was updated now and then.
    let mut study = scored(200, [0.97; 4], 1);
    let of_c = study.runs.iter().filter(|run| run.agent == "A").cloned();
    let of_c: Vec<Run> = of_c
        .map(|run| Run {
            agent: "C".into(),
            ..run
        })
        .collect();
    study.runs.extend(of_c);
    study.agents.push("C".into());
    let once = std::mem::take(&mut study.runs);
    let mut dice = Dice::new(1);
    for (run, round) in once
        .iter()
        .flat_map(|run| (1..=4).map(move |round| (run, round)))
    {
        let version = if dice.roll() < 0.5 { "1" } else { "2" };
        study.runs.push(Run {
            harness_version: (run.harness == "X").then(|| version.into()),
            task: format!("{} round {round}", run.task),
            repeat_of: Some(run.task.clone()),
            ..run.clone()
        });
    }
    let report = ask(study);
    assert_eq!(report.lost_runs, []);
    let is_between_versions = |s: &&halbrand_check::ScoreComparison| s.harnesses == ["X 1", "X 2"];
    let versions: Vec<_> = report.scores.iter().filter(is_between_versions).collect();
    assert_eq!(versions.len(), 3);
    let mut changes = report
        .scores
        .iter()
        .map(|s| (s.change, s.change_with_lost_runs));
    assert!(changes.all(|(change, with_lost)| with_lost == [change; 2]));
}

#[test]
fn a_no_about_a_version_allows_for_the_runs_that_could_be_in_it() {
    // The second half ran in another version of X. There, A lost every fourth run.
    let verdicts = |version: fn(&str, bool) -> &'static str, lose: fn(&mut Run)| {
        let mut study = scored(6000, ALIKE, 1);
        for (i, run) in study.runs.iter_mut().enumerate() {
            let is_late = i >= 12_000;
            if run.harness == "X" {
                run.harness_version = Some(version(&run.agent, is_late).into());
            }
            if is_late && i % 16 == 0 {
                lose(run);
            }
        }
        let scores = ask(study).scores.into_iter();
        let rows = scores.map(|s| (s.harnesses[0].clone(), s.tasks, s.verdict));
        rows.collect::<Vec<_>>()
    };
    let row = |place: &str, tasks, verdict| (place.to_owned(), tasks, verdict);
    use ScoreVerdict::{Holds, MissingScores};
    let updated = |_: &str, is_late| if is_late { "2" } else { "1" };
    let all = row("X", 5250, MissingScores);
    let expected = [
        row("X 1", 3000, Holds),
        row("X 2", 2250, MissingScores),
        all.clone(),
    ];
    assert_eq!(verdicts(updated, fail), expected);
    // A failed run that does not say its version could belong to the other half as well, but nobody
    // else has a run of its task there.
    let without_version = |run: &mut Run| {
        fail(run);
        run.harness_version = None;
    };
    assert_eq!(verdicts(updated, without_version), expected);
    // B ran in a third version, so no run of A has a counterpart in its own.
    let apart = |agent: &str, is_late| match (is_late, agent) {
        (false, _) => "1",
        (true, "A") => "2",
        _ => "3",
    };
    for lose in [fail, without_version] {
        let expected = [
            row("X 1", 3000, Holds),
            row("X 2 vs 3", 2250, MissingScores),
            all.clone(),
        ];
        assert_eq!(verdicts(apart, lose), expected);
    }
}

#[test]
fn small_versions_together_allow_for_their_lost_runs_too() {
    // The second half of the tasks ran in 20 versions of X, and A lost every fourth run there.
    let mut study = scored(400, ALIKE, 1);
    for (i, run) in study.runs.iter_mut().enumerate() {
        let task = i / 4;
        if run.harness == "X" {
            let version = if task < 200 { 1 } else { task / 10 };
            run.harness_version = Some(version.to_string());
            if task >= 200 && task % 4 == 0 && run.agent == "A" {
                fail(run);
            }
        }
    }
    let scores = ask(study).scores;
    let others = scores
        .iter()
        .find(|s| s.harnesses[0] == "X (other versions)");
    let [low, high] = others.unwrap().change_with_lost_runs.map(|c| c.value);
    assert!((high - low - 0.25).abs() < 1e-9, "{low} {high}");
}

#[test]
fn the_range_of_the_scores_is_that_of_all_versions() {
    let mut study = scored(200, [0.5; 4], 1);
    for (i, run) in study.runs.iter_mut().enumerate() {
        let is_late = i >= 400;
        run.harness_version = Some(if is_late { "2" } else { "1" }.into());
        if is_late {
            run.score = run.score.map(|score| 2.0 * score);
        }
    }
    // Beside the scores of version 1 alone, this would be an odd one.
    study.runs[0].score = Some(8.0);
    let report = ask(study);
    let ranges: Vec<f64> = report.scores.iter().map(|s| s.range).collect();
    assert_eq!(ranges, [2.0; 2]);
    assert_eq!(report.outlying_scores, []);
}

#[test]
fn a_version_in_which_every_run_failed_is_not_forgotten() {
    let mut study = scored(6000, ALIKE, 1);
    for (i, run) in study.runs.iter_mut().enumerate() {
        let version = 1 + i / 8000;
        if run.harness == "X" {
            run.harness_version = Some(version.to_string());
            if version == 3 && run.agent == "A" {
                fail(run);
            }
        }
    }
    let scores = ask(study).scores;
    let rows: Vec<_> = scores
        .iter()
        .map(|s| (&*s.harnesses[0], s.verdict))
        .collect();
    use ScoreVerdict::{Holds, MissingScores};
    assert_eq!(rows, [("X 1", Holds), ("X 2", Holds), ("X", MissingScores)]);
}

#[test]
fn lost_runs_are_counted_by_agent_and_harness() {
    let found = |study: Study| -> Vec<(String, [usize; 4])> {
        let found = ask(study).lost_runs.into_iter();
        let found = found.map(|f| {
            let place = format!("{} in {}", f.agent, f.harness);
            (place, [f.runs, f.failed, f.unscored, f.missing])
        });
        found.collect()
    };
    let row = |place: &str, counts| (place.to_owned(), counts);
    let all = || scored(40, [0.5; 4], 1);
    assert_eq!(found(all()), []);
    let failed = losing(all(), &[1, 2, 3], 10, fail);
    let expected = [
        row("A in Y", [40, 4, 0, 0]),
        row("B in X", [40, 4, 0, 0]),
        row("B in Y", [40, 4, 0, 0]),
    ];
    assert_eq!(found(failed), expected);

    // If A tried a task in X and only failed, B was to run it there as well.
    let mut only_failed = losing(all(), &[0], 10, fail);
    let mut i = 0;
    only_failed.runs.retain(|run| {
        i += 1;
        !(run.agent == "B" && run.harness == "X" && (i - 1) / 4 % 10 == 0)
    });
    let expected = [row("A in X", [40, 4, 0, 0]), row("B in X", [36, 0, 0, 4])];
    assert_eq!(found(only_failed), expected);

    // Each of the four has something else, and those with the most come first.
    let mut mixed = losing(all(), &[0], 20, fail);
    mixed = losing(mixed, &[1], 10, |run| run.score = None);
    mixed.runs.retain(|run| {
        let task: usize = run.task[1..].parse().unwrap();
        // B ran the first ten tasks in no harness, so they were not meant for it.
        !(run.agent == "B" && task < 10 || run.agent == "B" && run.harness == "Y" && task < 25)
    });
    let report = ask(mixed.clone());
    let expected = [
        row("B in Y", [15, 0, 0, 15]),
        row("B in X", [30, 0, 3, 0]),
        row("A in X", [40, 2, 0, 0]),
    ];
    assert_eq!(found(mixed), expected);
    assert_eq!(
        report.warnings(),
        [
            "Failed and incomplete runs are left out, except for known scores: 2 of 40 of A in X. \
             If the agent or the harness made them fail, the answers may be wrong.",
            "Some completed runs have no usable score, although other runs of the same task have \
             one: 3 of 30 of B in X. If that has to do with how good they were, the answers about \
             scores may be wrong.",
            "Some runs are missing: 15 of 30 of B in Y. The agent ran the same tasks more often in \
             another harness or version, and another agent did in this one. If that has to do with \
             how good the runs were, the answers may be wrong.",
        ]
    );
    // Without any score, none is missing. Nor is an agent missing where it was never used.
    let mut unused = all();
    unused.runs.iter_mut().for_each(|run| run.score = None);
    unused
        .runs
        .retain(|run| run.agent == "A" || run.harness == "X");
    assert_eq!(found(unused), []);
}

#[test]
fn a_few_odd_scores_decide_nothing_and_are_pointed_out() {
    // The gap turns around. One run of a third agent has another unit.
    let mut study = scored(100, [0.9, 0.5, 0.5, 0.9], 1);
    let of_a = study.runs.iter().filter(|run| run.agent == "A");
    let of_c = of_a.cloned().map(|run| Run {
        agent: "C".into(),
        ..run
    });
    let of_c: Vec<Run> = of_c.collect();
    study.runs.extend(of_c);
    study.agents.push("C".into());
    study.runs.last_mut().unwrap().score = Some(100.0);
    let with_c = study.clone();
    let report = ask(study.clone());
    let of_two = |report: &Report| {
        let mut scores = report.scores.iter();
        scores.find(|s| s.agents == ["A", "B"]).unwrap().clone()
    };
    study.agents.pop();
    study.runs.retain(|run| run.agent != "C");
    assert_eq!(of_two(&report).verdict, ScoreVerdict::ChangesWithHarness);
    // Only the limit for several tests depends on the third agent.
    let alone = of_two(&ask(study.clone()));
    assert_eq!(of_two(&report), alone);
    let mut other_unit = with_c;
    let of_c = other_unit.runs.iter_mut().filter(|run| run.agent == "C");
    of_c.for_each(|run| run.score = run.score.map(|score| 100.0 * score));
    assert_eq!(of_two(&ask(other_unit)), alone);
    assert_eq!(
        report.warnings(),
        [
            "Some scores lie far outside the others: 100 of C in Y. Make sure that they are right, \
             because a single one can decide an answer."
        ]
    );
    // An odd score of one of the two leaves the answer open, and does not make it a no.
    study.runs[1].score = Some(100.0);
    let report = ask(study);
    assert_eq!(report.scores[0].verdict, ScoreVerdict::Unclear);
    assert_eq!(
        (report.outlying_scores.len(), report.scores[0].range),
        (1, 1.0)
    );
}

#[test]
fn an_odd_score_is_seen_beside_the_scores_that_it_is_compared_with() {
    // The scores of C go up to 100, so that 20 is only odd beside those of A and B.
    let mut study = scored(100, [0.5; 4], 1);
    let c = study.runs.iter().filter(|run| run.agent == "A");
    let c = c.enumerate().map(|(i, run)| Run {
        agent: "C".into(),
        score: Some((i % 101) as f64),
        ..run.clone()
    });
    let c: Vec<Run> = c.collect();
    study.runs.extend(c);
    study.agents.push("C".into());
    for (run, score) in [(21, 20.0), (42, -30.0), (4, 5.0)] {
        study.runs[run].score = Some(score);
    }
    let report = ask(study);
    let odd = report.outlying_scores.iter();
    let odd: Vec<_> = odd.map(|s| (&*s.agent, &*s.harness, s.score)).collect();
    // From the farthest on, and each of them once.
    assert_eq!(odd, [("A", "Y", -30.0), ("B", "X", 20.0)]);
}

#[test]
fn odd_scores_are_listed_by_their_largest_distance() {
    // A is compared with B in X and Y, and then with C in X and Z. The scores of C go up to 3, so that
    // 20 is less odd beside them.
    let mut study = scored(100, [0.5; 4], 1);
    let copy = |run: &Run, agent: &str, harness: &str, score: Option<f64>| Run {
        agent: agent.into(),
        harness: harness.into(),
        score,
        ..run.clone()
    };
    let of_a = study.runs.iter().step_by(4).enumerate();
    let more = of_a.flat_map(|(i, run)| {
        let of_c = Some((i % 4) as f64);
        let in_z = copy(run, "A", "Z", run.score);
        [in_z, copy(run, "C", "X", of_c), copy(run, "C", "Z", of_c)]
    });
    let more: Vec<Run> = more.collect();
    study.runs.extend(more);
    study.agents.push("C".into());
    study.runs[0].score = Some(20.0);
    study.runs[1].score = Some(15.0);
    let odd = ask(study).outlying_scores.into_iter();
    let odd: Vec<_> = odd.map(|odd| (odd.agent, odd.score)).collect();
    assert_eq!(odd, [("A".to_string(), 20.0), ("B".to_string(), 15.0)]);
}

#[test]
fn scores_in_different_units_are_never_a_no() {
    // One half of these runs has scores from 0 to 100, and the others go from 0 to 1.
    let in_percent = |chances: [f64; 4], is_percent: fn(&Run) -> bool| {
        let mut study = scored(400, chances, 1);
        for run in study.runs.iter_mut().filter(|run| is_percent(run)) {
            run.score = run.score.map(|score| 100.0 * score);
        }
        ask(study)
    };
    let turned = [0.9, 0.1, 0.6, 0.6];
    let report = in_percent(turned, |run| run.harness == "Y");
    assert_eq!(report.scores[0].verdict, ScoreVerdict::UnitsDiffer);
    assert_eq!(
        report.warnings(),
        [
            "Some scores are much smaller than those they are compared with: nearly all of A in X \
             and B in X. Make sure that all scores have the same unit, such as 0.7 or 70%, but not \
             both."
        ]
    );
    let of_b = in_percent([0.9, 0.6, 0.1, 0.6], |run| run.agent == "B");
    assert_eq!(of_b.scores[0].verdict, ScoreVerdict::UnitsDiffer);
    // A difference in the smaller unit cannot hide it either.
    let yes = in_percent([0.5, 0.5, 0.9, 0.1], |run| run.harness == "Y");
    assert_eq!(yes.scores[0].verdict, ScoreVerdict::ChangesWithHarness);
    assert_eq!(yes.warnings().len(), 1);
    // An agent that solves nothing or little has the same unit as the others.
    for chance in [0.0, 0.01] {
        let weak = in_percent([chance, 0.5, chance, 0.5], |_| true);
        assert_eq!(weak.warnings(), [""; 0]);
        assert_ne!(weak.scores[0].verdict, ScoreVerdict::UnitsDiffer);
    }
}

#[test]
fn rounding_does_not_change_a_gap() {
    let mut study = scored(40, [1.0; 4], 1);
    let sum: f64 = [0.1; 10].iter().sum();
    study
        .runs
        .iter_mut()
        .step_by(4)
        .for_each(|run| run.score = Some(sum));
    let found = &ask(study).scores[0];
    assert!(found.change.value != 0.0 && found.p > 0.99, "{found:?}");
    assert_eq!(found.verdict, ScoreVerdict::Holds);
}

#[test]
fn the_unit_of_the_scores_changes_no_answer() {
    let cases = [
        // Every run gets full marks, except for one agent in one harness on some of a few tasks.
        (10, [1.0; 4]),
        (10, [0.9, 1.0, 1.0, 1.0]),
        (40, [1.0; 4]),
        (300, [0.9, 0.5, 0.5, 0.9]),
        (3000, [0.8, 0.6, 0.4, 0.2]),
    ];
    let mut verdicts = Vec::new();
    for (tasks, chances) in cases {
        let score = |times: f64, plus: f64| {
            let mut study = scored(tasks, chances, 1);
            for run in &mut study.runs {
                run.score = run.score.map(|score| times * score + plus);
            }
            ask(study).scores.remove(0)
        };
        let usual = score(1.0, 0.0);
        for (times, plus) in [(100.0, 0.0), (0.01, 0.0), (1.0, 50.0), (10.0, -3.0)] {
            let other = score(times, plus);
            assert_eq!(
                other.verdict, usual.verdict,
                "{tasks} tasks, x {times} + {plus}"
            );
            assert!((other.p - usual.p).abs() < 1e-9, "{} {}", other.p, usual.p);
        }
        verdicts.push(usual.verdict);
    }
    use ScoreVerdict::{ChangesWithHarness, Holds, Unclear};
    assert_eq!(
        verdicts,
        [Unclear, Unclear, Holds, ChangesWithHarness, Holds]
    );
}

#[test]
fn the_gap_between_scores_is_checked_on_its_own() {
    let verdict = |tasks, chances| {
        let found = (1..=6).map(|seed| with_scores(tasks, chances, seed).scores[0].verdict);
        found.collect::<Vec<_>>()
    };
    let changes = verdict(300, [0.8, 0.5, 0.5, 0.8]);
    assert_eq!(changes, [ScoreVerdict::ChangesWithHarness; 6]);
    // Harder for both, with the same gap.
    let holds = verdict(3000, [0.8, 0.6, 0.4, 0.2]);
    assert_eq!(holds, [ScoreVerdict::Holds; 6]);
    let few = verdict(20, [0.6, 0.6, 0.6, 0.6]);
    assert!(!few.contains(&ScoreVerdict::Holds), "{few:?}");
}

#[test]
fn a_run_that_failed_still_has_a_score() {
    let mut study = study(30, &two_by_two([NONE, NONE], [NONE, NONE]), 1);
    for run in &mut study.runs {
        run.score = Some(1.0);
        if run.agent == "B" && run.harness == "Y" {
            run.score = Some(0.0);
            run.completed = false;
            run.features.fill(None);
        }
    }
    let report = ask(study);
    assert_eq!(report.comparisons[0].verdict, Verdict::OneHarness);
    let score = &report.scores[0];
    assert_eq!((score.gaps[0].value, score.gaps[1].value), (0.0, 1.0));
    assert_eq!(score.verdict, ScoreVerdict::ChangesWithHarness);
    assert_eq!(report.answer(), Answer::Yes);
}

#[test]
fn scores_need_ten_tasks_as_well() {
    let scores = |tasks| {
        let report = with_scores(tasks, [0.5; 4], 1);
        (report.scores.len(), report.too_few_scores.len())
    };
    assert_eq!((scores(9), scores(10)), ((0, 1), (1, 0)));
}

#[test]
fn scores_that_are_nearly_all_lost_leave_the_answer_open() {
    let without = |is_lost: fn(usize, &Run) -> bool| {
        // Nothing else is unclear.
        let mut study = study(300, &two_by_two([NONE; 2], [NONE; 2]), 1);
        study.measures.truncate(1);
        for (i, run) in study.runs.iter_mut().enumerate() {
            run.features = vec![Some(vec![0.0])];
            run.lengths.clear();
            run.actions = BTreeMap::from([("read".into(), 1)]);
            run.score = (!is_lost(i / 4, run)).then_some(1.0);
        }
        let report = ask(study);
        assert_eq!(report.comparisons[0].verdict, Verdict::NoDifference);
        let too_few = report.too_few_scores.iter();
        let too_few: Vec<_> = too_few
            .map(|few| (few.agents.join("/"), few.harnesses.join("/"), few.tasks))
            .collect();
        (report.answer(), too_few)
    };
    let few = |tasks| vec![("A/B".to_string(), "X/Y".to_string(), tasks)];
    let nine_left = without(|task, run| run.agent == "A" && run.harness == "X" && task >= 9);
    assert_eq!(nine_left, (Answer::CannotTell, few(9)));
    let none_left = without(|_, run| run.agent == "A" && run.harness == "X");
    assert_eq!(none_left, (Answer::CannotTell, few(0)));
    let one_harness = without(|_, run| run.harness == "X");
    assert_eq!(one_harness, (Answer::CannotTell, few(0)));
    // Without any score, nobody asks.
    assert_eq!(without(|_, _| true), (Answer::No, vec![]));
    assert_eq!(without(|_, _| false), (Answer::No, vec![]));
}

/// The report on a study that only has scores. X ran in this version on each task.
fn with_scores_only(tasks: usize, version: impl Fn(usize) -> usize) -> Report {
    let mut study = study(tasks, &two_by_two([NONE, NONE], [NONE, NONE]), 1);
    for run in &mut study.runs {
        run.score = Some(0.5);
        run.features.fill(None);
        if run.harness == "X" {
            let task = run.task[1..].parse().unwrap();
            run.harness_version = Some(version(task).to_string());
        }
    }
    ask(study)
}

#[test]
fn versions_count_for_scores_as_they_do_for_actions() {
    let rows = |report: &Report| -> Vec<(String, usize, ScoreVerdict)> {
        let row =
            |s: &halbrand_check::ScoreComparison| (s.harnesses.join(" and "), s.tasks, s.verdict);
        report.scores.iter().map(row).collect()
    };
    let row = |places: &str, tasks, verdict| (places.to_string(), tasks, verdict);
    // A small version only has a row if it changes something.
    let small = with_scores_only(120, |task| if task < 11 { 2 } else { 1 });
    assert_eq!(rows(&small), [row("X and Y", 120, ScoreVerdict::Holds)]);
    assert_eq!((small.tests, small.not_compared.len()), (2, 0));

    // 60 tasks ran in one version, 54 in another and 6 in a third.
    let three = with_scores_only(120, |task| {
        1 + usize::from(task >= 60) + usize::from(task >= 114)
    });
    let expected = [
        row("X 1 and Y", 60, ScoreVerdict::Holds),
        row("X 2 and Y", 54, ScoreVerdict::Holds),
    ];
    assert_eq!(rows(&three), expected);
    let left = BTreeMap::from([
        ("X 3".to_string(), 12),
        ("Y (version not recorded)".into(), 12),
    ]);
    let listed: Vec<_> = three.not_compared.iter().map(|left| &left.runs).collect();
    assert_eq!(listed, [&left]);

    let many = with_scores_only(120, |task| task / 8);
    assert_eq!(rows(&many), [row("X and Y", 120, ScoreVerdict::Unclear)]);
}

/// Says that every two tasks are related.
fn in_pairs(mut study: Study) -> Study {
    for run in &mut study.runs {
        let task: usize = run.task[1..].parse().unwrap();
        run.group = format!("pair {}", task / 2);
    }
    study
}

#[test]
fn repeated_runs_count_with_their_mean_score() {
    let mut study = in_pairs(study(40, &two_by_two([NONE, NONE], [NONE, NONE]), 1));
    let runs = std::mem::take(&mut study.runs);
    for run in runs {
        let scores = if run.agent == "A" {
            vec![1.0, 0.0, 0.5]
        } else {
            vec![0.25]
        };
        study.runs.extend(scores.into_iter().map(|score| Run {
            score: Some(score),
            ..run.clone()
        }));
    }
    let score = &ask(study).scores[0];
    assert_eq!(score.tasks, 20);
    assert_eq!(score.means.map(|h| h.map(|e| e.value)), [[0.5, 0.25]; 2]);
    assert_eq!(score.gaps.map(|g| g.value), [0.25; 2]);
}

#[test]
fn scores_are_compared_even_if_no_run_shows_what_was_done() {
    let mut study = study(30, &two_by_two([NONE, NONE], [NONE, NONE]), 1);
    for run in &mut study.runs {
        run.score = Some(f64::from(u8::from(run.agent == "A" || run.harness == "X")));
        run.features.fill(None);
    }
    let report = ask(study);
    assert_eq!(report.comparisons[0].verdict, Verdict::NoRuns);
    assert_eq!(report.scores[0].verdict, ScoreVerdict::ChangesWithHarness);
    assert_eq!(report.answer(), Answer::Yes);
}

#[test]
fn ten_tasks_are_enough_for_numbers_and_nine_are_not() {
    let of = |tasks| {
        let mut report = ask(study(tasks, &two_by_two([READS, EDITS], [READS, EDITS]), 1));
        (report.comparisons.remove(0), report.harness_effects.len())
    };
    let (nine, effects) = of(9);
    assert_eq!((nine.verdict, effects), (Verdict::TooFewTasks, 0));
    assert!(nine.steps.is_empty());
    let (ten, effects) = of(10);
    assert_eq!((ten.steps.len(), effects), (4, 2));
    for step in &ten.steps {
        let [x, y] = step.within.map(|w| w.value);
        assert!((step.within_mean.unwrap().value - (x + y) / 2.0).abs() < 1e-12);
        let [to_x, to_y] = step.across.map(|a| a.value);
        let drop = (x + y - to_x - to_y) / 2.0;
        assert!((step.drop.value - drop).abs() < 1e-12);
    }
}

#[test]
fn the_report_says_how_much_the_harness_itself_changes() {
    let told_apart = |shift| {
        let report = ask(study(
            100,
            &two_by_two([READS, EDITS], [plus(READS, shift), EDITS]),
            1,
        ));
        let of = |agent: &str| {
            let effect = report
                .harness_effects
                .iter()
                .find(|e| e.agent == agent)
                .unwrap();
            assert_eq!((effect.tasks, &effect.cutoffs[..]), (100, &CUTOFFS[..]));
            effect.told_apart[3].value
        };
        (of("A"), of("B"), report.to_string())
    };
    let (a, b, text) = told_apart(SHIFT);
    assert!(a > 0.9 && (0.35..0.65).contains(&b), "{a} {b}");
    let text: Vec<&str> = text.split_whitespace().collect();
    assert!(text
        .join(" ")
        .contains("The harness alone: runs of one agent in two harnesses are told"));
    let (a, _, _) = told_apart(NONE);
    assert!((0.35..0.65).contains(&a), "{a}");
}

#[test]
fn input_that_makes_no_sense_is_refused() {
    let good = || study(12, &two_by_two([READS, EDITS], [READS, EDITS]), 1);
    let error = |study| check(study, QUICK).unwrap_err().to_string();
    let mut one = good();
    one.agents.truncate(1);
    assert_eq!(check(one, QUICK), Err(CheckError::OneAgent));
    let mut none = good();
    none.runs.clear();
    assert_eq!(check(none, QUICK), Err(CheckError::NoRuns));
    let mut short = good();
    short.runs[3].features.pop();
    assert_eq!(
        error(short),
        "run 3 (B in Y) cannot be compared: 7 vectors instead of 8"
    );
    let mut hostile = good();
    hostile.runs[3].harness = "Y\u{1b}[2J".into();
    hostile.runs[3].features.pop();
    assert!(error(hostile).starts_with("run 3 (B in Y\\u{1b}[2J) cannot be compared"));
    let mut unmeasured = good();
    unmeasured.runs[3].lengths.pop();
    assert!(error(unmeasured).ends_with("7 lengths instead of 8"));
    let mut narrow = good();
    narrow.runs[3].features[0] = Some(vec![1.0]);
    assert!(error(narrow).ends_with("a vector has another length than before"));
    let mut nan = good();
    nan.runs[2].features[1] = Some(vec![f64::NAN; 7]);
    assert!(error(nan).ends_with("a value is not a number"));
    let mut huge = good();
    huge.runs[2].features[1] = Some(vec![1e200; 7]);
    assert!(error(huge).ends_with("a value is 1e200, which is too large to compare"));
}

#[test]
fn the_report_fits_on_one_screen_and_says_what_to_do() {
    let cells = two_by_two([READS, EDITS], [EDITS, READS]);
    let mut study = study(40, &cells, 2);
    study.tasks_held_back = 20;
    let text = ask(study).to_string();
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines.len() < 30 && lines.iter().all(|l| l.chars().count() <= 100),
        "{text}"
    );
    for part in [
        "YES. What sets these agents apart in one harness does not fully carry over to the other.",
        "Agents  Harness  Tasks          5 steps  10 steps  20 steps  40 steps",
        "A vs B  X, Y        40  within",
        "-> Compare them within one harness at a time, and say which.",
        "20 more tasks are kept for later tests",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
}

#[test]
fn runs_that_are_the_same_are_a_coin_toss() {
    let mut same = in_pairs(study(40, &two_by_two([READS, READS], [EDITS, EDITS]), 1));
    let features = same.runs[0].features.clone();
    for run in &mut same.runs {
        run.features.clone_from(&features);
    }
    let report = ask(same);
    assert_eq!(report.comparisons[0].tasks, 20);
    for step in &report.comparisons[0].steps {
        let rates = step.within.iter().chain(&step.across);
        assert!(rates.map(|r| r.value).all(|r| r == 0.5), "{step:?}");
    }
}

/// The same study must give the same numbers on every machine and in every later version. Change
/// them only together with a reason in the changelog.
#[test]
fn the_numbers_of_a_study_stay_the_same() {
    let report = ask(study(30, &two_by_two([READS, NONE], [NONE, EDITS]), 1));
    let found: Vec<[f64; 6]> = report.comparisons[0]
        .steps
        .iter()
        .map(|s| {
            let [a, b] = s.within.map(|e| e.value);
            let [c, d] = s.across.map(|e| e.value);
            [a, b, c, d, s.drop.value, s.drop.error].map(|v| (v * 1e6).round() / 1e6)
        })
        .collect();
    let expected = [
        [0.666667, 0.788889, 0.65, 0.627778, 0.088889, 0.10076],
        [0.611111, 0.788889, 0.666667, 0.688889, 0.022222, 0.091057],
        [0.722222, 0.783333, 0.716667, 0.75, 0.019444, 0.084647],
        [0.861111, 0.855556, 0.816667, 0.772222, 0.063889, 0.092618],
    ];
    assert_eq!(found, expected);
}

#[test]
fn a_report_can_be_read_back() {
    let report = with_scores(40, [0.9, 0.2, 0.3, 0.8], 1);
    assert!(!report.scores.is_empty() && !report.comparisons[0].steps.is_empty());
    let json = serde_json::to_string(&report).unwrap();
    let read: Report = serde_json::from_str(&json).unwrap();
    assert_eq!(serde_json::to_string(&read).unwrap(), json);
    assert_eq!(read.to_string(), report.to_string());
    assert_eq!(read.answer(), report.answer());
}

/// The report, and how many percent were done each time that somebody heard of it.
fn watched(study: Study, effort: Effort) -> (Report, Vec<u8>) {
    let said = Mutex::new(Vec::new());
    let watch = Watch {
        stop: &AtomicBool::new(false),
        progress: &|percent| said.lock().unwrap().push(percent),
    };
    let report = check_watched(study, effort, watch).unwrap();
    (report, said.into_inner().unwrap())
}

#[test]
fn a_check_can_be_watched_and_stopped() {
    let made_up = || study(40, &two_by_two([READS, EDITS], [EDITS, READS]), 1);
    let (report, said) = watched(made_up(), QUICK);
    assert_eq!(report, ask(made_up()));
    assert!(
        said.len() > 20 && said.is_sorted_by(|a, b| a < b),
        "{said:?}"
    );
    assert_eq!(said.last(), Some(&100));

    // It would take hours, but somebody stops it.
    let endless = Effort {
        divisions: 1_000_000,
        ..QUICK
    };
    let stop = AtomicBool::new(false);
    let watch = Watch {
        stop: &stop,
        progress: &|_| stop.store(true, Ordering::Relaxed),
    };
    assert_eq!(
        check_watched(made_up(), endless, watch),
        Err(CheckError::Stopped)
    );
}

#[test]
fn progress_counts_what_turns_out_not_to_be_needed() {
    // B and C have too few tasks in common, and the difference between A and B is clear.
    let turned = two_by_two([READS, EDITS], [EDITS, READS]);
    let idle = ["X", "Y"].map(|harness| cell("C", harness, NONE));
    let mut study = study(60, &[&turned[..], &idle].concat(), 1);
    let is_common = |run: &Run| (0..9).contains(&run.task[1..].parse().unwrap());
    study.runs.retain(|run| run.agent != "C" || is_common(run));
    let effort = Effort {
        divisions: 6,
        resamples: 400,
        if_clear: 20,
    };
    let (report, said) = watched(study, effort);
    assert_eq!(report.answer(), Answer::Yes);
    // The three effects of the harnesses come last, in any order. Each is 26 of 1296 parts, and the
    // one of C is skipped at once.
    let before_last = said[said.len() - 2];
    assert!(before_last >= 97, "{said:?}");
}

#[test]
fn progress_counts_the_effects_of_the_harnesses_too() {
    // The agents have too few tasks in common, but each ran on enough of them in both harnesses.
    let mut study = study(60, &two_by_two([READS, EDITS], [READS, EDITS]), 1);
    study.runs.retain(|run| {
        let task: usize = run.task[1..].parse().unwrap();
        if run.agent == "A" {
            task < 34
        } else {
            task >= 25
        }
    });
    let effort = Effort {
        divisions: 6,
        resamples: 20,
        if_clear: 20,
    };
    let (report, said) = watched(study, effort);
    assert_eq!(report.comparisons[0].verdict, Verdict::TooFewTasks);
    // The comparison is done at once, and the two effects are 26 parts each.
    let expected: Vec<u8> = (26..=78).map(|done| (100 * done / 78) as u8).collect();
    assert_eq!(said, expected);
}

#[test]
fn the_effect_of_a_harness_takes_as_few_resamples_as_a_clear_answer() {
    let effects = |resamples| {
        let effort = Effort {
            divisions: 6,
            resamples,
            if_clear: 20,
        };
        let cells = two_by_two([READS, EDITS], [READS, NONE]);
        check(study(40, &cells, 1), effort).unwrap().harness_effects
    };
    assert_eq!(effects(60), effects(20));
}

#[test]
fn an_agent_that_ran_only_a_part_of_the_tasks_needs_no_new_ones() {
    let cells = two_by_two([READS, EDITS], [READS, EDITS]);
    let needed = |tasks: usize, by_b: usize, unfinished: usize| {
        let mut study = study(tasks, &cells, 1);
        let number = |run: &Run| run.task[1..].parse::<usize>().unwrap();
        study
            .runs
            .retain(|run| run.agent == "A" || number(run) < by_b);
        for run in &mut study.runs {
            run.completed = number(run) < by_b - unfinished || run.agent == "A";
        }
        let report = ask(study);
        let found = &report.comparisons[0];
        assert_eq!(
            (found.verdict, found.tasks),
            (Verdict::Unclear, by_b - unfinished)
        );
        (found.tasks_needed.unwrap(), report.to_string())
    };
    // How many tasks A ran alone makes no difference.
    let (alone, text) = needed(40, 40, 0);
    assert!(
        text.contains(&format!(
            "-> Collect more tasks. If the harness does not matter, about {alone} should"
        )),
        "{text}"
    );
    let (with_more, text) = needed(400, 40, 0);
    assert_eq!(with_more, alone);
    assert!(
        text.contains("-> The study has enough tasks, but not both agents ran them."),
        "{text}"
    );
    // Those that B tried and did not finish do: it will not finish all of the others either.
    let (half_done, _) = needed(400, 80, 40);
    assert!(half_done.abs_diff(2 * alone) <= 10, "{half_done} {alone}");
}

#[test]
fn if_a_version_needs_more_tasks_the_others_do_too() {
    let cells = two_by_two([READS, EDITS], [READS, EDITS]);
    let report = ask(study_with_update(100, 50, &cells, &cells, 1));
    assert_eq!(report.comparisons.len(), 2);
    for version in &report.comparisons {
        assert_eq!((version.tasks, version.verdict), (50, Verdict::Unclear));
        let widths = version
            .steps
            .iter()
            .map(|step| step.drop.high - step.drop.value);
        // 2.8 errors have to fit into 10 points, and new tasks are spread over both versions.
        let error = widths.fold(0.0, f64::max) / 1.96;
        let needed = 100.0 * (2.8 * error / 0.1).powi(2);
        let rounded = (needed / 10.0).ceil() as usize * 10;
        assert_eq!(version.tasks_needed, Some(rounded));
    }
}

#[test]
fn a_task_that_nobody_completed_is_still_a_task_of_the_study() {
    let mut study = study(40, &two_by_two([READS, EDITS], [READS, EDITS]), 1);
    for run in study.runs.iter_mut().filter(|run| run.task == "t7") {
        run.completed = false;
    }
    let report = ask(study);
    assert_eq!((report.tasks, report.comparisons[0].tasks), (40, 39));
}

#[test]
fn a_clear_answer_takes_fewer_resamples_and_stays_the_same() {
    let asked = |cells: &[Cell], if_clear| {
        let effort = Effort {
            divisions: 6,
            resamples: 60,
            if_clear,
        };
        check(study(100, cells, 1), effort)
            .unwrap()
            .comparisons
            .remove(0)
    };
    let turned = two_by_two([READS, EDITS], [EDITS, READS]);
    let (quick, thorough) = (asked(&turned, 20), asked(&turned, 60));
    assert_eq!(quick.verdict, Verdict::DependsOnHarness);
    assert_eq!(thorough.verdict, quick.verdict);
    for (a, b) in quick.steps.iter().zip(&thorough.steps) {
        assert_eq!(a.drop.value, b.drop.value);
        assert_ne!(a.drop.error, b.drop.error);
    }
    let weaker = two_by_two([READS, EDITS], [READS, NONE]);
    assert_eq!(asked(&weaker, 60).verdict, Verdict::Unclear);
    assert_eq!(asked(&weaker, 20), asked(&weaker, 60));
}

#[test]
fn an_answer_that_is_clear_alone_may_not_be_so_among_many() {
    let turned = two_by_two([READS, EDITS], [EDITS, READS]);
    let idle = ["C", "D", "E", "F"].map(|agent| ["X", "Y"].map(|x| cell(agent, x, NONE)));
    let many = study(60, &[turned, idle.concat()].concat(), 1);
    let mut alone = many.clone();
    alone.agents.truncate(2);
    alone.runs.retain(|run| alone.agents.contains(&run.agent));
    let errors = |study: &Study, if_clear| {
        let effort = Effort {
            divisions: 6,
            resamples: 60,
            if_clear,
        };
        let found = check(study.clone(), effort).unwrap().comparisons.remove(0);
        assert_eq!(found.verdict, Verdict::DependsOnHarness);
        found.steps.iter().map(|s| s.drop.error).collect::<Vec<_>>()
    };
    let after_all = errors(&alone, 60);
    assert_ne!(errors(&alone, 20), after_all);
    assert_eq!(errors(&many, 20), after_all);
}
