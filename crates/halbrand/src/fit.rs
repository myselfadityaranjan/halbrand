//! Trains models that name agents.

use halbrand_anor::StudyConfig;
use halbrand_bundle::{context_as_text, BundleError, Contents};
use halbrand_gil::{ExtractOptions, TrialEvents, ViewKind};
use halbrand_hollin::{
    fit_models_until, recording_digest, Cutoff, Design, EstimatorName, FitReport, FitRequest,
    GateSettings, Settings, StudySettings, TrialRecord,
};

use crate::error::Result;
use crate::features::{self, as_views, for_each, Measures};
use crate::plan;
use crate::stop::StopSignal;
use crate::study::{as_json, ids, Study};
use crate::tables::{self, Trial};

/// Which models to train.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FitOptions {
    /// The model to use unless the challenger does better.
    pub estimator: EstimatorName,
    /// A second model that is compared with the first one.
    pub challenger: Option<EstimatorName>,
    /// Train even if a model could learn the harness instead of the agent. The result is then
    /// labelled as a negative control.
    pub allow_negative_control: bool,
}

impl Default for FitOptions {
    fn default() -> Self {
        Self {
            estimator: EstimatorName::Logistic,
            challenger: Some(EstimatorName::WhiteTree),
            allow_negative_control: false,
        }
    }
}

impl Study {
    /// Trains, calibrates and selects models without looking at any test trial.
    pub fn fit(&self, options: &FitOptions) -> Result<FitReport> {
        self.stop.check()?;
        let mut contents = self.bundle.load()?;
        let plan = plan::before_a_step(&mut contents, &self.stop)?;
        let study = &contents.study;
        let (view, cutoff_ms) = study.primary_target().map_err(BundleError::from)?;
        let cutoff = Cutoff {
            view: view.to_owned(),
            cutoff_ms,
            cutoff_unit: study.cutoff_unit().to_owned(),
        };

        let joined = tables::join(&contents)?;
        let usable = joined
            .iter()
            .filter(|t| !t.withdrawn && t.is_for_training());
        let usable: Vec<&Trial> = usable.collect();
        let request = FitRequest {
            estimator: options.estimator,
            challenger: options.challenger,
            settings: settings(study).model,
            design: Design::from(plan.report.clone()),
            allow_negative_control: options.allow_negative_control,
            trials: self.with_features(&contents, &usable, &cutoff, true)?,
            cutoff,
        };
        let shaping = request.trials.iter().filter(|t| t.shapes_models());
        let made_from = ids(shaping.map(|t| &*t.record.trial_id));
        let (mut report, models) = fit_models_until(request, self.stop.flag())?;

        let used = ids(usable.iter().map(|t| t.id()));
        self.bundle.store(&mut contents, |update| {
            plan::store(update, &plan)?;
            for (name, model) in &models {
                let sha256 = update.model(name.as_str(), &model.to_json(), &made_from)?;
                if let Some(fitted) = report.models.get_mut(name) {
                    fitted.sha256 = Some(sha256);
                }
            }
            update.report("fit.json", &report, &used)
        })?;
        Ok(report)
    }

    /// Trials as the models see them: what was recorded, and one view of it at one cutoff.
    pub(crate) fn with_features(
        &self,
        contents: &Contents,
        trials: &[&Trial],
        cutoff: &Cutoff,
        check_vocabulary: bool,
    ) -> Result<Vec<halbrand_hollin::Trial>> {
        let view = ViewKind::parse(&cutoff.view)?;
        let options = ExtractOptions::from(&contents.study.extract);
        let events = features::events(contents, trials, &self.stop)?;
        if check_vocabulary && view.uses_vocabulary() {
            features::vocabulary_coverage(&events, &options.vocabulary)?;
        }
        let measures = Measures {
            views: vec![view],
            cutoffs: &[cutoff.cutoff_ms],
            options,
        };
        let tables = measures.of(trials, &events, &self.stop)?;
        let views = tables.into_iter().flat_map(as_views);
        let records = records(trials, &events, &self.stop)?;
        let together = records.into_iter().zip(views);
        Ok(together
            .map(|(record, view)| halbrand_hollin::Trial { record, view })
            .collect())
    }
}

/// The settings that a model and its test depend on.
pub(crate) fn settings(study: &StudyConfig) -> StudySettings {
    let model = Settings {
        candidates: study.candidates.clone(),
        extract: as_json(&study.extract),
        gate: GateSettings {
            max_outsider_naming_rate: study.gate.max_outsider_naming_rate,
        },
        group_by: study.group_by.clone(),
        outside_candidate_test: study.outside_candidate_test,
        primary: study.primary.clone(),
        seed: study.seed,
    };
    StudySettings {
        model,
        claim: study.claim,
        vary: study.vary.clone(),
    }
}

/// What was written down about each trial, with a fingerprint of its events. Trials that are in no
/// part of the study are left out.
pub(crate) fn records(
    trials: &[&Trial],
    events: &[TrialEvents],
    stop: &StopSignal,
) -> Result<Vec<TrialRecord>> {
    let recordings: Vec<(&&Trial, &TrialEvents)> = trials.iter().zip(events).collect();
    let records = for_each(&recordings, stop, |(trial, events)| {
        let (Some(group_id), Some(role)) = (trial.group.clone(), trial.role) else {
            return Ok(None);
        };
        let context = trial.context.map(context_as_text).unwrap_or_default();
        let context = context.into_iter();
        Ok(Some(TrialRecord {
            trial_id: trial.id().to_owned(),
            block_id: trial.plan.block_id.clone(),
            group_id,
            role,
            label: trial.label.map(str::to_owned),
            terminal_status: trial.plan.terminal_status,
            dropped_events: trial.plan.dropped_events,
            context: context
                .map(|(field, value)| (field, value.unwrap_or_default()))
                .collect(),
            recording_sha256: recording_digest(&events.observations),
        }))
    })?;
    Ok(records.into_iter().flatten().collect())
}
