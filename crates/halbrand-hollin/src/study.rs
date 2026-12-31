//! Trains, selects and tests the models of one study.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;

use halbrand_anor::text::{count, percent_in_tenths, with_examples};
use halbrand_anor::ClaimLevel;
use halbrand_westfold::{
    check_fit, CoverageStatus, PlanReport, SplitRole, Step, Warning, WarningCode,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::compare::changes;
use crate::error::{HollinError, HollinResult};
use crate::estimator::EstimatorName;
use crate::gate::{GateRules, GateStatus};
use crate::model::{FitTrials, GateReport, Model};
use crate::scorecard::{LeftOutTrial, Scorecard, ScoredTrial, WithdrawnTrial};
use crate::slices::{Conditions, Slices};
use crate::trial::{count_by_agent, records_digest, OutsiderAgent, Trial, TrialRecord};

/// How many outsider agents a warning names.
const MOST_AGENTS_SHOWN: usize = 3;

/// The settings that shape a model. Changing one after training means training again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// The listed agents.
    pub candidates: Vec<String>,
    /// How features are extracted. The extractors check it.
    pub extract: Value,
    /// What the section `[gate]` says.
    pub gate: GateSettings,
    /// The setting `group_by`.
    pub group_by: Vec<String>,
    /// The setting `outside_candidate_test`.
    pub outside_candidate_test: bool,
    /// The setting `primary`.
    pub primary: String,
    /// The setting `seed`.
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

/// The settings that decide when a model may give a name.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GateSettings {
    /// The largest share of outsiders that may get a name, from 0 to 1.
    pub max_outsider_naming_rate: f64,
}

/// What a test takes from `study.toml`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StudySettings {
    /// These must be the ones that the models were trained with.
    #[serde(flatten)]
    pub model: Settings,
    /// What the names of the agents stand for.
    pub claim: ClaimLevel,
    /// The context fields that the study changes on purpose.
    pub vary: Vec<String>,
}

/// The moment at which trials are judged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cutoff {
    /// The view that the models read.
    pub view: String,
    /// The cutoff, from the start of a run. It counts steps if `cutoff_unit` is `steps`.
    pub cutoff_ms: i64,
    /// What the cutoff counts: `ms`, or `steps` for recordings without times.
    pub cutoff_unit: String,
}

/// Everything needed to train the models of a study.
#[derive(Debug, Clone, Deserialize)]
pub struct FitRequest {
    /// The model to train.
    pub estimator: EstimatorName,
    /// A second one to compare it with.
    pub challenger: Option<EstimatorName>,
    /// The settings that the models depend on.
    pub settings: Settings,
    /// What the models see of a run.
    #[serde(flatten)]
    pub cutoff: Cutoff,
    /// The plan of the study, or what training needs to know of it.
    #[serde(rename = "plan")]
    pub design: Design,
    /// Train even if a model could learn the runner instead of the agent. The result is then
    /// labelled as a negative control.
    pub allow_negative_control: bool,
    /// The runs to learn from.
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
    /// What limits the results of this study.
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
    /// Always `research_only`.
    pub scope: String,
    /// Whether the study was trained although a model could learn the harness instead of the agent.
    pub negative_control: bool,
    /// The model that you asked for.
    pub primary_model: EstimatorName,
    /// The second model that you asked for.
    pub challenger_model: Option<EstimatorName>,
    /// The model that was chosen.
    pub selected_model: EstimatorName,
    /// Earlier versions did not record it.
    #[serde(default)]
    pub selected_because: Option<SelectedBecause>,
    /// What each model did with the runs for choosing a model.
    pub selection: BTreeMap<EstimatorName, SelectionResult>,
    /// What the models see of a run.
    #[serde(flatten)]
    pub cutoff: Cutoff,
    /// The settings that the models depend on.
    pub settings: Settings,
    /// The models.
    pub models: BTreeMap<EstimatorName, FittedModel>,
    /// Fingerprint of the trials behind the models. Earlier versions did not record it.
    #[serde(default)]
    pub training_records_sha256: Option<String>,
    /// What only training found out about the design. The rest is in the plan. Earlier versions did
    /// not record it.
    #[serde(default)]
    pub design_problems: Vec<Warning>,
    /// Trials of known agents that nobody labelled, so they were not used.
    #[serde(default)]
    pub unlabelled_trials: BTreeMap<SplitRole, usize>,
    /// All warnings.
    pub warnings: Vec<String>,
}

/// Why a model is the one whose results count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectedBecause {
    /// It did best on the runs for choosing a model.
    BestOnSelection,
    /// Several models did equally well, so the requested one was kept.
    Tied,
    /// Only one model was trained.
    OnlyModel,
    /// There were no runs for choosing, so the requested one was kept.
    NoSelectionTrials,
    /// The user named it when starting the test.
    ChosenForTest,
}

/// What a model did to the trials that choose between models.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionResult {
    /// Known runs.
    #[serde(default)]
    pub known_trials: usize,
    /// Known runs that got their right name.
    pub correct: usize,
    /// Known runs that got a wrong name.
    pub wrong: usize,
    /// Known runs that got no name.
    #[serde(default)]
    pub silent: usize,
    /// Runs of outsiders.
    #[serde(default)]
    pub outsider_trials: usize,
    /// Runs of outsiders that got a name.
    #[serde(default)]
    pub outsiders_named: usize,
    /// The same for each outsider.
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

/// A trained model, and the runs behind it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FittedModel {
    /// The file of the model, inside the study.
    pub artifact: String,
    /// Checksum of the model file, added once it is written.
    #[serde(default)]
    pub sha256: Option<String>,
    /// Runs that the model learned from.
    pub fit_trials: usize,
    /// Runs with a label that it could not learn from. They show too little, did not finish or lost
    /// events, for example.
    pub fit_trials_unusable: usize,
    /// Runs that set the limits for giving a name.
    pub calibration_trials: usize,
    /// When the model gives a name.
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
    fit_models_until(request, &AtomicBool::new(false))
}

/// Like [`fit_models`], but fails with [`HollinError::Stopped`] soon after `stop` becomes true.
pub fn fit_models_until(
    request: FitRequest,
    stop: &AtomicBool,
) -> HollinResult<(FitReport, BTreeMap<EstimatorName, Model>)> {
    let FitRequest {
        estimator,
        challenger,
        settings,
        cutoff,
        design,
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
    let usable = |role| -> Vec<&Trial> {
        let trials = request.trials.iter();
        trials
            .filter(|t| t.record.role == role && t.is_usable())
            .collect()
    };
    let (mut assigned, mut unlabelled_trials) = (0, BTreeMap::new());
    for TrialRecord { role, label, .. } in request.trials.iter().map(|t| &t.record) {
        match (role, label) {
            (SplitRole::Fit, Some(_)) => assigned += 1,
            (SplitRole::Fit | SplitRole::Selection | SplitRole::Calibration, None) => {
                *unlabelled_trials.entry(*role).or_default() += 1;
            }
            _ => {}
        }
    }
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
    let new_problem = found.confounded.filter(|_| !design.names(code));
    let new_problems = Vec::from_iter(new_problem.map(|text| Warning {
        code,
        text,
        limits: vec![Step::Fit, Step::Evaluation],
    }));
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
        let mut model = Model::fit(name, &fit, settings.seed, stop)?;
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
                fit_trials: fit.count(),
                fit_trials_unusable: assigned - fit.count(),
                calibration_trials: calibration.len(),
                gate: model.gate(),
            },
        );
        models.insert(name, model);
    }

    let (selected_model, selected_because) = select(estimator, &selection);
    let mut warnings = Vec::new();
    if design.missing_trials > 0 && design.confounded.is_none() {
        let are = if design.missing_trials == 1 {
            "is"
        } else {
            "are"
        };
        warnings.push(format!(
            "{} {are} missing from the development tasks, so agents are not compared under exactly \
             the same conditions",
            count(design.missing_trials, "planned trial")
        ));
    }
    let limit = rules.max_outsider_naming_rate;
    warnings.extend(too_few_outsiders(outsiders.len(), limit));
    for (name, model) in &models {
        let found = outsiders_named(model, &outsiders)?;
        warnings.extend(over_limit(*name, "calibration outsiders", &found, limit));
        let found = &selection[name].outsider_agents;
        let whom = "development outsiders, which its gate had not seen";
        warnings.extend(over_limit(*name, whom, found, limit));
    }
    warnings.extend(found.weak);
    warnings.extend(that_limit(Step::Fit, [&new_problems, &design.problems]));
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
        design_problems: new_problems,
        unlabelled_trials,
        warnings,
    };
    Ok((report, models))
}

/// The design problems that the result of a step depends on.
fn that_limit(step: Step, problems: [&Vec<Warning>; 2]) -> impl Iterator<Item = String> + '_ {
    let problems = problems.into_iter().flatten();
    let limiting = problems.filter(move |p| p.limits.contains(&step));
    limiting.map(|p| p.text.clone())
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
    found.outsider_agents = outsiders_named(model, outsiders)?;
    found.outsiders_named = found.outsider_agents.iter().map(|a| a.named).sum();
    Ok(found)
}

fn outsiders_named(model: &Model, outsiders: &[&Trial]) -> HollinResult<Vec<OutsiderAgent>> {
    let named = model.decide(outsiders)?.into_iter().map(|d| d.is_named());
    let agents = outsiders.iter().map(|t| t.record.label.as_deref());
    Ok(count_by_agent(agents.zip(named)))
}

fn select(
    requested: EstimatorName,
    results: &BTreeMap<EstimatorName, SelectionResult>,
) -> (EstimatorName, SelectedBecause) {
    let worth = |name: &EstimatorName| results.get(name).map_or(i64::MIN, SelectionResult::worth);
    let Some(other) = results.keys().find(|name| **name != requested) else {
        return (requested, SelectedBecause::OnlyModel);
    };
    if results[other].known_trials == 0 {
        // On outsiders alone, a model that is always silent would win.
        return (requested, SelectedBecause::NoSelectionTrials);
    }
    match worth(other).cmp(&worth(&requested)) {
        std::cmp::Ordering::Equal => (requested, SelectedBecause::Tied),
        std::cmp::Ordering::Less => (requested, SelectedBecause::BestOnSelection),
        std::cmp::Ordering::Greater => (*other, SelectedBecause::BestOnSelection),
    }
}

fn too_few_outsiders(outsiders: usize, limit: f64) -> Option<String> {
    if outsiders == 0 || outsiders as f64 * limit >= 1.0 {
        return None;
    }
    let outsiders = count(outsiders, "calibration outsider");
    Some(if limit > 0.0 {
        format!(
            "{outsiders} cannot check a limit of {}: naming even one would \
             exceed it, so use at least {}",
            percent_in_tenths(limit),
            (1.0 / limit).ceil()
        )
    } else {
        format!("a limit of 0% was only checked on {outsiders}")
    })
}

/// Warns if outsiders got a name more often than the limit allows, all together or one agent alone.
/// The share of all trials could hide an agent that is always named behind one with more trials.
fn over_limit(
    model: EstimatorName,
    whom: &str,
    outsiders: &[OutsiderAgent],
    limit: f64,
) -> Option<String> {
    let is_over = |named: usize, trials: usize| named as f64 > limit * trials as f64;
    let named = outsiders.iter().map(|o| o.named).sum();
    let trials = outsiders.iter().map(|o| o.trials).sum();
    let all_over = is_over(named, trials);
    // An agent with a single name is over the limit only if it has too few trials to judge it.
    let mut over: Vec<&OutsiderAgent> = outsiders
        .iter()
        .filter(|o| is_over(o.named, o.trials) && (all_over || o.named > 1))
        .collect();
    if over.is_empty() {
        return None;
    }
    let share = |o: &OutsiderAgent| o.named as f64 / o.trials as f64;
    over.sort_by(|a, b| share(b).total_cmp(&share(a)).then(b.named.cmp(&a.named)));
    let worst = over.iter().take(MOST_AGENTS_SHOWN).map(|o| {
        let agent = o.agent.as_deref().unwrap_or("agents without a label");
        format!("{agent} in {} of {}", o.named, count(o.trials, "trial"))
    });
    let worst = worst.collect::<Vec<_>>().join(", ");
    let others = match over.len().saturating_sub(MOST_AGENTS_SHOWN) {
        0 => String::new(),
        others => format!(" and {}", count(others, "more agent")),
    };
    let limit = percent_in_tenths(limit);
    let verdict = if all_over {
        format!("above the limit of {limit}")
    } else {
        format!("within the limit of {limit}, but some agents alone are above it")
    };
    Some(format!(
        "{model} gave a known agent's name in {named} of {} by {whom}. That is {verdict}: \
         {worst}{others}",
        count(trials, "trial")
    ))
}

/// How the test set was used before, and whether it is still the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestSet {
    /// How often it was opened, this time included.
    pub times_opened: usize,
    /// How many other models were scored on it before.
    pub other_models_tested_before: usize,
    /// How many trials the user keeps out of the test, whether since the first one or before.
    #[serde(default)]
    pub excluded: usize,
    /// Trials of the first test that this one leaves out. Their blocks cannot pass.
    #[serde(default)]
    pub left_out: Vec<LeftOutTrial>,
    /// Trials that joined after the first test, by ID.
    #[serde(default)]
    pub added: Vec<String>,
}

/// A model file as it is on disk now.
#[derive(Debug, Clone, Deserialize)]
pub struct StoredModel {
    /// What the file says.
    pub file: Value,
    /// Its checksum.
    pub sha256: String,
}

/// Everything needed to test trained models.
#[derive(Debug, Clone, Deserialize)]
pub struct TestRequest {
    /// What the training reported.
    pub fit: FitReport,
    /// The settings of the study as they are now.
    pub settings: StudySettings,
    /// The plan of the study as it is now.
    #[serde(rename = "plan")]
    pub design: Design,
    /// The models to score.
    pub models: BTreeMap<EstimatorName, StoredModel>,
    /// The model the user asked for, if not the one that was selected in training.
    pub chosen: Option<EstimatorName>,
    /// The sealed trials, in the order in which they were planned.
    pub trials: Vec<Trial>,
    /// The sealed trials that were withdrawn after the plan.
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
    /// Each model with the checksum of its file.
    models: BTreeMap<EstimatorName, (Model, String)>,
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
        let changed = changes(&json!(fit.settings), &json!(request.settings.model));
        if let Some((name, change)) = changed.into_iter().next() {
            return Err(HollinError::SettingChanged { name, change });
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
            let withdrawn = request.withdrawn.iter().filter(|w| !w.outsider).count();
            return Err(match withdrawn {
                0 => HollinError::NoTestTrials,
                _ => HollinError::AllTestTrialsWithdrawn { withdrawn },
            });
        }
        let models = std::mem::take(&mut request.models).into_iter();
        let models = models
            .map(|(name, stored)| Ok((name, (Model::from_json(stored.file)?, stored.sha256))));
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

        let mut warnings = conditions.warnings();
        warnings.extend(test_set.warnings());
        let problems = [&fit.design_problems, &request.design.problems];
        warnings.extend(that_limit(Step::Evaluation, problems));
        if fit.training_records_sha256.is_none() {
            warnings.push(TRAINED_BY_AN_EARLIER_VERSION.to_string());
        }
        let mut results = BTreeMap::new();
        for (&name, (model, sha256)) in models {
            let result = ModelResult::score(
                (model, sha256),
                [&known, &outsiders],
                request,
                &test_set,
                &conditions,
            )?;
            if result.gate.status == GateStatus::NotUsed {
                warnings.push(format!(
                    "{name} was trained by an earlier version of Halbrand, which never checked \
                     how many outsiders it names; train again to apply the limit"
                ));
            }
            warnings.extend(over_limit(
                name,
                "test outsiders",
                &result.scorecard.outsider.by_agent,
                fit.settings.gate.max_outsider_naming_rate,
            ));
            results.insert(name, result);
        }
        Ok(EvaluationReport {
            scope: "sealed_evaluation_research_only".to_string(),
            claim: request.settings.claim,
            vary: request.settings.vary.clone(),
            negative_control: fit.negative_control,
            cutoff: fit.cutoff.clone(),
            candidates: fit.settings.candidates.clone(),
            settings: fit.settings.clone(),
            training_records_sha256: fit.training_records_sha256.clone(),
            test_records_sha256: records_digest(test),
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
    fn warnings(&self) -> impl Iterator<Item = String> {
        let others = self.other_models_tested_before;
        let used = (others > 0).then(|| {
            format!(
                "the test set was already used to score {}, so it is no longer unseen; confirm on \
                 new trials",
                count(others, "other model")
            )
        });
        let left_out = (!self.left_out.is_empty()).then(|| {
            let trials = self.left_out.iter().map(|trial| &*trial.trial_id);
            let trials: Vec<&str> = trials.collect();
            format!(
                "{} of the first test {} left out of this one, so the result can look better \
                 than it is; confirm on new trials",
                with_examples(&trials, "trial"),
                if self.left_out.len() == 1 {
                    "is"
                } else {
                    "are"
                }
            )
        });
        let added = (!self.added.is_empty()).then(|| {
            format!(
                "{} joined after the first test, so this is not the test that was planned; \
                 confirm on new trials",
                with_examples(&self.added, "trial"),
            )
        });
        [used, left_out, added].into_iter().flatten()
    }
}

/// `evaluation.json`: what the frozen models did to the sealed trials.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationReport {
    /// Always `sealed_evaluation_research_only`.
    pub scope: String,
    /// What the names of the agents stand for.
    pub claim: ClaimLevel,
    /// The setting `vary`.
    pub vary: Vec<String>,
    /// Whether the models were trained although they could learn the harness instead of the agent.
    pub negative_control: bool,
    /// What the models see of a run.
    #[serde(flatten)]
    pub cutoff: Cutoff,
    /// The listed agents.
    pub candidates: Vec<String>,
    /// The settings that the models depend on.
    pub settings: Settings,
    /// Fingerprint of the trials behind the models. `None` if an earlier version trained them.
    pub training_records_sha256: Option<String>,
    /// Fingerprint of the sealed trials that were scored.
    pub test_records_sha256: String,
    /// The model whose result counts.
    pub selected_model: EstimatorName,
    /// Why it was chosen.
    pub selected_because: Option<SelectedBecause>,
    /// The result of each model.
    pub models: BTreeMap<EstimatorName, ModelResult>,
    /// How often the test runs were looked at, and what changed since.
    pub test_set: TestSet,
    /// All warnings.
    pub warnings: Vec<String>,
}

/// What one model did with the test runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelResult {
    /// Checksum of the model file that was scored.
    pub sha256: String,
    /// When the model gives a name.
    pub gate: GateReport,
    /// How good it is.
    pub scorecard: Scorecard,
    /// The results under each recording condition.
    #[serde(flatten)]
    pub conditions: Slices,
    /// What it said about each known run.
    pub known_predictions: Vec<Prediction>,
    /// What it said about each run of an outsider.
    pub outsider_predictions: Vec<Prediction>,
}

/// One scored trial, with what is needed to check it against another run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prediction {
    /// What the model said, next to the truth.
    #[serde(flatten)]
    pub scored: ScoredTrial,
    /// What the names of the agents stand for.
    pub claim: ClaimLevel,
    /// Why it gave a name, or none.
    pub reason: String,
    /// A checksum of the recording.
    pub recording_sha256: String,
}

impl ModelResult {
    fn score(
        (model, sha256): (&Model, &str),
        [known, outsiders]: [&[&Trial]; 2],
        request: &TestRequest,
        test_set: &TestSet,
        conditions: &Conditions,
    ) -> HollinResult<Self> {
        let known_predictions = predict(model, known, request)?;
        let outsider_predictions = predict(model, outsiders, request)?;
        let (known, outsiders) = (scored(&known_predictions), scored(&outsider_predictions));
        Ok(Self {
            sha256: sha256.to_string(),
            gate: model.gate(),
            scorecard: Scorecard::count(&known, &outsiders, &request.withdrawn, &test_set.left_out),
            conditions: conditions.slice(&known, &outsiders),
            known_predictions,
            outsider_predictions,
        })
    }

    /// Whether the scores are the ones that the listed answers give.
    pub(crate) fn adds_up(&self) -> bool {
        let known = scored(&self.known_predictions);
        let outsiders = scored(&self.outsider_predictions);
        self.scorecard.fits(&known, &outsiders)
    }
}

fn scored(predictions: &[Prediction]) -> Vec<ScoredTrial> {
    predictions.iter().map(|p| p.scored.clone()).collect()
}

fn names<'a>(names: impl Iterator<Item = &'a EstimatorName>) -> String {
    names.map(|n| n.as_str()).collect::<Vec<_>>().join(", ")
}

fn predict(
    model: &Model,
    trials: &[&Trial],
    request: &TestRequest,
) -> HollinResult<Vec<Prediction>> {
    let factors = |record: &TrialRecord| -> BTreeMap<String, String> {
        // These two have fields of their own.
        let others = request.settings.vary.iter();
        let others = others.filter(|f| !["runner", "condition"].contains(&f.as_str()));
        others
            .filter_map(|f| Some((f.clone(), record.condition(f)?.to_string())))
            .collect()
    };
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
                factors: factors(record),
                state: decision.state,
                pred_label: decision.pred_label,
                best_guess: decision.best_guess,
                raw_score: Some(decision.raw_score),
            },
            claim: request.settings.claim,
            reason: decision.reason.to_string(),
            recording_sha256: record.recording_sha256.clone(),
        }
    });
    Ok(predictions.collect())
}
