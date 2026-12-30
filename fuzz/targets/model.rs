//! The file of a trained model.

#![no_main]

use halbrand_hollin::Model;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let Ok(file) = serde_json::from_str(text) else {
        return;
    };
    let Ok(model) = Model::from_json(file) else {
        return;
    };
    // A model that was accepted is still accepted, and the same, after it was stored.
    let stored = model.to_json();
    let again = Model::from_json(stored.clone()).unwrap();
    assert_eq!(again.to_json(), stored);
});
