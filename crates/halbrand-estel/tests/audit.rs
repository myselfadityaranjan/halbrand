//! The audit against a reference that tries every rule, and its answers on small studies.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_estel::audit::{
    audit, why_unusable, Answer, Assessment, AuditInput, AuditReport, Choice, Decision, InputKind,
    Pass, PlannedTrial, Request, Shows, ShuffleCheck, SolverSettings, TrialView, ViewInput,
    ViewReport,
};
use halbrand_estel::{EstelError, Limits};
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
        }),
    };
    assert_eq!(choice(&report).pass, expected);
    assert_eq!(choice(&report).input, InputKind::FeatureVector);
    let frontier = &assessed(&report, 0).feature_vector.frontier;
    // Two keys are fewer than ten blocks.
    assert_eq!(frontier.width, 2);
    for point in &frontier.curve {
        assert_eq!(
            point.witness.is_some(),
            point.target == 8,
            "one example is enough"
        );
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
    let text = report.to_string();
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
    input.known[3].dropped_events = 2;
    let report = run(&input, STRICT);
    let incomplete = &assessed(&report, 0).evidence.incomplete_blocks;
    assert_eq!(incomplete["0"], ["error:k0"]);
    assert_eq!(incomplete["1"], ["dropped_2_events:k3"]);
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
    assert!(report.to_string().contains(line), "{report}");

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
        !report.to_string().contains("could not be used"),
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
        Answer::Unresolved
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
Could any model name these agents? 20 development trials of known agents in 10 blocks, 2 of outsiders.
Asked for 8 complete blocks, with at most 1 outsider named and 0 known trials given a wrong name.

counts@800 is worth a test on fresh data: some rule that reads its numbers does what was asked.
  It completes 8 of 10 blocks and names 1 of 2 usable outsiders. Models to try: logistic.
  A pass only means that failure is not certain. It does not promise a good model.
  None of 19 tables with shuffled names passes. Of the 2 keys that the rule names, 2 occur in more than one block.

View             Blocks in reach  Outsiders to name  Known used  Outsiders used  Answer
counts@800       10 of 10         1                  20 of 20    2 of 2          test on fresh data
order@800        0 of 10          impossible         20 of 20    2 of 2          does not pass
  its exact key  10 of 10         1                  20 of 20    2 of 2          test on fresh data

A block is in reach if some rule names all of its trials correctly within these limits.
Outsiders to name: the fewest for 8 complete blocks.

Warning: Agent A never ran in harness Y.";
    assert_eq!(text, expected);
}

#[test]
fn many_views_are_cut_off_with_a_note() {
    let known = steady_agents(2);
    let name = |i| view(&format!("v@{i}"), &known, &[], |key| key.to_string());
    let input = study(&known, &[], (0..40).map(name).collect());
    let text = run(&input, STRICT).to_string();
    assert!(text.lines().count() <= 30, "{text}");
    assert!(text.contains("... and 24 more rows in the full report"));
    let answer = "The known agents can be told apart with v@0, v@1, v@2 and 37 more, but no \
                  outsider could be used.";
    assert!(text.contains(answer), "{text}");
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
            Answer::Unresolved => prop_assert!(false, "small tables are always solved"),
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
