//! What a withdrawal reaches, and what a deletion leaves.

mod common;

use std::fs;
use std::path::Path;

use common::{
    assignment, context, empty_study, files, full_study, label, lay_out, names, observation,
    outcome, small_study, split,
};
use halbrand_anor::{AssignmentRecord, OutcomeRecord, TerminalStatus};
use halbrand_bundle::{Bundle, BundleError, Trust, TABLE_FILES};
use halbrand_westfold::{SplitRole, TrialSplitRow};
use proptest::prelude::*;

/// Every trial that the file of a table still names.
fn trials_on_disk(bundle: &Bundle) -> Vec<(&'static str, Vec<String>)> {
    fn trials<R: halbrand_bundle::Record>(bundle: &Bundle) -> (&'static str, Vec<String>) {
        let table = bundle.table::<R>().unwrap();
        let mut trials: Vec<String> = table
            .texts("trial_id")
            .unwrap()
            .iter()
            .map(|id| id.unwrap().to_owned())
            .collect();
        trials.dedup();
        (R::FILE, trials)
    }
    vec![
        trials::<AssignmentRecord>(bundle),
        trials::<halbrand_anor::ObservationRecord>(bundle),
        trials::<halbrand_anor::ContextRecord>(bundle),
        trials::<halbrand_anor::LabelRecord>(bundle),
        trials::<TrialSplitRow>(bundle),
        trials::<OutcomeRecord>(bundle),
    ]
}

#[test]
fn a_withdrawal_blocks_what_was_made_from_it() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.revoke("person-1", "asked").unwrap();
    assert!(bundle
        .read_model("m")
        .unwrap_err()
        .to_string()
        .contains("revoked"));
    assert_eq!(bundle.read_report("r.json").unwrap(), "{}\n");
    let impact = bundle.revoke("t2", "asked").unwrap().impact;
    assert_eq!(impact.tainted_artifacts, ["report/r.json"]);
    assert!(bundle
        .read_report("r.json")
        .unwrap_err()
        .to_string()
        .contains("revoked"));
    assert!(bundle.has_report("r.json").unwrap());
    assert!(!bundle.has_report("other.json").unwrap());
}

/// Otherwise the model of someone who withdrew stays in use for as long as the table is damaged.
#[test]
fn a_withdrawal_takes_effect_even_if_a_table_cannot_be_read() {
    type Lose = fn(&Path);
    let damage: Lose = |file| fs::write(file, "PAR1").unwrap();
    let remove: Lose = |file| fs::remove_file(file).unwrap();
    let (_folder, bundle) = empty_study();
    full_study(&bundle);
    let whole = files(bundle.root());
    for file in TABLE_FILES {
        for (way, lose) in [("damaged", damage), ("missing", remove)] {
            for id in ["t1", "person-1"] {
                let case = format!("{way} {file}, {id}");
                lay_out(bundle.root(), &whole);
                lose(&bundle.root().join(file));
                let before = files(bundle.root());
                let withdrawn = bundle.revoke(id, "asked");
                if file == "assignments.parquet" && id == "person-1" {
                    // Nothing else says whose trials these are.
                    let expected = "no trial, participant or artifact called 'person-1', but \
                                    Halbrand could not read assignments.parquet; repair that and \
                                    withdraw it again";
                    assert_eq!(withdrawn.unwrap_err().to_string(), expected, "{case}");
                    assert_eq!(files(bundle.root()), before, "{case}");
                    continue;
                }
                let withdrawn = withdrawn.unwrap();
                assert_eq!(withdrawn.not_searched, [file], "{case}");
                let reached = withdrawn.impact.tainted_artifacts;
                assert!(reached.contains(&"model/m".to_owned()), "{case}");
                let error = bundle.read_model("m").unwrap_err().to_string();
                assert!(error.contains("revoked"), "{case}: {error}");
                // Nobody can take the rows out of a table that cannot be read.
                let error = bundle.delete_withdrawn().unwrap_err().to_string();
                assert!(error.starts_with(file), "{case}: {error}");
            }
        }
    }
}

#[test]
fn a_trial_that_only_a_damaged_table_may_name_is_not_withdrawn() {
    let (_folder, bundle) = empty_study();
    full_study(&bundle);
    for file in ["labels.parquet", "outcomes.parquet"] {
        fs::write(bundle.root().join(file), "PAR1").unwrap();
    }
    assert_eq!(
        bundle.revoke("t9", "asked").unwrap_err().to_string(),
        "no trial, participant or artifact called 't9', but Halbrand could not read \
         labels.parquet, outcomes.parquet; repair that and withdraw it again"
    );
    // One that a table names is known, whatever else cannot be read.
    let mut events = vec![observation("t1", 0), observation("t2", 0)];
    events.push(observation("t8", 0));
    bundle.write_observations(&events).unwrap();
    let withdrawn = bundle.revoke("t8", "asked").unwrap();
    assert_eq!(
        withdrawn.not_searched,
        ["labels.parquet", "outcomes.parquet"]
    );
    assert!(bundle.ensure_permitted("t8").is_err());
}

/// A study in which the ledger knows of `person-1`, but not that `t3` is theirs too.
fn with_a_trial_that_the_ledger_does_not_know(bundle: &Bundle) -> Vec<AssignmentRecord> {
    small_study(bundle);
    bundle.revoke("t2", "asked").unwrap();
    let trials = vec![
        assignment("t1", Some("person-1")),
        assignment("t2", Some("person-2")),
        assignment("t3", Some("person-1")),
    ];
    bundle.write_assignments(&trials).unwrap();
    bundle.write_model("n", "{}\n", &names(&["t3"])).unwrap();
    trials
}

#[test]
fn a_withdrawal_reaches_the_other_trials_of_the_person_once_the_assignments_are_repaired() {
    let withdraw = |bundle: &Bundle| {
        let withdrawn = bundle.revoke("person-1", "asked").unwrap();
        assert_eq!(withdrawn.not_searched, ["assignments.parquet"]);
        assert_eq!(withdrawn.impact.tainted_artifacts, ["model/m", "t1"]);
        assert!(bundle.read_model("n").is_ok());
    };
    let (_folder, bundle) = empty_study();
    let trials = with_a_trial_that_the_ledger_does_not_know(&bundle);
    let table = bundle.root().join("assignments.parquet");
    fs::write(&table, "PAR1").unwrap();
    withdraw(&bundle);
    bundle.write_assignments(&trials).unwrap();
    assert!(bundle.read_model("n").is_err());
    assert_eq!(
        bundle.withdrawn_trials().unwrap(),
        names(&["t1", "t2", "t3"])
    );

    // Someone can also put the old file back.
    let (_folder, bundle) = empty_study();
    with_a_trial_that_the_ledger_does_not_know(&bundle);
    let table = bundle.root().join("assignments.parquet");
    let whole = fs::read(&table).unwrap();
    fs::remove_file(&table).unwrap();
    withdraw(&bundle);
    fs::write(&table, whole).unwrap();
    let deleted = bundle.delete_withdrawn().unwrap();
    assert_eq!(deleted.trials, 3);
    assert_eq!(deleted.artifacts, ["model/m", "model/n", "report/r.json"]);
    assert!(!bundle.root().join("model/n.json").exists());
}

#[test]
fn a_withdrawal_reaches_what_a_program_registered_itself() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let made_from = |trial: &str| {
        bundle
            .register("my/chart.svg", "chart", &names(&[trial]))
            .unwrap();
    };
    made_from("t2");
    made_from("t1");
    let stored = bundle.ledger().unwrap();
    let node = stored.graph.get("my/chart.svg").unwrap();
    assert_eq!(
        (node.kind.as_str(), &node.parents[..]),
        ("chart", &["t1".to_owned()][..])
    );
    let impact = bundle.revoke("t1", "asked").unwrap().impact;
    assert_eq!(impact.tainted_artifacts, ["model/m", "my/chart.svg"]);
}

#[test]
fn deleting_withdrawn_trials_leaves_no_trace_of_the_person() {
    let (_folder, bundle) = empty_study();
    full_study(&bundle);
    let mut trials = [
        assignment("t1", Some("person-1")),
        assignment("t2", Some("person-2")),
    ];
    (trials[0].started_ms, trials[0].dropped_events) = (1_700_000_000_000, 3);
    bundle.write_assignments(&trials).unwrap();
    bundle.revoke("person-1", "asked").unwrap();
    assert_eq!(bundle.withdrawn_trials().unwrap(), names(&["t1"]));
    bundle.delete_withdrawn().unwrap();

    let tables = bundle.tables().unwrap();
    let gone = AssignmentRecord {
        terminal_status: TerminalStatus::Interrupted,
        reason: Some("withdrawn".into()),
        ..assignment("t1", None)
    };
    assert_eq!(
        tables.assignments,
        [gone, assignment("t2", Some("person-2"))]
    );
    assert_eq!(tables.observations.trials().collect::<Vec<_>>(), ["t2"]);
    assert_eq!(tables.context, [context("t2")]);
    assert_eq!(tables.labels, [label("t2", "B")]);
    assert_eq!(tables.outcomes, [outcome("t2")]);
    for (name, bytes) in files(bundle.root()) {
        let mentions = bytes.windows(8).any(|w| w == b"person-1");
        // The ledger still says who withdrew, so that nobody adds the data again.
        assert_eq!(mentions, name == "withdrawal_ledger.json", "{name}");
    }
}

/// A trial whose row was dropped from the assignments still has data in other tables.
#[test]
fn a_withdrawal_reaches_trials_that_are_not_assigned_any_more() {
    let drop_t1 = |bundle: &Bundle| {
        let only_t2 = [assignment("t2", Some("person-2"))];
        bundle.write_assignments(&only_t2).unwrap();
    };
    let withdraw = |bundle: &Bundle, id: &str| _ = bundle.revoke(id, "asked").unwrap();
    // Who withdraws, and whether that is before the row is dropped.
    for (id, first) in [("t1", true), ("t1", false), ("person-1", false)] {
        let case = format!("{id}, {first}");
        let (_folder, bundle) = empty_study();
        full_study(&bundle);
        if first {
            withdraw(&bundle, id);
        }
        drop_t1(&bundle);
        if !first {
            withdraw(&bundle, id);
        }
        assert_eq!(bundle.withdrawn_trials().unwrap(), names(&["t1"]), "{case}");
        assert!(bundle.read_model("m").is_err(), "{case}");
        let deleted = bundle.delete_withdrawn().unwrap();
        assert_eq!((deleted.trials, deleted.artifacts.len()), (1, 1), "{case}");
        for (file, trials) in trials_on_disk(&bundle) {
            assert_eq!(trials, ["t2"], "{case}: {file}");
        }
        assert_eq!(deleted.kept.len(), 1, "{:?}", deleted.kept);
        assert!(deleted.kept[0].starts_with("withdrawal_ledger.json keeps every withdrawn ID"));
    }
}

#[test]
fn a_trial_that_was_never_assigned_can_be_withdrawn() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.write_outcomes(&[outcome("o")]).unwrap();
    bundle
        .write_splits(&[split("s", "g", SplitRole::Fit)], None)
        .unwrap();
    bundle.write_observations(&[observation("e", 0)]).unwrap();
    bundle.write_context(&[context("c")]).unwrap();
    bundle
        .write_labels(&[label("l", "A")], Trust::default())
        .unwrap();
    for trial in ["o", "s", "e", "c", "l"] {
        bundle.revoke(trial, "asked").unwrap();
    }
    assert_eq!(
        bundle.withdrawn_trials().unwrap(),
        names(&["o", "s", "e", "c", "l"])
    );
    assert_eq!(bundle.delete_withdrawn().unwrap().trials, 5);
    for (file, trials) in &trials_on_disk(&bundle)[1..] {
        assert!(trials.is_empty(), "{file}: {trials:?}");
    }
    let error = bundle.revoke("nobody", "asked").unwrap_err();
    assert_eq!(
        error.to_string(),
        "no trial, participant or artifact called 'nobody'"
    );
}

#[test]
fn a_trial_that_is_added_after_its_person_withdrew_is_withdrawn() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.revoke("person-1", "asked").unwrap();
    let trials = [
        assignment("t1", Some("person-1")),
        assignment("t2", Some("person-2")),
        assignment("late", Some("person-1")),
    ];
    bundle.write_assignments(&trials).unwrap();
    assert_eq!(bundle.withdrawn_trials().unwrap(), names(&["late", "t1"]));
}

#[test]
fn trials_stay_withdrawn_when_a_second_person_withdraws() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.revoke("person-1", "asked").unwrap();
    bundle.delete_withdrawn().unwrap();
    bundle.revoke("person-2", "asked").unwrap();
    assert_eq!(bundle.withdrawn_trials().unwrap(), names(&["t1", "t2"]));
}

#[test]
fn a_withdrawn_trial_that_is_given_to_someone_else_stays_withdrawn() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let withdrawn = || {
        let contents = bundle.load().unwrap();
        assert_eq!(contents.withdrawn, bundle.withdrawn_trials().unwrap());
        contents.withdrawn
    };
    let trials = |of_first: &str| {
        let trials = [
            assignment("t1", Some(of_first)),
            assignment("t2", Some("person-2")),
        ];
        bundle.write_assignments(&trials).unwrap();
    };
    // Rows that say nothing new change nothing else.
    let before = bundle.ledger().unwrap();
    trials("person-1");
    assert_eq!(bundle.ledger().unwrap(), before);
    assert_eq!(withdrawn(), names(&[]));

    bundle.revoke("person-1", "asked").unwrap();
    trials("jane");
    assert_eq!(withdrawn(), names(&["t1"]));
    // A trial can be withdrawn without its person.
    bundle.revoke("t2", "asked").unwrap();
    assert_eq!(withdrawn(), names(&["t1", "t2"]));
    assert!(bundle.ensure_permitted("jane").is_ok());
    assert!(bundle.ensure_permitted("person-2").is_ok());
}

/// Nothing links a deleted trial to its person any more, so it has to stand for itself.
#[test]
fn a_deleted_trial_cannot_come_back() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.revoke("person-1", "asked").unwrap();
    bundle.delete_withdrawn().unwrap();
    bundle
        .register("t1", "trial", &names(&["person-3"]))
        .unwrap();
    let trials = [
        assignment("t1", Some("person-3")),
        assignment("t2", Some("person-2")),
    ];
    bundle.write_assignments(&trials).unwrap();
    assert_eq!(bundle.withdrawn_trials().unwrap(), names(&["t1"]));
    bundle.revoke("person-1", "asked again").unwrap();
    bundle.revoke("t1", "asked again").unwrap();
    assert_eq!(bundle.withdrawn_trials().unwrap(), names(&["t1"]));
}

/// Only the ledger still knows such a trial, and it knew whose it was.
#[test]
fn a_deletion_forgets_whose_trial_it_was_even_if_no_table_names_the_trial() {
    let (_folder, bundle) = empty_study();
    let two = [
        assignment("t1", Some("person-1")),
        assignment("t2", Some("person-2")),
    ];
    bundle.write_assignments(&two).unwrap();
    bundle.write_assignments(&two[1..]).unwrap();
    let parents = |trial: &str| {
        let ledger = bundle.ledger().unwrap();
        ledger.graph.get(trial).unwrap().parents.clone()
    };
    assert_eq!(parents("t1"), ["person-1"]);
    bundle.revoke("person-1", "asked").unwrap();
    let deleted = bundle.delete_withdrawn().unwrap();
    assert_eq!(deleted.trials, 0);
    assert_eq!(parents("t1"), [""; 0]);
    assert!(bundle.ledger().unwrap().is_withdrawn("t1"));
    let error = bundle.write_assignments(&two).err();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(bundle.withdrawn_trials().unwrap(), names(&["t1"]));
}

#[test]
fn a_withdrawal_goes_by_the_person_that_the_assignments_name_now() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.revoke("person-2", "asked").unwrap();
    let trials = [
        assignment("t1", Some("jane")),
        assignment("t2", Some("person-2")),
    ];
    bundle.write_assignments(&trials).unwrap();
    assert!(bundle.read_model("m").is_ok());
    let impact = bundle.revoke("jane", "asked").unwrap().impact;
    assert_eq!(impact.tainted_artifacts, ["model/m", "t1"]);
    assert!(bundle.read_model("m").is_err());
    let error = bundle.revoke("person-1", "asked").unwrap_err();
    assert!(matches!(error, BundleError::NothingToWithdraw { .. }));
}

/// The reason can hold a name or an address, and so can that of an excluded trial.
#[test]
fn a_deletion_keeps_no_reason_and_no_link_to_the_person() {
    let (_folder, bundle) = empty_study();
    full_study(&bundle);
    let why = "jane@example.org moved to 5 Hill Rd";
    let mut splits = bundle.records::<TrialSplitRow>().unwrap();
    for (split, trial) in splits.iter_mut().zip(["t1", "t2"]) {
        split.excluded_reason = Some(format!("{trial} {why}"));
    }
    bundle.write_splits(&splits, None).unwrap();
    bundle.revoke("t1", why).unwrap();
    let error = bundle.read_model("m").unwrap_err().to_string();
    assert_eq!(
        error,
        "'model/m' has been revoked and cannot be used: it was withdrawn, or made from something \
         that was"
    );
    let deleted = bundle.delete_withdrawn().unwrap();

    let contains =
        |bytes: &[u8], text: &str| bytes.windows(text.len()).any(|w| w == text.as_bytes());
    for (name, bytes) in files(bundle.root()) {
        assert!(!contains(&bytes, "t1 jane"), "{name}");
        assert!(!contains(&bytes, "person-1"), "{name}");
        assert_eq!(contains(&bytes, "jane"), name == "splits.parquet", "{name}");
    }
    splits[0].excluded_reason = Some("withdrawn".into());
    assert_eq!(bundle.records::<TrialSplitRow>().unwrap(), splits);
    let ledger = bundle.ledger().unwrap();
    assert!(ledger.is_withdrawn("t1") && !ledger.is_withdrawn("t2"));
    assert_eq!(ledger.graph.get("t1").unwrap().parents, [""; 0]);
    assert_eq!(ledger.audit_log[0].affected_artifacts, ["model/m"]);
    let deletion = &ledger.audit_log[1];
    let is_about = [&*deletion.record_id, &*deletion.reason, &*deletion.action];
    assert_eq!(
        is_about,
        ["*", "delete_withdrawn", "deleted_data_of_1_trials"]
    );
    assert_eq!(deletion.affected_artifacts, deleted.artifacts);
    assert_eq!(
        deleted.kept,
        [
            "assignments.parquet keeps the ID, block, role and source revision of the deleted \
             trial, so that the block still counts as incomplete",
            "splits.parquet keeps the group and the role of the deleted trial",
            "withdrawal_ledger.json keeps every withdrawn ID, but no reason and not whose trial \
             it was, so that nobody adds the data again",
        ]
    );
}

/// A trial of the person can have lost its row in one table or in all of them before that.
#[test]
fn after_a_deletion_the_ledger_links_no_trial_to_its_person() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let mut trials = ["t1", "t2", "unassigned", "gone"].map(|t| assignment(t, Some("jane")));
    trials[1].participant_id = Some("person-2".into());
    bundle.write_assignments(&trials).unwrap();
    bundle.write_assignments(&trials[..2]).unwrap();
    let events = ["t1", "t2", "unassigned"].map(|trial| observation(trial, 0));
    bundle.write_observations(&events).unwrap();
    let withdrawn = bundle.revoke("jane", "asked").unwrap().impact;
    assert_eq!(
        withdrawn.tainted_artifacts,
        ["gone", "model/m", "t1", "unassigned"]
    );
    let deleted = bundle.delete_withdrawn().unwrap();
    assert_eq!(deleted.trials, 2);

    let ledger = bundle.ledger().unwrap();
    assert_eq!(ledger.graph.descendants("jane"), [""; 0]);
    for trial in ["t1", "unassigned", "gone"] {
        assert_eq!(ledger.graph.get(trial).unwrap().parents, [""; 0], "{trial}");
        assert!(ledger.is_withdrawn(trial), "{trial}");
    }
    let log = ledger.audit_log.iter();
    let log: Vec<_> = log
        .map(|entry| (entry.record_id.as_str(), entry.affected_artifacts.join(" ")))
        .collect();
    let deletion = ("*", "model/m".to_owned());
    assert_eq!(log, [("jane", "model/m".to_owned()), deletion]);
}

/// The manifest lists the trials of the first test.
#[test]
fn a_deletion_says_if_the_first_test_still_names_the_trial() {
    let was_kept = |tested: &str, is_dropped: bool| {
        let (_folder, bundle) = empty_study();
        small_study(&bundle);
        let split = split(tested, "g", SplitRole::Test);
        bundle.write_splits(&[split], None).unwrap();
        bundle.record_test_opening(&names(&["m"])).unwrap();
        bundle.revoke("t1", "asked").unwrap();
        if is_dropped {
            bundle.write_splits(&[], None).unwrap();
            let left = [assignment("t2", Some("person-2"))];
            bundle.write_assignments(&left).unwrap();
        }
        let kept = bundle.delete_withdrawn().unwrap().kept;
        let of_test = "manifest.json keeps the IDs of the trials that were in the first test";
        kept.iter().any(|line| line == of_test)
    };
    assert!(was_kept("t1", false) && was_kept("t1", true));
    assert!(!was_kept("t2", false) && !was_kept("t2", true));
}

/// Someone can delete a model by hand first.
#[test]
fn a_deletion_goes_on_if_a_file_is_gone_already() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    bundle.revoke("t1", "asked").unwrap();
    std::fs::remove_file(bundle.root().join("model/m.json")).unwrap();
    let deleted = bundle.delete_withdrawn().unwrap();
    assert_eq!(
        (deleted.trials, deleted.artifacts),
        (1, vec!["model/m".to_owned()])
    );
    let labels = bundle.tables().unwrap().labels;
    assert_eq!(labels, [label("t2", "B")]);
}

#[test]
fn a_deletion_without_a_withdrawal_keeps_everything() {
    let (_folder, bundle) = empty_study();
    full_study(&bundle);
    let tables = || {
        let mut files = files(bundle.root());
        files.retain(|name, _| name.ends_with(".parquet"));
        files
    };
    let before = tables();
    let deleted = bundle.delete_withdrawn().unwrap();
    assert_eq!((deleted.trials, deleted.artifacts.len()), (0, 0));
    assert_eq!(deleted.kept, [""; 0]);
    assert!(before.len() == 6 && tables() == before);
}

/// Otherwise nobody could repair the study.
#[test]
fn a_damaged_table_of_assignments_can_be_written_again() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    std::fs::write(bundle.root().join("assignments.parquet"), "x").unwrap();
    let trials = [assignment("t1", None), assignment("t2", None)];
    bundle.write_assignments(&trials).unwrap();
    assert_eq!(bundle.records::<AssignmentRecord>().unwrap(), trials);
}

#[derive(Debug, Clone)]
enum Step {
    Assign(Vec<Option<(usize, bool)>>),
    Withdraw(usize),
    WithdrawPerson(usize),
    Delete,
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    // For each of four trials: its person, if it is assigned, and whether the row says so.
    let person = prop::option::weighted(0.7, (0..3_usize, prop::bool::weighted(0.9)));
    let step = prop_oneof![
        2 => prop::collection::vec(person, 4).prop_map(Step::Assign),
        1 => (0..4_usize).prop_map(Step::Withdraw),
        2 => (0..3_usize).prop_map(Step::WithdrawPerson),
        1 => Just(Step::Delete),
    ];
    prop::collection::vec(step, 1..8)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Compares the ledger with a simple list of who had which trial, and who withdrew.
    #[test]
    fn whatever_happens_no_withdrawn_trial_is_used(steps in steps()) {
        let (_folder, bundle) = empty_study();
        let trial = |i: usize| format!("t{i}");
        let person = |i: usize| format!("p{i}");
        let events: Vec<_> = (0..4).map(|i| observation(&trial(i), 0)).collect();
        bundle.write_observations(&events).unwrap();

        // Who made each trial according to its last row, and what was withdrawn or deleted.
        let (mut last, mut assigned) = ([None; 4], [false; 4]);
        let (mut trials, mut people, mut deleted) = ([false; 4], [false; 3], [false; 4]);
        for step in steps {
            match step {
                Step::Assign(rows) => {
                    let mut records = vec![];
                    for (i, row) in rows.iter().enumerate() {
                        let Some((who, named)) = row else { continue };
                        last[i] = named.then_some(*who);
                        records.push(assignment(&trial(i), last[i].map(person).as_deref()));
                    }
                    if bundle.write_assignments(&records).is_ok() {
                        assigned = std::array::from_fn(|i| rows[i].is_some());
                    } else {
                        prop_assert!(records.is_empty());
                    }
                }
                Step::Withdraw(i) => {
                    bundle.revoke(&trial(i), "asked").unwrap();
                    trials[i] = true;
                }
                Step::WithdrawPerson(i) => {
                    let is_known = bundle.revoke(&person(i), "asked").is_ok();
                    let has_trial = (0..4).any(|t| last[t] == Some(i) && !trials[t]);
                    prop_assert!(is_known || !has_trial);
                    people[i] |= is_known;
                }
                Step::Delete => {
                    bundle.delete_withdrawn().unwrap();
                    deleted = trials;
                    // Nothing says any more whose the withdrawn trials were.
                    let ledger = bundle.ledger().unwrap();
                    for who in (0..3).filter(|who| people[*who]).map(person) {
                        prop_assert_eq!(ledger.graph.descendants(&who), [""; 0]);
                    }
                    for entry in &ledger.audit_log {
                        prop_assert_eq!(&entry.affected_artifacts, &[""; 0]);
                    }
                }
            }
            for i in 0..4 {
                trials[i] |= last[i].is_some_and(|who: usize| people[who]);
                last[i] = last[i].filter(|_| !deleted[i]);
            }
            let of = |marks: [bool; 4]| -> Vec<String> {
                (0..4).filter(|i| marks[*i]).map(trial).collect()
            };
            // A deleted trial that is not assigned has no row left in any table.
            let named = std::array::from_fn(|i| trials[i] && (assigned[i] || !deleted[i]));
            let withdrawn = Vec::from_iter(bundle.withdrawn_trials().unwrap());
            prop_assert_eq!(withdrawn, of(named));
            prop_assert_eq!(&trials_on_disk(&bundle)[1].1, &of(deleted.map(|gone| !gone)));
        }
    }
}
