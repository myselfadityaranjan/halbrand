//! The reports as text for a reader, one screen each.

use std::collections::BTreeSet;
use std::fmt::{self, Write};

use halbrand_anor::text::{
    as_code, count, list_some, listed, percent_in_tenths, printable, shortened, wrap, wrap_after,
    Table,
};
use halbrand_estel::GroupedInterval;
use serde_json::json;

use crate::compare::{Change, ComparisonReport, PairedTest, TrainingData, LONGEST_SETTING};
use crate::estimator::EstimatorName;
use crate::scorecard::Scorecard;
use crate::slices::{described, Slice};
use crate::study::{EvaluationReport, FitReport, ModelResult, SelectedBecause};

/// With fewer independent groups than this, no paired test can reach 5%.
const FEWEST_GROUPS: usize = 6;
/// Longer lists of agents end with how many more there are.
const MOST_NAMES: usize = 5;

/// An empty table of how models or runs did.
fn results(first: &str) -> Table {
    ["Right", "Wrong", "Silent", "Outsiders named"]
        .into_iter()
        .fold(Table::new().words(first), Table::numbers)
}

/// Adds how one of them did: the right, wrong and withheld names, and how many outsiders it named.
fn add(table: &mut Table, name: &str, names: [usize; 3], [named, outsiders]: [usize; 2]) {
    let [right, wrong, silent] = names.map(|n| n.to_string());
    let named = format!("{named} of {outsiders}");
    table.row([name, &right, &wrong, &silent, &named]);
}

fn write_warnings(f: &mut fmt::Formatter<'_>, warnings: &[String]) -> fmt::Result {
    warnings
        .iter()
        .try_for_each(|w| write!(f, "\n\n{}", wrap(&format!("Warning: {w}"))))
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
            "was asked for first. It was not chosen on evidence, because there are no usable \
             selection trials of known agents"
        }
        Some(SelectedBecause::ChosenForTest) => "was asked for when the test was started",
        None => "was selected in training by an earlier version of Halbrand",
    }
}

impl FitReport {
    /// Which model was chosen, and why.
    pub fn finding(&self) -> String {
        let why = why_selected(self.selected_because);
        format!("{} {why}.", self.selected_model)
    }
}

impl EvaluationReport {
    /// What the selected model did to the test trials.
    pub fn finding(&self) -> String {
        let model = self.selected_model;
        let Some(result) = self.models.get(&model) else {
            return format!("{model} was selected, but it was not tested.");
        };
        let (known, outsiders) = (&result.scorecard.known, &result.scorecard.outsider);
        let mut finding = format!(
            "{model} named {} of {} right and {} wrong, and was silent on {}.",
            known.correct,
            count(known.labelled(), "trial"),
            known.wrong,
            known.silent()
        );
        if outsiders.assigned > 0 {
            let _ = write!(
                finding,
                " It named {} of {}.",
                outsiders.named_wrongly,
                count(outsiders.assigned, "outsider trial")
            );
        }
        finding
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
        let trained = format!(
            "Trained on {}, by {} after {} {}. {} {}.",
            count(trials, "trial"),
            self.cutoff.view,
            self.cutoff.cutoff_ms,
            self.cutoff.cutoff_unit,
            self.selected_model,
            why_selected(self.selected_because)
        );
        f.write_str(&wrap(&trained))?;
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
        let mut table = results("Model");
        for (name, found) in &self.selection {
            let names = [found.correct, found.wrong, found.silent];
            let outsiders = [found.outsiders_named, found.outsider_trials];
            add(&mut table, name.as_str(), names, outsiders);
        }
        writeln!(f, "\n{table}")?;
        for (name, model) in &self.models {
            let gate = format!("{name} {}.", model.gate.explain());
            write!(f, "\n{}", wrap(&gate))?;
        }
        if self.negative_control {
            write!(f, "\n\n{}", wrap(NEGATIVE_CONTROL))?;
        }
        write_warnings(f, &self.warnings)
    }
}

const NEGATIVE_CONTROL: &str = "This is a negative control: some agents share no runner with the \
     others, so a good score may come from the runner alone.";

impl fmt::Display for EvaluationReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = why_selected(self.selected_because);
        writeln!(f, "{}", wrap(&format!("{} {why}.", self.selected_model)))?;
        let mut table = results("Model");
        for (name, result) in self.in_order() {
            let (known, outsiders) = (&result.scorecard.known, &result.scorecard.outsider);
            let names = [known.correct, known.wrong, known.silent()];
            let outsiders = [outsiders.named_wrongly, outsiders.assigned];
            add(&mut table, name.as_str(), names, outsiders);
        }
        write!(f, "\n{table}")?;
        for (name, result) in self.in_order() {
            if name == self.selected_model {
                write!(f, "\n\n{name}")?;
                for line in result.explain(printable) {
                    write!(f, "\n{}", wrap_after("  ", "    ", &line))?;
                }
            } else {
                let gate = result.gate.explain();
                let other = format!("{name} is for comparison only. It {gate}.");
                write!(f, "\n\n{}", wrap(&other))?;
            }
        }
        write!(
            f,
            "\n\nThe test set was opened {}.",
            times(self.test_set.times_opened)
        )?;
        let excluded = self.test_set.excluded;
        if excluded > 0 {
            let trials = count(excluded, "trial");
            write!(f, " The splits leave {trials} out of it.")?;
        }
        if self.negative_control {
            write!(f, "\n\n{}", wrap(NEGATIVE_CONTROL))?;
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
            count(known.labelled(), "trial")
        ));
        let explained = result.explain(as_code).into_iter();
        lines.extend(explained.map(|line| format!("    - {line}")));
    }
    lines
}

impl ModelResult {
    /// What the result means, one short line for each point. Names are written with `show`.
    fn explain(&self, show: fn(&str) -> String) -> Vec<String> {
        let Scorecard {
            known, outsider, ..
        } = &self.scorecard;
        let mut lines = vec![format!("It {}.", self.gate.explain())];
        if known.issued + outsider.named_wrongly == 0 {
            lines.push("It never gave a name.".to_string());
        } else {
            lines.extend(self.explain_names(show));
        }
        for (n, what) in [
            (
                known.unlabelled,
                "without a label, so nobody can say whether a name is right",
            ),
            (
                known.withdrawn.saturating_add(outsider.withdrawn),
                "withdrawn after planning",
            ),
        ] {
            if n > 0 {
                lines.push(format!("Not counted: {}, {what}", count(n, "trial")));
            }
        }
        lines.extend(self.unfamiliar(show));
        lines
    }

    fn explain_names(&self, show: fn(&str) -> String) -> Vec<String> {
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
            percent_in_tenths(right),
            interval(uncertainty.accuracy.as_ref(), "group")
        ));
        match known.selective_error {
            None => lines.push("It never gave a known agent a name.".to_string()),
            Some(error) => lines.push(format!(
                "Wrong when it gave a name: {}{}",
                percent_in_tenths(error),
                interval(uncertainty.selective_error.as_ref(), "group")
            )),
        }
        let recalls = known.per_candidate.iter();
        let weakest = recalls.min_by(|(_, a), (_, b)| a.recall.total_cmp(&b.recall));
        let weakest =
            weakest.filter(|(_, agent)| known.issued > 0 && agent.correct < agent.assigned);
        if let Some((name, agent)) = weakest {
            lines.push(format!(
                "Weakest agent: {}, named right in {} of {}",
                show(name),
                agent.correct,
                count(agent.assigned, "trial")
            ));
        }
        let agents = known.per_candidate.iter();
        let never: Vec<String> = agents
            .filter(|(_, agent)| agent.times_named == 0)
            .map(|(name, _)| show(name))
            .collect();
        if !never.is_empty() && known.issued > 0 {
            let never = list_some(&never, MOST_NAMES);
            lines.push(format!("It never gave these names: {never}"));
        }
        if let Some(rate) = outsider.naming_rate_assigned {
            lines.push(format!(
                "Outsiders named: {} of trials by {}{}",
                percent_in_tenths(rate),
                count(outsider.agents, "outsider agent"),
                interval(uncertainty.outsider_naming.as_ref(), "agent")
            ));
        }
        lines
    }

    /// Results under conditions that the model never met in training, one line for each field.
    fn unfamiliar(&self, show: fn(&str) -> String) -> Vec<String> {
        let listed = self.conditions.slices.iter().map(|(field, values)| {
            let new = values.iter().filter(|(_, slice)| !slice.seen_in_fit);
            let (names, slices): (BTreeSet<&str>, Vec<&Slice>) =
                new.map(|(value, slice)| (value.as_str(), slice)).unzip();
            (described(field, &names), slices)
        });
        let summed = self.conditions.wide_fields.iter().map(|(field, wide)| {
            let new = wide.not_seen_in_fit.iter().collect();
            (format!("new values of {field}"), new)
        });
        let new = listed.chain(summed).filter(|(_, new)| !new.is_empty());
        new.map(|(conditions, new)| {
            let sum = |count: fn(&Slice) -> usize| new.iter().map(|s| count(s)).sum::<usize>();
            let mut line = format!(
                "On {}, unlike every trial it learned from: {} right, {} wrong, {} silent",
                show(&conditions),
                sum(|s| s.known.correct),
                sum(|s| s.known.wrong),
                sum(|s| s.known.silent)
            );
            let outsiders = sum(|s| s.outsiders.assigned);
            if outsiders > 0 {
                let named = sum(|s| s.outsiders.named);
                let _ = write!(line, ", {named} of {outsiders} outsiders named");
            }
            line
        })
        .collect()
    }
}

fn interval(found: Option<&GroupedInterval>, unit: &str) -> String {
    let Some(found) = found else {
        return format!(" (no interval: that takes at least two independent {unit}s)");
    };
    format!(
        " ({}% interval: {} to {}, from {})",
        ((1.0 - found.alpha) * 100.0).round(),
        percent_in_tenths(found.lower),
        percent_in_tenths(found.upper),
        count(found.n_groups, &format!("independent {unit}"))
    )
}

impl fmt::Display for ComparisonReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut line = |text: &str| writeln!(f, "{}", wrap(text));
        line(&format!("A: {} with {}", self.run_a, self.model_a))?;
        line(&format!("B: {} with {}", self.run_b, self.model_b))?;
        if self.changed_settings.is_empty() {
            line("Both runs have the same settings.")?;
        }
        for (name, Change { a, b }) in &self.changed_settings {
            line(&format!(
                "Changed: {name}, from {} to {}",
                words(a),
                words(b)
            ))?;
        }
        line(match self.training_data {
            TrainingData::Same => "Both models were trained on the same data.",
            TrainingData::Different => {
                "The models were trained on different data: their trials, labels, conditions, \
                 groups or splits are not the same."
            }
            TrainingData::Unknown => {
                "Nobody can tell whether the models were trained on the same data, because an \
                 earlier version of Halbrand did not record it."
            }
        })?;
        let control = match (self.negative_control_a, self.negative_control_b) {
            (false, false) => None,
            (true, false) => Some("A is a negative control"),
            (false, true) => Some("B is a negative control"),
            (true, true) => Some("Both models are negative controls"),
        };
        if let Some(control) = control {
            line(&format!(
                "{control}: some agents share no runner with the others, so a good score may come \
                 from the runner alone."
            ))?;
        }

        let mut compared = format!(
            "{} compared, in {}.",
            count(self.compared_trials, "trial"),
            count(self.independent_groups, "independent group")
        );
        let left_out = &self.left_out;
        for (n, why) in [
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
                "of agents that only one model knows",
            ),
        ] {
            if n > 0 {
                let _ = write!(compared, " Left out: {} {why}.", count(n, "trial"));
            }
        }
        if self.compared_trials == 0 {
            compared.push_str(
                " The studies have nothing in common, so neither model can be called better.",
            );
            return write!(f, "\n{}", wrap(&compared));
        }
        write!(f, "\n{}", wrap(&compared))?;

        let mut table = results("Study");
        for (study, counts, named) in [
            ("A", &self.counts_a, self.outsiders.named_a),
            ("B", &self.counts_b, self.outsiders.named_b),
        ] {
            let names = [counts.correct, counts.wrong, counts.silent];
            let outsiders = [named, self.outsiders.compared_trials];
            add(&mut table, study, names, outsiders);
        }
        write!(f, "\n\n{table}")?;
        let named = format!(
            "Named right by both: {}. Only by A: {}. Only by B: {}. By neither: {}.",
            self.both_correct, self.only_a_correct, self.only_b_correct, self.neither_correct
        );
        write!(f, "\n\n{}", wrap(&named))?;
        let (a, b) = (self.counts_a, self.counts_b);
        let right = tested("Right names", a.correct, b.correct, self.right_names);
        let wrong = tested("Wrong names", a.wrong, b.wrong, self.wrong_names);
        write!(f, "\n{}\n{}", wrap(&right), wrap(&wrong))
    }
}

/// The value of a setting in words, so that a long list can go on in the next line.
fn words(value: &serde_json::Value) -> String {
    let word = |value: &serde_json::Value| match value.as_str() {
        Some(text) => text.to_owned(),
        None => value.to_string(),
    };
    let text = match value.as_array() {
        Some(list) if !list.is_empty() => listed(&list.iter().map(word).collect::<Vec<_>>()),
        _ => word(value),
    };
    shortened(&text, LONGEST_SETTING)
}

fn tested(what: &str, a: usize, b: usize, test: PairedTest) -> String {
    if a == b {
        return format!("{what}: as many by both models.");
    }
    let more = if a > b { "A" } else { "B" };
    let more = format!("{what}: {more} has {} more.", a.abs_diff(b));
    if test.groups_that_differ < FEWEST_GROUPS {
        let groups = test.groups_that_differ;
        let differ = if groups == 1 { "differs" } else { "differ" };
        format!(
            "{more} Only {} {differ}, which is too few to tell this from chance.",
            count(groups, "independent group")
        )
    } else {
        let cases = if test.p_value < 0.001 {
            "less than 0.1%".to_string()
        } else {
            percent_in_tenths(test.p_value)
        };
        format!("{more} Two equally good models would differ this much in {cases} of cases.")
    }
}
