//! `anor` — Runtime initialization, typed observation schemas, `.hb` bundle manifests,
//! and consent-withdrawal lineage tracking for Halbrand.
//!
//! All data-contract types in this crate are WASM-compatible and enforce strict separation
//! between content-free behavioral observations, experimental context, ground-truth labels,
//! and scoped identity references.

pub mod error;
mod json;
pub mod lineage;
pub mod manifest;
pub mod schema;
pub mod study;
mod text;

pub use error::{AnorError, AnorResult};
pub use json::{read_json, read_stored_json, stored_json_problem};
pub use lineage::{
    ArtifactLineageGraph, ArtifactNode, WithdrawalAuditEntry, WithdrawalImpact, WithdrawalLedger,
};
pub use manifest::{
    sha256_hex, verify_bundle_compatibility, BundleCompatibilitySpec, ImportedWith, RunManifest,
    TestOpening, BUNDLE_FORMAT,
};
pub use schema::{
    shown_field, validate_assignment, validate_assignments, validate_context, validate_identifier,
    validate_label_targets, validate_label_trust, validate_new_observation, validate_observation,
    validate_one_row_per_trial, validate_one_target_per_trial, validate_outcome, validate_text,
    AssessmentState, AssignmentRecord, ClaimLevel, ClockDomain, ContextRecord, Factor, FeatureView,
    InputMode, LabelRecord, LabelSource, ObservationRecord, OutcomeRecord, PhysicalUnit,
    PlannedRole, QualityFlag, RecipeKind, SourceGranularity, TerminalStatus, ViewDescriptor,
    LONGEST_FACTOR, LONGEST_TEXT, MAX_EXACT_INTEGER,
};
pub use study::{
    parse_study_toml, AuditConfig, ContinuityConfig, ExtractConfig, PrivacyConfig, StudyConfig,
    DEFAULT_SEED, MAX_SOLVER_WIDTH_CAP,
};
pub use text::{is_invisible, printable, printable_lines, shortened};
