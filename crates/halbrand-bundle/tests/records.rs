//! What a record may hold, and that nothing changes on its way to the disk and back.

mod common;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::fs;
use std::path::Path;

use common::{
    assignment, context, empty_study, files, label, lay_out, names, observation, record_checksum,
    small_study, split,
};
use halbrand_anor::{
    AssignmentRecord, ContextRecord, Factor, LabelRecord, LabelSource, ObservationRecord,
    OutcomeRecord, QualityFlag, TerminalStatus, TestOpening, MAX_EXACT_INTEGER,
};
use halbrand_bundle::{
    columns_of, json_file, record, records, Bundle, BundleError, Column, Named, Record, Row, Texts,
    Trust, Value,
};
use halbrand_westfold::{SplitRole, TrialSplitRow};
use proptest::collection::{btree_map, vec};
use proptest::option;
use proptest::prelude::*;
use proptest::sample::select;

// --- There and back ----------------------------------------------------------------------------

fn id() -> impl Strategy<Value = String> {
    "[A-Za-z0-9_/.-]{1,64}"
}

/// An id that cannot be a path.
fn plain_name() -> impl Strategy<Value = String> {
    "[A-Za-z0-9_.-]{1,48}"
}

/// One line of any text, in any script.
fn line(longest: usize) -> impl Strategy<Value = String> {
    vec(
        any::<char>().prop_filter("one line", |c| !c.is_control()),
        0..longest,
    )
    .prop_map(String::from_iter)
}

fn name() -> impl Strategy<Value = String> {
    line(40).prop_filter("not empty", |name| !name.is_empty())
}

fn one_of<T: Named + Debug>() -> impl Strategy<Value = T> {
    select(T::ALL)
}

/// Any number, brought into the range that a movement can have.
fn movement(number: f64) -> f64 {
    number % MAX_EXACT_INTEGER as f64
}

fn finite() -> impl Strategy<Value = f64> {
    any::<f64>().prop_filter("finite", |number| number.is_finite())
}

/// Gives every record a trial of its own.
fn number_trials<R>(mut records: Vec<R>, trial: impl Fn(&mut R) -> &mut String) -> Vec<R> {
    for (i, record) in records.iter_mut().enumerate() {
        *trial(record) = format!("t{i}");
    }
    records
}

prop_compose! {
    fn any_assignment()(
        block_id in id(),
        planned_role in one_of(),
        source_revision in line(40),
        started_ms in 0..=i64::MAX,
        terminal_status in one_of(),
        reason in option::of(line(40)),
        participant_id in option::of(id()),
        dropped_events in 0..=i64::MAX as u64,
    ) -> AssignmentRecord {
        AssignmentRecord {
            trial_id: String::new(),
            block_id, planned_role, source_revision, started_ms, terminal_status, reason,
            participant_id, dropped_events,
        }
    }
}

prop_compose! {
    fn any_observation()(
        trial_id in id(),
        stream_id in plain_name(),
        seq in 0..=MAX_EXACT_INTEGER as u64,
        event_kind in plain_name(),
        times in (0..=MAX_EXACT_INTEGER, 0..=MAX_EXACT_INTEGER),
        mapped in any::<bool>(),
        device_ms in option::of(0..=MAX_EXACT_INTEGER),
        unit in one_of(),
        numbers in (option::of(finite()), option::of(finite()), option::of(finite())),
        segment_id in any::<u32>(),
        input_mode in one_of(),
        quality_flags in vec(one_of::<QualityFlag>(), 0..4),
        revision in 1..=u32::MAX,
    ) -> ObservationRecord {
        use halbrand_anor::ClockDomain::{MappedCrossClock, ServiceAvailability};
        ObservationRecord {
            trial_id, stream_id, seq, event_kind,
            occurred_ms: times.0.min(times.1),
            available_ms: times.0.max(times.1),
            device_ms: device_ms.filter(|_| mapped),
            clock_domain: if mapped { MappedCrossClock } else { ServiceAvailability },
            unit,
            value: numbers.0, dx: numbers.1.map(movement), dy: numbers.2.map(movement),
            segment_id, input_mode, quality_flags, revision,
        }
    }
}

fn factor() -> impl Strategy<Value = Option<Factor>> {
    prop_oneof![
        Just(None),
        any::<bool>().prop_map(|flag| Some(Factor::Flag(flag))),
        any::<i64>().prop_map(|whole| Some(Factor::Whole(whole))),
        finite().prop_map(|number| Some(Factor::Number(number))),
        line(40).prop_map(|text| Some(Factor::Text(text))),
    ]
}

prop_compose! {
    fn any_context()(
        task_lineage in name(),
        application_family in line(40),
        runner in name(),
        input_mode in one_of(),
        texts in (line(40), line(40), line(40)),
        source_granularity in one_of(),
        // No column has a digit in its name.
        factors in btree_map("[a-zé ]{0,5}[0-9]", factor(), 0..4),
    ) -> ContextRecord {
        ContextRecord {
            trial_id: String::new(),
            task_lineage, application_family, runner, input_mode,
            condition: texts.0, platform: texts.1, protocol: texts.2,
            source_granularity, factors,
        }
    }
}

prop_compose! {
    fn any_label()(
        interval in (0..=i64::MAX, 0..=i64::MAX),
        target in name(),
        source in one_of(),
        confidence in 0.0..=1.0f64,
        segment_id in option::of(any::<u32>()),
    ) -> LabelRecord {
        LabelRecord {
            trial_id: String::new(),
            interval_start_ms: interval.0.min(interval.1),
            interval_end_ms: interval.0.max(interval.1),
            target, source, confidence, segment_id,
        }
    }
}

prop_compose! {
    fn any_split()(role in one_of(), excluded_reason in option::of(line(40))) -> TrialSplitRow {
        TrialSplitRow { trial_id: String::new(), group_id: String::new(), role, excluded_reason }
    }
}

prop_compose! {
    fn any_outcome()(
        score in option::of(finite()),
        solved in option::of(any::<bool>()),
        cost_usd in option::of(0.0..1e9f64),
    ) -> OutcomeRecord {
        OutcomeRecord { trial_id: String::new(), score, solved, cost_usd }
    }
}

fn check_round_trip<R: Record + PartialEq + Debug>(
    records: &[R],
    write: impl FnOnce(&Bundle, &[R]) -> halbrand_bundle::Result<()>,
) {
    let (_folder, bundle) = empty_study();
    write(&bundle, records).unwrap();
    let back = bundle.records::<R>().unwrap();
    assert_eq!(back, records);
    let table = bundle.table::<R>().unwrap();
    assert_eq!(table.len(), records.len());
    let found: Vec<&str> = table.columns().map(|(name, _)| name).collect();
    let expected: Vec<&str> = columns_of::<R>().iter().map(|column| column.name).collect();
    assert_eq!(found, expected);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn assignments_come_back_as_they_were(records in vec(any_assignment(), 1..20)) {
        let records = number_trials(records, |r| &mut r.trial_id);
        check_round_trip(&records, Bundle::write_assignments);
    }

    #[test]
    fn observations_come_back_as_they_were(records in vec(any_observation(), 0..40)) {
        check_round_trip(&records, Bundle::write_observations);
    }

    #[test]
    fn context_comes_back_as_it_was(records in vec(any_context(), 0..20)) {
        let records = number_trials(records, |r| &mut r.trial_id);
        check_round_trip(&records, Bundle::write_context);
    }

    #[test]
    fn labels_come_back_as_they_were(records in vec(any_label(), 0..20)) {
        let records = number_trials(records, |r| &mut r.trial_id);
        let trust = Trust { inferred: true, self_declared: true };
        check_round_trip(&records, |bundle, records| bundle.write_labels(records, trust));
    }

    #[test]
    fn splits_come_back_as_they_were(records in vec(any_split(), 0..20)) {
        let mut records = number_trials(records, |r| &mut r.trial_id);
        for record in &mut records {
            record.group_id = format!("[\"{}\", \"é\"]", record.role.name());
        }
        check_round_trip(&records, |bundle, records| bundle.write_splits(records, None));
    }

    #[test]
    fn outcomes_come_back_as_they_were(records in vec(any_outcome(), 0..20)) {
        let records = number_trials(records, |r| &mut r.trial_id);
        check_round_trip(&records, Bundle::write_outcomes);
    }
}

#[test]
fn events_can_be_read_trial_by_trial() {
    let (_folder, bundle) = empty_study();
    let events: Vec<_> = (0..300)
        .map(|seq| observation(["a", "b", "c"][seq % 3], 300 - seq as u64))
        .collect();
    bundle.write_observations(&events).unwrap();
    let trials = ["c", "b", "a", "idle"].map(|t| assignment(t, None));
    bundle.write_assignments(&trials).unwrap();
    let stored = bundle.tables().unwrap().observations;
    assert_eq!((stored.len(), stored.is_empty()), (300, false));
    assert!(empty_study().1.tables().unwrap().observations.is_empty());
    assert_eq!(stored.trials().collect::<Vec<_>>(), ["a", "b", "c"]);
    for trial in ["a", "b", "c", "idle", "nobody"] {
        let expected: Vec<_> = events
            .iter()
            .filter(|e| e.trial_id == trial)
            .cloned()
            .collect();
        assert_eq!(stored.of_trial(trial).unwrap(), expected);
    }
}

// --- Loose rows --------------------------------------------------------------------------------

fn text(text: &str) -> Value<'_> {
    Value::Text(Cow::Borrowed(text))
}

fn row<'a>(fields: &[(&'a str, Value<'a>)]) -> Row<'a> {
    fields
        .iter()
        .map(|(name, value)| (Cow::Borrowed(*name), value.clone()))
        .collect()
}

fn refused<R: Record + Debug>(fields: &[(&str, Value)]) -> String {
    let error = records::<R>([row(fields)]).unwrap_err();
    assert!(matches!(error, BundleError::Record { .. }));
    error.to_string()
}

#[test]
fn fields_that_are_left_out_get_their_usual_value() {
    let given = [
        ("trial_id", text("t1")),
        ("block_id", text("b0")),
        ("planned_role", text("known")),
        ("reason", Value::Missing),
        ("started_ms", Value::Missing),
    ];
    assert_eq!(
        record::<AssignmentRecord>(1, row(&given)).unwrap(),
        assignment("t1", None)
    );

    let given = [
        ("available_ms", Value::Number(110.0)),
        ("occurred_ms", Value::Whole(100)),
        ("event_kind", text("read")),
        ("seq", Value::Whole(1)),
        ("trial_id", text("t1")),
        ("clock_domain", text("service_availability")),
    ];
    assert_eq!(
        record::<ObservationRecord>(1, row(&given)).unwrap(),
        observation("t1", 1)
    );

    let given = [
        ("trial_id", text("t1")),
        ("task_lineage", text("task")),
        ("runner", text("X")),
        ("action_limit", Value::Whole(5)),
        ("note", Value::Missing),
    ];
    let mut expected = context("t1");
    expected
        .factors
        .insert("action_limit".into(), Some(Factor::Whole(5)));
    expected.factors.insert("note".into(), None);
    assert_eq!(record::<ContextRecord>(1, row(&given)).unwrap(), expected);

    let given = [("trial_id", text("t1")), ("target", text("A"))];
    assert_eq!(
        record::<LabelRecord>(1, row(&given)).unwrap(),
        label("t1", "A")
    );

    let given = [("trial_id", text("t1"))];
    assert_eq!(
        record::<OutcomeRecord>(1, row(&given)).unwrap(),
        OutcomeRecord::new("t1")
    );
}

#[test]
fn an_error_names_the_row_the_trial_and_the_field() {
    let good = row(&[
        ("trial_id", text("t1")),
        ("block_id", text("b0")),
        ("planned_role", text("known")),
    ]);
    let bad = row(&[("trial_id", text("t2")), ("planned_role", text("known"))]);
    let error = records::<AssignmentRecord>([good, bad]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "assignment 2: block_id is missing (trial 't2')"
    );

    let bad = [
        ("trial_id", text("t1")),
        ("target", text("A")),
        ("source", text("controller")),
    ];
    assert_eq!(
        refused::<LabelRecord>(&bad),
        "label 1: source must be one of verified_lab, self_declared, inferred (trial 't1')"
    );
    // Only the name of the trial is shown.
    let bad = [
        ("target", text("SECRET")),
        ("source", text("controller")),
        ("trial_id", text("t1")),
    ];
    assert!(refused::<LabelRecord>(&bad).ends_with("inferred (trial 't1')"));
    assert_eq!(
        refused::<LabelRecord>(&bad[..2]),
        "label 1: trial_id is missing"
    );
    let bad = [("trial_id", text("t1")), ("solve", Value::Flag(true))];
    assert_eq!(
        refused::<OutcomeRecord>(&bad),
        "outcome 1: solve is not a field of this table, which has trial_id, score, solved, \
         cost_usd (trial 't1')"
    );
}

/// The accepted values are those of a simple rule for each field.
#[test]
fn numbers_are_never_rounded_or_guessed() {
    let with = |field: &'static str, value: Value<'static>| {
        let mut fields = vec![
            ("trial_id", text("t1")),
            ("seq", Value::Whole(0)),
            ("event_kind", text("read")),
            ("occurred_ms", Value::Whole(0)),
            ("available_ms", Value::Whole(i64::MAX.into())),
            ("clock_domain", text("service_availability")),
        ];
        fields.retain(|(name, _)| *name != field);
        fields.push((field, value));
        record::<ObservationRecord>(1, row(&fields)).map_err(|e| e.to_string())
    };
    assert_eq!(
        with("seq", Value::Whole(u64::MAX.into())).unwrap().seq,
        u64::MAX
    );
    assert_eq!(
        with("segment_id", Value::Whole(u32::MAX.into()))
            .unwrap()
            .segment_id,
        u32::MAX
    );
    assert_eq!(
        with("occurred_ms", Value::Number(225.0))
            .unwrap()
            .occurred_ms,
        225
    );
    assert_eq!(with("dx", Value::Whole(-3)).unwrap().dx, Some(-3.0));
    for whole in [0, 1 << 53, -(1 << 53), (1 << 53) + 2, 3 << 70, i128::MIN] {
        let stored = with("value", Value::Whole(whole)).unwrap().value.unwrap();
        assert_eq!(stored as i128, whole);
    }
    for whole in [(1 << 53) + 1, -(1 << 53) - 1, i64::MAX.into(), i128::MAX] {
        let error = with("value", Value::Whole(whole)).unwrap_err();
        assert!(
            error.contains("value has more digits than a number can keep"),
            "{error}"
        );
    }
    for (field, value, problem) in [
        (
            "occurred_ms",
            Value::Number(225.9),
            "must be a whole number",
        ),
        (
            "occurred_ms",
            Value::Number(f64::NAN),
            "must be a whole number",
        ),
        ("occurred_ms", Value::Number(1e30), "must be a whole number"),
        // The first one that does not fit.
        (
            "occurred_ms",
            Value::Number(2f64.powi(63)),
            "must be a whole number",
        ),
        ("occurred_ms", text("225"), "must be a whole number"),
        ("occurred_ms", Value::Flag(true), "must be a whole number"),
        ("seq", Value::Whole(-1), "cannot be negative"),
        ("seq", Value::Whole(1 << 64), "is too large"),
        ("segment_id", Value::Whole(1 << 32), "is too large"),
        (
            "value",
            Value::Number(f64::INFINITY),
            "must be a finite number",
        ),
        ("value", text("1.5"), "must be a finite number"),
        ("event_kind", Value::Whole(5), "must be text"),
    ] {
        let error = with(field, value).unwrap_err();
        assert_eq!(
            error,
            format!("observation 1: {field} {problem} (trial 't1')")
        );
    }
}

/// What a check of whole records refuses, and why.
#[test]
fn records_that_make_no_sense_are_refused() {
    let (_folder, bundle) = empty_study();
    let check = |result: halbrand_bundle::Result<()>, expected: &str| {
        let error = result.unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    };

    check(bundle.write_assignments(&[]), "at least one assignment");
    let twice = [assignment("t1", None), assignment("t1", Some("p"))];
    check(
        bundle.write_assignments(&twice),
        "assignments.parquet: duplicate trial_id 't1': there must be one row for each trial",
    );
    let bad = AssignmentRecord {
        started_ms: -1,
        ..assignment("t1", None)
    };
    check(
        bundle.write_assignments(&[bad]),
        "assignment 1: started_ms cannot be negative (trial 't1')",
    );

    type Edit = fn(&mut ObservationRecord);
    let edits: [(Edit, &str); 8] = [
        (
            |e| e.clock_domain = halbrand_anor::ClockDomain::DeviceMonotonic,
            "device_monotonic times cannot be compared with a server cutoff; convert each batch \
             with to_server_clock, which marks it as 'mapped_cross_clock' (in Rust, it is in the \
             crate halbrand-ithil)",
        ),
        (
            |e| e.occurred_ms = 500,
            "observation 2: available_ms cannot be before occurred_ms (trial 't1')",
        ),
        (
            |e| e.occurred_ms = -1,
            "observation 2: occurred_ms cannot be negative (trial 't1')",
        ),
        (
            |e| e.dy = Some(f64::NAN),
            "observation 2: dy must be a finite number (trial 't1')",
        ),
        (
            |e| e.revision = 0,
            "observation 2: revision must be at least 1 (trial 't1')",
        ),
        (
            |e| e.event_kind = "src/main.rs".into(),
            "observation 2: event_kind must be a plain name, so it cannot contain '/' (trial 't1')",
        ),
        (
            |e| e.stream_id = "home/someone".into(),
            "observation 2: stream_id must be a plain name, so it cannot contain '/' (trial 't1')",
        ),
        (
            |e| e.clock_domain = halbrand_anor::ClockDomain::StepOrder,
            "step_order",
        ),
    ];
    for (edit, expected) in edits {
        let mut events = [observation("t1", 0), observation("t1", 1)];
        edit(&mut events[1]);
        check(bundle.write_observations(&events), expected);
    }

    let twice = [
        context("t1"),
        ContextRecord {
            runner: "Y".into(),
            ..context("t1")
        },
    ];
    check(
        bundle.write_context(&twice),
        "context.parquet: duplicate trial_id 't1'",
    );
    let long = ContextRecord {
        runner: "x".repeat(257),
        ..context("t1")
    };
    check(
        bundle.write_context(&[long]),
        "runner must be one line of at most 256 characters",
    );
    let mut long = context("t1");
    long.factors
        .insert("note".into(), Some(Factor::Text("x".repeat(129))));
    check(
        bundle.write_context(&[long]),
        "note must be a short text, number or true/false",
    );

    let trust = Trust {
        inferred: true,
        self_declared: true,
    };
    let differ = [label("t1", "A"), label("t2", "B"), label("t1", "B")];
    check(
        bundle.write_labels(&differ, trust),
        "labels.parquet: target differs between the labels of one trial (trial 't1')",
    );
    check(
        bundle.write_labels(&[label("t1", "A"), label("t1", "A")], trust),
        "two labels",
    );
    let part = |start, end| LabelRecord {
        interval_start_ms: start,
        interval_end_ms: end,
        ..label("t1", "A")
    };
    let in_segment = |segment_id| LabelRecord {
        segment_id,
        ..part(5, 9)
    };
    let parts = [part(0, 5), in_segment(Some(0)), in_segment(Some(1))];
    bundle.write_labels(&parts, trust).unwrap();
    check(
        bundle.write_labels(&[part(6, 5)], trust),
        "cannot be before interval_start_ms",
    );
    let unsure = LabelRecord {
        confidence: f64::NAN,
        ..label("t1", "A")
    };
    check(
        bundle.write_labels(&[unsure], trust),
        "confidence must be from 0 to 1",
    );

    let guessed = LabelRecord {
        source: LabelSource::Inferred,
        ..label("t2", "A")
    };
    let guessed = [label("t1", "A"), guessed];
    check(
        bundle.write_labels(&guessed, Trust::default()),
        "label 2: untrusted label source",
    );
    let trust = Trust {
        inferred: false,
        self_declared: true,
    };
    check(
        bundle.write_labels(&guessed, trust),
        "label 2: untrusted label source 'inferred'",
    );
    bundle
        .write_labels(
            &guessed,
            Trust {
                inferred: true,
                self_declared: false,
            },
        )
        .unwrap();

    let two_roles = [
        split("t1", "a", SplitRole::Fit),
        split("t1", "b", SplitRole::Test),
    ];
    check(
        bundle.write_splits(&two_roles, None),
        "trial t1 has more than one row",
    );
    let leak = [
        split("t1", "a", SplitRole::Fit),
        split("t2", "a", SplitRole::Test),
    ];
    check(
        bundle.write_splits(&leak, None),
        "splits.parquet: split leakage detected: trials 't1' (fit) and 't2' (test) belong to one \
         group, so they need the same part of the study",
    );
    let left_out = TrialSplitRow {
        excluded_reason: Some("broken".into()),
        ..split("t2", "a", SplitRole::Test)
    };
    let apart = [
        split("t1", "a", SplitRole::Fit),
        left_out,
        split("t3", "a", SplitRole::Fit),
    ];
    bundle.write_splits(&apart, None).unwrap();
    check(
        bundle.write_splits(&[split("t1", "", SplitRole::Fit)], None),
        "group_id",
    );

    let paid = |cost| OutcomeRecord {
        trial_id: "t1".into(),
        score: None,
        solved: Some(true),
        cost_usd: Some(cost),
    };
    check(
        bundle.write_outcomes(&[paid(-0.1)]),
        "cost_usd cannot be negative (trial 't1')",
    );
    check(
        bundle.write_outcomes(&[paid(0.1), paid(0.2)]),
        "outcomes.parquet: duplicate",
    );
}

/// Every one of these checks guards a rule that nothing else would notice.
#[test]
fn records_that_would_mislead_later_steps_are_refused() {
    let (_folder, bundle) = empty_study();
    let check = |result: halbrand_bundle::Result<()>, expected: &str| {
        assert_eq!(result.unwrap_err().to_string(), expected);
    };
    let excluded = TrialSplitRow {
        excluded_reason: Some("two\nlines".into()),
        ..split("t1", "g", SplitRole::Fit)
    };
    check(
        bundle.write_splits(&[excluded], None),
        "split 1: excluded_reason must be one line of at most 256 characters (trial 't1')",
    );
    let dropped = AssignmentRecord {
        dropped_events: 1 << 63,
        ..assignment("t1", None)
    };
    check(
        bundle.write_assignments(&[dropped]),
        "assignment 1: dropped_events is too large (trial 't1')",
    );
    let early = LabelRecord {
        interval_start_ms: -1,
        ..label("t1", "A")
    };
    check(
        bundle.write_labels(&[early], Trust::default()),
        "label 1: interval_start_ms cannot be negative (trial 't1')",
    );
    for score in [f64::NAN, f64::INFINITY] {
        let odd = OutcomeRecord {
            score: Some(score),
            ..outcome("t1")
        };
        check(
            bundle.write_outcomes(&[odd]),
            "outcome 1: score must be a finite number (trial 't1')",
        );
    }
    for (name, problem) in [
        ("", "cannot be empty"),
        ("two\nlines", "must be one line of at most 256 characters"),
    ] {
        let mut record = context("t1");
        record.factors.insert(name.into(), None);
        let expected = format!("context record 1: the name of a field {problem} (trial 't1')");
        check(bundle.write_context(&[record]), &expected);
    }
}

/// Whatever private text ends up in whatever field, no error repeats it.
#[test]
fn errors_never_repeat_private_text() {
    const SECRET: &str = "my password is hunter2, see https://example.com/?q=1";
    fn check<R: Record + Debug>(fields: &[&'static str]) {
        let values = [text(SECRET), Value::Texts(vec![SECRET.into()])];
        for value in values {
            for field in fields {
                let mut others: Vec<_> = fields
                    .iter()
                    .filter(|other| *other != field)
                    .map(|other| (*other, text("t1")))
                    .collect();
                others.push((field, value.clone()));
                for fields in [vec![(*field, value.clone())], others] {
                    let Err(error) = records::<R>([row(&fields)]) else {
                        continue;
                    };
                    let error = error.to_string();
                    assert!(!error.contains("hunter2"), "{field}: {error}");
                }
            }
        }
        for value in [Value::Other, Value::Whole(i128::MAX)] {
            let odd = refused::<R>(&[
                ("trial_id", text("t1")),
                ("task_lineage", text("a")),
                ("runner", text("X")),
                (SECRET, value),
            ]);
            assert!(!odd.contains("hunter2"), "{odd}");
        }
    }
    check::<AssignmentRecord>(&["trial_id", "block_id", "planned_role", "started_ms"]);
    check::<ObservationRecord>(&["trial_id", "event_kind", "unit", "seq", "quality_flags"]);
    check::<ContextRecord>(&["trial_id", "task_lineage", "input_mode", "runner"]);
    check::<LabelRecord>(&["trial_id", "target", "source", "confidence"]);
    check::<TrialSplitRow>(&["trial_id", "group_id", "role"]);
    check::<OutcomeRecord>(&["trial_id", "solved", "score"]);

    // The same for values that only the check of the whole record can refuse.
    let (_folder, bundle) = empty_study();
    let event = |edit: fn(&mut ObservationRecord)| {
        let mut event = observation("t1", 0);
        edit(&mut event);
        bundle.write_observations(&[event])
    };
    let with_factor = |value| {
        let mut record = context("t1");
        record.factors.insert(SECRET.into(), Some(value));
        record
    };
    for error in [
        event(|e| e.event_kind = SECRET.into()),
        event(|e| e.stream_id = SECRET.into()),
        event(|e| e.trial_id = SECRET.into()),
        bundle.write_assignments(&[assignment("t1", Some(SECRET))]),
        bundle.write_assignments(&[assignment(SECRET, None)]),
        bundle.write_context(&[ContextRecord {
            condition: format!("{SECRET}\n"),
            ..context("t1")
        }]),
        bundle.write_context(&[with_factor(Factor::Text("a\nb".into()))]),
        bundle.write_context(&[with_factor(Factor::Number(f64::NAN))]),
        bundle.write_labels(&[label("t1", SECRET), label("t1", "A")], Trust::default()),
        bundle.write_labels(
            &[label("t1", SECRET), label("t1", SECRET)],
            Trust::default(),
        ),
        bundle.write_splits(
            &[
                split("t1", SECRET, SplitRole::Fit),
                split("t2", SECRET, SplitRole::Test),
            ],
            None,
        ),
        bundle.write_splits(
            &[
                split("t1", SECRET, SplitRole::Fit),
                split("t1", "b", SplitRole::Fit),
            ],
            None,
        ),
    ] {
        let error = error.unwrap_err().to_string();
        assert!(!error.contains("hunter2"), "{error}");
    }
    assert!(!bundle.root().join("observations.parquet").exists());
}

/// Rows that an earlier version returned hold the stored form of their own fields as well.
#[test]
fn factors_json_cannot_hide_a_field() {
    let base = [
        ("trial_id", text("t1")),
        ("task_lineage", text("a")),
        ("runner", text("X")),
    ];
    let mut fields = base.to_vec();
    fields.push(("factors_json", text("{\"limit\": 5, \"note\": 1}")));
    fields.push(("note", Value::Whole(1)));
    assert!(refused::<ContextRecord>(&fields).contains("factors_json holds a field"));
    fields.push(("limit", Value::Whole(6)));
    let record = record::<ContextRecord>(1, row(&fields)).unwrap();
    let whole = |name: &str, value| (name.to_owned(), Some(Factor::Whole(value)));
    let expected = [whole("limit", 6), whole("note", 1)];
    assert_eq!(record.factors, BTreeMap::from(expected));
}

// --- Studies written by earlier versions -------------------------------------------------------

fn old_study(name: &str) -> Bundle {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/bundles");
    Bundle::at(Path::new(root).join(name))
}

#[test]
fn columns_that_a_study_does_not_have_get_their_usual_value() {
    let tables = old_study("before-newer-columns").tables().unwrap();
    assert!(!tables.assignments.is_empty());
    assert!(tables.assignments.iter().all(|a| a.dropped_events == 0));
    assert!(tables.context.iter().all(|c| c.factors.is_empty()));
    assert_eq!(tables.outcomes, []);
    let events: Vec<ObservationRecord> = tables
        .observations
        .trials()
        .flat_map(|t| tables.observations.of_trial(t).unwrap())
        .collect();
    assert_eq!(events.len(), tables.observations.len());
    assert!(events.iter().all(|e| e.device_ms.is_none()));
}

#[test]
fn a_study_written_with_pyarrow_has_the_same_records() {
    let bundle = old_study("written-by-pyarrow");
    let [first, second] = &bundle.records::<ContextRecord>().unwrap()[..] else {
        panic!("the table has two rows");
    };
    let text = |text: &str| Some(Factor::Text(text.into()));
    let expected = [
        ("action_limit", Some(Factor::Whole(5))),
        // Older versions kept whole numbers of any size, and this is the closest value.
        ("big", Some(Factor::Number(2f64.powi(70)))),
        ("cached", Some(Factor::Flag(true))),
        ("note", None),
        ("site", text("eu \"west\"")),
        ("temperature", Some(Factor::Number(0.7))),
    ];
    let expected = expected.map(|(name, value)| (name.to_owned(), value));
    assert_eq!(first.factors, BTreeMap::from(expected));
    assert_eq!(
        (first.task_lineage.as_str(), second.platform.as_str()),
        ("täsk 1", "mac")
    );

    // An event that is not allowed any more can be seen, but not analysed.
    assert_eq!(bundle.table::<ObservationRecord>().unwrap().len(), 6);
    let error = bundle
        .records::<ObservationRecord>()
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        "observations.parquet, row 6: dx must be a finite number (trial 't2')"
    );
}

#[test]
fn the_files_of_an_old_study_would_be_written_again_byte_for_byte() {
    let study = old_study("steps-in-python");
    let manifest = study.manifest().unwrap();
    let files = manifest.artifact_checksums.keys();
    let files: Vec<&String> = files.filter(|name| name.ends_with(".json")).collect();
    assert_eq!(files.len(), 8);
    for file in files {
        let text = fs::read_to_string(study.root().join(file)).unwrap();
        let content: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json_file(&content).unwrap(), text, "{file}");
    }
}

// --- Tables together ---------------------------------------------------------------------------

/// Both ways to read the tables together must fail, and with the same error.
fn refused_together(bundle: &Bundle) -> String {
    let error = bundle.check_trials().unwrap_err().to_string();
    assert_eq!(bundle.tables().unwrap_err().to_string(), error);
    error
}

fn outcome(trial: &str) -> OutcomeRecord {
    OutcomeRecord {
        trial_id: trial.into(),
        score: Some(1.0),
        solved: None,
        cost_usd: None,
    }
}

#[test]
fn rows_of_unknown_trials_are_an_error_where_tables_meet() {
    fn check<R: Record>(
        write: impl Fn(&Bundle, &[R]) -> halbrand_bundle::Result<()>,
        of: fn(&str) -> R,
    ) {
        let (_folder, bundle) = empty_study();
        small_study(&bundle);
        write(&bundle, &[of("t1"), of("t2")]).unwrap();
        bundle.check_trials().unwrap();
        bundle.tables().unwrap();
        write(&bundle, &[of("t1"), of("T2")]).unwrap();
        let expected = format!(
            "{} has rows of 1 trial not in assignments.parquet, such as 'T2'; write the \
             assignments of all trials, or leave these rows out",
            R::FILE
        );
        assert_eq!(refused_together(&bundle), expected);
        write(&bundle, &[of("x1"), of("t1"), of("x2")]).unwrap();
        let expected = format!("{} has rows of 2 trials not in", R::FILE);
        assert!(refused_together(&bundle).starts_with(&expected));
    }
    check(Bundle::write_observations, |trial| observation(trial, 0));
    check(Bundle::write_context, context);
    check(
        |bundle, labels| bundle.write_labels(labels, Trust::default()),
        |trial| label(trial, "A"),
    );
    check(
        |bundle, splits| bundle.write_splits(splits, None),
        |trial| split(trial, "g", SplitRole::Fit),
    );
    check(Bundle::write_outcomes, outcome);
}

/// Earlier versions stored such rows, and answered with whichever came last.
#[test]
fn rows_that_contradict_each_other_are_an_error_where_tables_meet() {
    let folder = tempfile::tempdir().unwrap();
    let bundle = Bundle::at(folder.path().join("s.hb"));
    let twice = "duplicate trial_id 'fit-00000/A/X': there must be one row for each trial";
    for (file, problem) in [
        (
            "context.parquet",
            "duplicate trial_id 'fit-00000/A/Y': there must be one row for each trial",
        ),
        (
            "labels.parquet",
            "target differs between the labels of one trial (trial 'fit-00000/A/X')",
        ),
        ("outcomes.parquet", twice),
        ("splits.parquet", twice),
    ] {
        lay_out(
            bundle.root(),
            &files(old_study("before-newer-columns").root()),
        );
        bundle.check_trials().unwrap();
        let bytes = fs::read(old_study("contradictory-tables").root().join(file)).unwrap();
        fs::write(bundle.root().join(file), &bytes).unwrap();
        record_checksum(&bundle, file, &bytes);
        assert_eq!(refused_together(&bundle), format!("{file}: {problem}"));
    }
}

#[test]
fn withdrawn_trials_need_no_events() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let without_events = || bundle.check_trials().unwrap().without_events;
    assert_eq!(without_events(), Vec::<String>::new());
    bundle.write_observations(&[observation("t1", 0)]).unwrap();
    assert_eq!(without_events(), ["t2"]);
    bundle.revoke("person-2", "asked").unwrap();
    assert_eq!(without_events(), Vec::<String>::new());
}

#[test]
fn trials_that_lack_events_are_named_with_advice() {
    let (_folder, bundle) = empty_study();
    let ids = [
        "e", "d", "c", "b", "a", "late", "lost", "stopped", "second", "whole",
    ];
    let mut trials = ids.map(|id| assignment(id, None));
    trials[6].dropped_events = 2;
    trials[7].terminal_status = TerminalStatus::Interrupted;
    bundle.write_assignments(&trials).unwrap();
    let mut other_stream = observation("second", 1);
    other_stream.stream_id = "other".into();
    let events = [
        observation("late", 2),
        observation("late", 1),
        observation("lost", 2),
        observation("second", 1),
        observation("second", 0),
        other_stream,
        observation("whole", 0),
        observation("whole", 1),
    ];
    bundle.write_observations(&events).unwrap();

    let found = bundle.check_trials().unwrap();
    assert_eq!(found.without_events, ["e", "d", "c", "b", "a"]);
    assert_eq!(found.without_start, ["late", "second"]);
    assert_eq!(
        found.warnings(),
        [
            "5 completed trials have no events (e, d, c, ...): either observations are \
             missing, or the agent did nothing, which the terminal_status no_action says",
            "2 completed trials have events that do not start at seq 0, so the start counts as \
             lost (late, second): number the events of each stream from 0, or set dropped_events",
        ]
    );
    let three = found.clone().among(&names(&["a", "c", "d"]));
    let start = "3 completed trials have no events (d, c, a): either";
    assert!(three.warnings()[0].starts_with(start), "{three:?}");
    let found = found.among(&names(&["a", "lost", "nobody"]));
    assert_eq!(
        found.warnings(),
        [
            "1 completed trial has no events (a): either observations are missing, or the \
             agent did nothing, which the terminal_status no_action says"
        ]
    );
}

#[test]
fn a_test_opening_counts_other_models_only() {
    let (_folder, bundle) = empty_study();
    bundle
        .write_model("a", "{\"v\": 1}\n", &names(&[]))
        .unwrap();
    bundle
        .write_model("b", "{\"v\": 2}\n", &names(&[]))
        .unwrap();
    let open = |models: &[&str]| {
        let found = bundle.record_test_opening(&names(models)).unwrap();
        (found.times_opened, found.other_models_tested_before)
    };
    assert_eq!(open(&["a"]), (1, 0));
    assert_eq!(open(&["a"]), (2, 0));
    assert_eq!(open(&["b"]), (3, 1));
    // A model that was trained again is another model, whatever it is called.
    bundle
        .write_model("a", "{\"v\": 3}\n", &names(&[]))
        .unwrap();
    assert_eq!(open(&["a", "b"]), (4, 1));
}

#[test]
fn a_test_opening_is_compared_with_the_first_one_that_lists_its_trials() {
    use SplitRole::{Fit, OutsiderTest, Test};
    let (_folder, bundle) = empty_study();
    bundle
        .write_model("a", "{\"v\": 1}\n", &names(&[]))
        .unwrap();
    // An earlier version listed no trials.
    let mut manifest = bundle.manifest().unwrap();
    manifest.test_set_openings.push(TestOpening {
        opened_at: "2026-01-01T00:00:00Z".into(),
        models: BTreeMap::new(),
        trials: None,
        other: BTreeMap::new(),
    });
    bundle.write_manifest(manifest).unwrap();
    let open = |splits: &[(&str, SplitRole, Option<&str>)]| {
        let rows: Vec<_> = splits
            .iter()
            .map(|(trial, role, reason)| TrialSplitRow {
                excluded_reason: reason.map(Into::into),
                ..split(trial, trial, *role)
            })
            .collect();
        bundle.write_splits(&rows, None).unwrap();
        let found = bundle.record_test_opening(&names(&["a"])).unwrap();
        (found.left_out, found.added)
    };
    let of = |left_out: &[&str], added: &[&str]| {
        let list = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        (list(left_out), list(added))
    };
    let first = [
        ("t1", Test, None),
        ("t2", OutsiderTest, None),
        ("t3", Test, Some("odd")),
        ("t4", Fit, None),
    ];
    assert_eq!(open(&first), of(&[], &[]));
    let changed = [
        ("t1", Test, Some("odd")),
        ("t2", Fit, None),
        ("t3", Test, None),
        ("t4", OutsiderTest, None),
    ];
    assert_eq!(open(&changed), of(&["t1", "t2"], &["t3", "t4"]));
    // Every later one is compared with the first as well.
    assert_eq!(open(&changed), of(&["t1", "t2"], &["t3", "t4"]));
    assert_eq!(open(&first), of(&[], &[]));

    let openings = bundle.manifest().unwrap().test_set_openings;
    let lists: Vec<_> = openings.into_iter().map(|o| o.trials).collect();
    assert_eq!(lists, [None, Some(names(&["t1", "t2"])), None, None, None]);
}

#[test]
fn a_withdrawn_trial_is_neither_in_a_test_nor_left_out_of_it() {
    let (_folder, bundle) = empty_study();
    small_study(&bundle);
    let rows = ["t1", "t2"].map(|trial| split(trial, trial, SplitRole::Test));
    bundle.write_splits(&rows, None).unwrap();
    bundle.revoke("t2", "asked").unwrap();
    let opened = |bundle: &Bundle| bundle.record_test_opening(&names(&["m"])).unwrap();
    assert_eq!(opened(&bundle).left_out, [] as [&str; 0]);
    let listed = bundle.manifest().unwrap();
    assert_eq!(listed.first_test_trials(), Some(&names(&["t1"])));
    // The model is not made from this one.
    bundle.write_model("m", "{}\n", &names(&[])).unwrap();
    bundle.revoke("person-1", "asked").unwrap();
    let later = opened(&bundle);
    assert_eq!((later.left_out, later.added), (vec![], vec![]));
}

/// Nobody can be asked to put the rows of a withdrawn trial back.
#[test]
fn a_withdrawn_trial_without_a_row_is_not_left_out_of_a_test() {
    let without_t1 = |bundle: &Bundle| {
        bundle.write_splits(&[], None).unwrap();
        let left = [assignment("t2", Some("person-2"))];
        bundle.write_assignments(&left).unwrap();
    };
    for withdrawn in ["t1", "person-1"] {
        for (is_dropped_first, is_deleted) in [(true, false), (false, false), (false, true)] {
            let case = format!("{withdrawn}, {is_dropped_first}, {is_deleted}");
            let (_folder, bundle) = empty_study();
            small_study(&bundle);
            let row = split("t1", "g", SplitRole::Test);
            bundle.write_splits(&[row], None).unwrap();
            let opened = || {
                // The withdrawal blocks the model of the first test.
                bundle.write_model("n", "{}\n", &names(&[])).unwrap();
                bundle.record_test_opening(&names(&["n"])).unwrap()
            };
            opened();
            if is_dropped_first {
                without_t1(&bundle);
                assert_eq!(opened().left_out, ["t1"], "{case}");
            }
            bundle.revoke(withdrawn, "asked").unwrap();
            if is_deleted {
                bundle.delete_withdrawn().unwrap();
            }
            if !is_dropped_first {
                without_t1(&bundle);
            }
            assert_eq!(opened().left_out, [""; 0], "{case}");
            bundle.delete_withdrawn().unwrap();
            assert_eq!(opened().left_out, [""; 0], "{case}");
        }
    }
}

#[test]
fn texts_that_repeat_are_kept_once() {
    let (_folder, bundle) = empty_study();
    let events: Vec<_> = (0..100)
        .map(|seq| observation(["a", "b"][seq % 2], 0))
        .collect();
    bundle.write_observations(&events).unwrap();
    let table = bundle.table::<ObservationRecord>().unwrap();
    let Some(Column::Text(trials)) = table.column("trial_id") else {
        panic!("trial_id holds text");
    };
    let distinct: Vec<&str> = trials.distinct().iter().map(AsRef::as_ref).collect();
    assert_eq!(distinct, ["a", "b"]);
    assert_eq!((trials.get(3), trials.place_of(3)), (Some("b"), Some(1)));

    let texts = |rows: &[Option<&str>]| rows.iter().copied().collect::<Texts>();
    let some = [Some("a"), None, Some("b")];
    assert_eq!(texts(&some), texts(&some));
    for other in [
        &some[..2],
        &[Some("a"), None, None],
        &[Some("b"), None, Some("a")],
    ] {
        assert_ne!(texts(&some), texts(other));
    }
}
