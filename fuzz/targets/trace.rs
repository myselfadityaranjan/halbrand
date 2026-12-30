//! A file that is said to be the trace of an agent.

#![no_main]

use halbrand_traces::{read_traces, ToolMap};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let read = || read_traces(text, &ToolMap::default(), None);
    // The same file always gives the same runs.
    assert_eq!(format!("{:?}", read()), format!("{:?}", read()));
});
