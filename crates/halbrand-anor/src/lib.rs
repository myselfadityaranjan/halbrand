//! The settings, records and file formats that all parts of Halbrand share.

#![warn(missing_docs, unnameable_types)]

//!
//! What an agent did, the conditions it ran under and which agent it was are separate records, so
//! that no model can see its own answer. Everything here also works in the browser.

mod error;
mod json;
mod lineage;
mod manifest;
mod schema;
mod study;
pub mod text;

pub use error::{AnorError, AnorResult};
pub use json::{read_json, read_stored_json, stored_json_problem};
pub use lineage::{
    ArtifactLineageGraph, ArtifactNode, WithdrawalAuditEntry, WithdrawalImpact, WithdrawalLedger,
    TRIAL,
};
pub use manifest::{
    sha256_hex, verify_bundle_compatibility, BundleCompatibilitySpec, ImportedWith, RunManifest,
    TestOpening, BUNDLE_FORMAT,
};
pub use schema::{
    is_name, shown_field, validate_assignment, validate_assignments, validate_context,
    validate_identifier, validate_label_targets, validate_label_trust, validate_new_observation,
    validate_observation, validate_one_row_per_trial, validate_one_target_per_trial,
    validate_outcome, validate_own_field, validate_text, AssessmentState, AssignmentRecord,
    ClaimLevel, ClockDomain, ContextRecord, Factor, FeatureView, InputMode, LabelRecord,
    LabelSource, ObservationRecord, OutcomeRecord, PhysicalUnit, PlannedRole, QualityFlag,
    RecipeKind, SourceGranularity, TerminalStatus, ViewDescriptor, CONTEXT_COLUMNS, LONGEST_FACTOR,
    LONGEST_TEXT, MAX_EXACT_INTEGER,
};
pub use study::{
    parse_study_toml, problem_with_names, AuditConfig, ContinuityConfig, ExtractConfig, GateConfig,
    PrivacyConfig, StudyConfig, DEFAULT_SEED, MAX_SOLVER_WIDTH_CAP,
};
pub use text::{is_invisible, printable, printable_lines, shortened};
