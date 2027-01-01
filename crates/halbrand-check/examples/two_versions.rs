//! Compares two versions of an agent on 100 tasks.
//!
//! `cargo run --release -p halbrand-check --example two_versions`

use halbrand_check::diff::{compare, Report, Versions};
use halbrand_check::{CheckError, Effort, Run};

/// These runs are made up. Read your own here.
fn run(version: &str, task: usize) -> Run {
    let solved = match version {
        "prompt-v1" => !task.is_multiple_of(10),
        _ => !task.is_multiple_of(4),
    };
    let tests = match version {
        "prompt-v1" => 2 + task % 3,
        _ => task % 2,
    };
    Run {
        agent: version.into(),
        harness: "mini".into(),
        harness_version: Some("1.7.0".into()),
        task: format!("task-{task}"),
        // Give related tasks the same group. These are not related.
        group: format!("task-{task}"),
        score: Some(if solved { 1.0 } else { 0.0 }),
        cost_usd: Some(0.20 + 0.03 * tests as f64),
        actions: [("read", 6 + task % 5), ("edit", 3), ("test", tests)]
            .map(|(action, times)| (action.to_string(), times as u64))
            .into(),
        ..Run::default()
    }
}

pub fn report() -> Result<Report, CheckError> {
    let versions = Versions {
        old: (0..100).map(|task| run("prompt-v1", task)).collect(),
        new: (0..100).map(|task| run("prompt-v2", task)).collect(),
        ..Versions::default()
    };
    compare(versions, Effort::default())
}

pub fn main() -> Result<(), CheckError> {
    print!("{}", report()?);
    Ok(())
}
