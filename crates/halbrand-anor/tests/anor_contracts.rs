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
            "candidates lists 'A' twice",
        ),
        (
            r#"candidates = ["A", ""]"#,
            "candidates lists an empty name",
        ),
        (
            r#"candidates = ["A", "B\nC"]"#,
            r"candidates lists 'B\nC', which is not one line",
        ),
        (
            r#"views = ["counts_v1", "counts_v1"]"#,
            "views lists 'counts_v1' twice",
        ),
        (r#"vary = [""]"#, "vary lists an empty name"),
        (r#"group_by = ["x", ""]"#, "group_by lists an empty name"),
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
            "'path_v1' is not listed in views",
        ),
        (
            r#"primary = "counts_v1@801""#,
            "primary cutoff 801 is not listed in cutoffs_ms",
        ),
        (r#"primary = "counts_v1@soon""#, "invalid cutoff integer"),
        (continuity, "go together"),
        (r#"claim = "enrolled_continuity""#, "go together"),
        ("[continuity]", "[continuity] applies only to"),
        (
            r#"vary = ["runner", "runner"]"#,
            "vary lists 'runner' twice",
        ),
        (r#"group_by = ["a\tb"]"#, r"group_by lists 'a\tb', which"),
        (r#"group_by = ["x", "y", "x"]"#, "group_by lists 'x' twice"),
        (
            "[gate]\nmax_outsider_naming_rate = 1.01",
            "must be from 0 to 1 (got 1.01)",
        ),
        (
            "[gate]\nmax_outsider_naming_rate = nan",
            "must be from 0 to 1 (got NaN)",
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
            "extract.vocabulary lists 'read' more than once",
        ),
        ("[extract]\nmin_path_actions = 0", "must be at least 1"),
        (
            "[extract]\nscroll_burst_pause_ms = -1",
            "cannot be negative (got -1)",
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
        assert!(error.to_string().contains(message), "{line}: {error}");
    }

    // A study that someone sends must not take over the screen with its error.
    for (line, message) in [
        (
            "extract.vocabulary = [\"read\\u001b[2J\"]".to_owned(),
            "'read\\u{1b}[2J' in extract.vocabulary must be 1 to 48",
        ),
        (
            "extract.vocabulary = [\"read\", \"read\"]\nodd\u{202e} = 1".to_owned(),
            "cannot be used: line 10: expected",
        ),
        (
            format!("extract.vocabulary = [\"{}\"]", "x".repeat(70_000)),
            "x... must be 1 to 48",
        ),
    ] {
        let error = parse_study_toml(&with(STUDY, &line)).unwrap_err();
        let error = error.to_string();
        assert!(error.contains(message), "{error}");
        assert!(error.len() < 1000 && !error.contains(['\u{1b}', '\u{202e}']));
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
    for (odd, shown) in [
        (&*"x".repeat(257), &*format!("{}...", "x".repeat(80))),
        ("B\n", r"B\n"),
        (" ", " "),
        ("\u{200b}", r"\u{200b}"),
        (" \u{202e}", r" \u{202e}"),
    ] {
        let error = study(odd).unwrap_err().to_string();
        let expected = format!(
            "candidates lists '{shown}', which is not one line of at most 256 characters, some of \
             them visible"
        );
        assert!(error.contains(&expected), "{odd:?}: {error}");
    }
    for name in ["B b", " B", "b\u{200b}", "\u{e9}"] {
        study(name).unwrap();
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
    assert!(matches!(
        validate_observation(&bad),
        Err(AnorError::InvalidTimestampOrder { .. })
    ));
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
        let expected = format!("solver_width_cap can be at most 20 (got {width})");
        assert!(error.contains(&expected), "{error}");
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
