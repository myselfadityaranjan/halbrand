//! Plans a study: splits its trials, and says what its design can and cannot show.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::LabelSource;
use serde::{Deserialize, Serialize};

use crate::error::{WestfoldError, WestfoldResult};
use crate::factors::{check_factor, FactorStatus, FactorUse};
use crate::links::link_agents;
use crate::outsiders::ENOUGH_AGENTS;
use crate::planner::{coverage_of, CollectionPlan, CoverageStatus, MissingSlot, ObservedSlot};
use crate::shortcut::{setup_shortcut, SetupShortcut};
use crate::splits::SplitRole;
use crate::study_splits::StudySplits;
use crate::tables::{Label, Retention, StudyTables, Trial};
use crate::text::{count, listed, percent, some_of};

/// How many independent tasks it takes to train, calibrate and test a model.
const ENOUGH_GROUPS: usize = 3;
/// How many it takes to choose between models as well.
const GROUPS_FOR_ALL_PARTS: usize = 6;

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
    /// How far the fit and selection tasks are.
    pub status: CoverageStatus,
    /// Whether no run is missing in any part.
    pub complete: bool,
    pub assigned_trials: usize,
    pub withdrawn_trials: usize,
    /// The fit and selection tasks.
    pub coverage: CollectionPlan,
    /// The runs that the calibration and test tasks lack.
    pub sealed_missing_slots: Vec<MissingSlot>,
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
    /// Combinations of task, agent, runner and condition without a usable trial, in tasks with a
    /// known trial. Outsiders are not expected on every task.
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
    /// An agent has no usable run in a part that the results depend on.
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
        return Err(match tables.trials.is_empty() {
            true => WestfoldError::NoTrials,
            false => WestfoldError::AllWithdrawn,
        });
    }
    let splits = StudySplits::settle(tables, &trials)?;
    let roles = splits.roles();

    // Of the sealed parts, a plan only says which runs they have.
    let development = known_in(&trials, &roles, &[SplitRole::Fit, SplitRole::Selection]);
    let sealed = known_in(&trials, &roles, &[SplitRole::Calibration, SplitRole::Test]);
    if development.is_empty() {
        return Err(WestfoldError::NoKnownTrials);
    }
    let recorded = development.iter().copied().filter(|t| t.recorded());
    let recorded: Vec<&Trial> = recorded.collect();
    if recorded.is_empty() {
        return Err(WestfoldError::NothingToCompare);
    }
    let candidates = &tables.settings.candidates;
    let runners = distinct(recorded.iter().filter_map(|t| t.runner()));
    let conditions = distinct(recorded.iter().map(|t| t.condition()));
    let coverage_of = |planned: &[&Trial]| {
        let slots: Vec<ObservedSlot> = planned
            .iter()
            .filter_map(|t| slot(t))
            .filter(|s| runners.contains(&s.runner) && conditions.contains(&s.condition))
            .collect();
        let tasks = planned.iter().map(|t| t.block);
        coverage_of(tasks, &slots, candidates, &runners, &conditions, 1.0)
    };
    let coverage = coverage_of(&development)?;
    let sealed_missing_slots = coverage_of(&sealed)?.missing_slots;
    let usable: Vec<&Trial> = recorded.into_iter().filter(|t| t.usable).collect();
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
    warnings.extend(never_ran(candidates, &trials, &roles));
    let made_with = splits.made_with.as_ref();
    let empty = empty_parts(&parts, &trials, made_with.is_some(), tables.test_opened);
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
    warnings.extend(outsider_warnings(&outsiders, &splits, expected));
    let incomplete = tables.incomplete.iter().cloned();
    warnings.extend(incomplete.map(|text| warn(WarningCode::EventsMissing, text)));
    warnings.extend(label_warnings(&tables.labels));
    warnings.extend(retention_warning(&tables.retention));
    warnings.extend(tables.checked_before_split.then(tasks_seen));

    let report = PlanReport {
        scope: "study_plan".to_owned(),
        status: coverage.status,
        complete: coverage.missing_slots.is_empty() && sealed_missing_slots.is_empty(),
        assigned_trials: trials.len(),
        withdrawn_trials: tables.withdrawn.len(),
        coverage,
        sealed_missing_slots,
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

fn known_in<'t, 'a>(
    trials: &'t [Trial<'a>],
    roles: &BTreeMap<&str, SplitRole>,
    parts: &[SplitRole],
) -> Vec<&'t Trial<'a>> {
    let known = trials.iter().filter(|t| t.known());
    known
        .filter(|t| roles.get(t.id).is_some_and(|role| parts.contains(role)))
        .collect()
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

fn different<T: Ord>(names: impl Iterator<Item = T>) -> usize {
    names.collect::<BTreeSet<T>>().len()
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
        let known = || trials.iter().filter(|t| t.known());
        let filled: BTreeSet<_> = known()
            .filter(|t| t.usable)
            .filter_map(|t| Some((t.block, t.agent?, (t.runner()?, t.condition()))))
            .filter(|(_, _, setting)| settings.contains(setting))
            .collect();
        let expected = different(known().map(|t| t.block)) * candidates * settings.len();
        let usable = trials.iter().filter(|t| match t.known() {
            true => t.comparable(),
            false => t.usable,
        });
        Part {
            groups: different(trials.iter().map(|t| &t.group)),
            tasks: different(trials.iter().map(|t| t.block)),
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

/// Listed agents that a step can say nothing about, because its tasks have no usable run of them.
fn never_ran(
    candidates: &[String],
    trials: &[Trial],
    roles: &BTreeMap<&str, SplitRole>,
) -> Vec<Warning> {
    use SplitRole::{Calibration, Fit, Selection, Test};
    let steps = [
        (&[Fit, Selection][..], "fit and selection", "a model learns"),
        (&[Calibration], "calibration", "the calibration says"),
        (&[Test], "test", "the test says"),
    ];
    let warning = |(parts, tasks, step): (&[SplitRole], &str, &str)| {
        let planned = known_in(trials, roles, parts);
        let usable = planned.iter().copied().filter(|t| t.comparable());
        let ran = agents_of(&usable.collect::<Vec<_>>());
        let agents = candidates.iter().map(String::as_str);
        let absent: Vec<&str> = agents.filter(|agent| !ran.contains(agent)).collect();
        // A part without any task has its own warning.
        if absent.is_empty() || planned.is_empty() {
            return None;
        }
        let absent = listed(&absent);
        let text = format!(
            "no usable run of {absent} in the {tasks} tasks, so {step} nothing about {absent}"
        );
        Some(warn(WarningCode::AgentNeverRan, text))
    };
    steps.into_iter().filter_map(warning).collect()
}

fn empty_parts(
    parts: &BTreeMap<SplitRole, Part>,
    trials: &[Trial],
    made_by_halbrand: bool,
    test_opened: bool,
) -> Option<String> {
    let is_empty = |part: &SplitRole| parts.get(part).is_none_or(|p| p.trials == 0);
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
        let on_purpose = part == SplitRole::Selection && !made_by_halbrand;
        if !on_purpose && is_empty(&part) {
            empty.push(format!(
                "no task is left for {}, so {effect}",
                part.as_str()
            ));
        }
    }
    if empty.is_empty() {
        return None;
    }
    let text = empty.join("; ");
    if !made_by_halbrand {
        return Some(text);
    }
    let known = trials.iter().filter(|t| t.known());
    let groups = different(known.map(|t| &t.group));
    let tasks = count(groups, "independent task");
    let needed = SplitRole::NEEDED.into_iter().find(is_empty);
    let enough = needed.map_or(GROUPS_FOR_ALL_PARTS, |_| ENOUGH_GROUPS);
    if groups < enough {
        return Some(format!(
            "{text}. This study has {tasks}. Fit, calibration and test need {ENOUGH_GROUPS}, and \
             all four parts need {GROUPS_FOR_ALL_PARTS}"
        ));
    }
    let advice = match needed {
        _ if test_opened => "Make a new study".to_owned(),
        Some(part) => format!(
            "Let a listed agent run a new task, which becomes a {} task, or make a new study",
            part.as_str()
        ),
        None => "Add more tasks, or make a new study".to_owned(),
    };
    Some(format!(
        "{text}. This study has {tasks}, but they keep the parts they already have. {advice}"
    ))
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
            let text = format!("{runs} without {what}: this plan counts them as missing");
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
fn outsider_warnings(outsiders: &[&Trial], splits: &StudySplits, expected: bool) -> Vec<Warning> {
    let roles = splits.roles();
    let rows = splits.rows.iter();
    let placed: BTreeMap<&str, SplitRole> = rows.map(|r| (r.trial_id.as_str(), r.role)).collect();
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
    for (role, tasks, effect) in [
        (
            SplitRole::OutsiderCalibration,
            "calibration",
            "a trained model may never name an agent",
        ),
        (
            SplitRole::OutsiderTest,
            "test",
            "nothing shows what happens with a new agent",
        ),
    ] {
        let ran = outsiders.iter().filter(|t| placed.get(t.id) == Some(&role));
        let ran: Vec<&str> = ran.map(|t| t.id).collect();
        // With few agents, the text above already says that the test has none.
        let said = few && role == SplitRole::OutsiderTest;
        if !expected || said || ran.iter().any(|id| roles.contains_key(id)) {
            continue;
        }
        texts.push(if ran.is_empty() {
            format!("no outsider ran a {tasks} task, so {effect}")
        } else {
            format!(
                "no outsider trial can be used for {tasks}, so {effect}. Left out, because the \
                 agent is unknown or belongs to another part than the task: {}",
                some_of(ran, "trial")
            )
        });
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
