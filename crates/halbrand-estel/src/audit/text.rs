//! The audit on one screen.

use std::fmt;

use halbrand_anor::printable;

use super::evidence::most_frequent;
use super::{
    Answer, AuditReport, BlocksInReach, Choice, Decision, EvidenceReport, InputKind, KeyReport,
    Pass, ViewReport,
};
use crate::limits::StopReason;

/// More views than this do not fit on one screen.
const MOST_ROWS: usize = 16;
const COLUMNS: [&str; 6] = [
    "View",
    "Blocks in reach",
    "Outsiders to name",
    "Known used",
    "Outsiders used",
    "Answer",
];

impl AuditReport {
    /// The answer in a sentence or two.
    pub fn answer(&self) -> String {
        match &self.recommendation.decision {
            Decision::TestOnFreshData(choice) => format!(
                "{} is worth a test on fresh data: some rule that reads its {} does what was asked.",
                choice.view,
                reads(choice.input),
            ),
            Decision::BoundIsUninformative(choice) => {
                let (passed, shuffles) = shuffled(choice);
                format!(
                    "This audit cannot say anything yet: {} passes, but so {} {passed} of \
                     {shuffles} tables with shuffled names.",
                    choice.view,
                    if passed == 1 { "does" } else { "do" },
                )
            }
            Decision::OutsidersNotAssessed { views } => format!(
                "The known agents can be told apart with {}, but no outsider could be used.",
                list(views)
            ),
            Decision::Unresolved { views } => {
                let why = match self.unresolved()[..] {
                    [(_, pass)] => pass.and_then(open_shuffles).map(|open| {
                        format!("it passes, but {open} with shuffled names were not finished")
                    }),
                    _ => None,
                };
                let why = why.unwrap_or("the solver reached a limit first".to_string());
                format!("Not decided for {}: {why}.", list(views))
            }
            Decision::NoListedViewPasses => {
                let which = if self.recommendation.views_without_evidence.is_empty() {
                    "listed view"
                } else {
                    "view with evidence"
                };
                format!("No {which} passes: no model that reads them could do what was asked.")
            }
            Decision::Unsupported => {
                let mut reasons = self.views.iter().filter_map(|(_, view)| match view {
                    ViewReport::Unsupported { reason } => Some(reason.as_str()),
                    ViewReport::Assessed(_) => None,
                });
                let reason = reasons.next().unwrap_or("the study lists no view");
                format!("No listed view can read these traces: {reason}.")
            }
        }
    }

    /// What the answer rests on, or what to do about it.
    fn advice(&self) -> Vec<String> {
        match &self.recommendation.decision {
            Decision::TestOnFreshData(choice) => {
                let mut lines = vec![
                    format!(
                        "It completes {} and names {} of {} usable outsiders. Models to try: {}.",
                        self.share_of_blocks(self.request.target),
                        choice.pass.at_most,
                        choice.pass.outsiders_usable,
                        choice.estimators.join(", ")
                    ),
                    "A pass only means that failure is not certain. It does not promise a good \
                     model."
                        .to_string(),
                ];
                lines.push(match choice.pass.shuffle {
                    Some(check) => format!(
                        "None of {} tables with shuffled names passes. {}",
                        check.shuffles,
                        repeated_keys(choice),
                    ),
                    None => "Nobody could check whether shuffled names pass too, because no block \
                             has two agents in the same harness."
                        .to_string(),
                });
                lines
            }
            Decision::BoundIsUninformative(choice) => {
                let reach = self.reach(choice);
                let more = if reach > self.request.target {
                    format!(
                        "Collect more tasks, or ask for more complete blocks (target). Up to \
                         {reach} are in reach. Choose the number before you look at new data."
                    )
                } else {
                    "Collect more tasks. No rule is known to complete more blocks in this budget."
                        .to_string()
                };
                vec![repeated_keys(choice), more]
            }
            Decision::OutsidersNotAssessed { .. } => vec![
                "So nobody knows how often a stranger would be given one of their names."
                    .to_string(),
                "Add development outsiders: trials of agents that the study does not list."
                    .to_string(),
            ],
            Decision::Unresolved { .. } => {
                let stopped = self.unresolved();
                let time = stopped.iter().any(|(by, _)| *by == StopReason::TimeLimit);
                let work = stopped.iter().any(|(by, _)| *by != StopReason::TimeLimit);
                let settings = match (work, time) {
                    (true, true) => "solver_work_limit and solver_time_limit_s",
                    (false, true) => "solver_time_limit_s",
                    _ => "solver_work_limit",
                };
                vec![format!(
                    "Raise {settings} under [audit] in study.toml. The tables with shuffled names \
                     share one more limit of the same size."
                )]
            }
            Decision::NoListedViewPasses => {
                let reports = self.views.iter().flat_map(|(_, view)| reports(view));
                let most = reports.map(|(_, r)| r.blocks_in_reach.at_most).max();
                vec![format!(
                    "The most that any view reaches is {}.",
                    self.share_of_blocks(most.unwrap_or(0))
                )]
            }
            Decision::Unsupported => Vec::new(),
        }
    }

    fn evidence(&self) -> impl Iterator<Item = &EvidenceReport> {
        self.views.iter().filter_map(|(_, view)| match view {
            ViewReport::Assessed(found) => Some(&found.evidence),
            ViewReport::Unsupported { .. } => None,
        })
    }

    /// What stopped the solver, and the pass that it was about to confirm.
    fn unresolved(&self) -> Vec<(StopReason, Option<&Pass>)> {
        let reports = self.views.iter().flat_map(|(_, view)| reports(view));
        let unresolved = reports.filter_map(|(_, report)| match &report.answer {
            Answer::Unresolved {
                stopped_by,
                unconfirmed_pass,
            } => Some((*stopped_by, unconfirmed_pass.as_ref())),
            _ => None,
        });
        unresolved.collect()
    }

    /// The most blocks that the chosen view is known to reach.
    fn reach(&self, choice: &Choice) -> usize {
        let view = self.views.iter().find(|(name, _)| *name == choice.view);
        match view {
            Some((_, ViewReport::Assessed(found))) => {
                found.for_input(choice.input).blocks_in_reach.at_least
            }
            _ => 0,
        }
    }

    /// Views that the answer says nothing about.
    fn without_evidence(&self) -> Option<String> {
        let views = &self.recommendation.views_without_evidence;
        (!views.is_empty()).then(|| {
            format!(
                "Nothing is known about {}: not one trial of a known agent can be used there.",
                list(views)
            )
        })
    }

    /// Blocks that no view can complete, and the most frequent reason.
    fn incomplete(&self) -> Option<String> {
        // A view without any evidence is a problem of its own.
        let usable = self.evidence().filter(|evidence| evidence.known_usable > 0);
        let mut views = usable.map(|evidence| &evidence.incomplete_blocks);
        let first = views.next()?;
        let views: Vec<_> = views.collect();
        let everywhere = |block: &&String| views.iter().all(|blocks| blocks.contains_key(*block));
        let blocks: Vec<&String> = first.keys().filter(everywhere).collect();
        let reasons = blocks.iter().flat_map(|block| &first[*block]);
        let reason = most_frequent(reasons.map(|why| why.split(':').next().unwrap_or(why)))?;
        Some(format!(
            "No rule can complete {} because known trials are missing, failed or have no evidence \
             (most often: {reason}).",
            self.share_of_blocks(blocks.len()),
        ))
    }

    /// Runs that no view could use, although their blocks are complete without them.
    fn failed_repeats(&self) -> Option<String> {
        let failed = self
            .evidence()
            .map(|evidence| evidence.failed_repeats.len());
        let failed = failed.min().filter(|failed| *failed > 0)?;
        Some(format!(
            "{} could not be used, but {} repeated and the other runs count.",
            count(failed, "known trial"),
            if failed == 1 { "was" } else { "were" },
        ))
    }

    fn share_of_blocks(&self, blocks: usize) -> String {
        format!("{blocks} of {}", count(self.dev_blocks, "block"))
    }

    fn rows(&self) -> Vec<[String; 6]> {
        let blank = || "-".to_string();
        let mut rows = Vec::new();
        for (name, view) in &self.views {
            let ViewReport::Assessed(found) = view else {
                let answer = "cannot read these traces".to_string();
                rows.push([name.clone(), blank(), blank(), blank(), blank(), answer]);
                continue;
            };
            let evidence = &found.evidence;
            let known = format!("{} of {}", evidence.known_usable, evidence.known_assigned);
            let outsiders = format!(
                "{} of {}",
                evidence.outsiders_usable, evidence.outsiders_assigned
            );
            for (input, report) in reports(view) {
                let name = match input {
                    InputKind::FeatureVector => name.clone(),
                    InputKind::ExactKey => "  its exact key".to_string(),
                };
                let (reach, cost) = match report.answer {
                    Answer::NoUsableEvidence { .. } => (blank(), blank()),
                    _ => {
                        let reach = reach(report.blocks_in_reach);
                        (format!("{reach} of {}", evidence.blocks), self.cost(report))
                    }
                };
                rows.push([
                    name,
                    reach,
                    cost,
                    known.clone(),
                    outsiders.clone(),
                    short(&report.answer),
                ]);
            }
        }
        rows
    }

    /// Outsiders that the best rule names at the requested target.
    fn cost(&self, report: &KeyReport) -> String {
        let point = report.frontier.curve.get(self.request.target);
        match point.and_then(|point| point.range()) {
            None => "impossible".to_string(),
            Some((least, Some(most))) if least == most => least.to_string(),
            Some((least, Some(most))) => format!("{least} to {most}"),
            Some((least, None)) => format!("{least} or more"),
        }
    }
}

impl fmt::Display for AuditReport {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let request = self.request;
        writeln!(
            f,
            "Could any model name these agents? {} of known agents in {}, {} of outsiders.",
            count(self.dev_known_trials, "development trial"),
            count(self.dev_blocks, "block"),
            self.dev_outsider_trials,
        )?;
        writeln!(
            f,
            "Asked for {}, with at most {} named and {} given a wrong name.\n",
            count(request.target, "complete block"),
            count(request.budget, "outsider"),
            count(request.max_known_errors, "known trial"),
        )?;
        writeln!(f, "{}", self.answer())?;
        for line in self.advice() {
            writeln!(f, "  {line}")?;
        }
        writeln!(f)?;
        let rows = self.rows();
        let shown = &rows[..rows.len().min(MOST_ROWS)];
        write_table(f, shown)?;
        if rows.len() > shown.len() {
            writeln!(
                f,
                "... and {} more rows in the full report",
                rows.len() - shown.len()
            )?;
        }
        let notes = [
            self.without_evidence(),
            self.incomplete(),
            self.failed_repeats(),
        ];
        for note in notes.into_iter().flatten() {
            writeln!(f, "\n{note}")?;
        }
        write!(
            f,
            "\nA block is in reach if some rule names all of its trials correctly within these \
             limits.\nOutsiders to name: the fewest for {}.",
            count(request.target, "complete block")
        )?;
        self.warnings
            .iter()
            .try_for_each(|warning| write!(f, "\n\nWarning: {}", printable(warning)))
    }
}

/// The report on the numbers of a view, and the one on its key if that says something else.
fn reports(view: &ViewReport) -> Vec<(InputKind, &KeyReport)> {
    let ViewReport::Assessed(found) = view else {
        return Vec::new();
    };
    let mut reports = vec![(InputKind::FeatureVector, &found.feature_vector)];
    let same = found.exact_key.answer == found.feature_vector.answer
        && found.exact_key.blocks_in_reach == found.feature_vector.blocks_in_reach;
    if !same {
        reports.push((InputKind::ExactKey, &found.exact_key));
    }
    reports
}

fn write_table(f: &mut fmt::Formatter, rows: &[[String; 6]]) -> fmt::Result {
    let mut widths = COLUMNS.map(str::len);
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let heading = COLUMNS.map(String::from);
    for row in std::iter::once(&heading).chain(rows) {
        let cells = row
            .iter()
            .zip(widths)
            .map(|(cell, width)| format!("{cell:<width$}"));
        writeln!(f, "{}", cells.collect::<Vec<_>>().join("  ").trim_end())?;
    }
    Ok(())
}

fn reads(input: InputKind) -> &'static str {
    match input {
        InputKind::FeatureVector => "numbers",
        InputKind::ExactKey => "exact key",
    }
}

fn reach(blocks: BlocksInReach) -> String {
    if blocks.at_least == blocks.at_most {
        blocks.at_most.to_string()
    } else {
        format!("{} to {}", blocks.at_least, blocks.at_most)
    }
}

fn short(answer: &Answer) -> String {
    match answer {
        Answer::TestOnFreshData(_) => "test on fresh data".to_string(),
        Answer::BoundIsUninformative(pass) => {
            let check = pass
                .shuffle
                .map(|s| format!(" ({} of {})", s.passed, s.shuffles));
            format!("shuffled names pass too{}", check.unwrap_or_default())
        }
        Answer::OutsidersNotAssessed { .. } => "no usable outsider".to_string(),
        Answer::Unresolved {
            stopped_by,
            unconfirmed_pass,
        } => {
            let limit = match stopped_by {
                StopReason::TimeLimit => "time limit",
                StopReason::WorkLimit | StopReason::EnumerationLimit => "work limit",
            };
            match unconfirmed_pass.as_ref().and_then(open_shuffles) {
                Some(open) => format!("passes, but {open} are open ({limit})"),
                None => format!("not decided ({limit})"),
            }
        }
        Answer::DoesNotPass => "does not pass".to_string(),
        Answer::NoUsableEvidence { reason } => format!("no usable trial ({reason})"),
    }
}

fn open_shuffles(pass: &Pass) -> Option<String> {
    let check = pass.shuffle?;
    Some(format!("{} of {} tables", check.undecided, check.shuffles))
}

fn shuffled(choice: &Choice) -> (usize, usize) {
    choice
        .pass
        .shuffle
        .map_or((0, 0), |s| (s.passed, s.shuffles))
}

/// A rule for keys that never occur again has only learned its trials by heart.
fn repeated_keys(choice: &Choice) -> String {
    format!(
        "Of the {} that the rule names, {} occur in more than one block.",
        count(choice.pass.keys, "key"),
        choice.pass.repeated_keys,
    )
}

fn count(n: usize, thing: &str) -> String {
    let plural = if n == 1 { "" } else { "s" };
    format!("{n} {thing}{plural}")
}

fn list(names: &[String]) -> String {
    const MOST: usize = 3;
    let shown = names[..names.len().min(MOST)].join(", ");
    match names.len().checked_sub(MOST) {
        Some(more) if more > 0 => format!("{shown} and {more} more"),
        _ => shown,
    }
}
