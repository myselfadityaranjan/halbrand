//! The smallest table on which agents can be named in each runner, but not in both at once.

use halbrand_anor::{ClockDomain, PlannedRole};

use super::recorder::{NewTrial, Recorder};
use super::MadeUpStudy;

const RECORDER: Recorder = Recorder {
    platform: "synthetic",
    protocol: "east_west",
    clock: ClockDomain::ServiceAvailability,
    delay: 10,
    labelled_until: 800,
};

/// The actions that the panel has.
pub const EAST_WEST_ACTIONS: [&str; 5] = ["O", "P", "R", "S", "W"];

/// Task, agent, runner, and the three things that the agent did.
const RUNS: [(&str, &str, &str, [&str; 3]); 12] = [
    ("east", "A", "X", ["R", "O", "R"]),
    ("east", "A", "Y", ["O", "R", "O"]),
    ("east", "B", "X", ["P", "R", "O"]),
    ("east", "B", "Y", ["P", "O", "R"]),
    ("east", "C", "X", ["W", "R", "O"]),
    ("east", "C", "Y", ["O", "O", "R"]),
    ("west", "A", "X", ["S", "O", "R"]),
    ("west", "A", "Y", ["R", "R", "O"]),
    ("west", "B", "X", ["P", "O", "R"]),
    ("west", "B", "Y", ["P", "R", "O"]),
    ("west", "C", "X", ["S", "R", "O"]),
    ("west", "C", "Y", ["W", "O", "R"]),
];

/// Two tasks, two runners, the agents A and B and the outsider C, with one run of each.
///
/// Up to 450 ms, a rule that names A and B in one task under both runners also has to name C once.
/// By 800 ms, whether the second action was R settles it. [Its frontier is in the
/// documentation](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/feasibility.md).
pub fn east_west() -> MadeUpStudy {
    let mut study = MadeUpStudy::new("east-west-v1", study_toml());
    for (task, agent, runner, actions) in RUNS {
        let role = match agent {
            "C" => PlannedRole::Outsider,
            _ => PlannedRole::Known,
        };
        RECORDER.add(
            &mut study,
            NewTrial {
                id: format!("{task}/{agent}/{runner}"),
                task,
                agent,
                runner,
                application: "synthetic_booking",
                role,
                events: [200, 550, 760].into_iter().zip(actions).collect(),
            },
        );
    }
    study
}

fn study_toml() -> String {
    format!(
        r#"version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
vary = ["runner"]
group_by = ["task_lineage"]
views = ["counts_v1", "counts_bit_v1", "order_v1"]
cutoffs_ms = [450, 800]
primary = "order_v1@800"
outside_candidate_test = true

[extract]
vocabulary = {EAST_WEST_ACTIONS:?}
bit_target_kind = "R"
"#
    )
}
