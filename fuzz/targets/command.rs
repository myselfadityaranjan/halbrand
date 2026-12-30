//! A command that an agent gave to a shell.

#![no_main]

use halbrand_traces::read_script;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|script: &str| {
    assert_eq!(read_script(script), read_script(script));
});
