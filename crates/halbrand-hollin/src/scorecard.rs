//! Counts what a model did to the sealed trials, without losing any of them.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::AssessmentState;
use halbrand_estel::{
    brier_calibration, grouped_interval, zero_error_upper_bound, GroupedInterval,
};
use serde::{Deserialize, Serialize};

use crate::trial::{count_by_agent, OutsiderAgent};

/// A model that names fewer trials than this is not useful, however rarely it is wrong.
const LEAST_COVERAGE: f64 = 0.05;
const CALIBRATION_BINS: usize = 5;
/// Intervals hold the truth 19 times in 20.
const ALPHA: f64 = 0.05;

/// What a model said about one trial, next to the truth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoredTrial {
    /// The run.
    pub trial_id: String,
    /// Its task.
    pub block_id: String,
    /// Related trials share a group. Without one, the block is used.
    #[serde(default)]
    pub group_id: Option<String>,
    /// `None` if nobody recorded which agent it was.
    pub true_label: Option<String>,
    /// The harness, if it was recorded.
    #[serde(default)]
    pub runner: Option<String>,
    /// The condition, if it was recorded.
    #[serde(default)]
    pub condition: Option<String>,
    /// Everything else that the study changes on purpose, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub factors: BTreeMap<String, String>,
    /// Whether the model gave a name.
    pub state: AssessmentState,
    /// The name that it gave.
    pub pred_label: Option<String>,
    /// The agent with the best score, even if the model did not name it.
    #[serde(default)]
    pub best_guess: Option<String>,
    /// The best score.
    #[serde(default)]
    pub raw_score: Option<f64>,
}

/// How a trial of a known agent turned out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It got its right name.
    Correct,
    /// It got a wrong name.
    Wrong,
    /// It got no name.
    Silent,
    /// Without a label, nobody can say whether a name would be right.
    Unlabelled,
}

impl ScoredTrial {
    /// Whether the model gave a name.
    pub fn is_named(&self) -> bool {
        self.state == AssessmentState::Issued && self.pred_label.is_some()
    }

    /// The name it got. All kinds of silence are alike.
    pub fn name(&self) -> Option<&str> {
        self.pred_label.as_deref().filter(|_| self.is_named())
    }

    /// Whether the name was right.
    pub fn outcome(&self) -> Outcome {
        match (&self.true_label, self.is_named()) {
            (None, _) => Outcome::Unlabelled,
            (Some(_), false) => Outcome::Silent,
            (truth, true) if *truth == self.pred_label => Outcome::Correct,
            _ => Outcome::Wrong,
        }
    }

    /// Whether a model could learn or be tested on it. The audit counts runs in the same way.
    fn is_usable(&self) -> bool {
        use AssessmentState::{Abstain, Issued};
        self.true_label.is_some() && matches!(self.state, Issued | Abstain)
    }

    /// What it shares with repeats of the same run: block, agent, harness and condition.
    fn slot(&self) -> [Option<&str>; 4] {
        let agent = self.true_label.as_deref();
        let (runner, condition) = (self.runner.as_deref(), self.condition.as_deref());
        [Some(&self.block_id), agent, runner, condition]
    }

    /// The group of related runs that it is in.
    pub fn group(&self) -> &str {
        self.group_id.as_deref().unwrap_or(&self.block_id)
    }
}

/// Test trials that were withdrawn after planning. Nothing about them is kept but their place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WithdrawnTrial {
    /// The task.
    pub block_id: String,
    /// Whether it was a run of an outsider.
    pub outsider: bool,
}

/// A trial that was in the first test of the study, and that a later one leaves out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOutTrial {
    /// The run.
    pub trial_id: String,
    /// Its task.
    pub block_id: String,
    /// Whether it is a run of an outsider.
    pub outsider: bool,
}

/// How good a model is on the test runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scorecard {
    /// The known runs.
    pub known: KnownScore,
    /// The blocks in which every known run got its right name.
    pub joint_task_success: JointSuccess,
    /// The runs of outsiders.
    pub outsider: OutsiderScore,
    /// What changes if only the harness or only the agent is another one.
    pub paired_sensitivity: PairedSensitivity,
    /// How sure the shares are.
    pub uncertainty: Uncertainty,
    /// How well the scores say how often the model is right. `None` if there are no scores.
    pub calibration: Option<ScoreCalibration>,
}

/// Trials of listed agents. All fields after `unlabelled` are about those with a label.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnownScore {
    /// All of them, without the withdrawn ones.
    pub assigned: usize,
    /// Trials taken out of the study after planning. They are not part of `assigned`.
    pub withdrawn: usize,
    /// Runs without a label. Nobody can say whether a name for them is right.
    pub unlabelled: usize,
    /// Runs with a label that got a name.
    pub issued: usize,
    /// Runs that got their right name.
    pub correct: usize,
    /// Runs that got a wrong name.
    pub wrong: usize,
    /// Runs without a name, because the model was not sure or may not give names.
    pub abstain: usize,
    /// Runs without a name, because they show too little or did not finish.
    pub insufficient: usize,
    /// Runs without a name, because the view does not cover them.
    pub unsupported: usize,
    /// Runs without a name, because events contradict each other or were lost.
    pub degraded: usize,
    /// Share of labelled trials that got a name.
    pub coverage: f64,
    /// Share of names that were wrong. `None` without names.
    pub selective_error: Option<f64>,
    /// Whether `coverage` is at least 0.05.
    pub passes_coverage_gate: bool,
    /// The same for each listed agent.
    pub per_candidate: BTreeMap<String, AgentScore>,
}

impl KnownScore {
    /// How many runs have a label.
    pub fn labelled(&self) -> usize {
        self.assigned - self.unlabelled
    }

    /// How many runs with a label got no name.
    pub fn silent(&self) -> usize {
        self.abstain + self.insufficient + self.unsupported + self.degraded
    }
}

/// What a model did with the runs of one agent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentScore {
    /// Runs of this agent.
    pub assigned: usize,
    /// Runs that got its name.
    pub correct: usize,
    /// Runs that got another name.
    pub wrong: usize,
    /// `correct` divided by `assigned`.
    pub recall: f64,
    /// How often a known run with a label got its name, rightly or not.
    pub times_named: usize,
}

/// Task blocks in which every planned trial was named, and named right. A trial without usable
/// evidence is not missed if a repeat of the same run has some.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JointSuccess {
    /// All blocks.
    pub scheduled_blocks: usize,
    /// Blocks in which every known run got its right name.
    pub passed_blocks: usize,
    /// `passed_blocks` divided by `scheduled_blocks`.
    pub rate: f64,
    /// The blocks that passed.
    pub blocks: Vec<String>,
}

/// Trials of agents that no model was trained on. Any name for them is wrong.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutsiderScore {
    /// All of them, without the withdrawn ones.
    pub assigned: usize,
    /// Runs that were withdrawn after the plan.
    pub withdrawn: usize,
    /// How many different agents they come from. The agent is the unit of evidence.
    pub agents: usize,
    /// Trials with enough evidence to be named.
    pub eligible: usize,
    /// Runs that got a name.
    pub named_wrongly: usize,
    /// Runs without a name, because the model was not sure or may not give names.
    pub abstain: usize,
    /// Runs without a name, because they show too little or did not finish.
    pub insufficient: usize,
    /// Runs without a name, because the view does not cover them.
    pub unsupported: usize,
    /// Runs without a name, because events contradict each other or were lost.
    pub degraded: usize,
    /// `named_wrongly` divided by `assigned`.
    pub naming_rate_assigned: Option<f64>,
    /// `named_wrongly` divided by `eligible`.
    pub naming_rate_eligible: Option<f64>,
    /// The same for each outsider.
    pub by_agent: Vec<OutsiderAgent>,
}

/// How often the answer changes when only the runner, or only the agent, is different.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedSensitivity {
    /// Trials of one block by the same agent on two runners, with all other factors the same.
    pub runner_pairs: usize,
    /// How many of these pairs got two different answers. Silence is an answer too.
    pub change_runner_all_state: usize,
    /// How many of these pairs got two different names.
    pub change_runner_both_issued: usize,
    /// Trials of one block by two agents on the same runner, with all other factors the same.
    pub agent_pairs: usize,
    /// How many of these pairs got two different answers. Silence is an answer too.
    pub change_agent_all_state: usize,
    /// How many of these pairs got two different names.
    pub change_agent_both_issued: usize,
}

/// How sure the shares are, given that trials of one group are related.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Uncertainty {
    /// Blocks with known runs.
    pub blocks: usize,
    /// Blocks in which a run with a label got a name.
    pub blocks_with_answers: usize,
    /// Independent groups of known runs.
    pub independent_groups: usize,
    /// Groups in which a run with a label got a name.
    pub groups_with_answers: usize,
    /// Share of labelled trials that were named right.
    pub accuracy: Option<GroupedInterval>,
    /// Share of names that were wrong.
    pub selective_error: Option<GroupedInterval>,
    /// Share of outsider trials that were named, grouped by the agent behind them.
    pub outsider_naming: Option<GroupedInterval>,
    /// With no wrong name, the largest error rate that is still plausible.
    pub zero_error_95_upper_limit: Option<f64>,
}

/// Whether a score of, say, 0.8 is right in 80% of cases.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreCalibration {
    /// Every labelled trial with enough evidence, whether or not it was named.
    pub all_scored: Reliability,
    /// Only the trials that were named, which are the easier ones.
    pub named_only: Option<Reliability>,
    /// Trials left out because their score is not a probability.
    pub invalid_scores: usize,
}

/// How far the scores are from what happened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reliability {
    /// How many runs it is about.
    pub trials: usize,
    /// The mean squared distance between a score and what happened, which is 1 for right and 0 for
    /// wrong. Lower is better.
    pub brier_loss: f64,
    /// The mean distance between the scores in a range and how often they were right.
    pub expected_calibration_error: f64,
    /// The ranges.
    pub bins: Vec<ReliabilityBin>,
}

/// The runs with a score in one range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReliabilityBin {
    /// Where the range starts.
    pub lower_edge: f64,
    /// Where it ends.
    pub upper_edge: f64,
    /// Runs with a score in it.
    pub trials: usize,
    /// `None` when no trial has a score in this range.
    pub mean_predicted: Option<f64>,
    /// The share of them that were right.
    pub observed_frequency: Option<f64>,
}

impl Scorecard {
    /// Counts what became of the test runs.
    pub fn count(
        known: &[ScoredTrial],
        outsiders: &[ScoredTrial],
        withdrawn: &[WithdrawnTrial],
        left_out: &[LeftOutTrial],
    ) -> Self {
        let withdrawn_outsiders = withdrawn.iter().filter(|w| w.outsider).count();
        let withdrawn_known: Vec<&str> = withdrawn
            .iter()
            .filter(|w| !w.outsider)
            .map(|w| w.block_id.as_str())
            .collect();
        let left_out = left_out.iter().filter(|trial| !trial.outsider);
        let incomplete = left_out.map(|trial| trial.block_id.as_str());
        let incomplete = incomplete.chain(withdrawn_known.iter().copied());
        Self {
            known: known_score(known, withdrawn_known.len()),
            joint_task_success: joint_success(known, incomplete),
            outsider: outsider_score(outsiders, withdrawn_outsiders),
            paired_sensitivity: paired_sensitivity(known),
            uncertainty: uncertainty(known, outsiders),
            calibration: calibration(known),
        }
    }

    /// Whether these are the counts of these trials. The trials do not say how many others were
    /// withdrawn.
    pub(crate) fn fits(&self, known: &[ScoredTrial], outsiders: &[ScoredTrial]) -> bool {
        self.known == known_score(known, self.known.withdrawn)
            && self.outsider == outsider_score(outsiders, self.outsider.withdrawn)
    }
}

fn share(part: usize, whole: usize) -> Option<f64> {
    (whole > 0).then_some(part as f64 / whole as f64)
}

fn known_score(known: &[ScoredTrial], withdrawn: usize) -> KnownScore {
    let count = |outcome| known.iter().filter(|t| t.outcome() == outcome).count();
    let silent = |state| {
        let trials = known.iter().filter(|t| t.outcome() == Outcome::Silent);
        trials.filter(|t| t.state == state).count()
    };
    let mut per_candidate: BTreeMap<String, AgentScore> = BTreeMap::new();
    for trial in known {
        let Some(label) = &trial.true_label else {
            continue;
        };
        let agent = per_candidate.entry(label.clone()).or_default();
        agent.assigned += 1;
        agent.correct += usize::from(trial.outcome() == Outcome::Correct);
        agent.wrong += usize::from(trial.outcome() == Outcome::Wrong);
    }
    for (name, agent) in &mut per_candidate {
        agent.recall = share(agent.correct, agent.assigned).unwrap_or(0.0);
        let named = known
            .iter()
            .filter(|t| t.is_named() && t.true_label.is_some());
        agent.times_named = named
            .filter(|t| t.pred_label.as_ref() == Some(name))
            .count();
    }
    let unlabelled = count(Outcome::Unlabelled);
    let (correct, wrong) = (count(Outcome::Correct), count(Outcome::Wrong));
    let issued = correct + wrong;
    let coverage = share(issued, known.len() - unlabelled).unwrap_or(0.0);
    KnownScore {
        assigned: known.len(),
        withdrawn,
        unlabelled,
        issued,
        correct,
        wrong,
        abstain: silent(AssessmentState::Abstain),
        insufficient: silent(AssessmentState::Insufficient),
        unsupported: silent(AssessmentState::Unsupported),
        degraded: silent(AssessmentState::Degraded),
        coverage,
        selective_error: share(wrong, issued),
        passes_coverage_gate: coverage >= LEAST_COVERAGE,
        per_candidate,
    }
}

fn joint_success<'a>(
    known: &'a [ScoredTrial],
    incomplete_blocks: impl Iterator<Item = &'a str>,
) -> JointSuccess {
    let usable = known.iter().filter(|trial| trial.is_usable());
    let usable: BTreeSet<_> = usable.map(ScoredTrial::slot).collect();
    let mut blocks: BTreeMap<&str, bool> = BTreeMap::new();
    for trial in known {
        let is_replaced = !trial.is_usable() && usable.contains(&trial.slot());
        let passed = blocks.entry(&trial.block_id).or_insert(true);
        *passed &= is_replaced || trial.outcome() == Outcome::Correct;
    }
    for block in incomplete_blocks {
        blocks.insert(block, false);
    }
    let passed = blocks.iter().filter(|(_, passed)| **passed);
    let passed: Vec<String> = passed.map(|(block, _)| block.to_string()).collect();
    JointSuccess {
        scheduled_blocks: blocks.len(),
        passed_blocks: passed.len(),
        rate: share(passed.len(), blocks.len()).unwrap_or(0.0),
        blocks: passed,
    }
}

fn outsider_score(outsiders: &[ScoredTrial], withdrawn: usize) -> OutsiderScore {
    let count = |state| outsiders.iter().filter(|t| t.state == state).count();
    let (insufficient, unsupported, degraded) = (
        count(AssessmentState::Insufficient),
        count(AssessmentState::Unsupported),
        count(AssessmentState::Degraded),
    );
    let assigned = outsiders.len();
    let eligible = assigned - insufficient - unsupported - degraded;
    let named = outsiders.iter().filter(|t| t.is_named()).count();
    let by_agent = outsiders_by_agent(outsiders);
    OutsiderScore {
        assigned,
        withdrawn,
        agents: by_agent.iter().filter(|a| a.agent.is_some()).count(),
        eligible,
        named_wrongly: named,
        abstain: count(AssessmentState::Abstain),
        insufficient,
        unsupported,
        degraded,
        naming_rate_assigned: share(named, assigned),
        naming_rate_eligible: share(named, eligible),
        by_agent,
    }
}

fn outsiders_by_agent(outsiders: &[ScoredTrial]) -> Vec<OutsiderAgent> {
    count_by_agent(
        outsiders
            .iter()
            .map(|t| (t.true_label.as_deref(), t.is_named())),
    )
}

fn paired_sensitivity(known: &[ScoredTrial]) -> PairedSensitivity {
    let mut blocks: BTreeMap<&str, Vec<&ScoredTrial>> = BTreeMap::new();
    for trial in known.iter().filter(|t| t.true_label.is_some()) {
        blocks.entry(&trial.block_id).or_default().push(trial);
    }
    let mut found = PairedSensitivity::default();
    for trials in blocks.values() {
        for (i, a) in trials.iter().enumerate() {
            for b in &trials[i + 1..] {
                if (&a.condition, &a.factors) != (&b.condition, &b.factors) {
                    continue;
                }
                let changed = (a.state, &a.pred_label) != (b.state, &b.pred_label);
                let renamed = a.is_named() && b.is_named() && a.pred_label != b.pred_label;
                match (a.true_label == b.true_label, a.runner == b.runner) {
                    (true, false) => {
                        found.runner_pairs += 1;
                        found.change_runner_all_state += usize::from(changed);
                        found.change_runner_both_issued += usize::from(renamed);
                    }
                    (false, true) => {
                        found.agent_pairs += 1;
                        found.change_agent_all_state += usize::from(changed);
                        found.change_agent_both_issued += usize::from(renamed);
                    }
                    // Repeats, or trials that differ in more than one way.
                    (true, true) | (false, false) => {}
                }
            }
        }
    }
    found
}

/// `None` with fewer than two groups, because one group cannot show how much groups differ.
fn interval(groups: &[(usize, usize)]) -> Option<GroupedInterval> {
    (groups.len() > 1)
        .then(|| grouped_interval(groups, ALPHA).ok())
        .flatten()
}

fn uncertainty(known: &[ScoredTrial], outsiders: &[ScoredTrial]) -> Uncertainty {
    let mut groups: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
    for trial in known {
        let (labelled, correct, wrong) = groups.entry(trial.group()).or_default();
        match trial.outcome() {
            Outcome::Correct => *correct += 1,
            Outcome::Wrong => *wrong += 1,
            Outcome::Silent => {}
            Outcome::Unlabelled => continue,
        }
        *labelled += 1;
    }
    let judged = groups.values().filter(|(labelled, _, _)| *labelled > 0);
    let accuracy: Vec<_> = judged
        .map(|(labelled, correct, _)| (*correct, *labelled))
        .collect();
    // A group without a single answer says nothing about how often answers are wrong.
    let answers = groups
        .values()
        .map(|(_, correct, wrong)| (*wrong, correct + wrong));
    let errors: Vec<_> = answers.filter(|(_, answers)| *answers > 0).collect();
    let naming: Vec<_> = outsiders_by_agent(outsiders)
        .into_iter()
        .filter(|a| a.agent.is_some())
        .map(|a| (a.named, a.trials))
        .collect();

    let blocks = |trials: &mut dyn Iterator<Item = &ScoredTrial>| {
        trials
            .map(|t| t.block_id.as_str())
            .collect::<BTreeSet<_>>()
            .len()
    };
    let is_answer = |t: &&ScoredTrial| matches!(t.outcome(), Outcome::Correct | Outcome::Wrong);
    let no_errors = errors.iter().all(|(wrong, _)| *wrong == 0);
    Uncertainty {
        blocks: blocks(&mut known.iter()),
        blocks_with_answers: blocks(&mut known.iter().filter(is_answer)),
        independent_groups: groups.len(),
        groups_with_answers: errors.len(),
        accuracy: interval(&accuracy),
        selective_error: interval(&errors),
        outsider_naming: interval(&naming),
        zero_error_95_upper_limit: no_errors
            .then(|| zero_error_upper_bound(errors.len(), ALPHA).ok())
            .flatten(),
    }
}

fn calibration(known: &[ScoredTrial]) -> Option<ScoreCalibration> {
    let scored = known.iter().filter(|t| {
        t.true_label.is_some()
            && matches!(t.state, AssessmentState::Issued | AssessmentState::Abstain)
    });
    // Rows from outside may lack the best guess, but a given name was always the best one.
    let (scored, invalid): (Vec<_>, Vec<_>) = scored
        .filter_map(|t| {
            let guess = t.best_guess.as_ref().or(t.pred_label.as_ref())?;
            Some((
                t.raw_score?,
                Some(guess) == t.true_label.as_ref(),
                t.is_named(),
            ))
        })
        .partition(|(score, _, _)| (0.0..=1.0).contains(score));
    let named = scored.iter().filter(|(_, _, named)| *named);
    Some(ScoreCalibration {
        all_scored: reliability(scored.iter().map(|(p, right, _)| (*p, *right)))?,
        named_only: reliability(named.map(|(p, right, _)| (*p, *right))),
        invalid_scores: invalid.len(),
    })
}

fn reliability(scores: impl Iterator<Item = (f64, bool)>) -> Option<Reliability> {
    let (probabilities, outcomes): (Vec<f64>, Vec<bool>) = scores.unzip();
    let found = brier_calibration(&probabilities, &outcomes, CALIBRATION_BINS).ok()?;
    let bins = found.bins.into_iter().map(|bin| ReliabilityBin {
        lower_edge: bin.lower_edge,
        upper_edge: bin.upper_edge,
        trials: bin.support,
        mean_predicted: bin.mean_predicted,
        observed_frequency: bin.observed_frequency,
    });
    Some(Reliability {
        trials: found.n,
        brier_loss: found.brier_loss,
        expected_calibration_error: found.expected_calibration_error,
        bins: bins.collect(),
    })
}
