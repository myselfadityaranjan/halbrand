//! Compares two agents of one study as if they were two versions of one agent.
//!
//! `cargo run --release -p halbrand-check --example compare_versions -- TRIALS.json OLD NEW [--markdown | --json]`

use std::error::Error;

use halbrand_check::diff::{compare, Versions};
use halbrand_check::{Effort, Run, Trials};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, old, new, form @ ..] = &args[..] else {
        return Err("give a file with trials and the names of the old and the new version".into());
    };
    let trials: Trials = serde_json::from_slice(&std::fs::read(path)?)?;
    let study = trials.measure()?;
    let runs = |of: &str| -> Vec<Run> {
        let runs = study.runs.iter().filter(|run| run.agent == of);
        runs.cloned().collect()
    };
    let versions = Versions {
        old: runs(old),
        new: runs(new),
        measures: study.measures.clone(),
        unit: study.unit.clone(),
        ..Versions::default()
    };
    let report = compare(versions, Effort::default())?;
    match form.first().map(String::as_str) {
        Some("--json") => println!("{}", serde_json::to_string_pretty(&report)?),
        Some("--markdown") => print!("{}", report.to_markdown()),
        _ => print!("{report}"),
    }
    Ok(())
}
