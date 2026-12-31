use halbrand_anor::{
    parse_study_toml, sha256_hex, validate_assignments, validate_label_trust, validate_observation,
    verify_bundle_compatibility, AnorError, AssignmentRecord, BundleCompatibilitySpec, ClaimLevel,
    ClockDomain, ContinuityConfig, InputMode, LabelRecord, LabelSource, ObservationRecord,
    PhysicalUnit, PlannedRole, QualityFlag, RecipeKind, RunManifest, TerminalStatus,
    ViewDescriptor, WithdrawalLedger, DEFAULT_SEED,
};
use std::collections::BTreeMap;

#[test]
fn parses_a_study_toml_with_the_default_seed() {
    let raw = r#"
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
vary = ["runner", "task_family", "action_limit"]
group_by = ["application_family", "task_lineage"]
views = ["counts_v1", "path_v1"]
cutoffs_ms = [500, 1500, 3000]
primary = "path_v1@1500"
outside_candidate_test = true

[audit]
min_complete_blocks = 1
max_known_errors = 0
max_outside_names = 0
"#;
    let cfg = parse_study_toml(raw).expect("the study must parse");
    assert_eq!(cfg.version, 1);
    assert_eq!(cfg.recipe, RecipeKind::Agent);
    assert_eq!(cfg.claim, ClaimLevel::ModelFamily);
    assert_eq!(cfg.seed, DEFAULT_SEED);
    assert_eq!(cfg.seed, 111);
    assert_eq!(cfg.primary_target().unwrap(), ("path_v1", 1500));
}

#[test]
fn settings_that_are_left_out_have_the_documented_values() {
    let study =
        parse_study_toml(&with(STUDY, "[privacy]\nallow_network_features = false")).unwrap();
    assert!(study.outside_candidate_test && study.privacy.forbid_raw_content);
    assert_eq!(study.privacy.retention_days, 90);
    assert_eq!(study.privacy, parse_study_toml(STUDY).unwrap().privacy);
    assert_eq!(
        (study.cutoffs(), study.cutoff_unit()),
        (&[500, 800][..], "ms")
    );

    let own = with(STUDY, r#"recipe = "enrolled_continuity""#);
    let own = with(&own, r#"claim = "enrolled_continuity""#);
    let continuity = parse_study_toml(&with(&own, "[continuity]"))
        .unwrap()
        .continuity
        .unwrap();
    assert_eq!(
        (continuity.min_samples, continuity.min_feature_overlap),
        (3, 1)
    );
    assert_eq!(continuity.dev_false_match_limit, 0.05);
    assert_eq!(continuity, ContinuityConfig::default());
}

#[test]
fn a_study_can_count_steps() {
    let steps = STUDY.replace("cutoffs_ms = [500, 800]", "cutoffs_steps = [5, 800]");
    let steps = parse_study_toml(&steps).unwrap();
    assert_eq!(
        (steps.cutoffs(), steps.cutoff_unit()),
        (&[5, 800][..], "steps")
    );
}

#[test]
fn rejects_unsupported_study_version_and_mismatched_primary() {
    let bad_ver = r#"
version = 2
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
views = ["counts_v1"]
cutoffs_ms = [800]
primary = "counts_v1@800"
"#;
    assert!(matches!(
        parse_study_toml(bad_ver),
        Err(AnorError::UnsupportedStudyVersion { found: 2 })
    ));

    let bad_primary = r#"
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
views = ["counts_v1"]
cutoffs_ms = [800]
primary = "path_v1@800"
"#;
    assert!(matches!(
        parse_study_toml(bad_primary),
        Err(AnorError::MalformedStudy { .. })
    ));
}

/// A study that is right. Each case below replaces one line, or adds a section.
const STUDY: &str = r#"
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
views = ["counts_v1"]
cutoffs_ms = [500, 800]
primary = "counts_v1@800"
"#;

#[test]
fn every_mistake_in_a_study_file_is_named() {
    parse_study_toml(STUDY).unwrap();
    let continuity = r#"recipe = "enrolled_continuity""#;
    let cases = [
        (r#"candidates = ["A"]"#, "at least two declared candidates"),
        (
            r#"candidates = ["A", "B", "A"]"#,
            "candidates[2] is listed twice",
        ),
        (
            r#"candidates = ["A", ""]"#,
            "candidates[1] must be one line of at most 256 characters",
        ),
        (r#"candidates = ["A", "B\nC"]"#, "candidates[1] must be"),
        (
            r#"views = ["counts_v1", "counts_v1"]"#,
            "views[1] is listed twice",
        ),
        (r#"vary = [""]"#, "vary[0] must be"),
        (r#"group_by = ["x", ""]"#, "group_by[1] must be"),
        ("views = []", "at least one permitted observation view"),
        (
            "cutoffs_ms = []",
            "needs either cutoffs_ms or cutoffs_steps",
        ),
        (
            "cutoffs_steps = [5]",
            "needs either cutoffs_ms or cutoffs_steps",
        ),
        (
            "cutoffs_ms = [0, 800]",
            "all cutoffs_ms must be strictly positive",
        ),
        (
            "cutoffs_ms = [-5, 800]",
            "all cutoffs_ms must be strictly positive",
        ),
        (
            "cutoffs_ms = [800, 500, 800]",
            "cutoffs_ms lists a cutoff twice",
        ),
        (
            r#"primary = "path_v1@800""#,
            "primary names a view that is not listed in views",
        ),
        (
            r#"primary = "counts_v1@801""#,
            "primary names a cutoff that is not listed in cutoffs_ms",
        ),
        (r#"primary = "counts_v1@soon""#, "such as 'counts_v1@800'"),
        (r#"primary = "counts_v1""#, "such as 'counts_v1@800'"),
        (continuity, "go together"),
        (r#"claim = "enrolled_continuity""#, "go together"),
        ("[continuity]", "[continuity] applies only to"),
        (r#"vary = ["runner", "runner"]"#, "vary[1] is listed twice"),
        (r#"group_by = ["a\tb"]"#, "group_by[0] must be"),
        (
            r#"group_by = ["x", "y", "x"]"#,
            "group_by[2] is listed twice",
        ),
        (
            "[gate]\nmax_outsider_naming_rate = 1.01",
            "must be from 0 to 1",
        ),
        (
            "[gate]\nmax_outsider_naming_rate = nan",
            "must be from 0 to 1",
        ),
        (
            "[privacy]\nforbid_raw_content = false",
            "forbid_raw_content cannot be disabled",
        ),
        (
            "[privacy]\nallow_network_features = true",
            "cannot be enabled",
        ),
        (
            "[extract]\nvocabulary = []",
            "extract.vocabulary cannot be empty",
        ),
        (
            r#"extract.vocabulary = ["read", "read"]"#,
            "extract.vocabulary[1] is listed twice",
        ),
        (
            r#"extract.vocabulary = ["read", "a/b"]"#,
            "extract.vocabulary[1] has a '/', but no event",
        ),
        (
            r#"extract.bit_target_kind = "a/b""#,
            "extract.bit_target_kind has a '/', but no event",
        ),
        ("[extract]\nmin_path_actions = 0", "must be at least 1"),
        (
            "[extract]\nscroll_burst_pause_ms = -1",
            "cannot be negative",
        ),
        (
            "[extract]\nallowed_typing_modes = []",
            "needs at least one input mode",
        ),
        (
            "[extract]\nallowed_pointer_modes = []",
            "needs at least one input mode",
        ),
    ];
    for (line, message) in cases {
        let error = parse_study_toml(&with(STUDY, line)).expect_err(line);
        let error = error.to_string();
        assert!(error.starts_with("study.toml: "), "{line}: {error}");
        assert!(error.contains(message), "{line}: {error}");
    }

    // A study that someone sends must not take over the screen with its error.
    let long = "x".repeat(70_000);
    for (key, shown) in [
        ("odd\u{202e}", "unknown field `odd\\u{202e}`"),
        (&long, "xxx..."),
    ] {
        let error = parse_study_toml(&with(STUDY, &format!("\"{key}\" = 1"))).unwrap_err();
        let error = error.to_string();
        assert!(error.contains(shown), "{error}");
        assert!(error.len() < 1100 && !error.contains('\u{202e}'));
    }

    let least = "[extract]\nscroll_burst_pause_ms = 0\nvocabulary = [\"read\", \"open\"]";
    parse_study_toml(&with(STUDY, least)).unwrap();

    let continuity = with(&with(STUDY, continuity), r#"claim = "enrolled_continuity""#);
    parse_study_toml(&continuity).unwrap();
    for setting in ["min_samples", "min_feature_overlap"] {
        let with_least = |least| with(&continuity, &format!("[continuity]\n{setting} = {least}"));
        parse_study_toml(&with_least(1)).unwrap();
        let error = parse_study_toml(&with_least(0)).expect_err(setting);
        let expected = format!("continuity.{setting} must be at least 1");
        assert!(error.to_string().contains(&expected), "{error}");
    }
    for limit in ["-0.1", "1.1", "nan"] {
        let line = format!("[continuity]\ndev_false_match_limit = {limit}");
        let error = parse_study_toml(&with(&continuity, &line)).expect_err(limit);
        assert!(
            error.to_string().contains("must be in [0.0, 1.0]"),
            "{error}"
        );
    }
}

/// A study file can come from someone else, and an error is often shown in a terminal.
#[test]
fn errors_do_not_repeat_hidden_characters_of_a_study_file() {
    for (line, expected) in [
        (r#"primary = "\u001b[2J@800""#, "primary names a view that"),
        (r#"primary = "\u001b[2J""#, "primary must be a view and"),
        (
            r#"primary = "\u001b[2J@soon""#,
            "primary must be a view and",
        ),
        (
            "[extract]\nvocabulary = [\"\\u001b[2J\"]",
            "extract.vocabulary[0] must be",
        ),
        (
            r#"candidates = ["a\u202e", "a\u202e"]"#,
            "candidates[1] is listed twice",
        ),
        (r#"claim = "\u001b[2J""#, "claim must be"),
        (r#""\u001b[2J" = 1"#, r"unknown field `\u{1b}[2J`"),
    ] {
        let error = parse_study_toml(&with(STUDY, line)).expect_err(line);
        let text = error.to_string();
        assert!(!text.contains(['\u{1b}', '\u{202e}']), "{text:?}");
        assert!(text.contains(expected), "{line}: {text}");
    }
}

/// A name in a study file may be as long as the same name in a label, and no longer.
#[test]
fn names_of_agents_may_be_as_long_as_in_a_label() {
    let study = |name: &str| {
        let code = |c: char| format!("\\U{:08X}", u32::from(c));
        let name: String = name.chars().map(code).collect();
        parse_study_toml(&with(STUDY, &format!("candidates = [\"A\", \"{name}\"]")))
    };
    study(&"\u{e9}".repeat(256)).unwrap();
    // Nobody could tell a name of spaces, or one of hidden characters, from an empty one.
    for odd in [&*"x".repeat(257), "", "B\n", " ", "\u{200b}", " \u{202e}"] {
        assert_eq!(
            study(odd).unwrap_err().to_string(),
            "study.toml: candidates[1] must be one line of at most 256 characters, some of them \
             visible"
        );
    }
    for name in ["B b", " B", "b\u{200b}", "\u{e9}"] {
        study(name).unwrap();
    }
}

#[test]
fn a_study_file_that_cannot_be_read_says_where_and_what_belongs_there() {
    let number = "must be a whole number from 0";
    let cases = [
        ("seed = \"SECRET, expected u32\"", format!("seed {number}")),
        ("seed = -1", format!("seed {number}")),
        ("seed = SECRET", "invalid string, expected `\"`, `'`".into()),
        ("SECRET", "expected `.`, `=`".into()),
        (
            "outside_candidate_test = \"SECRET\"",
            "outside_candidate_test must be true or false".into(),
        ),
        ("vary = \"SECRET\"", "vary must be a list".into()),
        ("vary = [1]", "vary[0] must be text in quotes".into()),
        ("audit = \"SECRET\"", "audit must be a section".into()),
        (
            "audit.solver_width_cap = \"SECRET\"",
            format!("audit.solver_width_cap {number}"),
        ),
        (
            "privacy.retention_days = 4294967296",
            format!("privacy.retention_days {number} to 4294967295"),
        ),
        (
            "gate.max_outsider_naming_rate = \"SECRET\"",
            "gate.max_outsider_naming_rate must be a number".into(),
        ),
        (
            "extract.scroll_burst_pause_ms = \"SECRET\"",
            "extract.scroll_burst_pause_ms must be a whole number".into(),
        ),
        (
            "recipe = \"SECRET\"",
            "recipe must be `agent` or `enrolled_continuity`".into(),
        ),
        ("recipe = 5", "recipe must be text in quotes".into()),
        (
            "x = 1",
            "unknown field `x`, expected one of `version`, `recipe`, `claim`, \
                   `candidates`, `vary`, `group_by`, `views`, `cutoffs_ms`, `cutoffs_steps`, \
                   `primary`, `outside_candidate_test`, `seed`, `audit`, `extract`, `gate`, \
                   `continuity`, `privacy`"
                .into(),
        ),
    ];
    for (line, problem) in cases {
        let study = with(STUDY, line);
        let error = parse_study_toml(&study).expect_err(line);
        let number = study.lines().count();
        assert_eq!(
            error.to_string(),
            format!("study.toml, line {number}: {problem}"),
            "{line}"
        );
    }
    let error = parse_study_toml(&STUDY.replace("version = 1", "version = \"SECRET\""));
    assert_eq!(
        error.unwrap_err().to_string(),
        "study.toml, line 2: version must be a whole number from 0 to 4294967295"
    );
    assert_eq!(
        parse_study_toml("").unwrap_err().to_string(),
        "study.toml, line 1: missing field `version`"
    );
}

/// A value can be private, or a part of something that was pasted in the wrong place.
#[test]
fn no_error_about_a_study_file_repeats_a_value() {
    let settings = [
        "version",
        "recipe",
        "claim",
        "candidates",
        "vary",
        "group_by",
        "views",
        "cutoffs_ms",
        "cutoffs_steps",
        "primary",
        "outside_candidate_test",
        "seed",
        "audit",
        "audit.min_complete_blocks",
        "audit.solver_width_cap",
        "extract",
        "extract.vocabulary",
        "extract.bit_target_kind",
        "extract.min_timing_pairs",
        "extract.scroll_burst_pause_ms",
        "extract.allowed_typing_modes",
        "gate",
        "gate.max_outsider_naming_rate",
        "continuity",
        "continuity.dev_false_match_limit",
        "privacy",
        "privacy.retention_days",
        "privacy.forbid_raw_content",
    ];
    let values = [
        "\"SECRET\\u001b[2J\"",
        "[\"SECRET\\n\", \"SECRET\\n\"]",
        "[\"SECRET\", \"SECRET\"]",
        "[\"SECRET\\n\"]",
        "-70314159",
        "70314159",
        "[-70314159]",
        "[70314159, 70314159]",
        "70314159.5",
        "7031415900000000000000",
        "{ SECRET = 70314159 }",
        "SECRET",
        "\"SECRET",
        "[SECRET]",
        "1970-01-01 # SECRET",
    ];
    for setting in settings {
        for value in values {
            let study = with(STUDY, &format!("{setting} = {value}"));
            let Err(error) = parse_study_toml(&study) else {
                continue;
            };
            let error = error.to_string();
            assert!(
                error.starts_with("study.toml"),
                "{setting} = {value}: {error}"
            );
            // The name of a setting that does not exist is not a value.
            let is_name = value.starts_with('{') && error.contains("unknown field `SECRET`");
            assert!(
                (is_name || !error.contains("SECRET")) && !error.contains("7031415"),
                "{setting} = {value}: {error}"
            );
        }
    }
}

/// The study with `line` in place of the line that sets the same thing, or at its end.
fn with(study: &str, line: &str) -> String {
    let setting = |l: &str| l.split(" = ").next().unwrap().to_string();
    let kept = study.lines().filter(|l| setting(l) != setting(line));
    kept.chain([line]).collect::<Vec<_>>().join("\n")
}

#[test]
fn assignment_register_preserves_timed_out_trials_and_rejects_duplicates() {
    let valid = vec![
        AssignmentRecord {
            trial_id: "t-001".into(),
            block_id: "east".into(),
            planned_role: PlannedRole::Known,
            source_revision: "rev1".into(),
            started_ms: 0,
            terminal_status: TerminalStatus::Completed,
            reason: None,
            participant_id: None,
            dropped_events: 0,
        },
        AssignmentRecord {
            trial_id: "t-002".into(),
            block_id: "east".into(),
            planned_role: PlannedRole::Known,
            source_revision: "rev1".into(),
            started_ms: 10,
            terminal_status: TerminalStatus::TimedOut,
            reason: Some("runner_timeout".into()),
            participant_id: None,
            dropped_events: 0,
        },
    ];
    validate_assignments(&valid).expect("timed-out assignments must be preserved");

    let mut dup = valid.clone();
    dup.push(valid[0].clone());
    assert!(matches!(
        validate_assignments(&dup),
        Err(AnorError::DuplicateTrialId { trial_id }) if trial_id == "t-001"
    ));
}

#[test]
fn observation_validation_enforces_two_clock_causality() {
    let bad = ObservationRecord {
        trial_id: "t-001".into(),
        stream_id: "s0".into(),
        seq: 0,
        event_kind: "read".into(),
        occurred_ms: 900,
        available_ms: 500,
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
    };
    assert_eq!(
        validate_observation(&bad).unwrap_err().to_string(),
        "available_ms cannot be before occurred_ms (trial 't-001')"
    );
}

#[test]
fn self_declared_labels_cannot_enter_primary_evaluation() {
    let lbl = LabelRecord {
        trial_id: "t-001".into(),
        interval_start_ms: 0,
        interval_end_ms: 800,
        target: "agent-alpha".into(),
        source: LabelSource::SelfDeclared,
        confidence: 1.0,
        segment_id: None,
    };
    assert!(matches!(
        validate_label_trust(&lbl, false, false),
        Err(AnorError::UntrustedLabelSource { .. })
    ));
}

#[test]
fn west_gate_bundle_compatibility_rejects_reordered_columns() {
    let fixture_str = include_str!("../../../tests/fixtures/west_gate/schema_compat.json");
    let v: serde_json::Value = serde_json::from_str(fixture_str).unwrap();
    let expected: BundleCompatibilitySpec = serde_json::from_value(v["expected"].clone()).unwrap();
    let valid: BundleCompatibilitySpec = serde_json::from_value(v["valid_actual"].clone()).unwrap();
    let swapped: BundleCompatibilitySpec =
        serde_json::from_value(v["swapped_columns_actual"].clone()).unwrap();

    verify_bundle_compatibility(&expected, &valid).expect("identical spec must pass");
    let err = verify_bundle_compatibility(&expected, &swapped)
        .expect_err("reordered columns with equal array shape must fail");
    assert!(matches!(
        err,
        AnorError::ColumnOrderMismatch {
            index: 0,
            ref expected,
            ref found
        } if expected == "count_read" && found == "count_open"
    ));
}

#[test]
fn a_model_is_refused_if_anything_about_its_input_differs() {
    let model = BundleCompatibilitySpec {
        model_id: "logistic".into(),
        view_name: "counts_v1".into(),
        view_revision: "gil-1".into(),
        cutoff_ms: 800,
        candidate_set_version: "one".into(),
        feature_names: vec!["count_read".into(), "count_open".into()],
        units: vec![PhysicalUnit::Count, PhysicalUnit::Count],
        supported_profiles: vec![],
    };
    type Change = fn(&mut BundleCompatibilitySpec);
    let changes: [(&str, Change); 6] = [
        ("view_name", |s| s.view_name = "path_v1".into()),
        ("view_revision", |s| s.view_revision = "gil-2".into()),
        ("cutoff_ms", |s| s.cutoff_ms = 801),
        ("candidate_set_version", |s| {
            s.candidate_set_version = "two".into()
        }),
        ("feature_names.len", |s| s.feature_names.truncate(1)),
        ("units", |s| s.units[1] = PhysicalUnit::Pixels),
    ];
    for (changed, change) in changes {
        let mut other = model.clone();
        change(&mut other);
        match verify_bundle_compatibility(&model, &other) {
            Err(AnorError::IncompatibleBundle { field, .. }) => assert_eq!(field, changed),
            other => panic!("{changed}: {other:?}"),
        }
    }
    // The name of the model says nothing about its input.
    let renamed = BundleCompatibilitySpec {
        model_id: "tree".into(),
        ..model.clone()
    };
    verify_bundle_compatibility(&model, &renamed).unwrap();
}

#[test]
fn withdrawal_ledger_taints_descendants_and_blocks_downstream_use() {
    let mut ledger = WithdrawalLedger::new();
    ledger.graph.register("participant-09", "source", vec![]);
    ledger
        .graph
        .register("view-grey-havens-09", "view", vec!["participant-09".into()]);
    ledger.graph.register(
        "template-grey-havens-09",
        "reference_template",
        vec!["view-grey-havens-09".into()],
    );
    ledger.graph.register(
        "report-eval-01",
        "report",
        vec!["template-grey-havens-09".into()],
    );

    let impact = ledger.revoke("participant-09", "participant_withdrawal_request");
    assert!(impact.requires_retraining);
    assert_eq!(
        impact.tainted_artifacts,
        vec![
            "report-eval-01",
            "template-grey-havens-09",
            "view-grey-havens-09"
        ]
    );
    assert!(matches!(
        ledger.ensure_permitted("participant-09"),
        Err(AnorError::WithdrawnRecord { .. })
    ));
    assert!(matches!(
        ledger.ensure_permitted("template-grey-havens-09"),
        Err(AnorError::WithdrawnRecord { .. })
    ));
}

#[test]
fn only_a_model_made_from_a_withdrawn_trial_needs_a_new_training() {
    let revoke = |kind: &str| {
        let mut ledger = WithdrawalLedger::new();
        ledger.graph.register("made", kind, vec!["trial".into()]);
        let impact = ledger.revoke("trial", "asked");
        assert_eq!(impact.tainted_artifacts, ["made"], "{kind}");
        (impact.requires_retraining, impact.audit_entry.action)
    };
    let retrain = "delete_views_and_trigger_retraining_review".to_owned();
    assert_eq!(revoke("model"), (true, retrain.clone()));
    assert_eq!(revoke("reference_template"), (true, retrain));
    assert_eq!(
        revoke("report"),
        (false, "delete_derived_artifacts".to_owned())
    );
}

#[test]
fn an_event_in_json_needs_only_what_it_says_itself() {
    let json = r#"{"trial_id": "t", "stream_id": "s", "seq": 0, "event_kind": "read",
        "occurred_ms": 5, "available_ms": 6, "clock_domain": "device_monotonic", "unit": "count"}"#;
    let expected = ObservationRecord {
        trial_id: "t".into(),
        stream_id: "s".into(),
        seq: 0,
        event_kind: "read".into(),
        occurred_ms: 5,
        available_ms: 6,
        device_ms: None,
        clock_domain: ClockDomain::DeviceMonotonic,
        unit: PhysicalUnit::Count,
        value: None,
        dx: None,
        dy: None,
        segment_id: 0,
        input_mode: InputMode::Programmatic,
        quality_flags: vec![],
        revision: 1,
    };
    let read: ObservationRecord = serde_json::from_str(json).unwrap();
    assert_eq!(read, expected);
    validate_observation(&read).unwrap();
    let with_flags = |flags: &str| {
        let json = json.replace('}', &format!(r#", "quality_flags": [{flags}]}}"#));
        serde_json::from_str::<ObservationRecord>(&json).map(|read| read.quality_flags)
    };
    assert_eq!(
        with_flags(r#""collection_gap", "segment_reset""#).unwrap(),
        [QualityFlag::CollectionGap, QualityFlag::SegmentReset]
    );
    assert!(with_flags(r#""gap""#).is_err());
}

#[test]
fn a_gap_in_the_recording_separates_events_and_an_insert_does_not() {
    let separate = QualityFlag::ALL.into_iter().filter(|f| f.is_boundary());
    assert_eq!(
        separate.collect::<Vec<_>>(),
        [
            QualityFlag::PrivacyBoundary,
            QualityFlag::PrivacyInterruption,
            QualityFlag::CollectionGap,
            QualityFlag::SegmentReset,
        ]
    );
}

#[test]
fn an_unknown_quality_flag_gets_the_list_of_those_there_are() {
    assert_eq!(
        AnorError::UnknownQualityFlag.to_string(),
        "quality_flags may hold only privacy_boundary, privacy_interruption, collection_gap, \
         segment_reset, automated_insert, composition_span"
    );
}

#[test]
fn manifest_roundtrip_and_sha256_determinism() {
    let manifest = RunManifest {
        schema_version: 2,
        study_revision: "second_age-01".into(),
        study_sha256: sha256_hex(b"study.toml"),
        input_snapshot_sha256: sha256_hex(b"snapshot"),
        extractor_versions: BTreeMap::from([("gil".into(), "0.1.0".into())]),
        seed: DEFAULT_SEED,
        scope: "research_only".into(),
        owner: "halbrand-ci".into(),
        retention_days: 90,
        allowed_outputs: vec!["report".into()],
        view_descriptors: BTreeMap::new(),
        artifact_checksums: BTreeMap::new(),
        written_by: BTreeMap::new(),
        created_at: None,
        splits_made_with: None,
        test_set_openings: vec![],
        checked_before_split: false,
        imported_with: None,
        changes: 0,
        other: BTreeMap::new(),
    };
    let json = serde_json::to_string(&manifest).unwrap();
    // A study that has nothing to say about these looks as it always did.
    for field in ["written_by", "checked_before_split", "imported_with"] {
        assert!(!json.contains(field), "{field}");
    }
    let parsed = RunManifest::from_json(&json).unwrap();
    assert_eq!(manifest, parsed);
    let checked = RunManifest {
        checked_before_split: true,
        ..manifest.clone()
    };
    let json = serde_json::to_string(&checked).unwrap();
    assert_eq!(RunManifest::from_json(&json).unwrap(), checked);
    assert_eq!(manifest.study_sha256.len(), 64);
}

#[test]
fn a_view_that_was_described_by_an_earlier_version_can_be_read() {
    let old = r#"{"name": "counts_v1", "revision": "gil-1.1.0", "feature_names": ["count_read"],
        "units": ["count"], "requires_adjacency": false,
        "supported_input_modes": ["mouse_keyboard"]}"#;
    let view: ViewDescriptor = serde_json::from_str(old).unwrap();
    assert_eq!(view.feature_names, ["count_read"]);
    assert!(view.feature_meanings.is_empty());
}

#[test]
fn the_first_test_is_the_first_one_that_lists_its_trials() {
    let trials = |openings: &str| {
        let json = format!(
            r#"{{"schema_version": 2, "study_revision": "r", "study_sha256": "",
                "input_snapshot_sha256": "", "extractor_versions": {{}}, "seed": 1, "scope": "s",
                "owner": "o", "retention_days": 1, "allowed_outputs": [],
                "test_set_openings": [{openings}]}}"#
        );
        let manifest = RunManifest::from_json(&json).unwrap();
        manifest.first_test_trials().cloned()
    };
    let old = r#"{"opened_at": "now", "models": {}}"#;
    let new =
        |trial: &str| format!(r#"{{"opened_at": "now", "models": {{}}, "trials": ["{trial}"]}}"#);
    assert_eq!(trials(old), None);
    let all = [old.to_owned(), new("t1"), new("t2")].join(", ");
    assert_eq!(trials(&all), Some(["t1".to_owned()].into()));
}

#[test]
fn a_manifest_without_its_test_openings_or_of_another_format_is_refused() {
    let manifest = |format: u32, openings: &str| {
        let json = format!(
            r#"{{"schema_version": {format}, "study_revision": "r", "study_sha256": "",
                "input_snapshot_sha256": "", "extractor_versions": {{}}, "seed": 1, "scope": "s",
                "owner": "o", "retention_days": 1, "allowed_outputs": []{openings}}}"#
        );
        RunManifest::from_json(&json)
    };
    let openings = r#", "test_set_openings": [{"opened_at": "now", "models": {"m": "1"}}]"#;
    let good = manifest(2, openings).unwrap();
    assert_eq!(good.test_set_openings[0].models["m"], "1");
    let error = manifest(2, "").unwrap_err().to_string();
    assert!(error.contains("test_set_openings"), "{error}");
    let other = manifest(1, openings).unwrap_err();
    assert!(matches!(
        other,
        AnorError::UnsupportedBundleFormat { found: 1, .. }
    ));
}

#[test]
fn audit_settings_that_cannot_work_are_refused() {
    let study = |audit: &str| {
        let raw = format!(
            r#"
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
views = ["counts_v1"]
cutoffs_ms = [800]
primary = "counts_v1@800"

[audit]
{audit}
"#
        );
        parse_study_toml(&raw).map_err(|e| e.to_string())
    };
    assert!(study("solver_width_cap = 20").is_ok());
    for width in [21, 64, 70] {
        let error = study(&format!("solver_width_cap = {width}")).unwrap_err();
        let expected = "solver_width_cap can be at most 20; wider tables";
        assert!(error.contains(expected), "{error}");
    }
    let error = study("min_complete_blocks = 0").unwrap_err();
    assert!(error.contains("at least 1 complete block"), "{error}");
    assert!(study("solver_work_limit = -1").is_err());
    assert_eq!(
        study("").unwrap().audit.solver_work_limit,
        5_000_000_000,
        "the default is a count of steps, which is the same on every machine"
    );
}

#[test]
fn privacy_rules_cannot_be_switched_off() {
    let study = |privacy: &str| {
        let toml = r#"
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
views = ["counts_v1"]
cutoffs_ms = [800]
primary = "counts_v1@800"
"#;
        parse_study_toml(&format!("{toml}[privacy]\n{privacy}\n"))
    };
    assert!(study("forbid_raw_content = true\nallow_network_features = false").is_ok());
    for setting in [
        "forbid_raw_content = false",
        "allow_network_features = true",
    ] {
        let error = study(setting).unwrap_err().to_string();
        let name = setting.split(' ').next().unwrap();
        assert!(
            error.contains(&format!("privacy.{name} cannot be")),
            "{error}"
        );
    }
}

#[test]
fn a_model_is_blocked_exactly_as_long_as_it_rests_on_a_withdrawn_trial() {
    let mut ledger = WithdrawalLedger::new();
    let made_from = |trials: &[&str]| trials.iter().map(|t| (*t).to_string()).collect();
    ledger.register("t1", "source", vec![]);
    ledger.register("t2", "source", vec![]);
    ledger.register("model/early", "model", made_from(&["t1", "t2"]));
    ledger.register("report/early", "report", made_from(&["t2"]));

    let impact = ledger.revoke("t1", "asked");
    assert_eq!(impact.tainted_artifacts, ["model/early"]);
    assert!(impact.requires_retraining);
    assert!(ledger.ensure_permitted("report/early").is_ok());

    // One that is made later from the same trial is blocked from the start.
    ledger.register("model/late", "model", made_from(&["t1"]));
    assert!(ledger.ensure_permitted("model/late").is_err());
    // Trained again without that trial, both may be used, and no longer depend on it.
    for model in ["model/early", "model/late"] {
        ledger.register(model, "model", made_from(&["t2"]));
        assert!(ledger.ensure_permitted(model).is_ok(), "{model}");
    }
    let again = ledger.revoke("t1", "asked again");
    assert_eq!(again.tainted_artifacts, [] as [&str; 0]);
    assert!(!again.requires_retraining);
}

#[test]
fn a_ledger_forgets_whose_every_withdrawn_trial_was() {
    let mut ledger = WithdrawalLedger::new();
    for (trial, person) in [("t1", "jane"), ("t2", "jane"), ("t3", "joe")] {
        ledger.register(trial, "trial", vec![person.into()]);
    }
    ledger.register("model/m", "model", vec!["t2".into(), "t3".into()]);
    ledger.revoke("jane", "moved away");
    // Only one of the trials still has data.
    ledger.forget(&["t1".to_owned()].into());
    assert_eq!(ledger.graph.descendants("jane"), [""; 0]);
    for trial in ["t1", "t2"] {
        assert_eq!(ledger.graph.get(trial).unwrap().parents, [""; 0]);
        assert_eq!(ledger.revoked_reasons[trial], "withdrawn");
    }
    let [entry] = &ledger.audit_log[..] else {
        panic!("{:?}", ledger.audit_log);
    };
    assert_eq!(
        (entry.record_id.as_str(), entry.reason.as_str()),
        ("jane", "withdrawn")
    );
    assert_eq!(entry.affected_artifacts, ["model/m"]);
    // Nobody withdrew the trial of the other person.
    assert_eq!(ledger.graph.get("t3").unwrap().parents, ["joe"]);
    assert!(ledger.ensure_permitted("t3").is_ok());
    assert!(ledger.ensure_permitted("model/m").is_err());
}
