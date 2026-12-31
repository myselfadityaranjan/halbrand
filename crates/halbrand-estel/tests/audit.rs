//! The audit against a reference that tries every rule, and its answers on small studies.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use halbrand_estel::audit::{
    audit, why_unusable, Answer, Assessment, AuditInput, AuditReport, BlocksInReach, Choice,
    Decision, InputKind, Pass, PlannedTrial, Request, Shows, ShuffleCheck, SolverSettings,
    TrialView, ViewInput, ViewReport,
};
use halbrand_estel::{EstelError, FrontierMethod, FrontierPointStatus, Limits, StopReason};
use proptest::prelude::*;

const STRICT: Request = Request {
    target: 1,
    budget: 0,
    max_known_errors: 0,
};

/// A trial with the key that it shows in every view. No key means no evidence.
#[derive(Debug, Clone)]
struct Trial {
    block: String,
    runner: &'static str,
    label: Option<&'static str>,
    key: Option<String>,
}

fn known(block: impl ToString, label: &'static str, key: impl ToString) -> Trial {
    Trial {
        block: block.to_string(),
        runner: "x",
        label: Some(label),
        key: Some(key.to_string()),
    }
}

fn outsider(key: Option<&str>) -> Trial {
    Trial {
        block: "strangers".to_string(),
        runner: "x",
        label: None,
        key: key.map(String::from),
    }
}

fn planned(prefix: &str, trials: &[Trial]) -> Vec<PlannedTrial> {
    let plan = |(i, trial): (usize, &Trial)| PlannedTrial {
        trial_id: format!("{prefix}{i}"),
        block_id: trial.block.clone(),
        label: trial.label.map(String::from),
        runner: trial.runner.to_string(),
        condition: "default".to_string(),
        terminal_status: "completed".to_string(),
        dropped_events: 0,
    };
    trials.iter().enumerate().map(plan).collect()
}

/// A view in which each trial shows its key, and `input` of the key as its numbers.
fn view(
    name: &str,
    known: &[Trial],
    outsiders: &[Trial],
    input: impl Fn(&str) -> String,
) -> ViewInput {
    let show = |key: &Option<String>| TrialView {
        state: if key.is_some() { "issued" } else { "abstain" }.to_string(),
        reason: key
            .is_none()
            .then(|| "no_visible_events_at_cutoff".to_string()),
        exact_key: key.clone(),
        input_key: key.as_deref().map(&input),
    };
    let named = |prefix: &'static str, trials: &[Trial]| -> Vec<(String, TrialView)> {
        let trials = trials.iter().enumerate();
        trials
            .map(|(i, t)| (format!("{prefix}{i}"), show(&t.key)))
            .collect()
    };
    let trials = named("k", known).into_iter().chain(named("o", outsiders));
    ViewInput {
        name: name.to_string(),
        shows: Shows::Trials {
            trials: trials.collect(),
            vocabulary: None,
        },
    }
}

fn study(known: &[Trial], outsiders: &[Trial], views: Vec<ViewInput>) -> AuditInput {
    let models = |names: &[&str]| names.iter().map(|name| (*name).to_string()).collect();
    let labels: BTreeSet<&str> = known.iter().filter_map(|t| t.label).collect();
    AuditInput {
        candidates: labels.into_iter().map(String::from).collect(),
        known: planned("k", known),
        outsiders: planned("o", outsiders),
        views,
        estimators: BTreeMap::from([
            (InputKind::FeatureVector, models(&["logistic", "majority"])),
            (InputKind::ExactKey, models(&["cell_purity"])),
        ]),
        primary: "counts@800".to_string(),
        cutoff_unit: "ms".to_string(),
        seed: 111,
        warnings: Vec::new(),
    }
}

fn run_with(input: &AuditInput, request: Request, work: u64) -> Result<AuditReport, EstelError> {
    let limits = Limits {
        work,
        time: None,
        ..Limits::default()
    };
    let solver = SolverSettings {
        width_cap: 16,
        limits,
    };
    audit(input, request, solver)
}

fn run(input: &AuditInput, request: Request) -> AuditReport {
    run_with(input, request, 5_000_000_000).unwrap()
}

fn one_view(known: &[Trial], outsiders: &[Trial]) -> AuditInput {
    let views = vec![view("counts@800", known, outsiders, |key| key.to_string())];
    study(known, outsiders, views)
}

fn assessed(report: &AuditReport, index: usize) -> &Assessment {
    match &report.views[index].1 {
        ViewReport::Assessed(found) => found,
        ViewReport::Unsupported { reason } => panic!("{reason}"),
    }
}

fn assessed_mut(report: &mut AuditReport, index: usize) -> &mut Assessment {
    match &mut report.views[index].1 {
        ViewReport::Assessed(found) => found,
        ViewReport::Unsupported { reason } => panic!("{reason}"),
    }
}

fn choice(report: &AuditReport) -> &Choice {
    match &report.recommendation.decision {
        Decision::TestOnFreshData(choice) | Decision::BoundIsUninformative(choice) => choice,
        other => panic!("{other:?}"),
    }
}

/// Blocks in which agent A always shows "a" and agent B always shows "b".
fn steady_agents(blocks: usize) -> Vec<Trial> {
    let block = |b: usize| [known(b, "A", "a"), known(b, "B", "b")];
    (0..blocks).flat_map(block).collect()
}

/// Blocks in which no key ever occurs again.
fn unique_keys(blocks: usize) -> Vec<Trial> {
    let block = |b: usize| {
        let keys = [format!("{b}-first"), format!("{b}-second")];
        [known(b, "A", &keys[0]), known(b, "B", &keys[1])]
    };
    (0..blocks).flat_map(block).collect()
}

#[test]
fn agents_that_keep_their_keys_are_worth_a_test() {
    let known = steady_agents(10);
    let report = run(
        &one_view(&known, &[outsider(Some("c"))]),
        Request {
            target: 8,
            ..STRICT
        },
    );
    assert!(matches!(
        report.recommendation.decision,
        Decision::TestOnFreshData(_)
    ));
    let expected = Pass {
        minimum: Some(0),
        at_most: 0,
        outsiders_usable: 1.try_into().unwrap(),
        outsiders_assigned: 1,
        keys: 2,
        repeated_keys: 2,
        shuffle: Some(ShuffleCheck {
            shuffles: 19,
            passed: 0,
            undecided: 0,
            stopped_by: None,
        }),
    };
    assert_eq!(choice(&report).pass, expected);
    assert_eq!(choice(&report).input, InputKind::FeatureVector);
    let frontier = &assessed(&report, 0).feature_vector.frontier;
    // Two keys are fewer than ten blocks.
    assert_eq!(frontier.width, 2);
}

/// Examples for every target would take gigabytes of memory in a study of 1,000 blocks.
#[test]
fn an_audit_writes_out_one_example_for_each_table() {
    let mut known = steady_agents(10);
    // Block 9 cannot be completed, because A looks like B there.
    known[18].key = Some("b".to_string());
    for (target, work) in [(8, 1_000_000), (10, 1_000_000), (8, 0)] {
        let request = Request { target, ..STRICT };
        let outsiders = [outsider(Some("a"))];
        let report = run_with(&one_view(&known, &outsiders), request, work).unwrap();
        for found in [
            &assessed(&report, 0).feature_vector,
            &assessed(&report, 0).exact_key,
        ] {
            let curve = found.frontier.curve.iter();
            let shown = curve.filter(|point| point.witness.is_some());
            assert!(shown.map(|point| point.target).eq([target]));
        }
    }
}

#[test]
fn a_pass_that_shuffled_names_reach_too_says_nothing() {
    let known = unique_keys(10);
    let request = Request {
        target: 10,
        ..STRICT
    };
    let report = run(&one_view(&known, &[outsider(Some("c"))]), request);
    assert!(matches!(
        report.recommendation.decision,
        Decision::BoundIsUninformative(_)
    ));
    let pass = &choice(&report).pass;
    assert_eq!((pass.keys, pass.repeated_keys), (20, 0));
    let check = pass.shuffle.unwrap();
    assert_eq!((check.passed, check.undecided), (19, 0));
    let expected = "This audit cannot say anything yet: counts@800 passes, but so do 19 of 19 \
                    tables with shuffled names.";
    assert_eq!(report.answer(), expected);
}

#[test]
fn one_passing_shuffle_is_enough_to_doubt_a_pass() {
    // A shuffle passes if it swaps the names in all blocks or in none.
    let request = Request {
        target: 7,
        ..STRICT
    };
    let report = run(
        &one_view(&steady_agents(7), &[outsider(Some("c"))]),
        request,
    );
    assert_eq!(choice(&report).pass.shuffle.unwrap().passed, 1);
    let expected = "This audit cannot say anything yet: counts@800 passes, but so does 1 of 19 \
                    tables with shuffled names.";
    assert_eq!(report.answer(), expected);
}

#[test]
fn a_pass_without_two_agents_in_a_harness_cannot_be_checked() {
    let mut known = steady_agents(3);
    known.retain(|trial| trial.label == Some("A"));
    let report = run(&one_view(&known, &[outsider(Some("c"))]), STRICT);
    assert!(matches!(
        report.recommendation.decision,
        Decision::TestOnFreshData(_)
    ));
    assert_eq!(choice(&report).pass.shuffle, None);
}

#[test]
fn a_pass_needs_an_outsider_that_was_looked_at() {
    let known = steady_agents(10);
    let request = Request {
        target: 8,
        ..STRICT
    };
    for outsiders in [vec![], vec![outsider(None); 3]] {
        let report = run(&one_view(&known, &outsiders), request);
        let views = vec!["counts@800".to_string()];
        assert_eq!(
            report.recommendation.decision,
            Decision::OutsidersNotAssessed { views }
        );
        let answer = Answer::OutsidersNotAssessed {
            outsiders_assigned: outsiders.len(),
        };
        assert_eq!(assessed(&report, 0).feature_vector.answer, answer);
        let text = report.to_string();
        assert!(
            text.contains("how often an outsider would be given one"),
            "{text}"
        );
    }

    // One of the two kinds of models is enough for a view to be listed.
    let blank = view("blank@800", &known, &[], |_| "same".to_string());
    let report = run(&study(&known, &[], vec![blank]), request);
    let views = vec!["blank@800".to_string()];
    assert_eq!(
        report.recommendation.decision,
        Decision::OutsidersNotAssessed { views }
    );

    let mut outsiders = vec![outsider(None); 49];
    outsiders.push(outsider(Some("c")));
    let report = run(&one_view(&known, &outsiders), request);
    let pass = &choice(&report).pass;
    assert_eq!(
        (pass.outsiders_usable.get(), pass.outsiders_assigned),
        (1, 50)
    );
}

#[test]
fn known_errors_count_without_outsiders_too() {
    // One trial of B looks like A, so A can only be named by giving B's trial a wrong name.
    let mut known = steady_agents(5);
    known.push(self::known(0, "B", "a"));
    let input = one_view(&known, &[]);
    assert_eq!(
        run(&input, STRICT).recommendation.decision,
        Decision::NoListedViewPasses
    );
    let tolerant = Request {
        target: 4,
        max_known_errors: 1,
        ..STRICT
    };
    let report = run(&input, tolerant);
    let views = vec!["counts@800".to_string()];
    assert_eq!(
        report.recommendation.decision,
        Decision::OutsidersNotAssessed { views }
    );
    assert_eq!(
        assessed(&report, 0).feature_vector.blocks_in_reach.at_most,
        4
    );
}

#[test]
fn a_target_above_the_number_of_blocks_is_refused() {
    let input = one_view(&steady_agents(3), &[]);
    let request = Request {
        target: 4,
        ..STRICT
    };
    let error = run_with(&input, request, 1_000_000).unwrap_err();
    assert_eq!(
        error,
        EstelError::TargetAboveBlocks {
            target: 4,
            blocks: 3
        }
    );
    let expected = "the audit target is 4 complete blocks, but the development trials have only 3";
    assert_eq!(error.to_string(), expected);
}

#[test]
fn a_study_without_evidence_is_refused_with_the_reason() {
    let empty = one_view(&[], &[outsider(Some("c"))]);
    let error = run_with(&empty, STRICT, 1_000_000).unwrap_err();
    assert_eq!(error, EstelError::NoKnownTrials);

    let mut known = steady_agents(3);
    known.iter_mut().for_each(|trial| trial.key = None);
    known[0].key = Some("a".to_string());
    known[0].label = None;
    let error = run_with(&one_view(&known, &[]), STRICT, 1_000_000).unwrap_err();
    assert_eq!(
        error.to_string(),
        "none of the 6 development trials of known agents can be used in any view; most often \
         the reason is 'no_visible_events_at_cutoff'. Check that the observations were written, or choose \
         a later cutoff"
    );

    known.iter_mut().for_each(|trial| trial.label = None);
    known[1].key = Some("b".to_string());
    known[2].key = Some("a".to_string());
    known[3].key = Some("b".to_string());
    let error = run_with(&one_view(&known, &[]), STRICT, 1_000_000).unwrap_err();
    assert_eq!(
        error.to_string(),
        "none of the 6 development trials of known agents can be used in any view; most often \
         the reason is 'no_label'. Write a label for each trial that says which agent made it"
    );
}

#[test]
fn majority_is_offered_only_for_a_single_agent() {
    let outsiders = [outsider(Some("c"))];
    let mut known = steady_agents(4);
    // Blocks in which only A worked do not help: B is missing there, so they are incomplete.
    known.extend((4..9).map(|block| self::known(block, "A", "a")));
    let report = run(&one_view(&known, &outsiders), STRICT);
    assert_eq!(choice(&report).estimators, ["logistic"]);

    known.retain(|trial| trial.label == Some("A"));
    let report = run(&one_view(&known, &outsiders), STRICT);
    assert_eq!(choice(&report).estimators, ["logistic", "majority"]);
}

#[test]
fn incomplete_blocks_say_what_is_missing() {
    let mut known = steady_agents(4);
    known[2].key = None;
    known[4].label = None;
    known.pop();
    let report = run(&one_view(&known, &[outsider(Some("c"))]), STRICT);
    let evidence = &assessed(&report, 0).evidence;
    let expected = [
        ("1", vec!["no_visible_events_at_cutoff:k2"]),
        ("2", vec!["slot_not_assigned:A/x/default", "no_label:k4"]),
        ("3", vec!["slot_not_assigned:B/x/default"]),
    ];
    let expected: BTreeMap<String, Vec<String>> = expected
        .map(|(block, why)| {
            (
                block.to_string(),
                why.into_iter().map(String::from).collect(),
            )
        })
        .into();
    assert_eq!(evidence.incomplete_blocks, expected);
    assert_eq!(
        (
            evidence.blocks,
            evidence.known_assigned,
            evidence.known_usable
        ),
        (4, 7, 5)
    );
    let text = sentences(&report);
    let line = "No rule can complete 3 of 4 blocks because known trials are missing, failed or \
                have no evidence (most often: slot_not_assigned).";
    assert!(text.contains(line), "{text}");
}

#[test]
fn an_agent_must_have_run_under_every_condition() {
    let mut known = [steady_agents(2), steady_agents(2)].concat();
    known.pop();
    let mut input = one_view(&known, &[outsider(Some("c"))]);
    for trial in &mut input.known[4..] {
        trial.condition = "second".to_string();
    }
    let report = run(&input, STRICT);
    let incomplete = &assessed(&report, 0).evidence.incomplete_blocks;
    assert_eq!(incomplete.len(), 1);
    assert_eq!(incomplete["1"], ["slot_not_assigned:B/x/second"]);
}

#[test]
fn a_trial_that_failed_or_lost_events_is_not_evidence() {
    let known = steady_agents(4);
    let mut input = one_view(&known, &[outsider(Some("c"))]);
    input.known[0].terminal_status = "error".to_string();
    input.known[3].dropped_events = 1;
    let report = run(&input, STRICT);
    let incomplete = &assessed(&report, 0).evidence.incomplete_blocks;
    assert_eq!(incomplete["0"], ["error:k0"]);
    assert_eq!(incomplete["1"], ["dropped_1_events:k3"]);
    assert_eq!(assessed(&report, 0).exact_key.blocks_in_reach.at_most, 2);
}

#[test]
fn a_failed_run_does_not_matter_if_a_repeat_worked() {
    let repeats = |keys: [Option<&str>; 4]| {
        // Agent A ran twice in block 0, and so did agent B in block 1.
        let mut known = steady_agents(2);
        known.extend([self::known(0, "A", "a"), self::known(1, "B", "b")]);
        for (i, key) in [0, 4, 3, 5].into_iter().zip(keys) {
            known[i].key = key.map(String::from);
        }
        run(&one_view(&known, &[outsider(Some("c"))]), STRICT)
    };
    let reach = |report: &AuditReport| assessed(report, 0).exact_key.blocks_in_reach.at_most;
    let none = "no_visible_events_at_cutoff";

    let report = repeats([None, Some("a"), Some("b"), None]);
    let evidence = &assessed(&report, 0).evidence;
    assert_eq!(reach(&report), 2);
    assert!(evidence.incomplete_blocks.is_empty());
    let expected = [format!("{none}:k0"), format!("{none}:k5")];
    assert_eq!(evidence.failed_repeats, expected);
    let safe = &assessed(&report, 0).exact_key.safe_by_runner["x"];
    assert_eq!(*safe, ["0", "1"]);
    let line = "2 known trials could not be used, but were repeated and the other runs count.";
    assert!(sentences(&report).contains(line), "{report}");

    // Without any run that worked, the block is lost.
    let report = repeats([None, None, Some("b"), None]);
    let evidence = &assessed(&report, 0).evidence;
    assert_eq!(reach(&report), 1);
    let expected = vec![format!("{none}:k0"), format!("{none}:k4")];
    assert_eq!(evidence.incomplete_blocks["0"], expected);
    assert_eq!(evidence.failed_repeats, [format!("{none}:k5")]);

    // Every repeat that worked needs its right name, so one that looks like the other agent counts.
    assert_eq!(reach(&repeats([Some("b"), Some("a"), Some("b"), None])), 0);
}

#[test]
fn a_run_that_one_view_can_use_is_not_called_unusable() {
    let mut early = steady_agents(1);
    early.push(known(0, "A", "a"));
    let late = early.clone();
    early[0].key = None;
    let outsiders = [outsider(Some("c"))];
    let shown = |name, trials| view(name, trials, &outsiders, |key| key.to_string());
    let views = vec![shown("counts@800", &late), shown("counts@100", &early)];
    let report = run(&study(&late, &outsiders, views), STRICT);
    let failed = |index| assessed(&report, index).evidence.failed_repeats.len();
    assert_eq!((failed(0), failed(1)), (0, 1));
    assert!(
        !sentences(&report).contains("could not be used"),
        "{report}"
    );
}

#[test]
fn a_trial_needs_an_issued_view_with_a_key() {
    let view = |state: &str, reason: Option<&str>, key: Option<&str>| TrialView {
        state: state.to_string(),
        reason: reason.map(String::from),
        exact_key: key.map(String::from),
        input_key: None,
    };
    let why = |status, dropped, view: &TrialView| why_unusable(status, dropped, view);
    let seen = view("issued", None, Some("a"));
    assert_eq!(why("completed", 0, &seen), None);
    assert_eq!(why("failed", 2, &seen).as_deref(), Some("failed"));
    assert_eq!(
        why("completed", 2, &seen).as_deref(),
        Some("dropped_2_events")
    );
    let degraded = view("degraded", Some("gap"), Some("a"));
    assert_eq!(why("completed", 0, &degraded).as_deref(), Some("gap"));
    let silent = view("degraded", Some(""), Some("a"));
    assert_eq!(why("completed", 0, &silent).as_deref(), Some("degraded"));
    let blank = view("issued", None, None);
    assert_eq!(why("completed", 0, &blank).as_deref(), Some("issued"));
}

#[test]
fn harnesses_are_reported_one_by_one() {
    // An outsider looks like A does in harness y, so only x can be named without risk there.
    let trials = |block: usize, a_in_y: &str| {
        let mut found = [
            known(block, "A", "a"),
            known(block, "B", "b"),
            known(block, "A", a_in_y),
            known(block, "B", "b"),
        ];
        (found[2].runner, found[3].runner) = ("y", "y");
        found
    };
    let mut known = [trials(0, "c"), trials(1, "a")].concat();
    known[5].key = None;
    let report = run(&one_view(&known, &[outsider(Some("c"))]), STRICT);
    let safe = &assessed(&report, 0).feature_vector.safe_by_runner;
    assert_eq!(safe["x"], ["0"]);
    assert_eq!(safe["y"], ["1"]);
}

#[test]
fn the_best_view_is_recommended() {
    let known = unique_keys(10);
    let outsiders = [outsider(Some("c"))];
    // The keys are a new name every time, but the numbers tell the agents apart.
    let steady = |key: &str| key.split('-').nth(1).unwrap_or("c").to_string();
    let blank = |_: &str| "same".to_string();
    let views = vec![
        view("blank@800", &known, &outsiders, blank),
        view("unique@800", &known, &outsiders, |key| key.to_string()),
        view("steady@800", &known, &outsiders, steady),
    ];
    let request = Request {
        target: 10,
        ..STRICT
    };
    let mut input = study(&known, &outsiders, views);
    let report = run(&input, request);
    assert_eq!(report.views[0].0, "blank@800");
    assert_eq!(
        assessed(&report, 0).feature_vector.answer,
        Answer::DoesNotPass
    );
    assert!(matches!(
        assessed(&report, 0).exact_key.answer,
        Answer::BoundIsUninformative(_)
    ));
    let best = choice(&report);
    assert_eq!(
        (&*best.view, best.input),
        ("steady@800", InputKind::FeatureVector)
    );

    // Without it, numbers still come before exact keys.
    input.views.pop();
    let report = run(&input, request);
    let best = choice(&report);
    assert_eq!(
        (&*best.view, best.input),
        ("unique@800", InputKind::FeatureVector)
    );

    input.views.pop();
    let report = run(&input, request);
    let best = choice(&report);
    assert_eq!(
        (&*best.view, best.input),
        ("blank@800", InputKind::ExactKey)
    );
    assert_eq!(best.estimators, ["cell_purity"]);
}

#[test]
fn an_outsider_can_share_the_numbers_of_an_agent_but_not_its_key() {
    let known = steady_agents(12);
    let outsiders = [outsider(Some("c"))];
    let numbers = |key: &str| if key == "c" { "a" } else { key }.to_string();
    let views = vec![view("counts@800", &known, &outsiders, numbers)];
    let request = Request {
        target: 12,
        ..STRICT
    };
    let report = run(&study(&known, &outsiders, views), request);
    let found = assessed(&report, 0);
    assert_eq!(found.feature_vector.answer, Answer::DoesNotPass);
    assert!(matches!(found.exact_key.answer, Answer::TestOnFreshData(_)));
    assert_eq!(choice(&report).input, InputKind::ExactKey);
}

#[test]
fn a_stopped_solver_decides_nothing() {
    let known = steady_agents(30);
    let input = one_view(&known, &[outsider(Some("a"))]);
    let request = Request {
        target: 30,
        ..STRICT
    };
    let report = run_with(&input, request, 0).unwrap();
    let views = vec!["counts@800".to_string()];
    assert_eq!(
        report.recommendation.decision,
        Decision::Unresolved { views }
    );
    assert_eq!(
        assessed(&report, 0).feature_vector.answer,
        Answer::Unresolved {
            stopped_by: StopReason::WorkLimit,
            unconfirmed_pass: None
        }
    );
    // One key belongs to an outsider, but nothing was proved, so all blocks may be in reach.
    let expected = BlocksInReach {
        at_least: 0,
        at_most: 30,
    };
    assert_eq!(
        assessed(&report, 0).feature_vector.blocks_in_reach,
        expected
    );
    let answer = "Not decided for counts@800: the solver reached a limit first. Raise \
                  solver_work_limit under [audit] in study.toml.";
    assert!(sentences(&report).contains(answer), "{report}");
}

#[test]
fn an_audit_that_met_both_limits_names_both() {
    let known = steady_agents(30);
    let outsiders = [outsider(Some("a"))];
    let own_key = |key: &str| key.to_string();
    let views = ["a@800", "b@800"].map(|name| view(name, &known, &outsiders, own_key));
    let request = Request {
        target: 30,
        ..STRICT
    };
    let mut report = run_with(&study(&known, &outsiders, views.into()), request, 0).unwrap();
    assessed_mut(&mut report, 1).feature_vector.answer = Answer::Unresolved {
        stopped_by: StopReason::TimeLimit,
        unconfirmed_pass: None,
    };
    let advice = "Raise solver_work_limit and solver_time_limit_s under [audit]";
    assert!(report.to_string().contains(advice), "{report}");
}

/// 40 blocks in which each agent uses 13 keys of its own, and an outsider for every key.
fn varied_agents() -> (Vec<Trial>, Vec<Trial>) {
    let key = |b: usize, agent: usize| 2 * (b * (agent + 3) % 13) + agent;
    let block = |b: usize| [known(b, "A", key(b, 0)), known(b, "B", key(b, 1))];
    let known = (0..40).flat_map(block).collect();
    let outsiders = (0..26).map(|key| outsider(Some(&key.to_string())));
    (known, outsiders.collect())
}

const HALF: Request = Request {
    target: 20,
    budget: 19,
    max_known_errors: 0,
};

#[test]
fn shuffled_names_may_make_the_same_mistakes() {
    let (known, outsiders) = varied_agents();
    let input = one_view(&known, &outsiders);
    for (max_known_errors, passed) in [(0, 0), (8, 4), (10, 6)] {
        let request = Request {
            max_known_errors,
            ..HALF
        };
        let check = choice(&run(&input, request)).pass.shuffle.unwrap();
        assert_eq!((check.passed, check.undecided), (passed, 0));
    }
}

#[test]
fn a_pass_counts_only_the_keys_that_its_rule_names() {
    let (known, outsiders) = varied_agents();
    let report = run(&one_view(&known, &outsiders), HALF);
    let pass = &choice(&report).pass;
    // Every one of the 26 keys belongs to an outsider, so the best rule names as few as it can.
    assert_eq!((pass.minimum, pass.keys), (Some(14), 14));
    assert_eq!(pass.repeated_keys, 14);
}

#[test]
fn a_pass_with_unfinished_shuffles_is_not_decided() {
    let (known, outsiders) = varied_agents();
    let request = Request {
        max_known_errors: 10,
        ..HALF
    };
    // One shuffled table needs less than this, but it gets only a nineteenth.
    let work = 100_000;
    let report = run_with(&one_view(&known, &outsiders), request, work).unwrap();
    let answer = &assessed(&report, 0).exact_key.answer;
    let json = serde_json::to_value(answer).unwrap();
    assert_eq!(
        (&json["status"], &json["stopped_by"]),
        (&"unresolved".into(), &"work_limit".into())
    );
    assert_eq!(serde_json::from_value::<Answer>(json).unwrap(), *answer);
    let Answer::Unresolved {
        stopped_by,
        unconfirmed_pass,
    } = answer
    else {
        panic!("{report}");
    };
    assert_eq!(*stopped_by, StopReason::WorkLimit);
    let pass = unconfirmed_pass.as_ref().unwrap();
    assert_eq!((pass.minimum, pass.at_most), (Some(14), 14));
    let expected = ShuffleCheck {
        shuffles: 19,
        passed: 0,
        undecided: 19,
        stopped_by: Some(StopReason::WorkLimit),
    };
    assert_eq!(pass.shuffle, Some(expected));
    let expected = "Not decided for counts@800: it passes, but 19 of 19 tables with shuffled \
                    names were not finished. Raise solver_work_limit under [audit]";
    let text = sentences(&report);
    assert!(text.contains(expected), "{text}");
    assert!(text.contains(" passes, but shuffles are open "), "{text}");

    // Outsiders come first: without them, more work would not help this study.
    let steady = steady_agents(40);
    let unseen = vec![outsider(None); outsiders.len()];
    let own_key = |key: &str| key.to_string();
    let hard = view("hard@800", &known, &outsiders, own_key);
    let views = vec![hard, view("unseen@800", &steady, &unseen, own_key)];
    let report = run_with(&study(&known, &outsiders, views), request, work).unwrap();
    assert!(matches!(
        assessed(&report, 0).exact_key.answer,
        Answer::Unresolved { .. }
    ));
    assert_eq!(
        report.recommendation.decision,
        Decision::OutsidersNotAssessed {
            views: vec!["unseen@800".to_string()]
        }
    );
}

#[test]
fn tables_wider_than_the_cap_are_searched() {
    let input = one_view(&steady_agents(10), &[outsider(Some("c"))]);
    let request = Request {
        target: 8,
        ..STRICT
    };
    for (width_cap, method) in [
        (2, FrontierMethod::KeySubsets),
        (1, FrontierMethod::ExactBranchAndBound),
    ] {
        let limits = Limits::default();
        let report = audit(&input, request, SolverSettings { width_cap, limits }).unwrap();
        let found = &assessed(&report, 0).exact_key;
        assert_eq!(found.frontier.method, method, "{width_cap}");
        assert!(matches!(found.answer, Answer::TestOnFreshData(_)));
    }
}

#[test]
fn a_report_with_a_list_of_views_is_refused() {
    let report = run(&one_view(&steady_agents(2), &[]), STRICT);
    let mut json = serde_json::to_value(report).unwrap();
    json["views"] = serde_json::json!([]);
    let error = serde_json::from_value::<AuditReport>(json).unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid type: sequence, expected an object"
    );
}

#[test]
fn an_audit_that_ran_out_of_time_says_which_limit_to_raise() {
    let (known, outsiders) = varied_agents();
    let limits = Limits {
        time: Some(Duration::ZERO),
        ..Limits::default()
    };
    let solver = SolverSettings {
        width_cap: 16,
        limits,
    };
    let report = audit(&one_view(&known, &outsiders), HALF, solver).unwrap();
    let text = sentences(&report);
    let expected = "Not decided for counts@800: the solver reached a limit first. \
                    Raise solver_time_limit_s under [audit]";
    assert!(text.contains(expected), "{text}");
    assert!(text.contains(" not decided (time limit) "), "{text}");
}

/// Two views that the solver could not finish, each for a reason of its own.
#[test]
fn the_text_says_what_is_still_open() {
    let (known, outsiders) = varied_agents();
    let own_key = |key: &str| key.to_string();
    let views = ["one@800", "two@800"].map(|name| view(name, &known, &outsiders, own_key));
    let input = study(&known, &outsiders, views.into());
    let mut report = run_with(&input, HALF, 1).unwrap();
    let ViewReport::Assessed(second) = &mut report.views[1].1 else {
        panic!("{report}");
    };
    // The key alone gets one block further, and the search has narrowed down the outsiders.
    second.exact_key.blocks_in_reach.at_most += 1;
    for found in [&mut second.feature_vector, &mut second.exact_key] {
        let Answer::Unresolved { stopped_by, .. } = &mut found.answer else {
            panic!("{:?}", found.answer);
        };
        *stopped_by = StopReason::TimeLimit;
        let point = &mut found.frontier.curve[HALF.target];
        (point.at_least, point.at_most) = (Some(2), Some(5));
    }
    let text = report.to_string();
    let advice = "Raise solver_work_limit and solver_time_limit_s under [audit]";
    assert!(text.contains(advice), "{text}");
    let rows: Vec<&str> = text.lines().filter(|l| l.contains("2 to 5")).collect();
    assert_eq!(rows.len(), 2, "{text}");
    assert!(rows[0].starts_with("  two@800"), "{text}");
    assert!(rows[1].starts_with("    its exact key"), "{text}");
}

#[test]
fn a_view_without_evidence_is_not_a_view_that_fails() {
    let mut known = steady_agents(4);
    known[0].key = Some("own".to_string());
    let outsiders = [outsider(Some("a"))];
    let own_key = |key: &str| key.to_string();
    let mut blank = known.clone();
    blank.iter_mut().for_each(|trial| trial.key = None);
    let views = vec![
        view("blank@800", &blank, &outsiders, own_key),
        view("counts@800", &known, &outsiders, own_key),
    ];
    let request = Request {
        target: 4,
        ..STRICT
    };
    let report = run(&study(&known, &outsiders, views), request);
    let expected = Answer::NoUsableEvidence {
        reason: "no_visible_events_at_cutoff".to_string(),
    };
    assert_eq!(assessed(&report, 0).feature_vector.answer, expected);
    assert_eq!(
        assessed(&report, 1).feature_vector.answer,
        Answer::DoesNotPass
    );
    let recommendation = &report.recommendation;
    assert_eq!(recommendation.decision, Decision::NoListedViewPasses);
    assert_eq!(recommendation.views_without_evidence, ["blank@800"]);
    let expected = "\
No view with evidence passes: no model that reads them could name every trial of 4 blocks right
within the limits.
  The most that any view reaches is 1 of 4 blocks.

  View        In reach  To name  Known used  Outsiders used  Answer
  counts@800  1 of 4    1        8 of 8      1 of 1          does not pass
  ... and 1 more row in the full report

Nothing is known about blank@800: not one trial of a known agent can be used there
(no_visible_events_at_cutoff).

In reach: ";
    assert!(report.to_string().contains(expected), "{report}");
}

#[test]
fn advice_never_asks_for_more_blocks_than_can_be_completed() {
    let known = unique_keys(10);
    // Four blocks look like an outsider, so six can be completed.
    let outsiders: Vec<Trial> = (0..4)
        .map(|b| outsider(Some(&format!("{b}-first"))))
        .collect();
    let input = one_view(&known, &outsiders);
    for (target, advice) in [
        (5, "ask for more complete blocks (target). Up to 6 are"),
        (6, "Collect more tasks. No rule is known to complete more"),
    ] {
        let report = run(&input, Request { target, ..STRICT });
        assert!(matches!(
            report.recommendation.decision,
            Decision::BoundIsUninformative(_)
        ));
        assert!(sentences(&report).contains(advice), "{report}");
    }

    // What nobody proved is not promised.
    let mut report = run(
        &input,
        Request {
            target: 5,
            ..STRICT
        },
    );
    let reach = &mut assessed_mut(&mut report, 0).feature_vector.blocks_in_reach;
    reach.at_most = 9;
    assert!(
        report.to_string().contains("Up to 6 are in reach."),
        "{report}"
    );
}

#[test]
fn a_view_that_cannot_read_the_traces_is_named() {
    let known = steady_agents(2);
    let mut input = one_view(&known, &[]);
    input.views[0].shows = Shows::Nothing {
        reason: "4 trials are summary_only".to_string(),
    };
    let report = run(&input, STRICT);
    assert_eq!(report.recommendation.decision, Decision::Unsupported);
    assert_eq!(
        report.answer(),
        "No listed view can read these traces: 4 trials are summary_only."
    );
    let first = "Could any model name these agents? 4 development trials of known agents in 2 \
                 blocks, 0 of outsiders.";
    assert!(sentences(&report).starts_with(first), "{report}");
}

#[test]
fn the_text_fits_on_one_screen() {
    let known = steady_agents(10);
    let outsiders = [outsider(Some("a")), outsider(Some("c"))];
    let views = vec![
        view("counts@800", &known, &outsiders, |key| key.to_string()),
        view("order@800", &known, &outsiders, |_| "same".to_string()),
    ];
    let input = study(&known, &outsiders, views);
    let request = Request {
        target: 8,
        budget: 1,
        max_known_errors: 0,
    };
    let mut input = input;
    input.warnings = vec!["Agent A never ran in harness Y.".to_string()];
    let text = run(&input, request).to_string();
    let expected = "\
Could any model name these agents? 20 development trials of known agents in 10 blocks, 2 of
outsiders.
Asked for 8 complete blocks, with at most 1 outsider named and 0 known trials given a wrong
name.

counts@800 is worth a test on fresh data: some rule that reads its numbers does what was asked.
  It completes 8 of 10 blocks and names 1 of 2 usable outsiders. Models to try: logistic.
  A pass only means that failure is not certain. It does not promise a good model.
  None of 19 tables with shuffled names passes. Of the 2 keys that the rule names, 2 occur in
  more than one block.

  View             In reach  To name     Known used  Outsiders used  Answer
  counts@800       10 of 10  1           20 of 20    2 of 2          test on fresh data
  order@800        0 of 10   impossible  20 of 20    2 of 2          does not pass
    its exact key  10 of 10  1           20 of 20    2 of 2          test on fresh data

In reach: blocks where some rule names all trials correctly within these limits.
To name: the fewest outsiders that such a rule names for 8 complete blocks.

Warning: Agent A never ran in harness Y.";
    assert_eq!(text, expected);
}

/// A view that lost the evidence of some trials.
fn without(mut view: ViewInput, lost: &[&str]) -> ViewInput {
    if let Shows::Trials { trials, .. } = &mut view.shows {
        for trial in lost {
            trials.get_mut(*trial).unwrap().exact_key = None;
        }
    }
    view
}

#[test]
fn the_text_keeps_apart_what_differs() {
    // Two blocks look like an outsider in their key, but only one of them in its numbers.
    let known = unique_keys(4);
    let keys = [Some("0-first"), Some("1-first"), None];
    let outsiders = keys.map(outsider);
    let numbers = |key: &str| if key == "1-first" { "own" } else { key }.to_string();
    let mut half = view("half@800", &known, &outsiders, numbers);
    if let Shows::Trials { trials, .. } = &mut half.shows {
        trials.get_mut("o1").unwrap().input_key = Some("none".to_string());
    }
    let blank = |name| view(name, &known, &outsiders, |_| "same".to_string());
    // Every view lost block 3, but not every view lost block 2.
    let views = vec![
        without(blank("a@800"), &["k4", "k6"]),
        without(blank("b@800"), &["k4", "k6"]),
        without(half, &["k6"]),
    ];
    let request = Request {
        target: 4,
        ..STRICT
    };
    let mut report = run(&study(&known, &outsiders, views), request);
    let expected = "\
No listed view passes: no model that reads them could name every trial of 4 blocks right within
the limits.
  The most that any view reaches is 2 of 4 blocks.

  View             In reach  To name     Known used  Outsiders used  Answer
  half@800         2 of 4    impossible  7 of 8      2 of 3          does not pass
    its exact key  1 of 4    impossible  7 of 8      2 of 3          does not pass
  ... and 2 more rows in the full report

No rule can complete 1 of 4 blocks because known trials are missing, failed or have no evidence
(most often: issued).
";
    assert!(report.to_string().contains(expected), "{report}");

    // Until it is proved, more may be in reach.
    let found = &mut assessed_mut(&mut report, 2).feature_vector;
    found.blocks_in_reach.at_most = 3;
    found.frontier.curve[4].status = FrontierPointStatus::Unresolved;
    found.frontier.curve[4].at_least = Some(2);
    let text = report.to_string();
    let line = "The most that any view reaches is 3 of 4 blocks.";
    assert!(text.contains(line), "{text}");
    let row = "half@800         2 to 3 of 4  2 or more   7 of 8 ";
    assert!(text.contains(row), "{text}");
}

#[test]
fn many_views_are_cut_off_with_a_note() {
    let known = steady_agents(2);
    let name = |i| view(&format!("v@{i}"), &known, &[], |key| key.to_string());
    let input = study(&known, &[], (0..40).map(name).collect());
    let report = run(&input, STRICT);
    let text = report.to_string();
    assert!(text.lines().count() <= 40, "{text}");
    assert!(text.lines().all(|line| line.chars().count() <= 100));
    assert!(text.contains("\n  ... and 24 more rows in the full report\n"));
    let answer = "The known agents can be told apart with v@0, v@1, v@2 and 37 more, but no \
                  outsider could be used.";
    assert!(sentences(&report).contains(answer), "{text}");

    let input = study(&known, &[], (0..3).map(name).collect());
    let answer = "The known agents can be told apart with v@0, v@1 and v@2, but no";
    let report = run(&input, STRICT);
    assert!(sentences(&report).contains(answer), "{report}");
}

/// The text without the places where its lines end.
fn sentences(report: &AuditReport) -> String {
    let text = report.to_string();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every rule that names some keys, and what it costs.
fn every_rule(known: &[Trial], outsiders: &[Trial]) -> Vec<(usize, usize, usize)> {
    let keys: BTreeSet<&str> = known.iter().filter_map(|t| t.key.as_deref()).collect();
    let keys: Vec<&str> = keys.into_iter().collect();
    let names = [None, Some("A"), Some("B")];
    let blocks: BTreeSet<&str> = known.iter().map(|t| &*t.block).collect();
    (0..names.len().pow(keys.len() as u32))
        .map(|number| {
            let name = |key: &Option<String>| {
                let place = keys.iter().position(|k| Some(*k) == key.as_deref())?;
                names[number / names.len().pow(place as u32) % names.len()]
            };
            let right = |t: &Trial| t.label.is_some() && name(&t.key) == t.label;
            // Every agent needs a run that can be used, and all of those need their right name. A
            // run that nobody labelled could be anyone's.
            let complete = blocks.iter().filter(|block| {
                let runs = || known.iter().filter(|t| t.block == **block);
                let usable = |t: &&Trial| t.key.is_some();
                ["A", "B"]
                    .into_iter()
                    .all(|agent| runs().filter(usable).any(|t| t.label == Some(agent)))
                    && runs().all(|t| t.label.is_some())
                    && runs().filter(usable).all(right)
            });
            let wrong = |t: &&Trial| t.label.is_some() && name(&t.key).is_some() && !right(t);
            (
                complete.count(),
                known.iter().filter(wrong).count(),
                outsiders.iter().filter(|t| name(&t.key).is_some()).count(),
            )
        })
        .collect()
}

fn random_trials() -> impl Strategy<Value = (Vec<Trial>, Vec<Trial>)> {
    let key = prop::option::weighted(0.9, 0..5usize).prop_map(|k| k.map(|k| format!("k{k}")));
    let label = prop::sample::select(vec![Some("A"), Some("B"), Some("A"), Some("B"), None]);
    let trial = (0..4usize, label, key.clone()).prop_map(|(block, label, key)| Trial {
        block: block.to_string(),
        runner: "x",
        label,
        key,
    });
    let stranger = key.prop_map(|key| outsider(key.as_deref()));
    // Both agents are there at least once, so that the design asks for both in every block.
    let known = prop::collection::vec(trial, 0..9).prop_map(|mut trials| {
        trials.extend([known(0, "A", "k0"), known(0, "B", "k1")]);
        trials
    });
    (known, prop::collection::vec(stranger, 0..5))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn answers_match_a_search_through_every_rule(
        (known, outsiders) in random_trials(),
        target in 1..5usize,
        budget in 0..3usize,
        max_known_errors in 0..3usize,
    ) {
        let blocks: BTreeSet<&str> = known.iter().map(|t| &*t.block).collect();
        prop_assume!(target <= blocks.len());
        let request = Request { target, budget, max_known_errors };
        let report = run(&one_view(&known, &outsiders), request);
        let found = &assessed(&report, 0).exact_key;

        let rules = every_rule(&known, &outsiders);
        let allowed = || rules.iter().filter(|rule| rule.1 <= max_known_errors);
        let reach = allowed().filter(|rule| rule.2 <= budget).map(|rule| rule.0).max().unwrap();
        prop_assert_eq!(found.blocks_in_reach.at_least, reach);
        prop_assert_eq!(found.blocks_in_reach.at_most, reach);
        let cost = allowed().filter(|rule| rule.0 >= target).map(|rule| rule.2).min();
        let usable = outsiders.iter().filter(|t| t.key.is_some()).count();
        match &found.answer {
            Answer::DoesNotPass => prop_assert!(reach < target),
            Answer::OutsidersNotAssessed { outsiders_assigned } => {
                prop_assert!(reach >= target && usable == 0);
                prop_assert_eq!(*outsiders_assigned, outsiders.len());
            }
            Answer::TestOnFreshData(pass) | Answer::BoundIsUninformative(pass) => {
                prop_assert_eq!(pass.minimum, cost);
                prop_assert_eq!(pass.outsiders_usable.get(), usable);
            }
            Answer::NoUsableEvidence { .. } | Answer::Unresolved { .. } => {
                prop_assert!(false, "there is evidence, and small tables are always solved");
            }
        }
    }

    /// Input keys that tell the same trials apart are not solved again, only renamed.
    #[test]
    fn renamed_keys_give_the_same_report((known, outsiders) in random_trials()) {
        // This turns the order of the keys around.
        let other = |key: &str| format!("n{}", 9 - key[1..].parse::<usize>().unwrap());
        let views = vec![
            view("renamed@800", &known, &outsiders, other),
            // An extra split makes the solver solve the numbers on their own.
            view("solved@800", &known, &outsiders, |key| key.to_string()),
        ];
        let mut input = study(&known, &outsiders, views);
        if let Shows::Trials { trials, .. } = &mut input.views[1].shows {
            for view in trials.values_mut() {
                view.exact_key = view.exact_key.as_deref().map(other);
                view.input_key.clone_from(&view.exact_key);
            }
        }
        let report = run(&input, Request { target: 1, budget: 1, max_known_errors: 1 });
        let (renamed, solved) = (assessed(&report, 0), assessed(&report, 1));
        let numbers = |found: &Assessment| {
            let mut report = found.feature_vector.clone();
            // Which of several equally good rules is shown may depend on the names.
            for point in &mut report.frontier.curve {
                point.witness = None;
                point.known_errors = None;
            }
            report
        };
        let (mut a, mut b) = (numbers(renamed), numbers(solved));
        for report in [&mut a, &mut b] {
            if let Answer::TestOnFreshData(pass) | Answer::BoundIsUninformative(pass) =
                &mut report.answer
            {
                (pass.keys, pass.repeated_keys) = (0, 0);
            }
        }
        prop_assert_eq!(a, b);
    }

    #[test]
    fn a_report_survives_json((known, outsiders) in random_trials(), target in 1..3usize) {
        prop_assume!(known.iter().any(|t| t.block != "0"));
        let own_key = |key: &str| key.to_string();
        let views = ["z@1", "a@1"].map(|name| view(name, &known, &outsiders, own_key));
        let input = study(&known, &outsiders, views.into());
        let request = Request { target, budget: 1, max_known_errors: 1 };
        let report = run(&input, request);
        let json = serde_json::to_string(&report).unwrap();
        prop_assert!(json.find("z@1").unwrap() < json.find("a@1").unwrap());
        prop_assert_eq!(serde_json::from_str::<AuditReport>(&json).unwrap(), report);
    }
}

#[test]
fn a_view_without_evidence_does_not_explain_incomplete_blocks() {
    let agents = [("B", "b"), ("B", "b"), ("A", "a")];
    let mut known: Vec<Trial> = (0..4)
        .flat_map(|block| agents.map(|(label, key)| self::known(block, label, key)))
        .collect();
    known.pop();
    let outsiders = [outsider(Some("c"))];
    let mut blank = known.clone();
    blank.iter_mut().for_each(|trial| trial.key = None);
    let own_key = |key: &str| key.to_string();
    let views = vec![
        view("blank@800", &blank, &outsiders, own_key),
        view("counts@800", &known, &outsiders, own_key),
    ];
    let text = sentences(&run(&study(&known, &outsiders, views), STRICT));
    let line = "No rule can complete 1 of 4 blocks because known trials are missing, failed or \
                have no evidence (most often: slot_not_assigned).";
    assert!(text.contains(line), "{text}");
}

/// 100 blocks with two trials of each agent, who has 20 keys of its own. Outsiders use any of them.
fn agents_with_many_keys() -> (Vec<Trial>, Vec<Trial>) {
    let mut state = 1u64;
    let mut below = move |n: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % n
    };
    let mut known = Vec::new();
    for block in 0..100 {
        for (label, first) in [("A", 0), ("A", 0), ("B", 20), ("B", 20)] {
            known.push(self::known(block, label, first + below(20)));
        }
    }
    let outsiders = (0..100).map(|_| outsider(Some(&below(40).to_string())));
    (known, outsiders.collect())
}

#[test]
fn an_audit_answers_before_it_knows_the_minimum() {
    let (known, outsiders) = agents_with_many_keys();
    let input = one_view(&known, &outsiders);
    for (budget, passes) in [(44, false), (51, true)] {
        let request = Request {
            target: 33,
            budget,
            max_known_errors: 0,
        };
        let report = run_with(&input, request, 20_000_000).unwrap();
        let found = &assessed(&report, 0).exact_key;
        match (&found.answer, passes) {
            (Answer::DoesNotPass, false) => {}
            (Answer::TestOnFreshData(pass), true) => {
                assert_eq!(pass.minimum, None);
                assert!(pass.at_most <= budget);
            }
            (other, _) => panic!("{budget}: {other:?}"),
        }
        assert_eq!(found.frontier.curve[33].minimum, None);
    }
}
