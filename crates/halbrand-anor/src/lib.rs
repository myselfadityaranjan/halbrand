//! `anor` — Runtime initialization, typed observation schemas, `.hb` bundle manifests,
//! and consent-withdrawal lineage tracking for Halbrand.
//!
//! All data-contract types in this crate are WASM-compatible and enforce strict separation
//! between content-free behavioral observations, experimental context, ground-truth labels,
//! and scoped identity references.

pub mod error;
pub mod lineage;
pub mod manifest;
pub mod schema;
pub mod study;

pub use error::{AnorError, AnorResult};
pub use lineage::{
    ArtifactLineageGraph, ArtifactNode, WithdrawalAuditEntry, WithdrawalImpact, WithdrawalLedger,
};
pub use manifest::{sha256_hex, verify_bundle_compatibility, BundleCompatibilitySpec, RunManifest};
pub use schema::{
    validate_assignments, validate_identifier, validate_label_trust, validate_observation,
    AssessmentState, AssignmentRecord, ClaimLevel, ClockDomain, ContextRecord, FeatureView,
    InputMode, LabelRecord, LabelSource, ObservationRecord, PhysicalUnit, PlannedRole, RecipeKind,
    ScopedAssessment, SourceGranularity, TerminalStatus, ViewDescriptor, MAX_EXACT_INTEGER,
};
pub use study::{
    parse_study_toml, AuditConfig, ContinuityConfig, ExtractConfig, PrivacyConfig, StudyConfig,
    DEFAULT_SEED,
};
