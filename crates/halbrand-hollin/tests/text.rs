//! What a reader sees on the screen.

mod common;

use common::{easy_study, fit_request, run, trials, B, BETWEEN};
use halbrand_hollin::{
    compare_runs, fit_models, markdown_lines, EstimatorName, FitRequest, Run, Trial,
};
use halbrand_westfold::SplitRole::{OutsiderCalibration, OutsiderDev, OutsiderTest, Test};
use EstimatorName::{Logistic, Majority};

/// Two easy agents plus outsiders that no model names, except for one in the test.
fn study() -> Vec<Trial> {
    let mut study = easy_study();
    study.extend(trials(10, OutsiderCalibration, "O1", &BETWEEN));
    study.extend(trials(10, OutsiderDev, "O1", &BETWEEN));
    study.extend(trials(3, OutsiderTest, "O2", &BETWEEN));
    study.extend(trials(1, OutsiderTest, "O3", &B));
    study
}

fn request(study: &[Trial]) -> FitRequest {
    FitRequest {
        challenger: Some(Majority),
        ..fit_request(study, Logistic)
    }
}

#[test]
fn fit_says_which_model_was_selected_and_why() {
    let (report, _) = fit_models(request(&study())).unwrap();
    let expected = "\
Trained on 20 trials, by counts_v1 after 800 ms. logistic was chosen on the selection trials, before the test.

On the trials for choosing a model:

  Model     Right  Wrong  Silent  Outsiders named
  majority      0      0       8          0 of 10
  logistic      8      0       0          0 of 10

majority stays silent, because no limits give names that are right often enough. Its best limits named 0 right and 0 wrong of 16 trials, and 0 of 10 outsider trials by 1 agent.
logistic may name agents. In calibration it named 16 right and 0 wrong of 16 trials, and 0 of 10 outsider trials by 1 agent.";
    assert_eq!(report.to_string(), expected);
}

#[test]
fn test_shows_the_selected_model_first() {
    let study = study();
    let (_, report) = run(&study, request(&study)).unwrap();
    let expected = "\
logistic was chosen on the selection trials, before the test.

  Model     Right  Wrong  Silent  Outsiders named
  logistic     12      0       0           1 of 4
  majority      0      0      12           0 of 4

logistic
  It may name agents. In calibration it named 16 right and 0 wrong of 16 trials, and 0 of 10 outsider trials by 1 agent.
  Named right: 100% of all trials (95% interval: 73.5% to 100%, from 12 independent groups)
  Wrong when it gave a name: 0% (95% interval: 0% to 26.5%, from 12 independent groups)
  Weakest agent: A, named right in 6 of 6 trials
  Outsiders named: 25% of trials by 2 outsider agents (95% interval: 0% to 100%, but rough with only 2 independent agents)

majority (for comparison only)
  It stays silent, because no limits give names that are right often enough. Its best limits named 0 right and 0 wrong of 16 trials, and 0 of 10 outsider trials by 1 agent.
  It never gave a name.

The test set was opened once.

Warning: logistic gave a known agent's name to 1 of 4 test outsiders: that is 25%, above the limit of 10%";
    assert_eq!(report.to_string(), expected);

    let lines = markdown_lines(&report);
    assert_eq!(
        lines[..2],
        [
            "- Model `logistic`: this model was chosen on the selection trials, before the test",
            "    - 12 right, 0 wrong, 0 silent, of 12 trials"
        ]
    );
    assert!(lines.contains(&"- Model `majority`: for comparison only".to_string()));
}

#[test]
fn compare_says_what_changed_and_whether_it_matters() {
    let study = study();
    let first = run(&study, fit_request(&study, Logistic)).unwrap().1;
    let second = run(&study, fit_request(&study, Majority)).unwrap().1;
    let run = |name, report| Run { name, report };
    let found = compare_runs(&run("one.hb", &first), &run("two.hb", &second)).unwrap();
    let expected = "\
A: one.hb with logistic
B: two.hb with majority
Changed: model, from logistic to majority

12 trials compared, in 12 independent groups.

  Run  Right  Wrong  Silent  Outsiders named
  A       12      0       0           1 of 4
  B        0      0      12           0 of 4

Named right by both: 0. Only by A: 12. Only by B: 0. By neither: 0.
Right names: A has 12 more. Two equally good runs would differ this much in less than 0.1% of cases.
Wrong names: as many in both runs.";
    assert_eq!(found.to_string(), expected);
}

#[test]
fn names_from_a_file_cannot_change_the_terminal() {
    let mut study = study();
    for t in &mut study {
        let role = t.record.role;
        let on = if role == Test {
            "\u{1b}[2Jtablet"
        } else {
            "laptop"
        };
        t.record
            .context
            .insert("platform".to_string(), on.to_string());
    }
    let text = run(&study, request(&study)).unwrap().1.to_string();
    assert!(!text.contains('\u{1b}'));
    assert!(text.contains("platform = \\u{1b}[2Jtablet"));
}
