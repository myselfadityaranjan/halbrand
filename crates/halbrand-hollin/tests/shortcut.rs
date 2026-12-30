//! How well the recording setup alone tells the agents apart.

use std::time::{Duration, Instant};

use halbrand_hollin::{setup_shortcut, SetupRow};

/// One trial for each task and agent. `context` gives the setup for a task and an agent.
fn share(
    tasks: usize,
    context: impl Fn(usize, &'static str) -> Vec<(&'static str, String)>,
) -> f64 {
    let rows: Vec<SetupRow> = (0..tasks)
        .flat_map(|task| ["A", "B", "C"].map(|agent| (task, agent)))
        .map(|(task, agent)| SetupRow {
            label: agent.to_string(),
            group: format!("task {task}"),
            context: context(task, agent)
                .into_iter()
                .map(|(field, value)| (field.to_string(), value))
                .collect(),
        })
        .collect();
    setup_shortcut(&rows).unwrap().unwrap()
}

#[test]
fn every_field_of_the_setup_counts() {
    // Each field tells one agent from the other two, so only both together name all three.
    let first = |agent| ("first", (agent == "A").to_string());
    let second = |agent| ("second", (agent == "B").to_string());
    assert_eq!(share(10, |_, agent| vec![first(agent), second(agent)]), 1.0);
    assert_eq!(share(10, |_, agent| vec![first(agent)]), 2.0 / 3.0);
    assert_eq!(
        share(10, |_, _| vec![("first", "same".to_string())]),
        1.0 / 3.0
    );
}

#[test]
fn a_start_time_for_every_trial_does_not_slow_planning_down() {
    let started = |task, agent| {
        let runner = ("runner", "X".to_string());
        vec![runner, ("started", format!("{task} {agent}"))]
    };
    let start = Instant::now();
    assert_eq!(share(1500, started), 1.0 / 3.0);
    // It takes a fraction of a second, but most of a minute if every trial holds a row of zeros.
    assert!(start.elapsed() < Duration::from_secs(20));
}
