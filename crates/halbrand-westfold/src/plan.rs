//! Plans a study: splits its trials, and says what its design can and cannot show.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::LabelSource;
use serde::{Deserialize, Serialize};

use crate::error::{WestfoldError, WestfoldResult};
use crate::factors::{check_factor, FactorStatus, FactorUse};
use crate::links::link_agents;
use crate::outsiders::ENOUGH_AGENTS;
use crate::planner::{analyze_coverage, CollectionPlan, CoverageStatus, ObservedSlot};
use crate::shortcut::{setup_shortcut, SetupShortcut};
use crate::splits::{SplitRole, SPLIT_RULE};
use crate::study_splits::StudySplits;
use crate::tables::{Label, MadeWith, Retention, StudyTables, Trial};
use crate::text::{count, listed, percent, some_of};

/// How many independent tasks it takes to train, calibrate and test a model.
const ENOUGH_GROUPS: usize = 3;

/// A finished plan. Nothing is stored until all of it succeeded.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub report: PlanReport,
    pub splits: StudySplits,
    /// The trials that the report is about.
    pub trials: Vec<String>,
}

/// The content of `plan.json`. Its text form is what `halbrand plan` prints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanReport {
    pub scope: String,
    pub status: CoverageStatus,
    pub assigned_trials: usize,
    pub withdrawn_trials: usize,
    pub coverage: CollectionPlan,
    /// The runners and conditions that every agent is expected in on every task.
    pub runners: Vec<String>,
    pub conditions: Vec<String>,
    /// How often the recording setup alone names the right agent, on tasks it did not learn from.
    pub context_shortcut_accuracy: Option<f64>,
    pub context_shortcut_chance: Option<f64>,
    /// The context fields that give the agent away on their own.
    pub context_shortcut_fields: Vec<String>,
    pub parts: BTreeMap<SplitRole, Part>,
    pub outsiders: Outsiders,
    pub factors: BTreeMap<String, FactorUse>,
    pub splits: SplitOrigin,
    /// Why no model may be trained on this study, if that is so.
    pub training_refused: Option<String>,
    /// Everything the reader should know, including the design problems.
    pub warnings: Vec<String>,
    /// The warnings that hold for every result of this study, whatever model it uses.
    pub design_problems: Vec<Warning>,
    pub splits_materialized: bool,
}

/// The trials that may be used for one purpose.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// Independent groups of related tasks.
    pub groups: usize,
    pub tasks: usize,
    pub agents: usize,
    pub trials: usize,
    /// Trials that finished, lost no events, and have the records they need.
    pub usable_trials: usize,
    /// Combinations of task, agent, runner and condition without a usable trial. Outsiders are
    /// not expected on every task.
    pub missing_trials: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outsiders {
    pub trials: usize,
    pub agents: usize,
    pub excluded_trials: usize,
}

/// Who made the splits, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitOrigin {
    pub made_by_halbrand: bool,
    /// The version of the splitting rule, if Halbrand made the splits.
    pub rule: Option<u32>,
    /// How many trials joined after the first plan.
    pub added_trials: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    pub code: WarningCode,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningCode {
    /// Some agents share no runner with the others.
    NoSharedRunner,
    /// The recording setup alone names the agent.
    SetupNamesAgent,
    /// A factor listed in `vary` moves together with the agent.
    FactorNotCrossed,
    /// An agent has no usable development run.
    AgentNeverRan,
    /// A part of the study has no tasks.
    EmptyPart,
    /// Known trials without a label or a context record.
    RecordMissing,
    /// A factor listed in `vary` was never recorded, or never changed.
    FactorUnused,
    /// Outsider trials cannot show what the study wants to know.
    Outsiders,
    /// Recordings that look incomplete.
    EventsMissing,
    /// Labels that nobody verified.
    LabelsNotVerified,
    /// The study is older than its retention period, or does not say how old it is.
    Retention,
    /// An earlier check already used the tasks that are now kept for the test.
    TestTasksSeen,
}

impl WarningCode {
    /// Whether it limits every result of the study, and not only the plan.
    pub fn is_design_problem(self) -> bool {
        matches!(
            self,
            Self::NoSharedRunner
                | Self::SetupNamesAgent
                | Self::FactorNotCrossed
                | Self::AgentNeverRan
        )
    }
}

fn warn(code: WarningCode, text: String) -> Warning {
    Warning { code, text }
}

/// Plans the study that the tables describe, or says why that is impossible.
pub fn plan(tables: &StudyTables) -> WestfoldResult<Plan> {
    let trials = tables.join()?;
    if trials.is_empty() {
        return Err(WestfoldError::NoTrials);
    }
    let splits = StudySplits::settle(tables, &trials)?;
    let roles = splits.roles();

    // The sealed parts must not influence how the study is judged.
    let development: Vec<&Trial> = trials
        .iter()
        .filter(|t| {
            let role = roles.get(t.id);
            t.known() && matches!(role, Some(SplitRole::Fit | SplitRole::Selection))
        })
        .collect();
    if development.is_empty() {
        return Err(WestfoldError::NoKnownTrials);
    }
    let comparable: Vec<&Trial> = development.into_iter().filter(|t| t.recorded()).collect();
    if comparable.is_empty() {
        return Err(WestfoldError::NothingToCompare);
    }
    let candidates = &tables.settings.candidates;
    let runners = distinct(comparable.iter().filter_map(|t| t.runner()));
    let conditions = distinct(comparable.iter().map(|t| t.condition()));
    let slots: Vec<ObservedSlot> = comparable.iter().filter_map(|t| slot(t)).collect();
    let coverage = analyze_coverage(&slots, candidates, &runners, &conditions, 1.0)?;
    let usable: Vec<&Trial> = comparable.into_iter().filter(|t| t.usable).collect();
    let shortcut = setup_shortcut(&usable);
    let factors: Vec<(&str, FactorUse)> = tables
        .settings
        .vary
        .iter()
        .map(|name| (name.as_str(), check_factor(name, &usable)))
        .collect();
    let settings = runners
        .iter()
        .flat_map(|r| conditions.iter().map(|c| (r.as_str(), c.as_str())))
        .collect();
    let parts = parts(&trials, &roles, candidates.len(), &settings);
    let outsiders: Vec<&Trial> = trials.iter().filter(|t| t.outsider()).collect();

    let mut warnings = Vec::new();
    warnings.extend(not_linked(&coverage, &usable, &roles, candidates));
    warnings.extend(shortcut_warning(&shortcut));
    warnings.extend(never_ran(candidates, &usable));
    let made_with = splits.made_with.as_ref();
    let empty = empty_parts(&parts, &trials, made_with);
    // Whoever makes the splits may test elsewhere.
    let training_refused = empty.clone().filter(|_| {
        let untestable = |part| parts.get(&part).is_none_or(|p| p.trials == 0);
        made_with.is_some() && SplitRole::NEEDED.into_iter().any(untestable)
    });
    warnings.extend(empty.map(|text| warn(WarningCode::EmptyPart, text)));
    warnings.extend(records_missing(&trials));
    warnings.extend(
        factors
            .iter()
            .filter_map(|(name, used)| factor_warning(name, used)),
    );
    let expected = tables.settings.outside_candidate_test;
    warnings.extend(outsider_warnings(&outsiders, &roles, expected));
    let incomplete = tables.incomplete.iter().cloned();
    warnings.extend(incomplete.map(|text| warn(WarningCode::EventsMissing, text)));
    warnings.extend(label_warnings(&tables.labels));
    warnings.extend(retention_warning(&tables.retention));
    warnings.extend(tables.checked_before_split.then(tasks_seen));

    let report = PlanReport {
        scope: "study_plan".to_owned(),
        status: coverage.status,
        assigned_trials: trials.len(),
        withdrawn_trials: tables.withdrawn.len(),
        coverage,
        runners,
        conditions,
        context_shortcut_accuracy: shortcut.accuracy,
        context_shortcut_chance: shortcut.chance,
        context_shortcut_fields: shortcut.fields.into_iter().map(|f| f.field).collect(),
        parts,
        outsiders: Outsiders {
            trials: outsiders.len(),
            agents: agents_of(&outsiders).len(),
            excluded_trials: outsiders
                .iter()
                .filter(|t| !roles.contains_key(t.id))
                .count(),
        },
        factors: factors
            .into_iter()
            .map(|(name, used)| (name.to_owned(), used))
            .collect(),
        splits: SplitOrigin {
            made_by_halbrand: made_with.is_some(),
            rule: made_with.map(|m| m.rule),
            added_trials: made_with.map_or(0, |m| m.added_trials),
        },
        training_refused,
        warnings: warnings.iter().map(|w| w.text.clone()).collect(),
        design_problems: warnings
            .into_iter()
            .filter(|w| w.code.is_design_problem())
            .collect(),
        splits_materialized: true,
    };
    let trials = trials.iter().map(|t| t.id.to_owned()).collect();
    Ok(Plan {
        report,
        splits,
        trials,
    })
}

/// Refuses labels that contradict the candidates. If the study is split, it also makes sure that
/// every trial has a part, and that the splits still fit the tables.
pub fn check_tables(tables: &StudyTables) -> WestfoldResult<()> {
    let trials = tables.join()?;
    if !tables.splits.is_empty() {
        StudySplits::in_force(tables, &trials)?;
    }
    Ok(())
}

fn slot(trial: &Trial) -> Option<ObservedSlot> {
    Some(ObservedSlot {
        block_id: trial.block.to_owned(),
        candidate: trial.agent?.to_owned(),
        runner: trial.runner()?.to_owned(),
        condition: trial.condition().to_owned(),
        completed: trial.usable,
    })
}

fn distinct<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let names: BTreeSet<&str> = names.collect();
    names.into_iter().map(str::to_owned).collect()
}

fn agents_of<'a>(trials: &[&Trial<'a>]) -> BTreeSet<&'a str> {
    trials.iter().filter_map(|t| t.agent).collect()
}

/// Counts what each part holds, and what it lacks if every listed agent should run each task under
/// every one of `settings`, given as (runner, condition).
fn parts(
    trials: &[Trial],
    roles: &BTreeMap<&str, SplitRole>,
    candidates: usize,
    settings: &BTreeSet<(&str, &str)>,
) -> BTreeMap<SplitRole, Part> {
    let mut members: BTreeMap<SplitRole, Vec<&Trial>> =
        SplitRole::PARTS.map(|part| (part, Vec::new())).into();
    for trial in trials {
        if let Some(role) = roles.get(trial.id) {
            members.entry(*role).or_default().push(trial);
        }
    }
    let part = |role: SplitRole, trials: &[&Trial]| {
        let tasks = trials
            .iter()
            .map(|t| t.block)
            .collect::<BTreeSet<_>>()
            .len();
        let usable = trials
            .iter()
            .filter(|t| t.usable && (t.recorded() || !t.known()));
        let filled: BTreeSet<_> = usable
            .clone()
            .filter(|t| t.known())
            .filter_map(|t| Some((t.block, t.agent?, (t.runner()?, t.condition()))))
            .filter(|(_, _, setting)| settings.contains(setting))
            .collect();
        let expected = tasks * candidates * settings.len();
        Part {
            groups: trials
                .iter()
                .map(|t| &t.group)
                .collect::<BTreeSet<_>>()
                .len(),
            tasks,
            agents: agents_of(trials).len(),
            trials: trials.len(),
            usable_trials: usable.count(),
            missing_trials: (role != role.for_outsiders()).then(|| expected - filled.len()),
        }
    };
    members
        .iter()
        .map(|(role, trials)| (*role, part(*role, trials)))
        .collect()
}

/// Agents that share no runner in all development tasks, or at least in the ones to learn from.
fn not_linked(
    coverage: &CollectionPlan,
    usable: &[&Trial],
    roles: &BTreeMap<&str, SplitRole>,
    candidates: &[String],
) -> Option<Warning> {
    let text = coverage.warning.clone().or_else(|| {
        let fit = usable
            .iter()
            .filter(|t| roles.get(t.id) == Some(&SplitRole::Fit));
        let runs = fit.filter_map(|t| Some((t.agent?, t.runner()?)));
        let gap = link_agents(candidates, runs).gap()?;
        Some(format!(
            "in the fit tasks alone, {gap}, so a model trained on them could learn the runner \
             instead of the agent"
        ))
    })?;
    Some(warn(WarningCode::NoSharedRunner, text))
}

fn shortcut_warning(shortcut: &SetupShortcut) -> Option<Warning> {
    let (accuracy, chance) = (shortcut.accuracy?, shortcut.chance?);
    if !shortcut.clear && shortcut.fields.is_empty() {
        return None;
    }
    let mut accuracy = accuracy;
    let which = match &shortcut.fields[..] {
        [] => String::new(),
        [best, ..] => {
            accuracy = accuracy.max(best.accuracy);
            let names: Vec<&str> = shortcut.fields.iter().map(|f| f.field.as_str()).collect();
            format!(" ({})", names.join(", "))
        }
    };
    Some(warn(
        WarningCode::SetupNamesAgent,
        format!(
            "the recording setup alone{which} names the right agent in {} of runs, and chance is \
             {}: a model could learn the setup instead of the agent",
            percent(accuracy),
            percent(chance)
        ),
    ))
}

fn never_ran(candidates: &[String], usable: &[&Trial]) -> Option<Warning> {
    let ran = agents_of(usable);
    let absent: Vec<&str> = candidates
        .iter()
        .map(String::as_str)
        .filter(|agent| !ran.contains(agent))
        .collect();
    (!absent.is_empty()).then(|| {
        warn(
            WarningCode::AgentNeverRan,
            format!(
                "no usable run of {} in the fit and selection tasks: nothing can be learned about \
                 what is missing there",
                listed(&absent)
            ),
        )
    })
}

fn empty_parts(
    parts: &BTreeMap<SplitRole, Part>,
    trials: &[Trial],
    made_with: Option<&MadeWith>,
) -> Option<String> {
    let mut empty = Vec::new();
    for (part, effect) in [
        (SplitRole::Test, "a trained model cannot be tested"),
        (
            SplitRole::Calibration,
            "a trained model may never name an agent",
        ),
        (
            SplitRole::Selection,
            "nothing shows which of several models is better",
        ),
    ] {
        // Whoever made the splits may have left out this part on purpose.
        let on_purpose = part == SplitRole::Selection && made_with.is_none();
        if !on_purpose && parts.get(&part).is_none_or(|p| p.trials == 0) {
            empty.push(format!(
                "no task is left for {}, so {effect}",
                part.as_str()
            ));
        }
    }
    if empty.is_empty() {
        return None;
    }
    let mut text = empty.join("; ");
    if let Some(made_with) = made_with {
        let known = trials.iter().filter(|t| t.known());
        let groups = known
            .map(|t| t.group.as_str())
            .collect::<BTreeSet<_>>()
            .len();
        if groups >= ENOUGH_GROUPS && made_with.rule < SPLIT_RULE {
            text +=
                ". An older version of Halbrand made these splits; a new study would have both \
                     a calibration and a test part";
        } else {
            text += &format!(
                ". This study has {}. Fit, calibration and test need {ENOUGH_GROUPS}, and all \
                 four parts need 6",
                count(groups, "independent task")
            );
        }
    }
    Some(text)
}

fn records_missing(trials: &[Trial]) -> Vec<Warning> {
    let known = || trials.iter().filter(|t| t.known());
    let no_label: Vec<&str> = known()
        .filter(|t| t.agent.is_none())
        .map(|t| t.id)
        .collect();
    let no_context: Vec<&str> = known()
        .filter(|t| t.runner().is_none())
        .map(|t| t.id)
        .collect();
    let warning = |ids: Vec<&str>, what: &str| {
        (!ids.is_empty()).then(|| {
            let runs = some_of(ids, "known trial");
            let text = format!("{runs} without {what}: this plan leaves them out");
            warn(WarningCode::RecordMissing, text)
        })
    };
    let found = [
        warning(no_label, "a label"),
        warning(no_context, "a context record that names the runner"),
    ];
    found.into_iter().flatten().collect()
}

fn factor_warning(name: &str, used: &FactorUse) -> Option<Warning> {
    match used.status {
        FactorStatus::Crossed => None,
        FactorStatus::NotRecorded => Some(warn(
            WarningCode::FactorUnused,
            format!("vary lists {name}, but no context record says what it was"),
        )),
        FactorStatus::Constant => Some(warn(
            WarningCode::FactorUnused,
            format!("vary lists {name}, but it had one value throughout"),
        )),
        FactorStatus::NotCrossed => {
            let (value, agents) = used.missing.first_key_value()?;
            Some(warn(
                WarningCode::FactorNotCrossed,
                format!(
                    "{name} is mixed up with the agent: for example, {} never ran with \
                     {name} = {value}",
                    agents.join(", ")
                ),
            ))
        }
    }
}

/// Says what the outsider trials cannot show.
fn outsider_warnings(
    outsiders: &[&Trial],
    roles: &BTreeMap<&str, SplitRole>,
    expected: bool,
) -> Vec<Warning> {
    let mut texts = Vec::new();
    if outsiders.is_empty() {
        if expected {
            texts.push(
                "no outsider trials: nothing here shows what happens with an unlisted agent; \
                 collect some, or set outside_candidate_test = false to study only the listed \
                 agents"
                    .to_owned(),
            );
        }
        return outsider_notes(texts);
    }
    let unlabelled = outsiders.iter().filter(|t| t.agent.is_none()).count();
    if unlabelled > 0 {
        texts.push(format!(
            "{unlabelled} outsider trials have no label naming their agent, so nothing shows \
             whether the test agents are new"
        ));
    }
    let mut used: BTreeMap<&str, BTreeSet<SplitRole>> = BTreeMap::new();
    for trial in outsiders {
        if let Some(agent) = trial.agent {
            used.entry(agent).or_default().extend(roles.get(trial.id));
        }
    }
    let tested = |used: &BTreeSet<SplitRole>| used.contains(&SplitRole::OutsiderTest);
    let few = !used.is_empty() && used.len() < ENOUGH_AGENTS;
    if few {
        let effect = if used.values().any(tested) {
            "the test says little about other unlisted agents"
        } else {
            "none is left for the test"
        };
        texts.push(format!(
            "{}: {effect}; use at least {ENOUGH_AGENTS}",
            count(used.len(), "outsider agent")
        ));
    }
    let in_use: BTreeSet<SplitRole> = outsiders
        .iter()
        .filter_map(|t| roles.get(t.id).copied())
        .collect();
    let idle = outsiders
        .iter()
        .filter(|t| !roles.contains_key(t.id))
        .count();
    let effects = [
        (
            SplitRole::OutsiderCalibration,
            "calibration, so a trained model may never name an agent",
        ),
        (
            SplitRole::OutsiderTest,
            "the test, so nothing shows what happens with a new agent",
        ),
    ];
    for (role, effect) in effects {
        // With few agents, the text above already says that the test has none.
        if expected && !in_use.contains(&role) && !(few && role == SplitRole::OutsiderTest) {
            texts.push(format!(
                "no outsider trial is left for {effect}: {idle} of {} are left out, because their \
                 agent is unknown or belongs to another part than their task",
                outsiders.len()
            ));
        }
    }
    let reused: Vec<&str> = used
        .iter()
        .filter(|(_, used)| tested(used) && used.len() > 1)
        .map(|(agent, _)| *agent)
        .collect();
    if !reused.is_empty() {
        texts.push(format!(
            "test outsiders are not new: {} also used before the test",
            reused.join(", ")
        ));
    }
    outsider_notes(texts)
}

fn outsider_notes(texts: Vec<String>) -> Vec<Warning> {
    let note = |text| warn(WarningCode::Outsiders, text);
    texts.into_iter().map(note).collect()
}

/// Says how many labels rest on someone's word or a guess.
fn label_warnings(labels: &[Label]) -> Vec<Warning> {
    let sources = [
        (LabelSource::Inferred, "inferred"),
        (LabelSource::SelfDeclared, "self_declared"),
    ];
    let count_of = |source| labels.iter().filter(|l| l.source == source).count();
    sources
        .into_iter()
        .map(|(source, name)| (count_of(source), name))
        .filter(|(count, _)| *count > 0)
        .map(|(count, name)| {
            warn(
                WarningCode::LabelsNotVerified,
                format!(
                    "{count} labels are {name}, not verified: results are only as good as those \
                     labels"
                ),
            )
        })
        .collect()
}

fn tasks_seen() -> Warning {
    let text = "`check` ran before the tasks were split, so its answers already used the test \
                tasks; for a test nobody has looked at, plan first and check afterwards";
    warn(WarningCode::TestTasksSeen, text.to_owned())
}

fn retention_warning(retention: &Retention) -> Option<Warning> {
    const DAY: f64 = 86_400.0;
    let days = retention.days;
    let text = match retention.age_s {
        None => format!(
            "this study does not say when it was created, so its retention period of {days} days \
             cannot be checked"
        ),
        Some(age) if age <= f64::from(days) * DAY => return None,
        Some(age) => format!(
            "this study was created {:.0} days ago and its retention period of {days} days has \
             ended: delete it, or set a longer retention_days if you may keep it",
            (age / DAY).floor()
        ),
    };
    Some(warn(WarningCode::Retention, text))
}
