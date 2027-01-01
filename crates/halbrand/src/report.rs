//! Puts the reports of all steps together.

use std::fmt;

use halbrand_anor::text::{as_code, percent, printable};
use halbrand_anor::RunManifest;
use halbrand_bundle::{Contents, Reports, StoredReport};
use halbrand_check::MIN_TASKS;
use halbrand_estel::AuditReport;
use halbrand_hollin::{
    markdown_lines, EvaluationReport, FitReport, Stale, StoredEvaluation, TrialRecord,
};
use halbrand_westfold::PlanReport;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::check::CheckReport;
use crate::error::{Error, Result};
use crate::features;
use crate::fit::{records, settings};
use crate::stop::StopSignal;
use crate::study::{as_json, Study};
use crate::tables::{self, Trial};

pub(crate) const FIT: &str = "fit.json";
pub(crate) const EVALUATION: &str = "evaluation.json";

/// What every step has found out so far. Its text form is a page in Markdown.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StudyReport {
    /// The name of the folder that the study is in.
    #[serde(skip)]
    pub name: String,
    /// What the study says about itself.
    pub manifest: RunManifest,
    /// The result of `plan`.
    pub plan: Option<PlanReport>,
    /// The result of `check`.
    pub check: Option<CheckReport>,
    /// The result of `audit`.
    pub audit: Option<AuditReport>,
    /// The result of `fit`.
    pub fit: Option<FitReport>,
    /// The result of `test`.
    pub evaluation: Option<EvaluationReport>,
    /// Which results are left out, and why.
    pub withheld: Vec<String>,
}

impl Study {
    /// Puts the stored reports of all steps together. It leaves out what was made from withdrawn
    /// records, and a test that no longer describes the study.
    pub fn report(&self) -> Result<StudyReport> {
        self.stop.check()?;
        let names = ["plan.json", "check.json", "audit.json", FIT, EVALUATION];
        let mut stored = self.bundle.reports(&names)?;
        let mut test = Ok(None);
        if let Some(StoredReport::Text(_)) = stored.reports.get(EVALUATION) {
            test = match self.latest_test(&names) {
                Err(Error::Stopped) => return Err(Error::Stopped),
                // Someone may be halfway through a change to the study.
                Err(problem) => Err(format!(
                    "report/{EVALUATION} cannot be checked against the study: {problem}"
                )),
                Ok((as_now, test)) => {
                    stored = as_now;
                    test.map(Some).map_err(|stale| stale.to_string())
                }
            };
        }
        let mut found = Found {
            stored: &stored,
            withheld: Vec::new(),
        };
        let name = self.bundle.root().file_name().unwrap_or_default();
        Ok(StudyReport {
            name: name.to_string_lossy().into_owned(),
            plan: found.report("plan.json", "plan"),
            check: found.report("check.json", "check"),
            audit: found.report("audit.json", "audit"),
            fit: found.report(FIT, "fit"),
            evaluation: found.read(EVALUATION, |_| test).flatten(),
            withheld: found.withheld,
            manifest: stored.manifest,
        })
    }

    /// The reports as they are now, with the one of the last test if it may be shown.
    fn latest_test(&self, names: &[&str]) -> Result<(Reports, Result<EvaluationReport, Stale>)> {
        let (contents, stored) = self.bundle.load_newest_with_reports(names)?;
        let test = latest_test(&contents, &stored, &self.stop)?;
        Ok((stored, test))
    }
}

struct Found<'a> {
    stored: &'a Reports,
    withheld: Vec<String>,
}

impl Found<'_> {
    fn report<T: DeserializeOwned>(&mut self, name: &str, step: &str) -> Option<T> {
        self.read(name, |text| {
            serde_json::from_str(text).map_err(|_| {
                format!("report/{name} was made by another version of Halbrand; run {step} again")
            })
        })
    }

    fn read<T>(&mut self, name: &str, read: impl FnOnce(&str) -> Result<T, String>) -> Option<T> {
        let report = match self.stored.reports.get(name)? {
            StoredReport::NotWritten => return None,
            StoredReport::Withdrawn => Err(format!(
                "report/{name} was made from withdrawn records; run that step again"
            )),
            StoredReport::Text(text) => read(text),
        };
        report.map_err(|why| self.withheld.push(why)).ok()
    }
}

/// The report of the last test, or why it no longer describes the study.
pub(crate) fn latest_test(
    contents: &Contents,
    stored: &Reports,
    stop: &StopSignal,
) -> Result<Result<EvaluationReport, Stale>> {
    let json = |name| match stored.reports.get(name) {
        Some(StoredReport::Text(text)) => serde_json::from_str(text).unwrap_or_default(),
        _ => Value::Null,
    };
    let trials = tables::join(contents)?;
    let records_of = |is_wanted: fn(&Trial) -> bool| -> Result<Vec<TrialRecord>> {
        let wanted = trials.iter().filter(|t| !t.withdrawn && is_wanted(t));
        let wanted: Vec<&Trial> = wanted.collect();
        let events = features::events(contents, &wanted, stop)?;
        records(&wanted, &events, stop)
    };
    let stored = StoredEvaluation {
        evaluation: json(EVALUATION),
        fit: json(FIT),
        settings: settings(&contents.study),
        checksums: stored.manifest.artifact_checksums.clone(),
        development: records_of(|t| t.is_for_training())?,
        test: records_of(|t| t.is_sealed())?,
    };
    Ok(match stored.why_stale() {
        Some(why) => Err(why),
        None => serde_json::from_value(json(EVALUATION)).map_err(|_| Stale::EarlierVersion),
    })
}

impl fmt::Display for StudyReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Names in someone else's study must not add lines of their own.
        let lines = self.lines();
        let lines: Vec<String> = lines.iter().map(|line| printable(line)).collect();
        f.write_str(&lines.join("\n"))
    }
}

impl StudyReport {
    fn lines(&self) -> Vec<String> {
        let manifest = &self.manifest;
        let snapshot: String = manifest.input_snapshot_sha256.chars().take(16).collect();
        let mut lines = vec![
            format!("# Halbrand Study Report ({})", as_code(&self.name)),
            format!(
                "- Scope: {} | Seed: `{}`",
                as_code(&manifest.scope),
                manifest.seed
            ),
            format!("- Input Snapshot SHA-256: {}", as_code(&(snapshot + "..."))),
        ];
        let withheld = self.withheld.iter();
        lines.extend(withheld.map(|why| format!("- Withheld: {}", as_code(why))));
        lines.extend(self.other_versions());
        if let Some(plan) = &self.plan {
            lines.push(format!(
                "- Coverage Status: `{}` (missing slots: `{}`)",
                name_of(&plan.status),
                plan.coverage.missing_count
            ));
            let setup = plan.context_shortcut_accuracy;
            if let Some((accuracy, chance)) = setup.zip(plan.context_shortcut_chance) {
                lines.push(format!(
                    "- Recording setup alone: names the right agent in {} of trials (chance {})",
                    percent(accuracy),
                    percent(chance)
                ));
            }
            warn(&mut lines, &plan.warnings);
        }
        if let Some(check) = &self.check {
            lines.extend(check.found.comparisons.iter().map(|pair| {
                let agents = pair
                    .agents
                    .each_ref()
                    .map(|name| as_code(name))
                    .join(" vs ");
                format!(
                    "- Harness check, {agents}: {}",
                    pair.finding(&check.found.unit)
                )
            }));
            let scores = check.found.scores.iter();
            let scores = scores.map(|s| (&s.agents, &s.harnesses, s.verdict.finding()));
            let why = format!(
                "Fewer than {MIN_TASKS} tasks have a score from both agents in both harnesses."
            );
            let too_few = check.found.too_few_scores.iter();
            let too_few = too_few.map(|s| (&s.agents, &s.harnesses, &*why));
            lines.extend(scores.chain(too_few).map(|(agents, harnesses, finding)| {
                let agents = agents.each_ref().map(|name| as_code(name)).join(" vs ");
                let harnesses = harnesses.each_ref().map(|name| as_code(name));
                let harnesses = harnesses.join(" and ");
                format!("- Scores of {agents} in {harnesses}: {finding}")
            }));
            warn(&mut lines, &check.warnings);
        }
        if let Some(audit) = &self.audit {
            lines.push(format!("- Feasibility audit: {}", audit.answer()));
            warn(&mut lines, &audit.warnings);
        }
        if let Some(fit) = &self.fit {
            if fit.negative_control {
                lines.push(
                    "- This is a negative control: agents share no runner, so a good score may \
                     come from the runner alone"
                        .to_owned(),
                );
            }
            warn(&mut lines, &fit.warnings);
        }
        if let Some(evaluation) = &self.evaluation {
            let opened = evaluation.test_set.times_opened;
            lines.push(format!("- Test set opened: {opened} time(s)"));
            warn(&mut lines, &evaluation.warnings);
            lines.push(format!("- Claim tested: `{}`", name_of(&evaluation.claim)));
            lines.extend(markdown_lines(evaluation));
        }
        lines
    }

    /// Says which of the shown results another version of Halbrand has worked out.
    fn other_versions(&self) -> Vec<String> {
        let this = env!("CARGO_PKG_VERSION");
        let shown = [
            ("plan.json", "plan", self.plan.is_some()),
            ("check.json", "check", self.check.is_some()),
            ("audit.json", "audit", self.audit.is_some()),
            (FIT, "fit", self.fit.is_some()),
            (EVALUATION, "test", self.evaluation.is_some()),
        ];
        let line = |(file, step, is_shown): (&str, &str, bool)| {
            let version = self.manifest.written_by.get(&format!("report/{file}"))?;
            (is_shown && version != this).then(|| {
                format!(
                    "- The result of {step} is from Halbrand {}; run it again for that of {this}",
                    as_code(version)
                )
            })
        };
        shown.into_iter().filter_map(line).collect()
    }
}

/// Adds the warnings that no earlier step gave.
fn warn(lines: &mut Vec<String>, warnings: &[String]) {
    for warning in warnings {
        let line = format!("- Warning: {}", as_code(warning));
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
}

fn name_of(value: &impl Serialize) -> String {
    as_json(value).as_str().unwrap_or_default().to_owned()
}
