//! Asks whether some rule could name the agents at all.

use std::collections::BTreeMap;
use std::time::Duration;

use halbrand_anor::{AuditConfig, SourceGranularity};
use halbrand_bundle::{Contents, Named};
use halbrand_estel::audit::{
    audit, AuditInput, InputKind, PlannedTrial, Request, Shows, SolverSettings, TrialView,
    ViewInput,
};
use halbrand_estel::{AuditReport, Limits};
use halbrand_gil::{ExtractOptions, FeatureRow, FeatureTable, ViewKind};
use halbrand_hollin::{EstimatorName, ModelInput};
use halbrand_westfold::{SplitRole, Step};

use crate::error::{Error, Result};
use crate::features::{self, Measures};
use crate::plan;
use crate::study::{ids, Study};
use crate::tables::{self, Trial};

/// What a rule has to manage. An option that is not given comes from `[audit]` in `study.toml`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AuditOptions {
    /// Blocks in which the rule must name every known trial correctly.
    pub target: Option<usize>,
    /// Outsiders that it may name.
    pub budget: Option<usize>,
    /// Known trials that it may give a wrong name.
    pub max_known_errors: Option<usize>,
}

impl AuditOptions {
    fn applied_to(self, mut settings: AuditConfig) -> Result<AuditConfig> {
        let given = [
            (&mut settings.min_complete_blocks, self.target),
            (&mut settings.max_outside_names, self.budget),
            (&mut settings.max_known_errors, self.max_known_errors),
        ];
        for (setting, value) in given {
            *setting = value.unwrap_or(*setting);
        }
        match settings.problem() {
            Some(problem) => Err(Error::Setting(problem)),
            None => Ok(settings),
        }
    }
}

impl Study {
    /// Says whether some rule could name the known agents of the development trials.
    ///
    /// Each view is solved twice: for models that read its numbers, and for models that read its
    /// exact key. The trials that are kept for calibration and for the test are not looked at.
    pub fn audit(&self, options: &AuditOptions) -> Result<AuditReport> {
        self.stop.check()?;
        let mut contents = self.bundle.load()?;
        let settings = options.applied_to(contents.study.audit.clone())?;
        let plan = plan::before_a_step(&mut contents, &self.stop)?;

        let trials = tables::join(&contents)?;
        let known = trials.iter().filter(|t| t.is_known() && is_seen(t));
        let outsiders = trials.iter().filter(|t| t.is_outsider() && is_seen(t));
        let (known, outsiders): (Vec<&Trial>, Vec<&Trial>) = (known.collect(), outsiders.collect());
        let seen = [&known[..], &outsiders[..]].concat();
        let seen_ids = ids(seen.iter().map(|t| t.id()));
        let problems = plan.report.design_problems.iter();
        let problems = problems.filter(|problem| problem.limits.contains(&Step::Audit));
        let mut warnings: Vec<String> = problems.map(|problem| problem.text.clone()).collect();
        let incomplete = contents.incomplete.clone().among(&seen_ids);
        warnings.extend(incomplete.warnings());

        let study = &contents.study;
        let input = AuditInput {
            candidates: study.candidates.clone(),
            known: known.iter().map(|t| planned(t)).collect(),
            outsiders: outsiders.iter().map(|t| planned(t)).collect(),
            views: self.views(&contents, &seen)?,
            estimators: estimators(),
            primary: study.primary.clone(),
            cutoff_unit: study.cutoff_unit().to_owned(),
            seed: study.seed,
            warnings,
        };
        let request = Request {
            target: settings.min_complete_blocks,
            budget: settings.max_outside_names,
            max_known_errors: settings.max_known_errors,
        };
        let solver = SolverSettings {
            width_cap: settings.solver_width_cap,
            limits: Limits {
                work: settings.solver_work_limit,
                time: Some(Duration::from_secs(settings.solver_time_limit_s)),
                cancel: Some(self.stop.flag()),
            },
        };
        let mut report = audit(&input, request, solver)?;
        let in_use = ids(seen.iter().filter(|t| !t.withdrawn).map(|t| t.id()));
        let not_stored = self.store_if_possible(&mut contents, |update| {
            plan::store(update, &plan)?;
            update.report("audit.json", &report, &in_use)
        })?;
        report.warnings.extend(not_stored);
        Ok(report)
    }

    /// What every view of the study shows of these trials.
    fn views(&self, contents: &Contents, trials: &[&Trial]) -> Result<Vec<ViewInput>> {
        let study = &contents.study;
        let mut kinds = Vec::new();
        for view in &study.views {
            kinds.push((view, ViewKind::parse(view)?));
        }
        let options = ExtractOptions::from(&study.extract);
        let events = features::events(contents, trials, &self.stop)?;
        let counts_actions = kinds.iter().any(|(_, kind)| kind.uses_vocabulary());
        let vocabulary = if counts_actions {
            let coverage = features::vocabulary_coverage(&events, &options.vocabulary)?;
            Some(coverage)
        } else {
            None
        };
        let summaries = trials
            .iter()
            .filter(|t| t.source_granularity() == SourceGranularity::SummaryOnly)
            .count();
        let is_possible = |kind: ViewKind| summaries == 0 || !kind.requires_adjacency();

        let possible = kinds.iter().map(|(_, kind)| *kind);
        let measures = Measures {
            views: possible.filter(|kind| is_possible(*kind)).collect(),
            cutoffs: study.cutoffs(),
            options,
        };
        let mut found = measures.of(trials, &events, &self.stop)?.into_iter();
        let mut views = Vec::new();
        for (view, kind) in kinds {
            for cutoff in study.cutoffs() {
                let table = is_possible(kind).then(|| found.next()).flatten();
                let shows = match table {
                    Some(table) => Shows::Trials {
                        trials: by_trial(table),
                        vocabulary: vocabulary.clone().filter(|_| kind.uses_vocabulary()),
                    },
                    None => Shows::Nothing {
                        reason: format!("{summaries} trials are summary_only (no event order)"),
                    },
                };
                let name = format!("{view}@{cutoff}");
                views.push(ViewInput { name, shows });
            }
        }
        Ok(views)
    }
}

/// Whether an audit may look at a trial. The other ones are kept for calibration and the test.
fn is_seen(trial: &Trial) -> bool {
    match trial.role {
        Some(SplitRole::Fit | SplitRole::Selection) => true,
        Some(SplitRole::OutsiderDev) => trial.is_outsider(),
        _ => false,
    }
}

/// What the audit needs to know about a trial, whatever came of it. A withdrawn one still leaves
/// its block incomplete, so its place in the design stays.
fn planned(trial: &Trial) -> PlannedTrial {
    PlannedTrial {
        trial_id: trial.id().to_owned(),
        block_id: trial.plan.block_id.clone(),
        label: trial.label.map(str::to_owned),
        runner: trial.runner().to_owned(),
        condition: trial.condition().to_owned(),
        terminal_status: if trial.withdrawn {
            "withdrawn".to_owned()
        } else {
            trial.plan.terminal_status.name().to_owned()
        },
        dropped_events: trial.plan.dropped_events,
    }
}

fn by_trial(table: FeatureTable) -> BTreeMap<String, TrialView> {
    let view = |row: FeatureRow| {
        let view = TrialView {
            state: row.state.name().to_owned(),
            reason: row.reason,
            exact_key: row.exact_key,
            input_key: row.input_key,
        };
        (row.trial_id, view)
    };
    table.rows.into_iter().map(view).collect()
}

/// The models that read each kind of input, in the order of their names.
fn estimators() -> BTreeMap<InputKind, Vec<String>> {
    let mut by_input: BTreeMap<InputKind, Vec<String>> = BTreeMap::new();
    for name in EstimatorName::ALL {
        let input = match name.input() {
            ModelInput::FeatureVector => InputKind::FeatureVector,
            ModelInput::ExactKey => InputKind::ExactKey,
        };
        by_input.entry(input).or_default().push(name.to_string());
    }
    by_input.values_mut().for_each(|names| names.sort());
    by_input
}
