//! What all steps have found out, in one line for each.

use halbrand_anor::text::{count, listed, wrap_after};
use halbrand_check::Answer;

use crate::check::CheckReport;
use crate::report::StudyReport;

/// The text of `halbrand report`.
pub(super) fn overview(report: &StudyReport, study: &str) -> String {
    let steps = [
        (
            "plan",
            "Did every agent run every task?",
            "plan.json",
            report.plan.as_ref().map(|plan| plan.answer()),
        ),
        (
            "check",
            "Could the harness explain the differences?",
            "check.json",
            report.check.as_ref().map(answers),
        ),
        (
            "audit",
            "Could any model name the agents?",
            "audit.json",
            report.audit.as_ref().map(|audit| audit.answer()),
        ),
        (
            "fit",
            "Which model?",
            "fit.json",
            report.fit.as_ref().map(|fit| fit.finding()),
        ),
        (
            "test",
            "How good is it?",
            "evaluation.json",
            report.evaluation.as_ref().map(|test| test.finding()),
        ),
    ];
    let mut lines = vec![format!("What is known about {study}"), String::new()];
    for (step, question, file, found) in steps {
        let withheld = report.withheld.iter().find(|why| why.contains(file));
        let found = found.or_else(|| withheld.map(|why| format!("Not usable: {why}.")));
        let found = found.unwrap_or_else(|| "Not run yet.".to_owned());
        let found = format!("{question} {found}");
        lines.push(wrap_after(&format!("  {step:<5}  "), "         ", &found));
    }
    lines.push(String::new());
    lines.push("All warnings: --format md. All numbers: --format json.".to_owned());
    lines.join("\n")
}

/// How often each answer was given.
fn answers(check: &CheckReport) -> String {
    let found = &check.found;
    let behaviour = found.comparisons.iter().map(|c| c.verdict.answer());
    let mut text = tally("comparison", &Vec::from_iter(behaviour));
    let scores = found.scores.iter().map(|s| s.verdict.answer());
    let too_few = found.too_few_scores.iter().map(|_| Answer::CannotTell);
    let scores: Vec<Answer> = scores.chain(too_few).collect();
    if !scores.is_empty() {
        text += " Scores: ";
        text += &tally("comparison", &scores);
    }
    text
}

fn tally(what: &str, answers: &[Answer]) -> String {
    let kinds = [
        (Answer::Yes, "YES"),
        (Answer::CannotTell, "CAN'T TELL"),
        (Answer::No, "NO"),
    ];
    let counted = kinds.iter().filter_map(|(kind, word)| {
        let n = answers.iter().filter(|answer| *answer == kind).count();
        (n > 0).then(|| format!("{word} for {n}"))
    });
    let counted: Vec<String> = counted.collect();
    format!("{} of {}.", listed(&counted), count(answers.len(), what))
}
