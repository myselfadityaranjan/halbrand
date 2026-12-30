//! Reads the traces that AI agents leave behind and keeps only what they did, in which order.
//!
//! Every harness names its tools in its own way. This crate turns each step of a trace into one of
//! six shared [`Action`]s, so that agents can be compared across harnesses. No text, code, path or
//! command is kept.

mod action;
mod json;
mod shell;
mod trace;

pub use action::{Action, Actions};
pub use json::parse_json;
pub use shell::shell_action;
pub use trace::{
    harbor, is_harbor_log, mini_swe_agent, openhands, read_trace, supported_in_harbor, TraceError,
};
