//! The made-up studies: what is in them, and that their answers are what they say.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::fs;

use halbrand::demo::{
    archive, east_west, harness, study_toml, write, write_traces, Companion, DemoError,
    MadeUpStudy, NineAgents, Preset, Rhythms, DEFAULT_SEED, LARGEST_SEED,
};
use halbrand_anor::{parse_study_toml, sha256_hex, PlannedRole, TerminalStatus};
use halbrand_bundle::{Bundle, BundleError, Record};
use halbrand_check::{check, Effort, Report, Trial, Trials, Verdict};
use halbrand_traces::{plan_study, read_folder, Layout, ToolMap, CUTOFFS};
use halbrand_westfold::SplitRole;
use proptest::prelude::*;
use serde_json::json;

/// The beginning of a checksum of everything in a study.
fn digest(study: &MadeUpStudy) -> String {
    let everything = json!([
        study.revision,
        study.study_toml,
        study.assignments,
        study.observations,
        study.context,
        study.labels,
        study.splits,
        study.outcomes,
    ]);
    sha256_hex(everything.to_string().as_bytes())[..16].to_owned()
}

/// The actions of each trial.
fn actions(study: &MadeUpStudy) -> BTreeMap<&str, Vec<&str>> {
    let mut actions: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for event in &study.observations {
        let of_trial = actions.entry(event.trial_id.as_str()).or_default();
        assert_eq!(event.seq as usize, of_trial.len());
        of_trial.push(event.event_kind.as_str());
    }
    actions
}

/// Checks the tasks of a harness study that are asked for.
fn check_tasks(seed: u64, used: impl Fn(usize) -> bool) -> Report {
    let made = harness(seed).unwrap();
    let settings = parse_study_toml(&made.study_toml).unwrap();
    let mut events: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for event in made.observations {
        let of_trial = events.entry(event.trial_id.clone()).or_default();
        of_trial.push(event);
    }
    let runs = made.context.into_iter().zip(made.labels);
    let runs = runs.filter(|(context, _)| used(context.task_lineage[5..].parse().unwrap()));
    let trials = runs.map(|(context, label)| Trial {
        observations: events.remove(&context.trial_id).unwrap(),
        trial_id: context.trial_id,
        agent: label.target,
        harness: context.runner,
        harness_version: None,
        task: context.task_lineage.clone(),
        repeat_of: None,
        group: context.task_lineage,
        completed: true,
        score: None,
        cost_usd: None,
        source_granularity: context.source_granularity,
    });
    let trials = Trials {
        trials: trials.collect(),
        agents: settings.candidates,
        views: settings.views,
        cutoffs: settings.cutoffs_steps,
        unit: "steps".into(),
        extract: serde_json::from_value(json!(settings.extract)).unwrap(),
        tasks_held_back: 0,
        tasks_in_groups: None,
        seed,
    };
    check(trials.measure().unwrap(), Effort::default()).unwrap()
}

#[test]
fn studies_stay_the_same() {
    let few_tasks = Companion {
        fit_blocks: 6,
        test_blocks: 4,
        calibration_blocks: 3,
    };
    let two_runners = NineAgents {
        blocks: 4,
        runners: vec!["a".into(), "b".into()],
    };
    let made = [
        digest(&Companion::default().study()),
        digest(&few_tasks.study()),
        digest(&east_west()),
        digest(&NineAgents::default().study(DEFAULT_SEED).unwrap()),
        digest(&two_runners.study(5).unwrap()),
        digest(&archive(DEFAULT_SEED).unwrap()),
        digest(&harness(DEFAULT_SEED).unwrap()),
        digest(&harness(0).unwrap()),
    ];
    let expected = [
        "3efef6d993ccc390",
        "a1a9200719e63cda",
        "1f6fc6bd3ced7c1b",
        "e6b0854b236e2b9e",
        "63d6ec79203c5599",
        "150d31ba959f1c08",
        "9515e8b5796d8b3b",
        "fd1ab9bcfa511863",
    ];
    assert_eq!(made, expected);
}

#[test]
fn a_seed_changes_every_study_that_has_chance_in_it_and_no_other_takes_one() {
    for preset in Preset::ALL {
        let usual = preset.study(None).unwrap();
        assert_eq!(usual, preset.study(None).unwrap());
        assert!(usual.study_toml.contains("\nseed = 111\n"));
        if preset == Preset::Companion {
            let refused = preset.study(Some(DEFAULT_SEED)).unwrap_err();
            assert_eq!(
                refused.to_string(),
                "nothing in 'companion' is random, so a seed would change nothing; leave the seed \
                 out"
            );
            continue;
        }
        assert_eq!(usual, preset.study(Some(DEFAULT_SEED)).unwrap());
        let other = preset.study(Some(112)).unwrap();
        assert_ne!(usual.observations, other.observations);
        assert!(other.study_toml.contains("\nseed = 112\n"));
    }
    let archives = [1, 2].map(|seed| archive(seed).unwrap().observations);
    assert_ne!(archives[0], archives[1]);
}

#[test]
fn presets_are_found_by_name() {
    for preset in Preset::ALL {
        assert_eq!(preset.name().parse::<Preset>().unwrap(), preset);
        assert_eq!(preset.to_string(), preset.name());
    }
    assert_eq!(
        "Harness".parse::<Preset>().unwrap_err().to_string(),
        "there is no made-up study called 'Harness'; there are 'harness', 'companion', \
         'nine_agents'"
    );
}

#[test]
fn a_seed_must_fit_into_the_study_file() {
    let largest = study_toml(3, LARGEST_SEED).unwrap();
    assert_eq!(parse_study_toml(&largest).unwrap().seed, LARGEST_SEED);
    let too_large = LARGEST_SEED + 1;
    let folder = tempfile::tempdir().unwrap();
    let errors = [
        study_toml(3, too_large).unwrap_err(),
        harness(too_large).unwrap_err(),
        archive(too_large).unwrap_err(),
        write_traces(too_large, folder.path()).unwrap_err(),
    ];
    let refused =
        "a seed is a whole number from 0 to 9223372036854775807 (got 9223372036854775808)";
    assert_eq!(errors.map(|e| e.to_string()), [refused; 4]);
}

#[test]
fn a_study_file_lists_three_seven_or_nine_agents() {
    for agents in [3, 7, 9] {
        let settings = parse_study_toml(&study_toml(agents, 5).unwrap()).unwrap();
        assert_eq!(settings.candidates.len(), agents);
        assert_eq!(settings.candidates[agents - 1], format!("agent-0{agents}"));
        assert_eq!(
            (settings.primary.as_str(), settings.seed),
            ("path_v1@800", 5)
        );
    }
    assert_eq!(
        study_toml(4, 5).unwrap_err().to_string(),
        "a made-up study can list 3, 7 or 9 agents, not 4"
    );
}

#[test]
fn what_is_written_is_what_was_made() {
    fn stored<R: Record + PartialEq + Debug>(bundle: &Bundle, made: &[R]) {
        assert_eq!(bundle.records::<R>().unwrap(), made, "{}", R::FILE);
    }
    let folder = tempfile::tempdir().unwrap();
    for preset in Preset::ALL {
        let made = preset.study(None).unwrap();
        let bundle = write(preset, None, folder.path().join(preset.name())).unwrap();
        stored(&bundle, &made.assignments);
        stored(&bundle, &made.observations);
        stored(&bundle, &made.context);
        stored(&bundle, &made.labels);
        assert_eq!(!made.splits.is_empty(), preset == Preset::Companion);
        assert_eq!(!made.outcomes.is_empty(), preset == Preset::Harness);
        let has = |file| bundle.root().join(file).exists();
        assert_eq!(has("splits.parquet"), preset == Preset::Companion);
        assert_eq!(has("outcomes.parquet"), preset == Preset::Harness);
        if preset == Preset::Companion {
            stored(&bundle, &made.splits);
        }
        if preset == Preset::Harness {
            stored(&bundle, &made.outcomes);
        }
        let manifest = bundle.manifest().unwrap();
        assert_eq!(manifest.study_revision, made.revision);
        assert_eq!(manifest.scope, "research_only");
        let taken = write(preset, None, bundle.root()).unwrap_err();
        assert!(matches!(
            taken,
            DemoError::Bundle(BundleError::AlreadyAStudy(_))
        ));
    }
}

#[test]
fn companions_do_the_same_things_in_another_order() {
    let study = Companion::default().study();
    let roles = |role| study.splits.iter().filter(|s| s.role == role).count();
    let parts = [
        SplitRole::Fit,
        SplitRole::Test,
        SplitRole::OutsiderTest,
        SplitRole::Calibration,
        SplitRole::OutsiderDev,
        SplitRole::OutsiderCalibration,
    ];
    assert_eq!(parts.map(roles), [160, 80, 40, 80, 40, 40]);
    let actions = actions(&study);
    assert_eq!(actions["fit-00001/A/X"], ["point", "read", "open"]);
    assert_eq!(actions["fit-00001/B/X"], ["point", "open", "read"]);
    assert_eq!(actions["fit-00005/A/X"], ["point", "open", "read"]);
    assert_eq!(actions["fit-00005/B/Y"], ["point", "point", "read", "open"]);
    let mut usual = 0;
    for (trial, actions) in &actions {
        let reads_first = actions[actions.len() - 2..] == ["read", "open"];
        if trial.contains("/A/") || trial.contains("/B/") {
            usual += usize::from(reads_first == trial.contains("/A/"));
        }
    }
    assert_eq!(usual, 256, "80% of 320 runs");
}

#[test]
fn the_nine_agents_swap_their_first_two_actions_in_eight_percent_of_runs() {
    let (mut swapped, mut runs) = (0, 0);
    for seed in 0..10 {
        let study = NineAgents::default().study(seed).unwrap();
        assert_eq!(study.assignments.len(), 30 * 12 * 3);
        for (trial, actions) in actions(&study) {
            let parts: Vec<&str> = trial.split('/').collect();
            let runner: usize = parts[2].strip_prefix("runner-").unwrap().parse().unwrap();
            let (added, own) = actions.split_at(runner);
            assert!(added.iter().all(|action| *action == "point"));
            let usual = match parts[1] {
                "agent-01" => ["read", "open", "read"],
                "agent-05" => ["read", "scroll", "open"],
                "agent-09" => ["read", "wait", "open"],
                "agent-outsider-1" => ["wait", "scroll", "wait"],
                "agent-outsider-2" => ["scroll", "wait", "scroll"],
                _ => continue,
            };
            if own == [usual[1], usual[0], usual[2]] {
                assert!(!parts[1].contains("outsider"));
                swapped += 1;
            } else {
                assert_eq!(own, usual);
            }
            runs += usize::from(!parts[1].contains("outsider"));
        }
    }
    assert_eq!(runs, 2700);
    // 216 are expected, with a standard deviation of 14.
    assert!((160..=272).contains(&swapped), "{swapped}");
}

#[test]
fn everybody_in_the_archive_can_withdraw() {
    let study = archive(DEFAULT_SEED).unwrap();
    assert_eq!(study.assignments.len(), 7 * 12 * 2 + 1);
    let people = study.assignments.iter().map(|a| a.participant_id.clone());
    let people: BTreeSet<_> = people.map(Option::unwrap).collect();
    assert_eq!(people.len(), 7);
    let timed_out = study.assignments.last().unwrap();
    assert_eq!(timed_out.terminal_status, TerminalStatus::TimedOut);
    assert_eq!(timed_out.planned_role, PlannedRole::Known);
    assert!(!actions(&study).contains_key(&*timed_out.trial_id));
    let folder = tempfile::tempdir().unwrap();
    study.write(folder.path().join("archive.hb")).unwrap();
}

#[test]
fn the_harness_explains_one_pair_and_not_another() {
    for seed in [DEFAULT_SEED, 0, 1] {
        // All tasks, and as many as a plan leaves for the check.
        let all = check_tasks(seed, |_| true);
        let some = check_tasks(seed, |task| !(task + seed as usize).is_multiple_of(3));
        for report in [all, some] {
            assert_eq!(report.comparisons.len(), 6);
            let verdict = |pair: [&str; 2]| {
                let found = report.comparisons.iter().find(|c| c.agents == pair);
                found.unwrap().verdict
            };
            let careful_and_quick = verdict(["careful", "quick"]);
            assert_eq!(careful_and_quick, Verdict::Holds, "seed {seed}");
            let twins = verdict(["twin-a", "twin-b"]);
            assert_eq!(twins, Verdict::DependsOnHarness, "seed {seed}");
        }
    }
}

#[test]
fn runs_in_the_harness_study_are_believable() {
    let study = harness(DEFAULT_SEED).unwrap();
    assert_eq!(study.assignments.len(), 60 * 2 * 4);
    let actions = actions(&study);
    let steps_before_editing = |agent: &str| {
        let runs = actions.iter().filter(|(id, _)| id.ends_with(agent));
        let steps = runs.map(|(_, run)| run.iter().position(|a| *a == "edit").unwrap());
        steps.sum::<usize>() as f64 / 120.0
    };
    assert!(steps_before_editing("careful") > 9.0);
    assert!(steps_before_editing("quick") < 3.0);
    for (id, run) in &actions {
        assert!((3..=43).contains(&run.len()), "{id}: {} steps", run.len());
    }
    let solved = study.outcomes.iter().filter(|o| o.solved == Some(true));
    assert!((180..340).contains(&solved.count()));
    for outcome in &study.outcomes {
        let cents = 100.0 * outcome.cost_usd.unwrap() / actions[&*outcome.trial_id].len() as f64;
        assert!((1.99..=4.01).contains(&cents), "{cents} cents for a step");
        assert_eq!(outcome.score, None);
    }
}

#[test]
fn traces_of_the_harness_study_import_as_the_same_study() {
    let folder = tempfile::tempdir().unwrap();
    let traces = folder.path().join("traces");
    assert_eq!(write_traces(5, &traces).unwrap(), 480);
    let found = read_folder(&traces, &Layout::default(), &ToolMap::default()).unwrap();
    let imported = plan_study(&found, &BTreeSet::new(), &CUTOFFS).unwrap();
    assert_eq!(imported.report.warnings, [""; 0]);
    let study = harness(5).unwrap();
    assert_eq!(
        study.study_toml.replace("seed = 5\n", ""),
        imported.study_toml
    );

    let actions = actions(&study);
    let runs = study.context.iter().zip(&study.labels).zip(&study.outcomes);
    let made: BTreeMap<_, _> = runs
        .map(|((context, label), outcome)| {
            let id = context.trial_id.as_str();
            let run = [&context.runner, &label.target, &context.task_lineage];
            let ended = (outcome.solved, outcome.cost_usd, outcome.score);
            (id, (run, ended, actions[id].clone()))
        })
        .collect();
    let read: BTreeMap<_, _> = imported
        .trials
        .iter()
        .map(|t| {
            let ended = t.outcome.unwrap();
            let ended = (ended.solved, ended.cost_usd, ended.score);
            let steps: Vec<_> = t.actions.iter().map(|(_, a)| a.as_str()).collect();
            (
                &*t.trial_id,
                ([&t.harness, &t.agent, &t.task], ended, steps),
            )
        })
        .collect();
    assert_eq!(made, read);
}

#[test]
fn traces_go_only_into_an_empty_folder() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("notes.txt");
    fs::write(&file, "mine").unwrap();
    let refused = write_traces(5, folder.path()).unwrap_err().to_string();
    assert!(refused.ends_with("already exists and is not an empty folder"));
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    let no_folder = write_traces(5, &file).unwrap_err();
    assert!(matches!(no_folder, DemoError::Io { .. }));
}

/// The comparisons of [`Rhythms`], with every sample written out.
fn rhythms(people: i64, min_samples: usize, shift: i64, dev: bool) -> Vec<(bool, Option<i64>)> {
    let median = |samples: &[i64]| samples[samples.len() / 2];
    let profile = |person: i64| {
        let center = 60 + (7 * person + if dev { 3 } else { 0 }) % 31;
        median(&[center - 2, center, center + 1])
    };
    let mut compared = Vec::new();
    for enrolled in 0..people {
        for person in [enrolled, (enrolled + 1) % people] {
            let today = (5 * person + if dev { 2 } else { 1 }) % 9 - 4;
            let usual = profile(person) + today + shift;
            let mut samples = vec![usual - 1, usual, usual + 1];
            if person % 11 == 0 {
                samples.truncate(1);
            }
            let distance = (median(&samples) - profile(enrolled)).abs();
            let enough = samples.len() >= min_samples;
            compared.push((person == enrolled, enough.then_some(distance)));
        }
    }
    compared
}

proptest! {
    #[test]
    fn people_are_compared_as_if_every_sample_was_written_out(
        people in 0_usize..80,
        min_samples in 0_usize..5,
        shift in -50_i32..50,
    ) {
        let made = Rhythms { people, min_samples, shift }.compare();
        let written = |shift, dev| rhythms(people as i64, min_samples, shift, dev);
        prop_assert_eq!(&made.dev_familiar, &written(0, true));
        prop_assert_eq!(&made.dev_shifted, &written(shift.into(), true));
        prop_assert_eq!(&made.eval_familiar, &written(0, false));
        prop_assert_eq!(&made.eval_shifted, &written(shift.into(), false));
        prop_assert_eq!((made.assigned_pairs, made.assigned_nonmates), (people, 2 * people));

        let mut genuine = BTreeMap::new();
        let mut nonmates = BTreeMap::new();
        for (i, (a, b)) in made.dev_familiar.iter().zip(&made.dev_shifted).enumerate() {
            let person = i / 2;
            if let (true, Some(before), Some(after)) = (a.0, a.1, b.1) {
                genuine.insert(person.to_string(), [before, after]);
            }
            if !a.0 {
                nonmates.extend(a.1.map(|d| (format!("{person}/0"), d)));
                nonmates.extend(b.1.map(|d| (format!("{person}/1"), d)));
            }
        }
        prop_assert_eq!(made.gap_genuine, genuine);
        prop_assert_eq!(made.gap_nonmates, nonmates);
    }
}
