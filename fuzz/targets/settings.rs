//! The settings of a study.

#![no_main]

use halbrand_bundle::parse_study;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    if let Ok(study) = parse_study(text) {
        study.validate().unwrap();
    }
});
