//! `ithil` — Temporal analysis and deterministic two-clock replay engine.
//!
//! Guarantees that offline historical feature reconstruction sees *only* observations
//! whose service availability timestamp satisfies `available_ms <= cutoff_ms`, enforces
//! sequence ordering and gap segmentation, quarantines conflicting duplicates, and surfaces
//! bounded-queue overload as an explicit `Degraded` state.

pub mod overload;
pub mod replay;

pub use overload::{BoundedIngestionQueue, IngestionReport};
pub use replay::{
    replay_trial, IthilError, IthilResult, QuarantinePolicy, QuarantinedEvent, ReplayConfig,
    ReplaySegment, ReplaySummary, ReplayedStream, SequenceGap,
};
