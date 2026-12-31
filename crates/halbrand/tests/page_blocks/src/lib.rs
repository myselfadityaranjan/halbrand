//! The Rust code on the pages of the documentation. `build.rs` collects it, and `tests/pages.rs` of
//! the crate `halbrand` runs it.
#![allow(clippy::all, unused)]

include!(concat!(env!("OUT_DIR"), "/blocks.rs"));
