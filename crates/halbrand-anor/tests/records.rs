//! The limits of every record: the last value that is accepted, and the first one that is not.

use std::collections::BTreeMap;

use halbrand_anor::{
    parse_study_toml, validate_assignment, validate_context, validate_identifier,
    validate_label_targets, validate_label_trust, validate_new_observation, validate_observation,
    validate_outcome, AnorResult, AssignmentRecord, AuditConfig, ClockDomain, ContextRecord,
    ContinuityConfig, Factor, InputMode, LabelRecord, LabelSource, ObservationRecord,
    OutcomeRecord, PhysicalUnit, PlannedRole, PrivacyConfig, SourceGranularity, TerminalStatus,
    DEFAULT_SEED, MAX_EXACT_INTEGER,
};

const MOST: &str = "9007199254740991";

fn event() -> ObservationRecord {
    ObservationRecord {
        trial_id: "t".into(),
        stream_id: "s".into(),
        seq: 0,
        event_kind: "read".into(),
        occurred_ms: 0,
        available_ms: 0,
        device_ms: None,
        clock_domain: ClockDomain::ServiceAvailability,
        unit: PhysicalUnit::Count,
        value: None,
        dx: None,
        dy: None,
        segment_id: 0,
        input_mode: InputMode::Programmatic,
        quality_flags: vec![],
        revision: 1,
    }
}

fn assignment() -> AssignmentRecord {
    AssignmentRecord {
        trial_id: "t".into(),
        block_id: "b".into(),
        participant_id: None,
        planned_role: PlannedRole::Known,
        terminal_status: TerminalStatus::Completed,
        source_revision: String::new(),
        reason: None,
        started_ms: 0,
        dropped_events: 0,
    }
}

fn context() -> ContextRecord {
    ContextRecord {
        trial_id: "t".into(),
        task_lineage: "task".into(),
        application_family: String::new(),
        runner: "X".into(),
        input_mode: InputMode::Programmatic,
        condition: String::new(),
        platform: String::new(),
        protocol: String::new(),
        source_granularity: SourceGranularity::EventStream,
        factors: BTreeMap::new(),
    }
}

fn label() -> LabelRecord {
    LabelRecord {
        trial_id: "t".into(),
        interval_start_ms: 0,
        interval_end_ms: 0,
        target: "A".into(),
        source: LabelSource::VerifiedLab,
        confidence: 1.0,
        segment_id: None,
    }
}

/// An edit of a record, and what the rule says about it then: nothing, or the text of an error.
type Case<'a, R> = (fn(&mut R), &'a str);

fn check<R>(record: fn() -> R, rule: impl Fn(&R) -> AnorResult<()>, cases: &[Case<R>]) {
    for (i, (edit, expected)) in cases.iter().enumerate() {
        let mut record = record();
        edit(&mut record);
        let found = rule(&record).err().map(|error| error.to_string());
        assert_eq!(found.unwrap_or_default(), *expected, "case {i}");
    }
}

#[test]
fn events_have_limits() {
    let at_most = |field: &str| format!("{field} must be at most {MOST} (trial 't')");
    let (late, high) = (at_most("available_ms"), at_most("seq"));
    let device = format!("device_ms must be from 0 to {MOST} (trial 't')");
    let far = |field: &str, moved: &str| {
        format!("{field} ({moved}) must be from -{MOST} to {MOST} (trial 't')")
    };
    let (far_x, far_y) = (
        far("dx", "9.007199254740992e15"),
        far("dy", "-9.007199254740992e15"),
    );
    let negative = |occurred: i64, available: i64| {
        format!(
            "negative timestamp for trial 't' seq 0: occurred_ms={occurred}, \
             available_ms={available}"
        )
    };
    let (before, both) = (negative(-1, 0), negative(-2, -1));
    check(
        event,
        validate_observation,
        &[
            (|_| {}, ""),
            (|e| (e.occurred_ms, e.available_ms) = (5, 5), ""),
            (|e| e.occurred_ms = -1, &before),
            (|e| (e.occurred_ms, e.available_ms) = (-2, -1), &both),
            (
                |e| (e.occurred_ms, e.available_ms) = (6, 5),
                "invalid timestamp ordering for trial 't' seq 0: occurred_ms (6) > available_ms (5)",
            ),
            (|e| e.available_ms = MAX_EXACT_INTEGER, ""),
            (|e| e.available_ms = MAX_EXACT_INTEGER + 1, &late),
            (|e| e.seq = MAX_EXACT_INTEGER as u64, ""),
            (|e| e.seq = MAX_EXACT_INTEGER as u64 + 1, &high),
            (
                |e| e.device_ms = Some(0),
                "device_ms goes with clock_domain 'mapped_cross_clock' only (trial 't')",
            ),
            (
                |e| {
                    e.clock_domain = ClockDomain::MappedCrossClock;
                    e.device_ms = Some(MAX_EXACT_INTEGER);
                },
                "",
            ),
            (
                |e| {
                    e.clock_domain = ClockDomain::MappedCrossClock;
                    e.device_ms = Some(-1);
                },
                &device,
            ),
            (|e| e.revision = 0, "revision must be at least 1 (trial 't')"),
            (|e| e.value = Some(f64::MAX), ""),
            (
                |e| e.value = Some(f64::NAN),
                "value must be a finite number (trial 't')",
            ),
            (
                |e| e.dx = Some(f64::INFINITY),
                "dx must be a finite number (trial 't')",
            ),
            (
                |e| {
                    e.dx = Some(MAX_EXACT_INTEGER as f64);
                    e.dy = Some(-MAX_EXACT_INTEGER as f64);
                },
                "",
            ),
            (|e| e.dx = Some(MAX_EXACT_INTEGER as f64 + 1.0), &far_x),
            (|e| e.dy = Some(-MAX_EXACT_INTEGER as f64 - 1.0), &far_y),
        ],
    );
    assert_eq!(MAX_EXACT_INTEGER.to_string(), MOST);
}

#[test]
fn names_in_a_new_event_have_no_slash() {
    let path =
        |field: &str| format!("{field} must be a plain name, so it cannot contain '/' (trial 't')");
    let (stream, kind) = (path("stream_id"), path("event_kind"));
    check(
        event,
        validate_new_observation,
        &[
            (|_| {}, ""),
            (|e| e.trial_id = "task/agent/run".into(), ""),
            (|e| e.stream_id = "a/b".into(), &stream),
            (|e| e.event_kind = "a/b".into(), &kind),
        ],
    );
    // One that is stored already can still be read.
    let old = ObservationRecord {
        event_kind: "a/b".into(),
        ..event()
    };
    validate_observation(&old).unwrap();
}

#[test]
fn identifiers_have_limits() {
    for good in ["a", "Z9", "a-b_c/d.e", "12345678"] {
        validate_identifier("name", good, 8 + 1).unwrap();
    }
    for bad in ["", "1234567890", "a b", "é", "a\n"] {
        assert_eq!(
            validate_identifier("name", bad, 9).unwrap_err().to_string(),
            "name must be 1 to 9 ASCII letters, digits, '-', '_', '/' or '.'"
        );
    }
}

#[test]
fn assignments_have_limits() {
    let too_long = "reason must be one line of at most 256 characters (trial 't')";
    check(
        assignment,
        validate_assignment,
        &[
            (|_| {}, ""),
            (
                |a| a.started_ms = -1,
                "started_ms cannot be negative (trial 't')",
            ),
            (|a| a.dropped_events = i64::MAX as u64, ""),
            (
                |a| a.dropped_events = i64::MAX as u64 + 1,
                "dropped_events is too large (trial 't')",
            ),
            (|a| a.reason = Some("é".repeat(256)), ""),
            (|a| a.reason = Some("é".repeat(257)), too_long),
            (|a| a.reason = Some("two\nlines".into()), too_long),
        ],
    );
}

#[test]
fn context_has_limits() {
    let odd = "model must be a short text, number or true/false: one line of at most 128 \
               characters (trial 't')";
    check(
        context,
        validate_context,
        &[
            (|_| {}, ""),
            (
                |c| c.runner = String::new(),
                "runner cannot be empty (trial 't')",
            ),
            (
                |c| c.platform = "\u{7f}".into(),
                "platform must be one line of at most 256 characters (trial 't')",
            ),
            (
                |c| drop(c.factors.insert(String::new(), None)),
                "the name of a field cannot be empty (trial 't')",
            ),
            (
                |c| {
                    let text = Factor::Text("x".repeat(128));
                    c.factors.insert("model".into(), Some(text));
                },
                "",
            ),
            (
                |c| {
                    let text = Factor::Text("x".repeat(129));
                    c.factors.insert("model".into(), Some(text));
                },
                odd,
            ),
            (
                |c| {
                    let number = Factor::Number(f64::NAN);
                    c.factors.insert("a field".into(), Some(number));
                },
                "a field with an odd name must be a finite number (trial 't')",
            ),
        ],
    );
}

#[test]
fn labels_have_limits() {
    let confidence = "confidence must be from 0 to 1 (trial 't')";
    check(
        label,
        |label| validate_label_trust(label, false, false),
        &[
            (|_| {}, ""),
            (
                |l| l.interval_start_ms = -1,
                "interval_start_ms cannot be negative (trial 't')",
            ),
            (
                |l| (l.interval_start_ms, l.interval_end_ms) = (5, 4),
                "interval_end_ms cannot be before interval_start_ms (trial 't')",
            ),
            (|l| (l.interval_start_ms, l.interval_end_ms) = (5, 5), ""),
            (|l| l.confidence = 0.0, ""),
            (|l| l.confidence = 1.1, confidence),
            (|l| l.confidence = f64::NAN, confidence),
        ],
    );
}

#[test]
fn labels_that_nobody_verified_need_a_yes() {
    let accepted = |source: LabelSource, inferred: bool, self_declared: bool| {
        let label = LabelRecord { source, ..label() };
        validate_label_trust(&label, inferred, self_declared).is_ok()
    };
    use LabelSource::{Inferred, SelfDeclared, VerifiedLab};
    for (source, expected) in [
        (VerifiedLab, [true, true, true, true]),
        (Inferred, [false, true, false, true]),
        (SelfDeclared, [false, false, true, true]),
    ] {
        let found = [(false, false), (true, false), (false, true), (true, true)]
            .map(|(inferred, own)| accepted(source, inferred, own));
        assert_eq!(found, expected, "{source:?}");
    }
}

#[test]
fn labels_of_one_trial_agree_and_are_about_different_parts() {
    let problem = |second: LabelRecord| {
        let found = validate_label_targets(&[label(), second]);
        found.err().map_or(String::new(), |error| error.to_string())
    };
    let twice = "trial_id has two labels for the same interval and segment (trial 't')";
    assert_eq!(problem(label()), twice);
    let other_trial = LabelRecord {
        trial_id: "u".into(),
        target: "B".into(),
        ..label()
    };
    assert_eq!(problem(other_trial), "");
    let other_segment = LabelRecord {
        segment_id: Some(1),
        ..label()
    };
    assert_eq!(problem(other_segment.clone()), "");
    let other_agent = LabelRecord {
        target: "B".into(),
        ..other_segment
    };
    assert_eq!(
        problem(other_agent),
        "target differs between the labels of one trial (trial 't')"
    );
}

#[test]
fn outcomes_have_limits() {
    let outcome = || OutcomeRecord {
        trial_id: "t".into(),
        score: None,
        solved: None,
        cost_usd: None,
    };
    check(
        outcome,
        validate_outcome,
        &[
            (|_| {}, ""),
            (|o| o.score = Some(-5.0), ""),
            (
                |o| o.score = Some(f64::NAN),
                "score must be a finite number (trial 't')",
            ),
            (|o| o.cost_usd = Some(0.0), ""),
            (
                |o| o.cost_usd = Some(-0.01),
                "cost_usd cannot be negative (trial 't')",
            ),
            (
                |o| o.cost_usd = Some(f64::INFINITY),
                "cost_usd must be a finite number (trial 't')",
            ),
        ],
    );
}

#[test]
fn settings_that_a_study_leaves_out_get_their_usual_value() {
    let agents = r#"version = 1
        recipe = "agent"
        claim = "model_family"
        candidates = ["A", "B"]
        views = ["counts_v1"]
        primary = "counts_v1@1500"
        cutoffs_ms = [1500]"#;
    let study = parse_study_toml(agents).unwrap();
    let privacy = PrivacyConfig {
        retention_days: 90,
        allow_network_features: false,
        forbid_raw_content: true,
    };
    assert_eq!(study.privacy, privacy);
    assert_eq!(
        (study.audit.clone(), study.seed),
        (AuditConfig::default(), DEFAULT_SEED)
    );
    assert!(study.outside_candidate_test && study.continuity.is_none());
    assert_eq!((study.cutoffs(), study.cutoff_unit()), (&[1500][..], "ms"));

    let table = parse_study_toml(&format!("{agents}\n[privacy]")).unwrap();
    assert_eq!(table.privacy, privacy);

    let steps = agents
        .replace("cutoffs_ms = [1500]", "cutoffs_steps = [20]")
        .replace("@1500", "@20");
    let steps = parse_study_toml(&steps).unwrap();
    assert_eq!((steps.cutoffs(), steps.cutoff_unit()), (&[20][..], "steps"));

    let people = agents
        .replace("\"agent\"", "\"enrolled_continuity\"")
        .replace("model_family", "enrolled_continuity");
    let people = parse_study_toml(&format!("{people}\n[continuity]")).unwrap();
    let usual = ContinuityConfig {
        min_samples: 3,
        min_feature_overlap: 1,
        dev_false_match_limit: 0.05,
    };
    assert_eq!(people.continuity, Some(usual.clone()));
    assert_eq!(ContinuityConfig::default(), usual);
}
