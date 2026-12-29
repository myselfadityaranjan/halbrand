//! `gil` — Signal utilities and content-free behavioral feature extractors.
//!
//! Every extractor in this crate is pure, deterministic, and WASM-compatible so the
//! identical Rust implementation runs across offline Python/Rust pipelines and live
//! browser TypeScript/WebAssembly hosts.

pub mod extractors;

pub use extractors::{
    descriptor_for_view, extract_view, ExtractOptions, GilError, GilResult, ViewKind,
    GIL_EXTRACTOR_REVISION,
};
