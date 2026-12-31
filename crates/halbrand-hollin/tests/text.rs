//! What a reader sees on the screen.

mod common;

use common::{easy_study, fit_request, run, test_request, trials, A, B, BETWEEN, FIRST_LOOK};
use halbrand_hollin::{
    compare_runs, fit_models, markdown_lines, EstimatorName, FitRequest, Run, SealedTest, Trial,
    WithdrawnTrial,
};
use halbrand_westfold::SplitRole::{
    Calibration, Fit, OutsiderCalibration, OutsiderDev, OutsiderTest, Test,
};
use EstimatorName::{Logistic, Majority};

/// The text without the places where its lines end.
fn sentences(report: &impl ToString) -> String {
    let text = report.to_string();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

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
Trained on 20 trials, by counts_v1 after 800 ms. logistic was chosen on the selection trials,
before the test.

On the trials for choosing a model:

  Model     Right  Wrong  Silent  Outsiders named
  majority      0      0       8          0 of 10
  logistic      8      0       0          0 of 10

majority stays silent, because no limits hold back outsiders and still give names that are right
often enough. Its best limits named 0 right and 0 wrong of 16 trials, and 0 of 10 outsider
trials by 1 agent.
logistic may name agents. In calibration it named 16 right and 0 wrong of 16 trials, and 0 of 10
outsider trials by 1 agent.";
    assert_eq!(report.to_string(), expected);
}

#[test]
fn fit_counts_the_trials_that_nobody_labelled() {
    let mut study = study();
    let known = study.iter_mut().filter(|t| t.record.role == Fit);
    known.take(3).for_each(|t| t.record.label = None);
    let calibration = study.iter_mut().find(|t| t.record.role == Calibration);
    calibration.unwrap().record.label = None;
    let text = fit_models(request(&study)).unwrap().0.to_string();
    let expected = "\n\nTrials without a label, which were not used: 1 calibration, 3 fit.\n\n";
    assert!(text.contains(expected));
}

#[test]
fn what_else_changed_between_two_runs_is_said_in_words() {
    let study = study();
    let first = run(&study, fit_request(&study, Logistic)).unwrap().1;
    let mut second = first.clone();
    let mut settings_and_data = |training: Option<&str>| {
        second.training_records_sha256 = training.map(str::to_string);
        let run = |name, report| Run { name, report };
        let found = compare_runs(&run("a", &first), &run("b", &second)).unwrap();
        let text = found.to_string();
        let lines = text.lines().skip(2).take_while(|line| !line.is_empty());
        lines.collect::<Vec<_>>().join(" ")
    };
    let same = first.training_records_sha256.as_deref();
    let settings = "Both runs have the same settings.";
    assert_eq!(
        settings_and_data(same),
        format!("{settings} Both models were trained on the same data.")
    );
    assert_eq!(
        settings_and_data(Some("others")),
        format!(
            "{settings} The models were trained on different data: their trials, labels, \
             conditions, groups or splits are not the same."
        )
    );
    let unknown = settings_and_data(None);
    assert!(unknown.starts_with(&format!("{settings} Nobody can tell whether")));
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
  It may name agents. In calibration it named 16 right and 0 wrong of 16 trials, and 0 of 10
    outsider trials by 1 agent.
  Named right: 100% of all trials (95% interval: 73.5% to 100%, from 12 independent groups)
  Wrong when it gave a name: 0% (95% interval: 0% to 26.5%, from 12 independent groups)
  Outsiders named: 25% of trials by 2 outsider agents (95% interval: 0% to 99.4%, from 2
    independent agents)

majority is for comparison only. It stays silent, because no limits hold back outsiders and
still give names that are right often enough. Its best limits named 0 right and 0 wrong of 16
trials, and 0 of 10 outsider trials by 1 agent.

The test set was opened once.

Warning: logistic gave a known agent's name in 1 of 4 trials by test outsiders. That is above
the limit of 10%: O3 in 1 of 1 trial";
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
Both models were trained on the same data.

12 trials compared, in 12 independent groups.

  Study  Right  Wrong  Silent  Outsiders named
  A         12      0       0           1 of 4
  B          0      0      12           0 of 4

Named right by both: 0. Only by A: 12. Only by B: 0. By neither: 0.
Right names: A has 12 more. Two equally good models would differ this much in less than 0.1% of
cases.
Wrong names: as many by both models.";
    assert_eq!(found.to_string(), expected);
}

#[test]
fn compare_says_which_trials_it_left_out() {
    let study = study();
    let first = run(&study, fit_request(&study, Logistic)).unwrap().1;
    let mut fewer = study.clone();
    let place = |study: &[Trial]| study.iter().position(|t| t.record.role == Test).unwrap();
    fewer.remove(place(&fewer));
    let unlabelled = place(&fewer);
    fewer[unlabelled].record.label = None;
    let second = run(&fewer, fit_request(&fewer, Logistic)).unwrap().1;
    let run = |name, report| Run { name, report };
    let text = |a, b| {
        compare_runs(&run("one", a), &run("two", b))
            .unwrap()
            .to_string()
    };
    let found = text(&first, &second);
    let expected = "10 trials compared, in 10 independent groups. Left out: 1 trial tested in A \
                    alone. Left out: 1 trial with different labels. ";
    let sentences = found.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(sentences.contains(expected), "{found}");
    assert!(!text(&first, &first).contains("Left out"));
}

#[test]
fn six_groups_are_enough_to_tell_two_runs_apart() {
    let text = |groups: usize| {
        let mut study = study();
        let sealed = study.iter_mut().filter(|t| t.record.role == Test);
        for (i, t) in sealed.enumerate() {
            t.record.group_id = format!("task {}", i % groups);
        }
        let named = run(&study, fit_request(&study, Logistic)).unwrap().1;
        let silent = run(&study, fit_request(&study, Majority)).unwrap().1;
        let run = |name, report| Run { name, report };
        let found = compare_runs(&run("a", &silent), &run("b", &named)).unwrap();
        sentences(&found)
    };
    assert!(text(6).contains(
        "Right names: B has 12 more. Two equally good models would differ this much in 3.1% of cases."
    ));
    assert!(text(5)
        .contains("Only 5 independent groups differ, which is too few to tell this from chance."));
    assert!(text(1)
        .contains("Only 1 independent group differs, which is too few to tell this from chance."));
}

#[test]
fn trials_that_do_not_count_are_mentioned() {
    let study = study();
    let (fit, models) = fit_models(fit_request(&study, Logistic)).unwrap();
    let mut request = test_request(&study, fit, &models);
    request.trials[0].record.label = None;
    request.withdrawn = [false, true]
        .map(|outsider| WithdrawnTrial {
            block_id: "gone".to_string(),
            outsider,
        })
        .to_vec();
    let text = SealedTest::new(request)
        .unwrap()
        .run(FIRST_LOOK)
        .unwrap()
        .to_string();
    assert!(text.contains("Not counted: 1 trial, without a label"));
    assert!(text.contains("Not counted: 2 trials, withdrawn after planning"));
}

#[test]
fn an_agent_that_is_never_named_is_mentioned() {
    let mut study = study();
    study.extend(trials(2, Test, "C", &BETWEEN));
    let text = run(&study, fit_request(&study, Logistic))
        .unwrap()
        .1
        .to_string();
    assert!(text.contains("Weakest agent: C, named right in 0 of 2 trials"));
    assert!(text.contains("It never gave these names: C\n"));
}

#[test]
fn a_name_that_was_only_given_wrongly_was_still_given() {
    let mut study = study();
    let sealed = study.iter_mut().filter(|t| t.record.role == Test);
    sealed.for_each(|t| t.view.values.reverse());
    let report = run(&study, fit_request(&study, Logistic)).unwrap().1;
    let text = report.to_string();
    assert!(text.contains("Weakest agent: A, named right in 0 of 6 trials"));
    assert!(!text.contains("It never gave"));
}

#[test]
fn unfamiliar_conditions_take_one_line_for_each_field() {
    let line = |values: usize| {
        let mut study = study();
        study.extend(trials(48, Test, "A", &A));
        for (i, t) in study.iter_mut().enumerate() {
            // Agent B is tested where training took place, and all others somewhere else.
            let is_new = match t.record.role {
                Test => t.record.label.as_deref() == Some("A"),
                role => role == OutsiderTest,
            };
            let site = if is_new { "new" } else { "old" };
            let site = format!("{site} {}", i % values);
            t.record.context.insert("site".to_string(), site);
        }
        let text = run(&study, fit_request(&study, Logistic)).unwrap().1;
        let text = sentences(&text);
        let lines: Vec<&str> = text.split(" On ").collect();
        assert_eq!(lines.len(), 2, "{text}");
        let end = lines[1].find(" The test set was opened").unwrap();
        format!("On {}", &lines[1][..end])
    };
    let results = "unlike every trial it learned from: 54 right, 0 wrong, 0 silent, 1 of 4 \
                   outsiders named";
    assert_eq!(line(1), format!("On site = new 0, {results}"));
    assert_eq!(
        line(3),
        format!("On site = new 0 or new 1 or new 2, {results}")
    );
    assert_eq!(line(4), format!("On 4 values of site, {results}"));
    assert_eq!(line(21), format!("On new values of site, {results}"));
}

#[test]
fn a_model_that_named_only_outsiders_did_give_names() {
    let mut study = study();
    let sealed = study.iter_mut().filter(|t| t.record.role == Test);
    sealed.for_each(|t| t.view.values = BETWEEN.to_vec());
    let report = run(&study, fit_request(&study, Logistic)).unwrap().1;
    let text = report.to_string();
    assert!(text.contains("It never gave a known agent a name."));
    assert!(text.contains("Outsiders named: 25% of trials"));
    for wrong in [
        "It never gave a name.",
        "It never gave these names",
        "Weakest agent",
    ] {
        assert!(!text.contains(wrong), "{text}");
    }
}

#[test]
fn a_calibration_without_outsiders_is_said_in_words() {
    let study = easy_study();
    let text = fit_models(fit_request(&study, Logistic)).unwrap().0;
    assert!(sentences(&text).contains(
        "In calibration it named 16 right and 0 wrong of 16 trials. There were no outsider trials."
    ));
}

#[test]
fn names_from_a_file_cannot_change_the_terminal() {
    let mut study = study();
    for t in &mut study {
        let role = t.record.role;
        let on = if role == Test {
            "\u{1b}[2Jtablet\nTested on: everything"
        } else {
            "laptop"
        };
        t.record
            .context
            .insert("platform".to_string(), on.to_string());
    }
    let text = run(&study, request(&study)).unwrap().1.to_string();
    assert!(!text.contains('\u{1b}'));
    assert!(text.contains("platform = \\u{1b}[2Jtablet\\nTested on: everything, unlike"));
    // No outsider was tested on it.
    assert!(!text.contains("of 0 outsiders"), "{text}");
}
