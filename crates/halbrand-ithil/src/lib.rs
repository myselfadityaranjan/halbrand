//! `ithil`: replays a recorded trial as the scoring service saw it at a given moment.

#![warn(missing_docs, unnameable_types)]

//!
//! Replay sees only the records that had arrived by the cutoff (`available_ms <= cutoff_ms`). It
//! puts them in sequence order, keeps the first copy of an event that was sent twice, sets
//! conflicting versions aside, and splits each stream wherever something is missing. Losses are
//! reported, never hidden.

mod clock;
mod overload;
mod replay;

pub use clock::{to_server_clock, BatchClock};
pub use overload::{BoundedIngestionQueue, IngestionReport};
pub use replay::{
    replay_trial, IthilError, IthilResult, QuarantinePolicy, QuarantinedEvent, ReplayConfig,
    ReplaySegment, ReplaySummary, ReplayedStream, SequenceGap,
};
