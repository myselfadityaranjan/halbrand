//! Which runs are missing, which come first, and which agents can be compared at all.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use halbrand_westfold::{
    analyze_coverage, check_fit, link_agents, CollectionPlan, CoverageStatus, MissingSlot,
    ObservedSlot, RepairRecommendation,
};
use proptest::prelude::*;

fn slot(block: &str, candidate: &str, runner: &str) -> ObservedSlot {
    ObservedSlot {
        block_id: block.into(),
        candidate: candidate.into(),
        runner: runner.into(),
        condition: "default".into(),
        completed: true,
    }
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn analyze(observed: &[ObservedSlot]) -> CollectionPlan {
    let [agents, runners] = [names(&["A", "B"]), names(&["X", "Y"])];
    analyze_coverage(observed, &agents, &runners, &names(&["default"]), 1.0).unwrap()
}

#[test]
fn agents_in_different_runners_cannot_be_compared() {
    let plan = analyze(&[slot("b0", "A", "X"), slot("b0", "B", "Y")]);
    assert_eq!(plan.status, CoverageStatus::ConfoundedNoOverlap);
    assert!(!plan.has_cross_runner_overlap);
    assert_eq!(plan.missing_count, 2);
    assert_eq!(
        plan.warning.as_deref(),
        Some("A and B share no runner, so a difference between them could come from the runner")
    );
    assert_eq!(plan.next_block_missing.len(), 2);
    // A in Y, or B in X, completes one comparison of agents and one of runners.
    assert_eq!(plan.recommendations[0].total_new_contrasts, 2);
}

#[test]
fn the_missing_corner_is_the_run_to_collect() {
    let observed = [("A", "X"), ("A", "Y"), ("B", "X")].map(|(a, r)| slot("b1", a, r));
    let plan = analyze(&observed);
    assert_eq!(plan.status, CoverageStatus::Collect);
    let first = &plan.recommendations[0];
    assert_eq!(
        (&*first.slots[0].candidate, &*first.slots[0].runner),
        ("B", "Y")
    );
    assert_eq!(first.newly_completed_agent_contrasts, 1);
    assert_eq!(first.newly_completed_runner_contrasts, 1);
}

/// The first run to collect lets agents meet in a new runner. Among equals, the runner with the
/// fewest runs comes first.
#[test]
fn what_to_collect_first_has_a_fixed_order() {
    let runs = [
        ("b1", "A", "X"),
        ("b1", "A", "Y"),
        ("b1", "B", "Y"),
        ("b2", "A", "X"),
        ("b2", "B", "X"),
        ("b2", "B", "Y"),
        ("b3", "A", "X"),
        ("b3", "B", "X"),
        ("b3", "B", "Y"),
    ];
    let order = |runs: &[(&str, &str, &str)]| -> Vec<(String, String, bool)> {
        let observed: Vec<ObservedSlot> = runs.iter().map(|(b, a, r)| slot(b, a, r)).collect();
        let found = analyze(&observed).recommendations.into_iter();
        let first = found.map(|r| (r.slots[0].clone(), r.completes_missing_factor_overlap));
        first
            .map(|(s, new)| (s.block_id, s.candidate + &s.runner, new))
            .collect()
    };
    let expected = |rows: &[(&str, &str, bool)]| -> Vec<(String, String, bool)> {
        let rows = rows.iter();
        rows.map(|(b, cell, new)| ((*b).into(), (*cell).into(), *new))
            .collect()
    };
    // X has five runs and Y has four, so Y comes first, although b1 lacks a run in X.
    let all = [
        ("b2", "AY", false),
        ("b3", "AY", false),
        ("b1", "BX", false),
    ];
    assert_eq!(order(&runs), expected(&all));
    // Without b1, agent A was never seen in Y.
    let new = [("b2", "AY", true), ("b3", "AY", true)];
    assert_eq!(order(&runs[3..]), expected(&new));
}

/// No single run completes a comparison in a block that has none, but two runs do.
#[test]
fn a_block_without_runs_needs_two() {
    let failed = ObservedSlot {
        completed: false,
        ..slot("b1", "A", "X")
    };
    let plan = analyze(&[failed]);
    assert_eq!(plan.missing_count, 4);
    let best = &plan.recommendations[0];
    assert_eq!((best.slots.len(), best.total_new_contrasts), (2, 1));
    // `analyze` counts 1 for each run.
    assert_eq!(
        (best.estimated_cost, best.contrasts_per_unit_cost),
        (2.0, 0.5)
    );
    assert!(best.completes_missing_factor_overlap);

    // They come before single runs, even if the agents have met in every runner elsewhere.
    let elsewhere = [("A", "X"), ("A", "Y"), ("B", "X")].map(|(a, r)| slot("b2", a, r));
    let failed = [("A", "Y"), ("B", "Y")].map(|(a, r)| ObservedSlot {
        completed: false,
        ..slot("b1", a, r)
    });
    let met = slot("b3", "B", "Y");
    let plan = analyze(&[&elsewhere[..], &failed, &[met]].concat());
    assert_eq!(plan.recommendations[0].slots.len(), 2);
}

/// Looking at every pair of many missing runs would take too long.
#[test]
fn pairs_are_only_ranked_in_tasks_that_lack_few_runs() {
    let runners: Vec<String> = (0..7).map(|i| format!("R{i}")).collect();
    let failed = ObservedSlot {
        completed: false,
        ..slot("b1", "A", "R0")
    };
    let ranked = |runners: &[String]| {
        let failed = std::slice::from_ref(&failed);
        let found = analyze_coverage(
            failed,
            &names(&["A", "B"]),
            runners,
            &names(&["default"]),
            1.0,
        );
        let found = found.unwrap().recommendations.into_iter();
        found.filter(|r| r.slots.len() == 2).count()
    };
    // Two agents in each of 6 runners, and 15 pairs of runners for each of 2 agents.
    assert_eq!(ranked(&runners[..6]), 6 + 2 * 15);
    assert_eq!(ranked(&runners), 0);
}

/// A study may lack very many runs, but only the first few recommendations are of any use.
#[test]
fn only_the_best_recommendations_are_kept() {
    let mut observed: Vec<_> = (100..250)
        .map(|i| slot(&format!("b{i}"), "A", "X"))
        .collect();
    // The best run to collect is in the last task. It completes two comparisons.
    observed.push(slot("b250", "A", "X"));
    observed.push(slot("b250", "B", "Y"));
    observed.push(slot("b250", "B", "X"));
    observed.push(slot("b100", "A", "Y"));
    let plan = analyze(&observed);
    assert_eq!(plan.missing_count, plan.missing_slots.len());
    assert_eq!(plan.missing_count, 2 + 149 * 3 + 1);
    assert_eq!(plan.recommendations.len(), 100);
    let best: Vec<&str> = plan.recommendations[..3]
        .iter()
        .map(|r| &*r.slots[0].block_id)
        .collect();
    assert_eq!(best, ["b250", "b100", "b101"]);
}

#[test]
fn a_name_that_is_given_twice_and_a_cost_that_is_none_are_refused() {
    let runs = [slot("b", "A", "x")];
    let refused = |agents: &[&str], runners: &[&str], conditions: &[&str], cost: f64| {
        let (agents, runners) = (names(agents), names(runners));
        analyze_coverage(&runs, &agents, &runners, &names(conditions), cost)
            .unwrap_err()
            .to_string()
    };
    let twice = |names: &str| format!("this design cannot be planned: {names} twice");
    let (two, one) = (&["A", "B"][..], &["x"][..]);
    let default = &["default"][..];
    assert_eq!(
        refused(&["A", "A"], one, default, 1.0),
        twice("candidates lists 'A'")
    );
    assert_eq!(
        refused(two, &["x", "x"], default, 1.0),
        twice("runners lists 'x'")
    );
    assert_eq!(
        refused(two, one, &["c", "c"], 1.0),
        twice("conditions lists 'c'")
    );
    for cost in [0.0, -5.0, f64::NAN, f64::INFINITY] {
        let error = refused(two, one, default, cost);
        assert!(error.contains("unit_cost must be a number from"), "{error}");
    }
    let plan = analyze_coverage(&runs, &names(two), &names(one), &names(default), 2.5).unwrap();
    assert_eq!(plan.recommendations[0].estimated_cost, 2.5);
}

#[test]
fn repeated_runs_count_once() {
    let mut observed = vec![
        slot("b1", "A", "X"),
        slot("b1", "B", "X"),
        slot("b1", "A", "Y"),
    ];
    let once = analyze(&observed);
    observed.push(slot("b1", "A", "X"));
    // One failed attempt does not undo a successful one.
    observed.push(ObservedSlot {
        completed: false,
        ..slot("b1", "B", "X")
    });
    assert_eq!(analyze(&observed), once);
}

/// A design that names an agent twice would count its runs twice, and a run that costs nothing
/// would make every recommendation equally good.
#[test]
fn a_design_that_makes_no_sense_is_refused() {
    let observed = [slot("b1", "A", "X")];
    let [ab, x, default] = [names(&["A", "B"]), names(&["X"]), names(&["default"])];
    let refused = |observed: &[ObservedSlot], agents, runners, conditions, cost| {
        let found = analyze_coverage(observed, agents, runners, conditions, cost);
        let error = found.unwrap_err().to_string();
        let start = "this design cannot be planned: ";
        error.strip_prefix(start).expect(&error).to_owned()
    };
    let twice = names(&["A", "B", "A"]);
    assert_eq!(
        refused(&observed, &twice, &x, &default, 1.0),
        "candidates lists 'A' twice"
    );
    let twice = names(&["X", "X"]);
    assert_eq!(
        refused(&observed, &ab, &twice, &default, 1.0),
        "runners lists 'X' twice"
    );
    let empty = names(&["default", ""]);
    assert_eq!(
        refused(&observed, &ab, &x, &empty, 1.0),
        "conditions lists an empty name"
    );
    let task = "a block_id must be one line of at most 256 characters, some of them visible";
    let lists = ["B\n", "\t", " ", "\u{200b}", &"x".repeat(257)].map(|name| names(&["A", name]));
    for agents in &lists {
        let odd = refused(&observed, agents, &x, &default, 1.0);
        let rule = "', which is not one line of at most 256 characters, some of them visible";
        assert!(
            odd.starts_with("candidates lists '") && odd.ends_with(rule),
            "{odd}"
        );
        assert!(
            !odd.contains(|c: char| c.is_control() || c == '\u{200b}'),
            "{odd}"
        );
        let runs = [slot("b1", "A", "X"), slot(&agents[1], "A", "X")];
        assert_eq!(refused(&runs, &ab, &x, &default, 1.0), task);
    }
    assert_eq!(refused(&[slot("", "A", "X")], &ab, &x, &default, 1.0), task);
    assert_eq!(
        refused(&[], &ab, &x, &default, 1.0),
        "no run is given; name at least one task, even if its runs failed"
    );
    let elsewhere = ObservedSlot {
        condition: "late".into(),
        ..slot("b1", "A", "X")
    };
    for (run, what) in [
        (slot("b1", "C", "X"), "by C in X under default"),
        (slot("b1", "A", "Y"), "by A in Y under default"),
        (elsewhere, "by A in X under late"),
    ] {
        assert_eq!(
            refused(&[observed[0].clone(), run], &ab, &x, &default, 1.0),
            format!("the run of b1 {what} is not part of it; list its agent, runner and condition")
        );
    }
    // Hidden characters in a name must not change what a terminal shows.
    let hidden = names(&["A", "B\u{202e}", "B\u{202e}"]);
    assert_eq!(
        refused(&observed, &hidden, &x, &default, 1.0),
        r"candidates lists 'B\u{202e}' twice"
    );
    let error = refused(&[slot("b1", "Z\u{1b}[2J", "X")], &ab, &x, &default, 1.0);
    assert!(
        error.starts_with(r"the run of b1 by Z\u{1b}[2J in X"),
        "{error}"
    );
    let none: &[String] = &[];
    for (agents, runners, conditions) in [
        (&ab[..1], &x[..], &default[..]),
        (&ab, none, &default),
        (&ab, &x, none),
    ] {
        assert_eq!(
            refused(&observed, agents, runners, conditions, 1.0),
            "it needs at least two candidates, one runner and one condition"
        );
    }
    for cost in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e-320, 9e-10, 2e15] {
        assert_eq!(
            refused(&observed, &ab, &x, &default, cost),
            format!("unit_cost must be a number from 1e-9 to 1e15 (got {cost:?})")
        );
    }
}

#[test]
fn a_run_counts_as_completed_under_default_unless_it_says_otherwise() {
    let run = r#"{"block_id": "b1", "candidate": "A", "runner": "X"}"#;
    assert_eq!(
        serde_json::from_str::<ObservedSlot>(run).unwrap(),
        slot("b1", "A", "X")
    );
}

/// The cost of a run changes what a recommendation costs, but not which one comes first.
#[test]
fn costs_are_counted_in_the_unit_that_was_given() {
    let observed = [("A", "X"), ("A", "Y"), ("B", "X")].map(|(a, r)| slot("b1", a, r));
    let [agents, runners] = [names(&["A", "B"]), names(&["X", "Y"])];
    for cost in [1e-9, 0.25, 1.0, 1e15] {
        let plan = analyze_coverage(&observed, &agents, &runners, &names(&["default"]), cost);
        let plan = plan.unwrap();
        let found: Vec<_> = (plan.recommendations.iter())
            .map(|r| (r.slots.len(), r.estimated_cost, r.contrasts_per_unit_cost))
            .collect();
        assert_eq!(found, [(1, cost, 2.0 / cost)]);
    }
}

#[test]
fn nine_agents_in_three_runners_can_be_crossed() {
    let agents: Vec<String> = (1..=9).map(|i| format!("agent-{i}")).collect();
    let runners = names(&["r1", "r2", "r3"]);
    let mut observed = Vec::new();
    for block in ["b1", "b2", "b3"] {
        for agent in &agents {
            observed.extend(runners.iter().map(|runner| slot(block, agent, runner)));
        }
    }
    let plan = analyze_coverage(&observed, &agents, &runners, &names(&["default"]), 1.0).unwrap();
    assert_eq!(plan.status, CoverageStatus::Crossed);
    assert_eq!((plan.complete_blocks, plan.missing_count), (3, 0));
}

// --- What a model could learn wrongly ----------------------------------------------------------

#[test]
fn a_fit_needs_every_agent_and_shared_runners() {
    let agents = names(&["A", "B", "C"]);
    let runs = |cells: &[(&'static str, &'static str, usize)]| -> Vec<(&str, &str)> {
        let runs = cells.iter();
        runs.flat_map(|(agent, runner, n)| vec![(*agent, *runner); *n])
            .collect()
    };
    let judge = |cells| check_fit(&agents, runs(cells));

    let missing = judge(&[("A", "X", 9), ("B", "X", 9)]);
    assert!(missing
        .absent
        .unwrap()
        .starts_with("there is no usable fit trial of C, "));
    assert_eq!(missing.confounded, None);

    let apart = judge(&[("A", "X", 9), ("B", "X", 9), ("C", "Y", 9)]);
    assert_eq!(apart.absent, None);
    let text = "in the usable fit trials, A and B share no runner with C";
    assert_eq!(apart.confounded.as_deref(), Some(text));
    assert_eq!(apart.weak, None);

    // C only meets the others in one run of B.
    let chained = judge(&[("A", "X", 9), ("B", "X", 9), ("B", "Y", 1), ("C", "Y", 9)]);
    assert_eq!(chained.confounded, None);
    assert!(chained
        .weak
        .unwrap()
        .contains("by only 1 usable fit trial under"));

    // An agent on its own is linked to nobody, and that is not a weak link.
    assert_eq!(judge(&[("A", "X", 1)]).weak, None);

    let few = judge(&[("A", "X", 4), ("B", "X", 9), ("C", "X", 9)]);
    assert!(few.weak.unwrap().ends_with("collect at least 5"));

    let enough = judge(&[("A", "X", 5), ("B", "X", 9), ("B", "Y", 5), ("C", "Y", 9)]);
    assert_eq!(
        (enough.absent, enough.confounded, enough.weak),
        (None, None, None)
    );
}

// --- Random designs against a simple reference -------------------------------------------------

const AGENTS: [&str; 4] = ["A", "B", "C", "D"];
const RUNNERS: [&str; 3] = ["X", "Y", "Z"];
const CONDITIONS: [&str; 2] = ["c", "d"];

/// Follows shared runners from agent to agent until nothing new is reached.
fn reachable(runs: &BTreeSet<(&str, &str)>, start: &str) -> BTreeSet<String> {
    let mut reached = BTreeSet::from([start.to_owned()]);
    for _ in 0..AGENTS.len() {
        for (a, x) in runs {
            for (b, y) in runs {
                if x == y && reached.contains(*a) {
                    reached.insert((*b).to_owned());
                }
            }
        }
    }
    reached
}

/// How many pairs of runs in one block differ in exactly the agent, or in exactly the runner.
fn comparisons(block: &BTreeSet<(usize, usize, usize)>) -> (usize, usize) {
    let (mut agents, mut runners) = (0, 0);
    for a in block {
        for b in block {
            agents += usize::from(a.0 < b.0 && a.1 == b.1 && a.2 == b.2);
            runners += usize::from(a.0 == b.0 && a.1 < b.1 && a.2 == b.2);
        }
    }
    (agents, runners)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn coverage_agrees_with_counting_by_hand(
        runs in prop::collection::vec((0..3usize, 0..4usize, 0..3usize, 0..2usize, prop::bool::weighted(0.8)), 1..40),
        (agents, runners, conditions) in (2..5usize, 1..4usize, 1..3usize),
    ) {
        let levels = [&AGENTS[..agents], &RUNNERS[..runners], &CONDITIONS[..conditions]];
        let runs: Vec<_> = runs
            .into_iter()
            .map(|(b, a, r, c, completed)| (b, a % agents, r % runners, c % conditions, completed))
            .collect();
        let observed: Vec<ObservedSlot> = runs.iter().map(|(b, a, r, c, completed)| ObservedSlot {
            block_id: format!("b{b}"),
            candidate: AGENTS[*a].into(),
            runner: RUNNERS[*r].into(),
            condition: CONDITIONS[*c].into(),
            completed: *completed,
        }).collect();
        let plan = analyze_coverage(
            &observed, &names(levels[0]), &names(levels[1]), &names(levels[2]), 1.0,
        ).unwrap();

        let mut blocks: BTreeMap<String, BTreeSet<(usize, usize, usize)>> = BTreeMap::new();
        for (b, a, r, c, completed) in &runs {
            let block = blocks.entry(format!("b{b}")).or_default();
            if *completed {
                block.insert((*a, *r, *c));
            }
        }
        prop_assert_eq!(plan.blocks, blocks.len());
        let complete = blocks.values().filter(|done| done.len() == agents * runners * conditions).count();
        prop_assert_eq!(plan.complete_blocks, complete);

        let mut missing = Vec::new();
        for (block, done) in &blocks {
            for (a, agent) in levels[0].iter().enumerate() {
                for (r, runner) in levels[1].iter().enumerate() {
                    for (c, condition) in levels[2].iter().enumerate() {
                        if !done.contains(&(a, r, c)) {
                            missing.push([&**block, agent, runner, condition].map(str::to_owned));
                        }
                    }
                }
            }
        }
        let found: Vec<[String; 4]> = plan.missing_slots.iter().cloned()
            .map(|s| [s.block_id, s.candidate, s.runner, s.condition]).collect();
        prop_assert_eq!(plan.missing_count, missing.len());
        prop_assert_eq!(found, missing);

        let done: BTreeSet<(&str, &str)> = runs.iter().filter(|run| run.4)
            .map(|(_, a, r, _, _)| (AGENTS[*a], RUNNERS[*r])).collect();
        let present: BTreeSet<String> = done.iter().map(|(a, _)| (*a).to_owned()).collect();
        let linked = present.iter().all(|agent| reachable(&done, agent) == present);
        prop_assert_eq!(plan.has_cross_runner_overlap, linked);

        for r in &plan.recommendations {
            let block = &blocks[&r.slots[0].block_id];
            let mut after = block.clone();
            for s in &r.slots {
                let at = |all: &[&str], name: &str| all.iter().position(|x| *x == name).unwrap();
                after.insert((at(&AGENTS, &s.candidate), at(&RUNNERS, &s.runner), at(&CONDITIONS, &s.condition)));
            }
            let ((a, b), (c, d)) = (comparisons(block), comparisons(&after));
            let gained = (r.newly_completed_agent_contrasts, r.newly_completed_runner_contrasts);
            prop_assert_eq!(gained, (c - a, d - b));
        }
        // New meetings first, then the most comparisons per run, then the rarest runner.
        let runs_in = |slot: &MissingSlot| {
            let cells = blocks.values().flatten();
            cells.filter(|(_, r, _)| RUNNERS[*r] == slot.runner).count()
        };
        let rank = |r: &RepairRecommendation| {
            let gained = r.total_new_contrasts * 2 / r.slots.len();
            let rarest = r.slots.iter().map(runs_in).min();
            (!r.completes_missing_factor_overlap, Reverse(gained), rarest, r.slots.clone())
        };
        prop_assert!(plan.recommendations.iter().map(rank).is_sorted());
    }

    #[test]
    fn links_agree_with_following_them_by_hand(
        runs in prop::collection::vec((0..4usize, 0..3usize), 0..25),
    ) {
        let runs: Vec<(&str, &str)> = runs.iter().map(|(a, r)| (AGENTS[*a], RUNNERS[*r])).collect();
        let agents = names(&AGENTS);
        let links = link_agents(&agents, runs.iter().copied());

        let used = |least: usize| -> BTreeSet<(&str, &str)> {
            let count = |run: &(&str, &str)| runs.iter().filter(|r| *r == run).count();
            runs.iter().filter(|run| count(run) >= least).copied().collect()
        };
        let present: BTreeSet<String> = runs.iter().map(|(a, _)| (*a).to_owned()).collect();
        let absent: Vec<String> = agents.iter().filter(|a| !present.contains(*a)).cloned().collect();
        prop_assert_eq!(&links.absent, &absent);

        let mut islands: Vec<Vec<String>> = Vec::new();
        for agent in &present {
            let island: Vec<String> = reachable(&used(1), agent).into_iter().collect();
            if !islands.contains(&island) {
                islands.push(island);
            }
        }
        prop_assert_eq!(&links.islands, &islands);
        prop_assert_eq!(links.gap().is_none(), islands.len() < 2);

        let linked = |least| present.iter().all(|agent| reachable(&used(least), agent) == present);
        let weakest = (1..=runs.len()).rev().find(|least| {
            used(*least).iter().next().is_some() && linked(*least)
        });
        prop_assert_eq!(links.weakest, weakest.unwrap_or(0));
    }
}
