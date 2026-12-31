//! Plans a study: splits its trials, and says what its design can and cannot show.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

use halbrand_anor::text::{count, listed, percent, with_examples};
use halbrand_anor::LabelSource;
use serde::{Deserialize, Serialize};

use crate::error::{WestfoldError, WestfoldResult};
use crate::factors::{check_factor, FactorStatus, FactorUse};
use crate::links::{link_agents, AgentLinks};
use crate::outsiders::{AGENT_UNKNOWN, ENOUGH_AGENTS};
use crate::planner::{Cell, CollectionPlan, CoverageStatus, Design, MissingSlot};
use crate::shortcut::{setup_shortcut, SetupShortcut};
use crate::splits::SplitRole;
use crate::study_splits::StudySplits;
use crate::tables::{Label, Retention, StudyTables, Trial};

/// How many independent tasks it takes to train, calibrate and test a model.
const ENOUGH_GROUPS: usize = 3;
/// How many it takes to choose between models as well.
const GROUPS_FOR_ALL_PARTS: usize = 6;

/// A finished plan. Nothing is stored until all of it succeeded.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// What the plan found.
    pub report: PlanReport,
    /// Which part of the study each run belongs to.
    pub splits: StudySplits,
    /// The trials that the report is about, and the group of related tasks that each belongs to.
    pub groups: BTreeMap<String, String>,
}

/// The content of `plan.json`. Its text form is what `halbrand plan` prints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanReport {
    /// Always `study_plan`.
    pub scope: String,
    /// How far the fit and selection tasks are.
    pub status: CoverageStatus,
    /// Whether the agents can be compared and nothing is missing in any part.
    pub complete: bool,
    /// All runs in the study, apart from the withdrawn ones.
    pub assigned_trials: usize,
    /// The withdrawn runs.
    pub withdrawn_trials: usize,
    /// The fit and selection tasks.
    pub coverage: CollectionPlan,
    /// The runs that the calibration and test tasks lack.
    pub sealed_missing_slots: Vec<MissingSlot>,
    /// Known trials without a label or a runner, so that nothing says which run they are.
    pub unrecorded_trials: usize,
    /// The runners and conditions that every agent is expected in on every task. A known trial in
    /// any part names them.
    pub runners: Vec<String>,
    /// The conditions under which every agent should run every task.
    pub conditions: Vec<String>,
    /// How often the recording setup alone names the right agent, on tasks it did not learn from.
    pub context_shortcut_accuracy: Option<f64>,
    /// How often a guess would be right, from 0 to 1.
    pub context_shortcut_chance: Option<f64>,
    /// The context fields that give the agent away on their own.
    pub context_shortcut_fields: Vec<String>,
    /// The pairs of context fields that say clearly more together than on their own.
    pub context_shortcut_pairs: Vec<[String; 2]>,
    /// How many fit and selection tasks it takes to judge such pairs, if there are fewer.
    pub context_shortcut_pairs_need_tasks: Option<usize>,
    /// The parts of the study.
    pub parts: BTreeMap<SplitRole, Part>,
    /// The runs of outsiders.
    pub outsiders: Outsiders,
    /// How the runs used each field that `vary` lists.
    pub factors: BTreeMap<String, FactorUse>,
    /// Who divided the tasks into parts.
    pub splits: SplitOrigin,
    /// Why no model may be trained on this study, if that is so.
    pub training_refused: Option<String>,
    /// Everything the reader should know, including the design problems.
    pub warnings: Vec<String>,
    /// The warnings that hold for every result of this study, whatever model it uses.
    pub design_problems: Vec<Warning>,
    /// Always `true`.
    pub splits_materialized: bool,
}

/// The trials that may be used for one purpose.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// Independent groups of related tasks.
    pub groups: usize,
    /// How many tasks they cover.
    pub tasks: usize,
    /// How many agents made them.
    pub agents: usize,
    /// How many there are.
    pub trials: usize,
    /// Trials that finished, lost no events, and have the records they need.
    pub usable_trials: usize,
    /// Combinations of task, agent, runner and condition without a usable trial in any part.
    /// Outsiders are not expected on every task.
    pub missing_trials: Option<usize>,
}

/// The runs of agents that the study does not list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outsiders {
    /// How many runs there are.
    pub trials: usize,
    /// How many agents made them.
    pub agents: usize,
    /// How many runs are left out.
    pub excluded_trials: usize,
    /// How many are left out for which reason.
    pub excluded: BTreeMap<LeftOut, usize>,
}

/// Why an outsider trial is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftOut {
    /// Nobody labelled the run.
    NoLabel,
    /// It got its label after the test.
    LabelledAfterTest,
    /// Its agent is used for another purpose than its task.
    AgentInOtherPart,
    /// By splits that Halbrand did not make.
    BySplitTable,
}

impl LeftOut {
    pub(crate) fn because(self) -> &'static str {
        match self {
            Self::NoLabel => "no label names their agent",
            Self::LabelledAfterTest => {
                "the test set was already open when a plan first saw their label"
            }
            Self::AgentInOtherPart => "their agent belongs to another part than their task",
            Self::BySplitTable => "the split table leaves them out",
        }
    }
}

/// Who made the splits, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitOrigin {
    /// Whether Halbrand divided the tasks. Otherwise, you did.
    pub made_by_halbrand: bool,
    /// The version of the splitting rule, if Halbrand made the splits.
    pub rule: Option<u32>,
    /// How many trials joined after the first plan.
    pub added_trials: usize,
}

/// A warning about the study that limits later results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    /// Which warning it is.
    pub code: WarningCode,
    /// The warning.
    pub text: String,
    /// The results that it limits. None if it is only about the plan.
    pub limits: Vec<Step>,
}

/// A step whose result depends on the design of the study.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// The audit.
    Audit,
    /// The training of a model.
    Fit,
    /// The test of a model.
    Evaluation,
}

impl Step {
    const ALL: [Self; 3] = [Self::Audit, Self::Fit, Self::Evaluation];
}

/// The kinds of warnings that a plan gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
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
    /// Most runners, or most conditions, were used in one task only.
    SettingOfOneTask,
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

fn warn(code: WarningCode, text: String) -> Warning {
    problem(code, text, &[])
}

/// A warning that holds for the results of these steps too.
fn problem(code: WarningCode, text: String, limits: &[Step]) -> Warning {
    let limits = limits.to_vec();
    Warning { code, text, limits }
}

/// Plans the study that the tables describe, or says why that is impossible.
pub fn plan(tables: &StudyTables) -> WestfoldResult<Plan> {
    plan_until(tables, &AtomicBool::new(false))
}

/// Like [`plan`], but fails with [`WestfoldError::Stopped`] soon after `stop` becomes true.
pub fn plan_until(tables: &StudyTables, stop: &AtomicBool) -> WestfoldResult<Plan> {
    plan_with(tables, stop, StudySplits::settle)
}

/// Like [`plan`], but refuses trials that have no part yet instead of finding one.
pub fn check_splits(tables: &StudyTables) -> WestfoldResult<Plan> {
    check_splits_until(tables, &AtomicBool::new(false))
}

/// Like [`check_splits`], but fails with [`WestfoldError::Stopped`] soon after `stop` becomes true.
pub fn check_splits_until(tables: &StudyTables, stop: &AtomicBool) -> WestfoldResult<Plan> {
    plan_with(tables, stop, StudySplits::in_force)
}

fn plan_with(
    tables: &StudyTables,
    stop: &AtomicBool,
    split: impl FnOnce(&StudyTables, &[Trial]) -> WestfoldResult<StudySplits>,
) -> WestfoldResult<Plan> {
    let trials = tables.join()?;
    if trials.is_empty() {
        return Err(match tables.trials.is_empty() {
            true => WestfoldError::NoTrials,
            false => WestfoldError::AllWithdrawn,
        });
    }
    let splits = split(tables, &trials)?;
    let roles = splits.roles();
    let placed: Vec<Placed> = trials
        .iter()
        .filter(|t| t.known())
        .filter_map(|t| Some((t, *roles.get(t.id)?)))
        .filter(|(_, part)| SplitRole::PARTS.contains(part))
        .collect();

    if placed.is_empty() {
        return Err(WestfoldError::NoKnownTrials);
    }
    if !placed.iter().any(|(t, _)| t.recorded()) {
        return Err(WestfoldError::NothingToCompare);
    }
    // Of the sealed parts, a plan only says which runs they have.
    let development = placed.iter().filter(|(_, part)| !sealed(*part));
    let development: Vec<&Trial> = development.map(|(t, _)| *t).collect();
    let candidates = &tables.settings.candidates;
    let named = || placed.iter().filter_map(|(t, _)| Some((t.runner()?, t)));
    let design = Design {
        agents: candidates,
        runners: &distinct(named().map(|(runner, _)| runner)),
        conditions: &distinct(named().map(|(_, t)| t.condition())),
    };
    design.check()?;
    let missing = missing_runs(&placed, &design)?;
    let parts = parts(&trials, &roles, &missing);
    let (sealed_missing, missing): (Vec<_>, Vec<_>) =
        missing.into_iter().partition(|(part, _)| sealed(*part));
    let sealed_missing_slots: Vec<MissingSlot> =
        sealed_missing.into_iter().map(|(_, slot)| slot).collect();
    let coverage = design.what_to_collect(
        different(development.iter().map(|t| t.block)),
        &development.iter().filter_map(|t| cell(t)).collect(),
        missing.into_iter().map(|(_, slot)| slot).collect(),
        1.0,
    );
    let usable: Vec<&Trial> = development.into_iter().filter(|t| t.comparable()).collect();
    let runs = usable.iter().filter_map(|t| {
        let learned = roles[t.id] == SplitRole::Fit;
        learned.then_some((t.agent?, t.runner()?))
    });
    let fit = link_agents(candidates, runs);
    // A part without any task has its own warning.
    let not_learned = fit
        .never_seen()
        .filter(|_| parts[&SplitRole::Fit].trials > 0);
    let shortcut = setup_shortcut(&usable, stop);
    if stop.load(Ordering::Relaxed) {
        return Err(WestfoldError::Stopped);
    }
    let factors: Vec<(&str, FactorUse)> = tables
        .settings
        .vary
        .iter()
        .map(|name| (name.as_str(), check_factor(name, &usable)))
        .collect();
    let outsiders: Vec<&Trial> = trials.iter().filter(|t| t.outsider()).collect();

    let mut warnings = Vec::new();
    warnings.extend(not_linked(&coverage, &fit));
    warnings.extend(shortcut_warning(&shortcut));
    let never_ran_fit = |text| problem(WarningCode::AgentNeverRan, text, &Step::ALL);
    warnings.extend(not_learned.clone().map(never_ran_fit));
    warnings.extend(never_ran(candidates, &placed));
    let made_with = splits.made_with.as_ref();
    let empty = empty_parts(&parts, &trials, made_with.is_some(), tables.test_opened);
    // Whoever makes the splits may test elsewhere.
    let untrainable = empty.clone().filter(|_| {
        let untestable = |part| parts.get(&part).is_none_or(|p| p.trials == 0);
        made_with.is_some() && SplitRole::NEEDED.into_iter().any(untestable)
    });
    let training_refused = untrainable.or(not_learned);
    warnings.extend(empty.map(|text| warn(WarningCode::EmptyPart, text)));
    warnings.extend(records_missing(&placed));
    let runners = named().map(|(runner, t)| (runner, t.block));
    warnings.extend(setting_warning("runner", runners));
    let conditions = named().map(|(_, t)| (t.condition(), t.block));
    warnings.extend(setting_warning("condition", conditions));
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

    let unrecorded_trials = placed.iter().filter(|(t, _)| !t.recorded()).count();
    let left_out = left_out(&outsiders, &splits);
    let report = PlanReport {
        scope: "study_plan".to_owned(),
        status: coverage.status,
        complete: coverage.status == CoverageStatus::Crossed
            && sealed_missing_slots.is_empty()
            && unrecorded_trials == 0,
        assigned_trials: trials.len(),
        withdrawn_trials: tables.withdrawn.len(),
        coverage,
        sealed_missing_slots,
        unrecorded_trials,
        runners: design.runners.to_vec(),
        conditions: design.conditions.to_vec(),
        context_shortcut_accuracy: shortcut.best_accuracy(),
        context_shortcut_chance: shortcut.chance,
        context_shortcut_fields: shortcut.fields.into_iter().map(|f| f.field).collect(),
        context_shortcut_pairs: shortcut.pairs.into_iter().map(|p| p.fields).collect(),
        context_shortcut_pairs_need_tasks: shortcut.pairs_need_tasks,
        parts,
        outsiders: Outsiders {
            trials: outsiders.len(),
            agents: agents_of(&outsiders).len(),
            excluded_trials: left_out.values().map(Vec::len).sum(),
            excluded: left_out
                .iter()
                .map(|(why, ids)| (*why, ids.len()))
                .collect(),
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
            .filter(|w| !w.limits.is_empty())
            .collect(),
        splits_materialized: true,
    };
    let groups = trials.into_iter().map(|t| (t.id.to_owned(), t.group));
    Ok(Plan {
        report,
        splits,
        groups: groups.collect(),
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

/// A known trial and its part.
type Placed<'t, 'a> = (&'t Trial<'a>, SplitRole);

/// Whether a part is kept for the end, when the model is finished.
fn sealed(part: SplitRole) -> bool {
    matches!(part, SplitRole::Calibration | SplitRole::Test)
}

/// Which run of the design a usable trial is.
fn cell<'a>(trial: &Trial<'a>) -> Option<Cell<'a>> {
    let run = (
        trial.block,
        trial.agent?,
        trial.runner()?,
        trial.condition(),
    );
    trial.usable.then_some(run)
}

/// The runs that no part has, with the part that each belongs to.
///
/// `group_by` can put the runs of one task into several parts. A missing run then belongs to the
/// part in which its task was run in the same way, or else to the first part that has the task.
fn missing_runs(
    placed: &[Placed],
    design: &Design,
) -> WestfoldResult<Vec<(SplitRole, MissingSlot)>> {
    let mut placed = placed.to_vec();
    // The last one with the same key wins below, and that must be the first part.
    placed.sort_by_key(|(_, part)| Reverse(*part));
    let of_task: BTreeMap<&str, SplitRole> = placed.iter().map(|(t, p)| (t.block, *p)).collect();
    let settings = placed.iter();
    let of_setting: BTreeMap<(&str, &str, &str), SplitRole> = settings
        .filter_map(|(t, part)| Some(((t.block, t.runner()?, t.condition()), *part)))
        .collect();
    let done = placed.iter().filter_map(|(t, _)| cell(t)).collect();
    let missing = design.missing(&of_task.keys().copied().collect(), &done)?;
    let placed = missing
        .into_iter()
        .map(|slot| {
            let setting = (&*slot.block_id, &*slot.runner, &*slot.condition);
            let of_run = of_setting.get(&setting).copied();
            (of_run.unwrap_or(of_task[&*slot.block_id]), slot)
        })
        .collect();
    Ok(placed)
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

/// Counts what each part holds, and which runs it lacks.
fn parts(
    trials: &[Trial],
    roles: &BTreeMap<&str, SplitRole>,
    missing: &[(SplitRole, MissingSlot)],
) -> BTreeMap<SplitRole, Part> {
    let mut members: BTreeMap<SplitRole, Vec<&Trial>> =
        SplitRole::PARTS.map(|part| (part, Vec::new())).into();
    for trial in trials {
        if let Some(role) = roles.get(trial.id) {
            members.entry(*role).or_default().push(trial);
        }
    }
    let part = |role: SplitRole, trials: &[&Trial]| {
        let usable = trials.iter().filter(|t| match t.known() {
            true => t.comparable(),
            false => t.usable,
        });
        let lacks = || missing.iter().filter(|(part, _)| *part == role).count();
        Part {
            groups: different(trials.iter().map(|t| &t.group)),
            tasks: different(trials.iter().map(|t| t.block)),
            agents: agents_of(trials).len(),
            trials: trials.len(),
            usable_trials: usable.count(),
            missing_trials: SplitRole::PARTS.contains(&role).then(lacks),
        }
    };
    members
        .iter()
        .map(|(role, trials)| (*role, part(*role, trials)))
        .collect()
}

/// Agents that share no runner in all development tasks, or at least in the ones to learn from.
fn not_linked(coverage: &CollectionPlan, fit: &AgentLinks) -> Option<Warning> {
    let text = coverage.warning.clone().or_else(|| {
        let gap = fit.gap()?;
        Some(format!(
            "in the fit tasks alone, {gap}, so a model trained on them could learn the runner \
             instead of the agent"
        ))
    })?;
    Some(problem(WarningCode::NoSharedRunner, text, &Step::ALL))
}

/// How many pairs of fields a warning names.
const MOST_PAIRS: usize = 3;

fn shortcut_warning(shortcut: &SetupShortcut) -> Option<Warning> {
    let (accuracy, chance) = (shortcut.best_accuracy()?, shortcut.chance?);
    let fields = shortcut.fields.iter().map(|f| f.field.clone());
    let pairs = shortcut.pairs.iter().map(|p| p.fields.join(" with "));
    let mut which: Vec<String> = fields.chain(pairs.take(MOST_PAIRS)).collect();
    if let Some(more @ 1..) = shortcut.pairs.len().checked_sub(MOST_PAIRS) {
        which.push(count(more, "more pair"));
    }
    let which = match (&which[..], shortcut.clear) {
        ([], false) => return None,
        ([], true) => String::new(),
        (names, _) => format!(" ({})", names.join(", ")),
    };
    Some(problem(
        WarningCode::SetupNamesAgent,
        format!(
            "the recording setup alone{which} names the right agent in {} of runs, and chance is \
             {}: a model could learn the setup instead of the agent",
            percent(accuracy),
            percent(chance)
        ),
        &Step::ALL,
    ))
}

/// Listed agents that the calibration or the test can say nothing about, because its tasks have no
/// usable run of them.
fn never_ran(candidates: &[String], placed: &[Placed]) -> Vec<Warning> {
    let steps: [(SplitRole, &[Step]); 2] = [
        (SplitRole::Calibration, &[Step::Fit, Step::Evaluation]),
        (SplitRole::Test, &[Step::Evaluation]),
    ];
    let warning = |(sealed, limits): (SplitRole, &[Step])| {
        let runs = placed.iter().filter(|(_, part)| *part == sealed);
        let runs: Vec<&Trial> = runs.map(|(t, _)| *t).collect();
        let ran: BTreeSet<&str> = runs
            .iter()
            .filter(|t| t.comparable())
            .filter_map(|t| t.agent)
            .collect();
        let agents = candidates.iter().map(String::as_str);
        let absent: Vec<&str> = agents.filter(|agent| !ran.contains(agent)).collect();
        // A part without any task has its own warning.
        if absent.is_empty() || runs.is_empty() {
            return None;
        }
        let (absent, part) = (listed(&absent), sealed.as_str());
        let text = format!(
            "no usable run of {absent} in the {part} tasks, so the {part} says nothing about \
             {absent}"
        );
        Some(problem(WarningCode::AgentNeverRan, text, limits))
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
        (SplitRole::Fit, "there is nothing to learn from"),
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

fn records_missing(placed: &[Placed]) -> Vec<Warning> {
    let known = || placed.iter().map(|(t, _)| *t);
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
            let runs = with_examples(&ids, "known trial");
            let text = format!("{runs} without {what}: this plan cannot count them");
            warn(WarningCode::RecordMissing, text)
        })
    };
    let found = [
        warning(no_label, "a label"),
        warning(no_context, "a context record that names the runner"),
    ];
    found.into_iter().flatten().collect()
}

/// A runner or condition that describes one task or one run cannot be crossed with the others.
/// `used` has the task of each run after the value of `field`.
fn setting_warning<'a>(
    field: &str,
    used: impl Iterator<Item = (&'a str, &'a str)>,
) -> Option<Warning> {
    let mut used_in: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (value, task) in used {
        used_in.entry(value).or_default().insert(task);
    }
    let once = used_in.values().filter(|tasks| tasks.len() == 1).count();
    let tasks = different(used_in.values().flatten());
    (tasks > 1 && 2 * once > used_in.len()).then(|| {
        let text = format!(
            "{once} of {} {field}s were used in one task only, but every agent is expected to run \
             every task under each of them; if `{field}` describes the task or a single run, \
             record it in another context field",
            used_in.len()
        );
        warn(WarningCode::SettingOfOneTask, text)
    })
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
            Some(problem(
                WarningCode::FactorNotCrossed,
                format!(
                    "{name} is mixed up with the agent: for example, {} never ran with \
                     {name} = {value}",
                    agents.join(", ")
                ),
                &Step::ALL,
            ))
        }
    }
}

/// The outsider trials that nothing uses, by the reason.
fn left_out<'a>(outsiders: &[&Trial<'a>], splits: &StudySplits) -> BTreeMap<LeftOut, Vec<&'a str>> {
    let rows = splits.rows.iter();
    let reasons: BTreeMap<&str, &str> = rows
        .filter_map(|r| Some((r.trial_id.as_str(), r.excluded_reason.as_deref()?)))
        .collect();
    let mut found: BTreeMap<LeftOut, Vec<&str>> = BTreeMap::new();
    for trial in outsiders {
        let Some(reason) = reasons.get(trial.id) else {
            continue;
        };
        let why = match *reason {
            _ if splits.made_with.is_none() => LeftOut::BySplitTable,
            AGENT_UNKNOWN if trial.agent.is_none() => LeftOut::NoLabel,
            AGENT_UNKNOWN => LeftOut::LabelledAfterTest,
            _ => LeftOut::AgentInOtherPart,
        };
        found.entry(why).or_default().push(trial.id);
    }
    found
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
        let ran = outsiders.iter().copied();
        let ran: Vec<&Trial> = ran.filter(|t| placed.get(t.id) == Some(&role)).collect();
        // With few agents, the text above already says that the test has none.
        let said = few && role == SplitRole::OutsiderTest;
        if !expected || said || ran.iter().any(|t| roles.contains_key(t.id)) {
            continue;
        }
        texts.push(if ran.is_empty() {
            format!("no outsider ran a {tasks} task, so {effect}")
        } else {
            let left_out = left_out(&ran, splits).into_iter();
            let reasons: Vec<String> = left_out
                .map(|(why, ids)| {
                    format!(
                        "{}, because {}",
                        with_examples(&ids, "trial"),
                        why.because()
                    )
                })
                .collect();
            format!(
                "no outsider trial can be used for {tasks}, so {effect}. Left out: {}",
                reasons.join("; ")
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

/// Says how many labels rest on someone's word or a guess, or may be wrong.
fn label_warnings(labels: &[Label]) -> Vec<Warning> {
    let unsure = labels.iter().filter(|l| !l.is_sure).count();
    let unsure = (unsure > 0).then(|| {
        warn(
            WarningCode::LabelsNotVerified,
            format!(
                "{unsure} of {} labels have a confidence below 1, and count as much as the others",
                labels.len()
            ),
        )
    });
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
        .chain(unsure)
        .collect()
}

fn tasks_seen() -> Warning {
    let text = "`check` ran before the tasks were split, so its answers already used the test \
                tasks; for a test nobody has looked at, plan first and check afterwards";
    let limits = &[Step::Fit, Step::Evaluation];
    problem(WarningCode::TestTasksSeen, text.to_owned(), limits)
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
