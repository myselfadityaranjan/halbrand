//! Joins the tables of a study, in the one way that all steps share.

use std::collections::BTreeMap;

use halbrand_anor::{
    stored_json_problem, AssignmentRecord, ContextRecord, PlannedRole, SourceGranularity,
    TerminalStatus,
};
use halbrand_bundle::{context_as_text, BundleError, Contents};
use halbrand_westfold::{
    Context, ContextFields, Label, PlannedTrial, Retention, Settings, SplitRole, StudyTables,
    WestfoldError,
};

use crate::error::{Error, Result};

/// A planned trial with everything that the study says about it.
pub(crate) struct Trial<'a> {
    pub plan: &'a AssignmentRecord,
    /// The agent that made it, if anyone recorded that.
    pub label: Option<&'a str>,
    pub context: Option<&'a ContextRecord>,
    /// The part of the study it is in. There is none if the study was not split, or left it out.
    pub role: Option<SplitRole>,
    pub withdrawn: bool,
    /// Trials of one group are related, so they count as one piece of evidence. A withdrawn trial
    /// is in none.
    pub group: Option<String>,
}

impl<'a> Trial<'a> {
    pub fn id(&self) -> &'a str {
        &self.plan.trial_id
    }

    pub fn is_known(&self) -> bool {
        self.plan.planned_role == PlannedRole::Known
    }

    pub fn is_outsider(&self) -> bool {
        self.plan.planned_role == PlannedRole::Outsider
    }

    pub fn runner(&self) -> &'a str {
        or_default(self.context.map(|c| &*c.runner))
    }

    pub fn condition(&self) -> &'a str {
        or_default(self.context.map(|c| &*c.condition))
    }

    pub fn source_granularity(&self) -> SourceGranularity {
        self.context
            .map_or(SourceGranularity::EventStream, |c| c.source_granularity)
    }

    /// A context field that not every study records, as text.
    pub fn factor(&self, name: &str) -> Option<String> {
        context_as_text(self.context?).remove(name)?
    }

    /// Whether the run ended normally and none of its events was lost.
    pub fn is_complete(&self) -> bool {
        self.plan.terminal_status == TerminalStatus::Completed && self.plan.dropped_events == 0
    }

    /// Whether models may be trained, calibrated or selected with it.
    pub fn is_for_training(&self) -> bool {
        use SplitRole::{Calibration, Fit, OutsiderCalibration, OutsiderDev, Selection};
        match self.role {
            Some(Fit | Selection | Calibration) => self.is_known(),
            Some(OutsiderDev | OutsiderCalibration) => self.is_outsider(),
            _ => false,
        }
    }

    /// Whether it is kept for the final test.
    pub fn is_sealed(&self) -> bool {
        match self.role {
            Some(SplitRole::Test) => self.is_known(),
            Some(SplitRole::OutsiderTest) => self.is_outsider(),
            _ => false,
        }
    }
}

fn or_default(value: Option<&str>) -> &str {
    value.filter(|text| !text.is_empty()).unwrap_or("default")
}

/// Every planned trial, in the order of the plan.
pub(crate) fn join(contents: &Contents) -> Result<Vec<Trial<'_>>> {
    let tables = &contents.tables;
    let design = of_design(contents)?;
    let mut groups = design.groups()?;
    let labels: BTreeMap<&str, &str> = tables
        .labels
        .iter()
        .map(|label| (&*label.trial_id, &*label.target))
        .collect();
    let context: BTreeMap<&str, &ContextRecord> = tables
        .context
        .iter()
        .map(|record| (&*record.trial_id, record))
        .collect();
    let splits = tables.splits.iter();
    let roles: BTreeMap<&str, SplitRole> = splits
        .filter(|split| split.excluded_reason.is_none())
        .map(|split| (&*split.trial_id, split.role))
        .collect();
    let trials = tables.assignments.iter().map(|plan| {
        let id = plan.trial_id.as_str();
        Trial {
            plan,
            label: labels.get(id).copied(),
            context: context.get(id).copied(),
            role: roles.get(id).copied(),
            withdrawn: contents.withdrawn.contains(id),
            group: groups.remove(id),
        }
    });
    Ok(trials.collect())
}

/// What the study says about the conditions of each trial, as text.
fn context(contents: &Contents) -> Context {
    let context = contents.tables.context.iter();
    context
        .map(|record| -> (String, ContextFields) {
            (record.trial_id.clone(), context_as_text(record))
        })
        .collect()
}

/// Does work on the design of the study.
pub(crate) fn with_design<T>(
    contents: &Contents,
    work: impl FnOnce(&StudyTables) -> Result<T, WestfoldError>,
) -> Result<T> {
    work(&of_design(contents)?).map_err(|error| {
        let (trial, problem) = match error {
            WestfoldError::NotACandidate { trial_id, .. } => {
                let advice = "is not in candidates; list it there or plan the trial as an outsider";
                (trial_id, advice)
            }
            WestfoldError::OutsiderIsCandidate { trial_id, .. } => (
                trial_id,
                "is in candidates, but the trial is planned as an outsider",
            ),
            other => return other.into(),
        };
        let labels = contents.tables.labels.iter();
        let before = labels.take_while(|label| label.trial_id != trial);
        Error::Label {
            row: before.count() + 1,
            trial,
            problem,
        }
    })
}

/// The tables as far as the design of the study depends on them.
fn of_design(contents: &Contents) -> Result<StudyTables> {
    let (study, manifest, tables) = (&contents.study, &contents.manifest, &contents.tables);
    let made_with = manifest.splits_made_with.clone();
    let made_with = made_with.map(serde_json::from_value).transpose();
    let trials = tables.assignments.iter().map(|plan| PlannedTrial {
        trial_id: plan.trial_id.clone(),
        block_id: plan.block_id.clone(),
        planned_role: plan.planned_role,
        terminal_status: plan.terminal_status,
        dropped_events: Some(plan.dropped_events),
    });
    let labels = tables.labels.iter().map(|label| Label {
        trial_id: label.trial_id.clone(),
        target: label.target.clone(),
        source: label.source,
        is_sure: label.confidence >= 1.0,
    });
    Ok(StudyTables {
        settings: Settings {
            candidates: study.candidates.clone(),
            vary: study.vary.clone(),
            group_by: study.group_by.clone(),
            seed: study.seed,
            outside_candidate_test: study.outside_candidate_test,
        },
        trials: trials.collect(),
        withdrawn: contents.withdrawn.clone(),
        context: context(contents),
        labels: labels.collect(),
        splits: tables.splits.clone(),
        splits_made_with: made_with.map_err(|error| BundleError::Unreadable {
            file: "manifest.json".to_owned(),
            problem: format!("splits_made_with: {}", stored_json_problem(&error)),
        })?,
        test_opened: !manifest.test_set_openings.is_empty(),
        checked_before_split: manifest.checked_before_split,
        incomplete: contents.incomplete.warnings(),
        retention: Retention {
            days: manifest.retention_days,
            age_s: contents.age_s()?,
        },
    })
}

#[cfg(test)]
mod tests {
    use halbrand_anor::{InputMode, LabelRecord, LabelSource};
    use halbrand_bundle::{Bundle, NewStudy, Trust};
    use halbrand_westfold::TrialSplitRow;
    use proptest::prelude::*;

    use super::*;

    const STUDY: &str = "version = 1\nrecipe = \"agent\"\nclaim = \"model_family\"\n\
                         candidates = [\"A\", \"B\"]\nviews = [\"path_v1\"]\n\
                         cutoffs_ms = [800]\nprimary = \"path_v1@800\"\n";

    /// What the tables say about one trial.
    #[derive(Debug, Clone)]
    struct Written {
        planned: PlannedRole,
        completed: bool,
        dropped: u64,
        label: Option<&'static str>,
        runner: Option<&'static str>,
        /// The part of the study, and whether the trial was left out of it.
        split: Option<(SplitRole, bool)>,
        withdrawn: bool,
    }

    fn written() -> impl Strategy<Value = Written> {
        use proptest::option::of;
        use proptest::sample::select;
        let role = select(vec![
            SplitRole::Fit,
            SplitRole::Selection,
            SplitRole::Calibration,
            SplitRole::Test,
            SplitRole::OutsiderDev,
            SplitRole::OutsiderCalibration,
            SplitRole::OutsiderTest,
        ]);
        let planned = select(vec![PlannedRole::Known, PlannedRole::Outsider]);
        let trial = (
            (planned, any::<bool>(), 0..2_u64),
            (of(select(vec!["A", "B"])), of(select(vec!["X", "Y"]))),
            (of((role, any::<bool>())), any::<bool>()),
        );
        trial.prop_map(
            |((planned, completed, dropped), (label, runner), (split, withdrawn))| Written {
                planned,
                completed,
                dropped,
                label,
                runner,
                split,
                withdrawn,
            },
        )
    }

    fn name(i: usize) -> String {
        format!("t{i}")
    }

    fn store(folder: &std::path::Path, trials: &[Written]) -> Bundle {
        let bundle = Bundle::create(folder.join("s.hb"), STUDY, NewStudy::default()).unwrap();
        let trials = || trials.iter().enumerate();
        let assignments = trials().map(|(i, trial)| AssignmentRecord {
            trial_id: name(i),
            block_id: format!("b{}", i / 2),
            planned_role: trial.planned,
            source_revision: "v1".to_owned(),
            started_ms: 0,
            terminal_status: match trial.completed {
                true => TerminalStatus::Completed,
                false => TerminalStatus::TimedOut,
            },
            reason: None,
            participant_id: None,
            dropped_events: trial.dropped,
        });
        let assignments: Vec<_> = assignments.collect();
        bundle.write_assignments(&assignments).unwrap();
        // The other tables are in another order, and leave trials out.
        let labels = trials().rev().filter_map(|(i, trial)| {
            Some(LabelRecord {
                trial_id: name(i),
                interval_start_ms: 0,
                interval_end_ms: 0,
                target: trial.label?.to_owned(),
                source: LabelSource::VerifiedLab,
                confidence: 1.0,
                segment_id: None,
            })
        });
        let labels: Vec<_> = labels.collect();
        bundle.write_labels(&labels, Trust::default()).unwrap();
        let context = trials().rev().filter_map(|(i, trial)| {
            Some(ContextRecord {
                trial_id: name(i),
                task_lineage: format!("task {i}"),
                application_family: "default".to_owned(),
                runner: trial.runner?.to_owned(),
                input_mode: InputMode::Programmatic,
                condition: String::new(),
                platform: String::new(),
                protocol: String::new(),
                source_granularity: SourceGranularity::SummaryOnly,
                factors: BTreeMap::new(),
            })
        });
        let context: Vec<_> = context.collect();
        bundle.write_context(&context).unwrap();
        let splits = trials().rev().filter_map(|(i, trial)| {
            let (role, left_out) = trial.split?;
            Some(TrialSplitRow {
                trial_id: name(i),
                group_id: name(i),
                role,
                excluded_reason: left_out.then(|| "a reason".to_owned()),
            })
        });
        let splits: Vec<_> = splits.collect();
        bundle.write_splits(&splits, None).unwrap();
        for (i, _) in trials().filter(|(_, trial)| trial.withdrawn) {
            bundle.revoke(&name(i), "asked").unwrap();
        }
        bundle
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        /// Every trial gets its own rows, wherever they are in their tables.
        #[test]
        fn joined_trials_say_what_the_tables_say(
            trials in proptest::collection::vec(written(), 1..12),
        ) {
            use SplitRole::*;
            let folder = tempfile::tempdir().unwrap();
            let contents = store(folder.path(), &trials).load().unwrap();
            let joined = join(&contents).unwrap();
            prop_assert_eq!(joined.len(), trials.len());
            for (i, (found, trial)) in joined.iter().zip(&trials).enumerate() {
                prop_assert_eq!(found.id(), name(i));
                prop_assert_eq!(found.label, trial.label);
                prop_assert_eq!(found.runner(), trial.runner.unwrap_or("default"));
                prop_assert_eq!(found.condition(), "default");
                let summary = found.source_granularity() == SourceGranularity::SummaryOnly;
                prop_assert_eq!(summary, trial.runner.is_some());
                prop_assert_eq!(found.withdrawn, trial.withdrawn);
                prop_assert_eq!(found.is_complete(), trial.completed && trial.dropped == 0);
                let role = trial.split.filter(|(_, left_out)| !left_out).map(|(role, _)| role);
                prop_assert_eq!(found.role, role);
                let known = trial.planned == PlannedRole::Known;
                let (training, test) = if known {
                    (vec![Fit, Selection, Calibration], Test)
                } else {
                    (vec![OutsiderDev, OutsiderCalibration], OutsiderTest)
                };
                let is_for_training = role.is_some_and(|role| training.contains(&role));
                prop_assert_eq!(found.is_for_training(), is_for_training);
                prop_assert_eq!(found.is_sealed(), role == Some(test));
                // Without a task of its own, it has the one of the other trial in its block.
                let task = |i: usize| {
                    let recorded = trials.get(i)?.runner.filter(|_| !trials[i].withdrawn);
                    recorded.map(|_| format!("task {i}"))
                };
                let group = task(i).or_else(|| task(i ^ 1));
                let group = group.unwrap_or_else(|| format!("b{}", i / 2));
                prop_assert_eq!(&found.group, &(!trial.withdrawn).then_some(group));
            }
        }
    }
}
