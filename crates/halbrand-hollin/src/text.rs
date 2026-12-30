//! The reports as text for a reader, one screen each.

use std::fmt::{self, Write};

use halbrand_estel::GroupedInterval;
use serde_json::json;

use crate::compare::{Change, Comparison, PairedTest, TrainingData};
use crate::estimator::EstimatorName;
use crate::scorecard::Scorecard;
use crate::slices::{shown_value, Slice};
use crate::study::{EvaluationReport, FitReport, ModelResult, SelectedBecause};

/// With fewer independent groups than this, no paired test can reach 5%.
const FEWEST_GROUPS: usize = 6;
/// How many unfamiliar conditions are written out. The rest is in the JSON report.
const MOST_CONDITIONS: usize = 8;

/// A share as a percentage with at most one decimal.
pub fn percent(share: f64) -> String {
    format!("{}%", (share * 1000.0).round() / 10.0)
}

/// `1 trial`, `2 trials`.
pub fn counted(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// A name from someone else's file, without characters that could change what a terminal shows.
fn shown(name: &str) -> String {
    let escape = |c: char| match c {
        c if c.is_control() => c.escape_default().to_string(),
        c => c.to_string(),
    };
    name.chars().map(escape).collect()
}

/// Writes a table with the first column to the left and all others to the right.
fn write_table(f: &mut fmt::Formatter<'_>, rows: &[Vec<String>]) -> fmt::Result {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |i: usize| {
        rows.iter()
            .filter_map(|r| r.get(i))
            .map(|c| c.chars().count())
            .max()
    };
    let widths: Vec<usize> = (0..columns).map(|i| width(i).unwrap_or(0)).collect();
    for row in rows {
        f.write_str("\n ")?;
        for (i, (cell, width)) in row.iter().zip(&widths).enumerate() {
            if i == 0 {
                write!(f, " {cell:<width$}")?;
            } else {
                write!(f, "  {cell:>width$}")?;
            }
        }
    }
    Ok(())
}

fn row(cells: [&dyn fmt::Display; 5]) -> Vec<String> {
    cells.iter().map(|cell| cell.to_string()).collect()
}

fn write_warnings(f: &mut fmt::Formatter<'_>, warnings: &[String]) -> fmt::Result {
    warnings
        .iter()
        .try_for_each(|w| write!(f, "\n\nWarning: {}", shown(w)))
}

/// Why this model is the one to report, as the end of a sentence that starts with its name.
fn why_selected(because: Option<SelectedBecause>) -> &'static str {
    match because {
        Some(SelectedBecause::BestOnSelection) => {
            "was chosen on the selection trials, before the test"
        }
        Some(SelectedBecause::Tied) => {
            "was asked for first, and no other model did better on the selection trials"
        }
        Some(SelectedBecause::OnlyModel) => "is the only model that was trained",
        Some(SelectedBecause::NoSelectionTrials) => {
            "was asked for first. It was not chosen on evidence, because the study has no \
             selection trials"
        }
        Some(SelectedBecause::ChosenForTest) => "was asked for when the test was started",
        None => "was selected in training by an earlier version of Halbrand",
    }
}

impl fmt::Display for FitReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let trials = self
            .models
            .values()
            .map(|m| m.fit_trials)
            .max()
            .unwrap_or(0);
        write!(
            f,
            "Trained on {}, by {} after {} {}.",
            counted(trials, "trial"),
            self.cutoff.view,
            self.cutoff.cutoff_ms,
            self.cutoff.cutoff_unit
        )?;
        write!(
            f,
            " {} {}.",
            self.selected_model,
            why_selected(self.selected_because)
        )?;
        let unlabelled = json!(self.unlabelled_trials);
        if let Some(counts) = unlabelled.as_object().filter(|counts| !counts.is_empty()) {
            let counts = counts
                .iter()
                .map(|(split, count)| format!("{count} {split}"));
            write!(
                f,
                "\n\nTrials without a label, which were not used: {}.",
                counts.collect::<Vec<_>>().join(", ")
            )?;
        }

        f.write_str("\n\nOn the trials for choosing a model:\n")?;
        let mut rows = vec![row([
            &"Model",
            &"Right",
            &"Wrong",
            &"Silent",
            &"Outsiders named",
        ])];
        rows.extend(self.selection.iter().map(|(name, found)| {
            let outsiders = format!("{} of {}", found.outsiders_named, found.outsider_trials);
            row([
                name,
                &found.correct,
                &found.wrong,
                &found.silent,
                &outsiders,
            ])
        }));
        write_table(f, &rows)?;

        f.write_char('\n')?;
        for (name, model) in &self.models {
            write!(f, "\n{name} {}.", model.gate.explain())?;
        }
        if self.negative_control {
            f.write_str(NEGATIVE_CONTROL)?;
        }
        write_warnings(f, &self.warnings)
    }
}

const NEGATIVE_CONTROL: &str = "\n\nThis is a negative control: some agents share no runner with \
     the others, so a good score may come from the runner alone.";

impl fmt::Display for EvaluationReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} {}.",
            self.selected_model,
            why_selected(self.selected_because)
        )?;
        let mut rows = vec![row([
            &"Model",
            &"Right",
            &"Wrong",
            &"Silent",
            &"Outsiders named",
        ])];
        rows.extend(self.in_order().map(|(name, result)| {
            let (known, outsiders) = (&result.scorecard.known, &result.scorecard.outsider);
            let named = format!("{} of {}", outsiders.named_wrongly, outsiders.assigned);
            row([&name, &known.correct, &known.wrong, &known.silent(), &named])
        }));
        write_table(f, &rows)?;
        for (name, result) in self.in_order() {
            let role = if name == self.selected_model {
                ""
            } else {
                " (for comparison only)"
            };
            write!(f, "\n\n{name}{role}")?;
            for line in result.explain(&self.settings.group_by) {
                write!(f, "\n  {line}")?;
            }
        }
        write!(
            f,
            "\n\nThe test set was opened {}.",
            times(self.test_set.times_opened)
        )?;
        if self.negative_control {
            f.write_str(NEGATIVE_CONTROL)?;
        }
        write_warnings(f, &self.warnings)
    }
}

fn times(count: usize) -> String {
    match count {
        1 => "once".to_string(),
        count => format!("{count} times"),
    }
}

impl EvaluationReport {
    /// The selected model first, because the others must not be picked by their test results.
    fn in_order(&self) -> impl Iterator<Item = (EstimatorName, &ModelResult)> {
        let mut models: Vec<_> = self
            .models
            .iter()
            .map(|(name, result)| (*name, result))
            .collect();
        models.sort_by_key(|(name, _)| *name != self.selected_model);
        models.into_iter()
    }
}

/// The lines about models in the Markdown report of a study.
pub fn markdown_lines(report: &EvaluationReport) -> Vec<String> {
    let mut lines = Vec::new();
    for (name, result) in report.in_order() {
        let role = if name == report.selected_model {
            format!("this model {}", why_selected(report.selected_because))
        } else {
            "for comparison only".to_string()
        };
        lines.push(format!("- Model `{name}`: {role}"));
        let known = &result.scorecard.known;
        lines.push(format!(
            "    - {} right, {} wrong, {} silent, of {}",
            known.correct,
            known.wrong,
            known.silent(),
            counted(known.labelled(), "trial")
        ));
        let explained = result.explain(&report.settings.group_by).into_iter();
        lines.extend(explained.map(|line| format!("    - {line}")));
    }
    lines
}

impl ModelResult {
    /// What the result means, one short line for each point.
    fn explain(&self, group_by: &[String]) -> Vec<String> {
        let Scorecard {
            known, outsider, ..
        } = &self.scorecard;
        let mut lines = vec![format!("It {}.", self.gate.explain())];
        if known.issued + outsider.named_wrongly == 0 {
            lines.push("It never gave a name.".to_string());
        } else {
            lines.extend(self.explain_names());
        }
        for (count, what) in [
            (
                known.unlabelled,
                "without a label, so nobody can say whether a name is right",
            ),
            (
                known.withdrawn + outsider.withdrawn,
                "withdrawn after planning",
            ),
        ] {
            if count > 0 {
                lines.push(format!("Not counted: {}, {what}", counted(count, "trial")));
            }
        }
        lines.extend(self.unfamiliar(group_by));
        lines
    }

    fn explain_names(&self) -> Vec<String> {
        let Scorecard {
            known,
            outsider,
            uncertainty,
            ..
        } = &self.scorecard;
        let mut lines = Vec::new();
        let right = known.correct as f64 / known.labelled().max(1) as f64;
        lines.push(format!(
            "Named right: {} of all trials{}",
            percent(right),
            interval(uncertainty.accuracy.as_ref(), "group")
        ));
        match known.selective_error {
            None => lines.push("It never gave a known agent a name.".to_string()),
            Some(error) => lines.push(format!(
                "Wrong when it gave a name: {}{}",
                percent(error),
                interval(uncertainty.selective_error.as_ref(), "group")
            )),
        }
        let recalls = known.per_candidate.iter();
        let weakest = recalls.min_by(|(_, a), (_, b)| a.recall.total_cmp(&b.recall));
        if let Some((name, agent)) = weakest.filter(|_| known.issued > 0) {
            lines.push(format!(
                "Weakest agent: {}, named right in {} of {}",
                shown(name),
                agent.correct,
                counted(agent.assigned, "trial")
            ));
        }
        let agents = known.per_candidate.iter();
        let never: Vec<String> = agents
            .filter(|(_, agent)| agent.times_named == 0)
            .map(|(name, _)| shown(name))
            .collect();
        if !never.is_empty() && known.issued > 0 {
            lines.push(format!("It never gave these names: {}", never.join(", ")));
        }
        if let Some(rate) = outsider.naming_rate_assigned {
            lines.push(format!(
                "Outsiders named: {} of trials by {}{}",
                percent(rate),
                counted(outsider.agents, "outsider agent"),
                interval(uncertainty.outsider_naming.as_ref(), "agent")
            ));
        }
        lines
    }

    /// Results under conditions that the model never met in training.
    fn unfamiliar(&self, group_by: &[String]) -> Vec<String> {
        let by_value = self.conditions.slices.iter().flat_map(|(field, values)| {
            let label = move |value: &str| format!("{field} = {}", shown(shown_value(value)));
            values
                .iter()
                .map(move |(value, slice)| (field, label(value), slice))
        });
        let summed = self.conditions.wide_fields.iter();
        let summed = summed.filter_map(|(field, wide)| {
            Some((
                field,
                format!("new values of {field}"),
                wide.not_seen_in_fit.as_ref()?,
            ))
        });
        let is_new = |(field, _, slice): &(&String, String, &Slice)| {
            !slice.seen_in_fit && !group_by.contains(field)
        };
        let new: Vec<_> = by_value.chain(summed).filter(is_new).collect();
        let more = new.len().saturating_sub(MOST_CONDITIONS);
        let mut lines: Vec<String> = new
            .into_iter()
            .take(MOST_CONDITIONS)
            .map(|(_, label, slice)| {
                let mut line = format!(
                    "On {label}, unlike every trial it learned from: {} right, {} wrong, {} silent",
                    slice.known.correct, slice.known.wrong, slice.known.silent
                );
                if slice.outsiders.assigned > 0 {
                    let _ = write!(
                        line,
                        ", {} of {} outsiders named",
                        slice.outsiders.named, slice.outsiders.assigned
                    );
                }
                line
            })
            .collect();
        if more > 0 {
            lines.push(format!(
                "And {} more, listed in the JSON report",
                counted(more, "condition")
            ));
        }
        lines
    }
}

fn interval(found: Option<&GroupedInterval>, unit: &str) -> String {
    let Some(found) = found else {
        return format!(" (no interval: that takes at least two independent {unit}s)");
    };
    format!(
        " ({}% interval: {} to {}, from {})",
        ((1.0 - found.alpha) * 100.0).round(),
        percent(found.lower),
        percent(found.upper),
        counted(found.n_groups, &format!("independent {unit}"))
    )
}

impl fmt::Display for Comparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "A: {} with {}", shown(&self.run_a), self.model_a)?;
        write!(f, "\nB: {} with {}", shown(&self.run_b), self.model_b)?;
        if self.changed_settings.is_empty() {
            f.write_str("\nBoth runs have the same settings.")?;
        }
        for (name, Change { a, b }) in &self.changed_settings {
            let short = |value: &serde_json::Value| match value.as_str() {
                Some(text) => shown(text),
                None => shown(&value.to_string()),
            };
            write!(f, "\nChanged: {name}, from {} to {}", short(a), short(b))?;
        }
        f.write_str(match self.training_data {
            TrainingData::Same => "\nBoth models were trained on the same data.",
            TrainingData::Different => {
                "\nThe models were trained on different data: their trials, labels, conditions, \
                 groups or splits are not the same."
            }
            TrainingData::Unknown => {
                "\nNobody can tell whether the models were trained on the same data, because an \
                 earlier version of Halbrand did not record it."
            }
        })?;
        let control = match (self.negative_control_a, self.negative_control_b) {
            (false, false) => None,
            (true, false) => Some("A is a negative control"),
            (false, true) => Some("B is a negative control"),
            (true, true) => Some("Both runs are negative controls"),
        };
        if let Some(control) = control {
            write!(
                f,
                "\n{control}: some agents share no runner with the others, so a good score may \
                 come from the runner alone."
            )?;
        }

        write!(
            f,
            "\n\n{} compared, in {}.",
            counted(self.compared_trials, "trial"),
            counted(self.independent_groups, "independent group")
        )?;
        let left_out = &self.left_out;
        for (count, why) in [
            (self.only_in_a, "tested in A alone"),
            (self.only_in_b, "tested in B alone"),
            (
                left_out.different_recordings,
                "with the same ID but different recordings",
            ),
            (left_out.different_labels, "with different labels"),
            (left_out.unlabelled, "without a label"),
            (
                left_out.known_in_one_run_only,
                "of agents that only one run knows",
            ),
        ] {
            if count > 0 {
                write!(f, " Left out: {} {why}.", counted(count, "trial"))?;
            }
        }
        if self.compared_trials == 0 {
            return f
                .write_str(" The runs have nothing in common, so neither can be called better.");
        }

        let mut rows = vec![row([
            &"Run",
            &"Right",
            &"Wrong",
            &"Silent",
            &"Outsiders named",
        ])];
        for (run, counts, named) in [
            ("A", &self.counts_a, self.outsiders.named_a),
            ("B", &self.counts_b, self.outsiders.named_b),
        ] {
            let outsiders = format!("{named} of {}", self.outsiders.compared_trials);
            rows.push(row([
                &run,
                &counts.correct,
                &counts.wrong,
                &counts.silent,
                &outsiders,
            ]));
        }
        f.write_char('\n')?;
        write_table(f, &rows)?;
        write!(
            f,
            "\n\nNamed right by both: {}. Only by A: {}. Only by B: {}. By neither: {}.",
            self.both_correct, self.only_a_correct, self.only_b_correct, self.neither_correct
        )?;
        let (a, b) = (self.counts_a, self.counts_b);
        write_test(f, "Right names", a.correct, b.correct, self.right_names)?;
        write_test(f, "Wrong names", a.wrong, b.wrong, self.wrong_names)
    }
}

fn write_test(
    f: &mut fmt::Formatter<'_>,
    what: &str,
    a: usize,
    b: usize,
    test: PairedTest,
) -> fmt::Result {
    if a == b {
        return write!(f, "\n{what}: as many in both runs.");
    }
    let more = if a > b { "A" } else { "B" };
    write!(f, "\n{what}: {more} has {} more. ", a.abs_diff(b))?;
    if test.groups_that_differ < FEWEST_GROUPS {
        write!(
            f,
            "Only {} differ, which is too few to tell this from chance.",
            counted(test.groups_that_differ, "independent group")
        )
    } else {
        let cases = if test.p_value < 0.001 {
            "less than 0.1%".to_string()
        } else {
            percent(test.p_value)
        };
        write!(
            f,
            "Two equally good runs would differ this much in {cases} of cases."
        )
    }
}
