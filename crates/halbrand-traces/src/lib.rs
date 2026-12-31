//! Reads the traces that AI agents leave behind and keeps only what they did, in which order.

#![warn(unnameable_types)]

//!
//! Every harness names its tools in its own way. This crate turns each step of a trace into one of
//! six shared [`Action`]s, so that agents can be compared across harnesses. No text, code, path or
//! command is kept.

mod action;
mod archive;
mod fields;
mod folder;
mod formats;
mod jobs;
mod json;
mod layout;
mod read;
mod recorder;
mod room;
mod shell;
mod spans;
mod study;
mod time;
mod tools;
mod trace;

pub use action::{Action, Actions, Calls, Known, ShellUse};
pub use folder::{read_folder, read_folder_until, Found, ImportError, Outside, Run};
pub use json::parse_json;
pub use layout::{Layout, Pattern};
pub use shell::{read_script, shell_action, Script};
pub use spans::{SpanCounts, Spans};
pub use study::{
    describe, plan_study, study_toml, Cell, Failure, Import, Report, Trial, Unreadable, CUTOFFS,
};
pub use tools::{Rule, ToolList, ToolMap, ToolMapError, ToolUse, UnknownTools};
pub use trace::{read_traces, Origin, Outcome, Trace, TraceError};
