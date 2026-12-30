//! Trains, selects and tests the models of one study.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::ClaimLevel;
use halbrand_westfold::{check_fit, CoverageStatus, PlanReport, SplitRole, Warning, WarningCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::compare::changes;
use crate::error::{HollinError, HollinResult};
use crate::estimator::EstimatorName;
use crate::gate::{GateRules, GateStatus};
use crate::model::{FitTrials, GateReport, Model};
use crate::scorecard::{Scorecard, ScoredTrial, WithdrawnTrial};
use crate::slices::{Conditions, Slices};
use crate::text::percent;
use crate::trial::{count_by_agent, records_digest, OutsiderAgent, Trial, TrialRecord};

/// The settings that shape a model. Changing one after training means training again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub candidates: Vec<String>,
    /// How features are extracted. The extractors check it.
    pub extract: Value,
    pub gate: GateSettings,
    pub group_by: Vec<String>,
    pub outside_candidate_test: bool,
    pub primary: String,
    pub seed: u64,
}

impl Settings {
    fn gate_rules(&self) -> GateRules {
        GateRules {
            max_outsider_naming_rate: self.gate.max_outsider_naming_rate,
            require_outsiders: self.outside_candidate_test,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GateSettings {
    pub max_outsider_naming_rate: f64,
}

/// The moment at which trials are judged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cutoff {
    pub view: String,
    pub cutoff_ms: i64,
    /// What the cutoff counts: `ms`, or `steps` for recordings without times.
    pub cutoff_unit: String,
}

/// Everything needed to train the models of a study.
#[derive(Debug, Clone, Deserialize)]
pub struct FitRequest {
    pub estimator: EstimatorName,
    pub challenger: Option<EstimatorName>,
    pub settings: Settings,
    #[serde(flatten)]
    pub cutoff: Cutoff,
    /// The plan of the study, or what training needs to know of it.
    #[serde(rename = "plan")]
    pub design: Design,
    /// Train even if a model could learn the runner instead of the agent. The result is then
    /// labelled as a negative control.
    pub allow_negative_control: bool,
    pub trials: Vec<Trial>,
}

/// What the plan of a study says about training a model on it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(from = "PlanReport")]
pub struct Design {
    /// Why agents cannot be told from their runners, if some share no runner with the others.
    pub confounded: Option<String>,
    /// Why no model may be trained at all.
    pub refused: Option<String>,
    /// Planned development trials that were never completed.
    pub missing_trials: usize,
    /// What limits every result of this study.
    pub problems: Vec<Warning>,
}

impl From<PlanReport> for Design {
    fn from(plan: PlanReport) -> Self {
        let confounded = plan.status == CoverageStatus::ConfoundedNoOverlap;
        let why = || {
            let unknown = || "some agents share no runner with the others".to_owned();
            plan.coverage.warning.unwrap_or_else(unknown)
        };
        Self {
            confounded: confounded.then(why),
            refused: plan.training_refused,
            missing_trials: plan.coverage.missing_count,
            problems: plan.design_problems,
        }
    }
}

/// `fit.json`: which models were trained, how they did before the test, and which one to use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FitReport {
    pub scope: String,
    pub negative_control: bool,
    pub primary_model: EstimatorName,
    pub challenger_model: Option<EstimatorName>,
    pub selected_model: EstimatorName,
    /// Earlier versions did not record it.
    #[serde(default)]
    pub selected_because: Option<SelectedBecause>,
    pub selection: BTreeMap<EstimatorName, SelectionResult>,
    #[serde(flatten)]
    pub cutoff: Cutoff,
    pub settings: Settings,
    pub models: BTreeMap<EstimatorName, FittedModel>,
    /// Fingerprint of the trials behind the models. Earlier versions did not record it.
    #[serde(default)]
    pub training_records_sha256: Option<String>,
    /// What limits every result of this study. Earlier versions did not record it.
    #[serde(default)]
    pub design_problems: Vec<Warning>,
    pub warnings: Vec<String>,
}

/// Why a model is the one whose results count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectedBecause {
    BestOnSelection,
    /// Several models did equally well, so the requested one was kept.
    Tied,
    OnlyModel,
    NoSelectionTrials,
    /// The user named it when starting the test.
    ChosenForTest,
}

/// What a model did to the trials that choose between models.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionResult {
    #[serde(default)]
    pub known_trials: usize,
    pub correct: usize,
    pub wrong: usize,
    #[serde(default)]
    pub silent: usize,
    #[serde(default)]
    pub outsider_trials: usize,
    #[serde(default)]
    pub outsiders_named: usize,
    #[serde(default)]
    pub outsider_agents: Vec<OutsiderAgent>,
}

impl SelectionResult {
    /// The rule of the gate: a wrong name costs twice what a right one earns, and any name for an
    /// outsider is wrong.
    fn worth(&self) -> i64 {
        self.correct as i64 - 2 * (self.wrong + self.outsiders_named) as i64
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FittedModel {
    pub artifact: String,
    /// Checksum of the model file, added once it is written.
    #[serde(default)]
    pub sha256: Option<String>,
    pub fit_trials: usize,
    pub fit_trials_unusable: usize,
    pub calibration_trials: usize,
    pub gate: GateReport,
}

impl Design {
    fn names(&self, code: WarningCode) -> bool {
        self.problems.iter().any(|problem| problem.code == code)
    }
}

/// Trains the requested models and selects one, without looking at any test trial.
pub fn fit_models(
    request: FitRequest,
) -> HollinResult<(FitReport, BTreeMap<EstimatorName, Model>)> {
    let FitRequest {
        estimator,
        challenger,
        settings,
        cutoff,
        mut design,
        allow_negative_control,
        ..
    } = request;
    let refuse_unless_allowed = |why: Option<&String>| match why {
        Some(why) if !allow_negative_control => Err(HollinError::Confounded { why: why.clone() }),
        _ => Ok(()),
    };
    refuse_unless_allowed(design.confounded.as_ref())?;
    if let Some(why) = design.refused {
        return Err(HollinError::UnfitDesign { why });
    }
    let labelled = |t: &&Trial| t.record.is_outsider() || t.record.label.is_some();
    let trials: Vec<&Trial> = request.trials.iter().filter(labelled).collect();
    let usable = |role| -> Vec<&Trial> {
        let trials = trials.iter().copied();
        trials
            .filter(|t| t.record.role == role && t.is_usable())
            .collect()
    };
    let assigned = trials
        .iter()
        .filter(|t| t.record.role == SplitRole::Fit)
        .count();
    if assigned == 0 {
        return Err(HollinError::NoFitTrials);
    }
    let mut fit = usable(SplitRole::Fit);
    if fit.is_empty() {
        return Err(HollinError::NoFitEvidence {
            view: settings.primary,
        });
    }
    // Without its runner, nothing shows whether a trial teaches the agent or the runner.
    fit.retain(|t| t.record.condition("runner").is_some());
    // The plan counts trials that are complete. Fewer may have enough evidence at the cutoff.
    let runs = fit.iter().filter_map(|t| {
        let agent = t.record.label.as_deref()?;
        Some((agent, t.record.condition("runner")?))
    });
    let found = check_fit(&settings.candidates, runs);
    if let Some(why) = found.absent {
        return Err(HollinError::UnfitDesign { why });
    }
    refuse_unless_allowed(found.confounded.as_ref())?;
    let negative_control = design.confounded.is_some() || found.confounded.is_some();
    let code = WarningCode::NoSharedRunner;
    if let Some(text) = found.confounded.filter(|_| !design.names(code)) {
        design.problems.insert(0, Warning { code, text });
    }
    let fit = FitTrials::collect(&fit)?;
    let calibration = usable(SplitRole::Calibration);
    let outsiders = usable(SplitRole::OutsiderCalibration);
    let rules = settings.gate_rules();
    let selection_trials = usable(SplitRole::Selection);
    let development_outsiders = usable(SplitRole::OutsiderDev);

    let names = [Some(estimator), challenger.filter(|c| *c != estimator)];
    let (mut models, mut selection, mut fitted) =
        (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    for name in names.into_iter().flatten() {
        let mut model = Model::fit(name, &fit, settings.seed)?;
        model.calibrate(&calibration, &outsiders, rules)?;
        selection.insert(
            name,
            compare_on(&model, &selection_trials, &development_outsiders)?,
        );
        fitted.insert(
            name,
            FittedModel {
                artifact: format!("model/{name}.json"),
                sha256: None,
                fit_trials: fit.len(),
                fit_trials_unusable: assigned - fit.len(),
                calibration_trials: calibration.len(),
                gate: model.gate(),
            },
        );
        models.insert(name, model);
    }

    let (selected_model, selected_because) = select(estimator, &selection);
    let mut warnings = Vec::new();
    if design.missing_trials > 0 && design.confounded.is_none() {
        warnings.push(format!(
            "{} planned trials are missing from the development tasks, so agents are not compared \
             under exactly the same conditions",
            design.missing_trials
        ));
    }
    warnings.extend(too_few_outsiders(
        outsiders.len(),
        rules.max_outsider_naming_rate,
    ));
    warnings.extend(selection.iter().filter_map(|(name, result)| {
        let whom = "development outsiders, which its gate had not seen";
        over_limit(
            *name,
            result.outsiders_named,
            result.outsider_trials,
            whom,
            rules,
        )
    }));
    warnings.extend(found.weak);
    warnings.extend(design.problems.iter().map(|p| p.text.clone()));
    let report = FitReport {
        scope: "research_only".to_string(),
        negative_control,
        primary_model: estimator,
        challenger_model: challenger,
        selected_model,
        selected_because: Some(selected_because),
        selection,
        cutoff,
        settings,
        models: fitted,
        training_records_sha256: Some(records_digest(request.trials.iter().map(|t| &t.record))),
        design_problems: design.problems,
        warnings,
    };
    Ok((report, models))
}

/// Applies the frozen model to the trials that choose between models.
fn compare_on(
    model: &Model,
    known: &[&Trial],
    outsiders: &[&Trial],
) -> HollinResult<SelectionResult> {
    let mut found = SelectionResult {
        known_trials: known.len(),
        outsider_trials: outsiders.len(),
        ..SelectionResult::default()
    };
    for (trial, decision) in known.iter().zip(model.decide(known)?) {
        match decision.pred_label {
            None => found.silent += 1,
            named if named == trial.record.label => found.correct += 1,
            Some(_) => found.wrong += 1,
        }
    }
    let named = model.decide(outsiders)?.into_iter().map(|d| d.is_named());
    let agents = outsiders.iter().map(|t| t.record.label.as_deref());
    found.outsider_agents = count_by_agent(agents.zip(named));
    found.outsiders_named = found.outsider_agents.iter().map(|a| a.named).sum();
    Ok(found)
}

fn select(
    requested: EstimatorName,
    results: &BTreeMap<EstimatorName, SelectionResult>,
) -> (EstimatorName, SelectedBecause) {
    let worth = |name: &EstimatorName| results.get(name).map_or(i64::MIN, SelectionResult::worth);
    let Some(other) = results.keys().find(|name| **name != requested) else {
        return (requested, SelectedBecause::OnlyModel);
    };
    match worth(other).cmp(&worth(&requested)) {
        std::cmp::Ordering::Equal if results[other].known_trials == 0 => {
            (requested, SelectedBecause::NoSelectionTrials)
        }
        std::cmp::Ordering::Equal => (requested, SelectedBecause::Tied),
        std::cmp::Ordering::Less => (requested, SelectedBecause::BestOnSelection),
        std::cmp::Ordering::Greater => (*other, SelectedBecause::BestOnSelection),
    }
}

fn too_few_outsiders(outsiders: usize, limit: f64) -> Option<String> {
    if outsiders == 0 || outsiders as f64 * limit >= 1.0 {
        return None;
    }
    Some(if limit > 0.0 {
        format!(
            "{outsiders} calibration outsiders cannot check a limit of {}: naming even one would \
             exceed it, so use at least {}",
            percent(limit),
            (1.0 / limit).ceil()
        )
    } else {
        format!("a limit of 0% was only checked on {outsiders} calibration outsiders")
    })
}

fn over_limit(
    model: EstimatorName,
    named: usize,
    trials: usize,
    whom: &str,
    rules: GateRules,
) -> Option<String> {
    let limit = rules.max_outsider_naming_rate;
    (named as f64 > limit * trials as f64).then(|| {
        format!(
            "{model} gave a known agent's name to {named} of {trials} {whom}: that is {}, above \
             the limit of {}",
            percent(named as f64 / trials as f64),
            percent(limit)
        )
    })
}

/// How often the test set was opened, this time included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestSet {
    pub times_opened: usize,
    pub other_models_tested_before: usize,
}

/// A model file as it is on disk now.
#[derive(Debug, Clone, Deserialize)]
pub struct StoredModel {
    pub file: Value,
    pub sha256: String,
}

/// Everything needed to test trained models.
#[derive(Debug, Clone, Deserialize)]
pub struct TestRequest {
    pub fit: FitReport,
    /// The settings of the study as they are now.
    pub settings: Settings,
    /// The models to score.
    pub models: BTreeMap<EstimatorName, StoredModel>,
    /// The model the user asked for, if not the one that was selected in training.
    pub chosen: Option<EstimatorName>,
    pub claim: ClaimLevel,
    /// The sealed trials, in the order in which they were planned.
    pub trials: Vec<Trial>,
    pub withdrawn: Vec<WithdrawnTrial>,
    /// The records of all trials that training could use, as they are now.
    pub development: Vec<TrialRecord>,
    /// The trials that the models learned from or were calibrated on, by ID.
    pub made_from: BTreeSet<String>,
}

/// A test that is ready to start: the models are the trained ones, and nothing they were made
/// from has changed since.
pub struct SealedTest {
    request: TestRequest,
    models: BTreeMap<EstimatorName, Model>,
    selected_model: EstimatorName,
}

impl SealedTest {
    /// Checks everything that can be checked without looking at a result.
    pub fn new(mut request: TestRequest) -> HollinResult<Self> {
        let fit = &request.fit;
        let selected_model = request.chosen.unwrap_or(fit.selected_model);
        for name in request.models.keys().chain([&selected_model]) {
            if !fit.models.contains_key(name) || !request.models.contains_key(name) {
                return Err(HollinError::NotTrained {
                    name: name.to_string(),
                    trained: names(fit.models.keys()),
                });
            }
        }
        let changed = changes(&json!(fit.settings), &json!(request.settings));
        if let Some((name, change)) = changed.into_iter().next() {
            return Err(HollinError::SettingChanged {
                name,
                from: change.a.to_string(),
                to: change.b.to_string(),
            });
        }
        for (name, stored) in &request.models {
            let recorded = fit.models.get(name).and_then(|m| m.sha256.as_ref());
            if recorded.is_some_and(|sha256| *sha256 != stored.sha256) {
                return Err(HollinError::OtherModel {
                    name: name.to_string(),
                });
            }
        }
        let is_reused = |t: &&Trial| request.made_from.contains(&t.record.trial_id);
        let reused = request.trials.iter().filter(is_reused).count();
        if reused > 0 {
            return Err(HollinError::TestTrialsReused { reused });
        }
        let found = records_digest(&request.development);
        if fit
            .training_records_sha256
            .as_ref()
            .is_some_and(|sha256| *sha256 != found)
        {
            return Err(HollinError::TrainingDataChanged);
        }
        if !request.trials.iter().any(|t| !t.record.is_outsider()) {
            return Err(HollinError::NoTestTrials);
        }
        let models = std::mem::take(&mut request.models).into_iter();
        let models = models.map(|(name, stored)| Ok((name, Model::from_json(stored.file)?)));
        Ok(Self {
            models: models.collect::<HollinResult<_>>()?,
            selected_model,
            request,
        })
    }

    /// Scores the frozen models on the sealed trials.
    pub fn run(&self, test_set: TestSet) -> HollinResult<EvaluationReport> {
        let Self {
            request,
            models,
            selected_model,
        } = self;
        let fit = &request.fit;
        let (outsiders, known): (Vec<&Trial>, Vec<&Trial>) =
            request.trials.iter().partition(|t| t.record.is_outsider());
        let test: Vec<&TrialRecord> = request.trials.iter().map(|t| &t.record).collect();
        let used = request.development.iter();
        let used: Vec<&TrialRecord> = used
            .filter(|r| request.made_from.contains(&r.trial_id))
            .collect();
        let conditions = Conditions::collect(&used, &test);

        let mut warnings = conditions.warnings(&fit.settings.group_by);
        warnings.extend(test_set.warning());
        warnings.extend(fit.design_problems.iter().map(|p| p.text.clone()));
        if fit.training_records_sha256.is_none() {
            warnings.push(TRAINED_BY_AN_EARLIER_VERSION.to_string());
        }
        let mut results = BTreeMap::new();
        for (&name, model) in models {
            let result = ModelResult::score(model, &known, &outsiders, request, &conditions)?;
            if result.gate.status == GateStatus::NotUsed {
                warnings.push(format!(
                    "{name} was trained by an earlier version of Halbrand, which never checked \
                     how many outsiders it names; train again to apply the limit"
                ));
            }
            let (score, rules) = (&result.scorecard.outsider, fit.settings.gate_rules());
            let whom = "test outsiders";
            warnings.extend(over_limit(
                name,
                score.named_wrongly,
                score.assigned,
                whom,
                rules,
            ));
            results.insert(name, result);
        }
        Ok(EvaluationReport {
            scope: "sealed_evaluation_research_only".to_string(),
            claim: request.claim,
            negative_control: fit.negative_control,
            cutoff: fit.cutoff.clone(),
            candidates: fit.settings.candidates.clone(),
            settings: fit.settings.clone(),
            selected_model: *selected_model,
            selected_because: match request.chosen {
                Some(_) => Some(SelectedBecause::ChosenForTest),
                None => fit.selected_because,
            },
            models: results,
            test_set,
            warnings,
        })
    }
}

const TRAINED_BY_AN_EARLIER_VERSION: &str =
    "these models were trained by an earlier version of Halbrand, which did not record what they \
     were trained on; train again to be sure that nothing changed since";

impl TestSet {
    fn warning(&self) -> Option<String> {
        let others = self.other_models_tested_before;
        (others > 0).then(|| {
            format!(
                "the test set was already used to score {others} other model{}, so it is no \
                 longer unseen; confirm on new trials",
                if others == 1 { "" } else { "s" }
            )
        })
    }
}

/// `evaluation.json`: what the frozen models did to the sealed trials.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationReport {
    pub scope: String,
    pub claim: ClaimLevel,
    pub negative_control: bool,
    #[serde(flatten)]
    pub cutoff: Cutoff,
    pub candidates: Vec<String>,
    pub settings: Settings,
    pub selected_model: EstimatorName,
    pub selected_because: Option<SelectedBecause>,
    pub models: BTreeMap<EstimatorName, ModelResult>,
    pub test_set: TestSet,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelResult {
    /// Checksum of the model file that was scored.
    pub sha256: Option<String>,
    pub gate: GateReport,
    pub scorecard: Scorecard,
    #[serde(flatten)]
    pub conditions: Slices,
    pub known_predictions: Vec<Prediction>,
    pub outsider_predictions: Vec<Prediction>,
}

/// One scored trial, with what is needed to check it against another run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prediction {
    #[serde(flatten)]
    pub scored: ScoredTrial,
    pub claim: ClaimLevel,
    pub reason: String,
    pub recording_sha256: String,
}

impl ModelResult {
    fn score(
        model: &Model,
        known: &[&Trial],
        outsiders: &[&Trial],
        request: &TestRequest,
        conditions: &Conditions,
    ) -> HollinResult<Self> {
        let known_predictions = predict(model, known, request.claim)?;
        let outsider_predictions = predict(model, outsiders, request.claim)?;
        let scored = |predictions: &[Prediction]| -> Vec<ScoredTrial> {
            predictions.iter().map(|p| p.scored.clone()).collect()
        };
        let (known, outsiders) = (scored(&known_predictions), scored(&outsider_predictions));
        let trained = request.fit.models.get(&model.name());
        Ok(Self {
            sha256: trained.and_then(|m| m.sha256.clone()),
            gate: model.gate(),
            scorecard: Scorecard::count(&known, &outsiders, &request.withdrawn),
            conditions: conditions.slice(&known, &outsiders),
            known_predictions,
            outsider_predictions,
        })
    }
}

fn names<'a>(names: impl Iterator<Item = &'a EstimatorName>) -> String {
    names.map(|n| n.as_str()).collect::<Vec<_>>().join(", ")
}

fn predict(model: &Model, trials: &[&Trial], claim: ClaimLevel) -> HollinResult<Vec<Prediction>> {
    let decisions = model.decide(trials)?.into_iter();
    let predictions = trials.iter().zip(decisions).map(|(trial, decision)| {
        let record = &trial.record;
        Prediction {
            scored: ScoredTrial {
                trial_id: record.trial_id.clone(),
                block_id: record.block_id.clone(),
                group_id: Some(record.group_id.clone()),
                true_label: record.label.clone(),
                runner: record.condition("runner").map(str::to_string),
                condition: record.condition("condition").map(str::to_string),
                state: decision.state,
                pred_label: decision.pred_label,
                best_guess: decision.best_guess,
                raw_score: Some(decision.raw_score),
            },
            claim,
            reason: decision.reason.to_string(),
            recording_sha256: record.recording_sha256.clone(),
        }
    });
    Ok(predictions.collect())
}

/// Why `evaluation.json` does not describe the models in `fit.json`, if it does not.
/// Both are read loosely, because earlier versions wrote less into them.
pub fn why_evaluation_is_stale(fit: &Value, evaluation: &Value) -> Option<&'static str> {
    let tested = evaluation["models"].as_object()?;
    let checksum = |model: &Value| model["sha256"].as_str().map(str::to_string);
    if evaluation.get("settings").is_none() || tested.values().any(|m| checksum(m).is_none()) {
        return Some(
            "report/evaluation.json was made by an earlier version of Halbrand, which did not \
             record which models it tested; run test again",
        );
    }
    let is_other = |(name, model): (&String, &Value)| {
        checksum(model) != checksum(&fit["models"][name.as_str()])
    };
    tested.iter().any(is_other).then_some(
        "report/evaluation.json tested other models than the ones in report/fit.json; run test \
         again",
    )
}
