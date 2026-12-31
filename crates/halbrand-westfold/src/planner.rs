//! Which runs of a crossed design are missing, and which of them to collect first.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::{is_name, problem_with_names};
use serde::{Deserialize, Serialize};

use crate::error::{WestfoldError, WestfoldResult};
use crate::links::link_agents;

/// Pairs of runs are only looked at in tasks that lack at most this many.
const MOST_PAIRED: usize = 12;
/// A list of more missing runs would fill the memory and help nobody.
const MOST_MISSING: usize = 500_000;
/// Within these, costs and comparisons per cost are numbers that can be written down.
const COSTS: std::ops::RangeInclusive<f64> = 1e-9..=1e15;
/// Nobody collects more runs than this before planning again.
const MOST_RECOMMENDED: usize = 100;

/// An observed known-candidate experimental slot in a matched task block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedSlot {
    /// The task.
    pub block_id: String,
    /// The agent.
    pub candidate: String,
    /// The harness.
    pub runner: String,
    /// The condition, which is `default` if you leave it out.
    #[serde(default = "default_condition")]
    pub condition: String,
    /// False for a planned trial that produced no usable run: its block is still counted.
    #[serde(default = "default_completed")]
    pub completed: bool,
}

fn default_completed() -> bool {
    true
}

fn default_condition() -> String {
    "default".to_string()
}

/// A missing required `(block_id, candidate, runner, condition)` cell.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MissingSlot {
    /// The task.
    pub block_id: String,
    /// The agent.
    pub candidate: String,
    /// The harness.
    pub runner: String,
    /// The condition.
    pub condition: String,
}

/// One run or two runs to collect, and how many comparisons they complete.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepairRecommendation {
    /// The runs.
    pub slots: Vec<MissingSlot>,
    /// How many comparisons of two agents they complete.
    pub newly_completed_agent_contrasts: usize,
    /// How many comparisons of two harnesses they complete.
    pub newly_completed_runner_contrasts: usize,
    /// Both together.
    pub total_new_contrasts: usize,
    /// What the runs cost. A plan counts 1 for each run.
    pub estimated_cost: f64,
    /// Comparisons for each unit of cost.
    pub contrasts_per_unit_cost: f64,
    /// Whether they are the first runs of an agent in a harness, or complete a comparison that no
    /// single run could.
    pub completes_missing_factor_overlap: bool,
}

/// Overall coverage status of a study's crossed design.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageStatus {
    /// Nothing is missing.
    Crossed,
    /// Runs are missing.
    Collect,
    /// Some agents share no harness with the others.
    ConfoundedNoOverlap,
}

/// What was collected of a crossed design, and what to collect next.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionPlan {
    /// How far the runs are.
    pub status: CoverageStatus,
    /// How many tasks there are.
    pub blocks: usize,
    /// Tasks with a usable run of every agent, in every harness and under every condition.
    pub complete_blocks: usize,
    /// How many runs are missing.
    pub missing_count: usize,
    /// Whether the agents can be compared across harnesses, because they share some.
    pub has_cross_runner_overlap: bool,
    /// The runs that are missing.
    pub missing_slots: Vec<MissingSlot>,
    /// The missing runs of the first task that lacks any.
    pub next_block_missing: Vec<MissingSlot>,
    /// The best ones first, and no more than 100.
    pub recommendations: Vec<RepairRecommendation>,
    /// Why the agents cannot be compared, if that is so.
    pub warning: Option<String>,
}

/// What every agent should do: run each task under every runner and condition.
#[derive(Clone, Copy)]
pub(crate) struct Design<'a> {
    pub agents: &'a [String],
    pub runners: &'a [String],
    pub conditions: &'a [String],
}

/// A run, as (task, agent, runner, condition).
pub(crate) type Cell<'a> = (&'a str, &'a str, &'a str, &'a str);

/// Compares the completed runs of each block with every combination of candidate, runner and
/// condition, and ranks the missing runs by how many comparisons they complete for their cost.
///
/// Repeated runs of one combination count once. `unit_cost` is what one run costs, in any unit.
pub fn analyze_coverage(
    observed: &[ObservedSlot],
    candidates: &[String],
    runners: &[String],
    conditions: &[String],
    unit_cost: f64,
) -> WestfoldResult<CollectionPlan> {
    let invalid = |detail: String| Err(WestfoldError::InvalidDesign { detail });
    if observed.is_empty() {
        return invalid("no run is given; name at least one task, even if its runs failed".into());
    }
    if !COSTS.contains(&unit_cost) {
        return invalid(format!(
            "unit_cost must be a number from {:e} to {:e} (got {unit_cost:?})",
            COSTS.start(),
            COSTS.end()
        ));
    }
    if !observed.iter().all(|slot| is_name(&slot.block_id)) {
        let needed = "a block_id must be one line of at most 256 characters, some of them visible";
        return invalid(needed.into());
    }
    for (list, names) in [
        ("candidates", candidates),
        ("runners", runners),
        ("conditions", conditions),
    ] {
        if let Some(problem) = problem_with_names(list, names) {
            return invalid(problem);
        }
    }
    let design = Design {
        agents: candidates,
        runners,
        conditions,
    };
    design.check()?;
    let unknown = observed.iter().find(|slot| {
        !candidates.contains(&slot.candidate)
            || !runners.contains(&slot.runner)
            || !conditions.contains(&slot.condition)
    });
    if let Some(slot) = unknown {
        return invalid(format!(
            "the run of {} by {} in {} under {} is not part of it; list its agent, runner and \
             condition",
            slot.block_id, slot.candidate, slot.runner, slot.condition
        ));
    }
    let tasks = observed.iter().map(|slot| &*slot.block_id).collect();
    let completed = observed.iter().filter(|slot| slot.completed);
    let done: BTreeSet<Cell> = completed
        .map(|s| (&*s.block_id, &*s.candidate, &*s.runner, &*s.condition))
        .collect();
    let missing = design.missing(&tasks, &done)?;
    Ok(design.what_to_collect(tasks.len(), &done, missing, unit_cost))
}

impl Design<'_> {
    pub fn check(&self) -> WestfoldResult<()> {
        if self.agents.len() < 2 || self.runners.is_empty() || self.conditions.is_empty() {
            return Err(WestfoldError::InvalidDesign {
                detail: "it needs at least two candidates, one runner and one condition".into(),
            });
        }
        Ok(())
    }

    /// The runs of `tasks` that are not `done`, in the order of the tasks.
    pub fn missing(
        &self,
        tasks: &BTreeSet<&str>,
        done: &BTreeSet<Cell>,
    ) -> WestfoldResult<Vec<MissingSlot>> {
        let factors = [self.agents, self.runners, self.conditions].map(<[String]>::len);
        let expected = factors.into_iter().fold(tasks.len(), usize::saturating_mul);
        if expected.saturating_sub(done.len()) > MOST_MISSING {
            return Err(WestfoldError::TooManyMissing {
                missing: expected.saturating_sub(done.len()),
                tasks: tasks.len(),
                runners: self.runners.len(),
                conditions: self.conditions.len(),
            });
        }
        let mut missing = Vec::new();
        for task in tasks {
            for agent in self.agents {
                for runner in self.runners {
                    for condition in self.conditions {
                        if !done.contains(&(task, agent, runner, condition)) {
                            missing.push(MissingSlot {
                                block_id: (*task).to_owned(),
                                candidate: agent.clone(),
                                runner: runner.clone(),
                                condition: condition.clone(),
                            });
                        }
                    }
                }
            }
        }
        Ok(missing)
    }

    /// Ranks the `missing` runs of some tasks, which are in the order of the tasks.
    pub fn what_to_collect(
        &self,
        tasks: usize,
        done: &BTreeSet<Cell>,
        missing: Vec<MissingSlot>,
        unit_cost: f64,
    ) -> CollectionPlan {
        let mut runs_in: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, _, runner, _) in done {
            *runs_in.entry(runner).or_default() += 1;
        }
        let met: BTreeSet<(&str, &str)> = done.iter().map(|(_, a, r, _)| (*a, *r)).collect();
        let recommend = |slots: &[&MissingSlot], agents: usize, runners: usize| {
            let estimated_cost = unit_cost * slots.len() as f64;
            RepairRecommendation {
                slots: slots.iter().map(|slot| (*slot).clone()).collect(),
                newly_completed_agent_contrasts: agents,
                newly_completed_runner_contrasts: runners,
                total_new_contrasts: agents + runners,
                estimated_cost,
                contrasts_per_unit_cost: (agents + runners) as f64 / estimated_cost,
                completes_missing_factor_overlap: slots.len() > 1
                    || slots
                        .iter()
                        .any(|s| !met.contains(&(&*s.candidate, &*s.runner))),
            }
        };

        let mut recommendations = Vec::new();
        let mut incomplete = 0;
        for lacks in missing.chunk_by(|a, b| a.block_id == b.block_id) {
            incomplete += 1;
            let mut any = false;
            let task = &*lacks[0].block_id;
            let of_task = done.range((task, "", "", "")..);
            let of_task: Vec<&Cell> = of_task.take_while(|run| run.0 == task).collect();
            for slot in lacks {
                let (agents, runners) = comparisons_with(slot, &of_task);
                any |= agents + runners > 0;
                recommendations.push(recommend(&[slot], agents, runners));
            }
            // Two runs may complete a comparison where no single run does.
            if any || lacks.len() > MOST_PAIRED {
                continue;
            }
            for (i, a) in lacks.iter().enumerate() {
                for b in &lacks[i + 1..] {
                    let agents = (&a.runner, &a.condition) == (&b.runner, &b.condition);
                    let runners = (&a.candidate, &a.condition) == (&b.candidate, &b.condition);
                    if agents || runners {
                        recommendations.push(recommend(&[a, b], agents.into(), runners.into()));
                    }
                }
            }
        }
        // First the runs that let an agent meet the others in a new runner, then those that
        // complete the most comparisons for their cost, then those in the rarest runner.
        let rarest = |r: &RepairRecommendation| {
            let runs = r.slots.iter().map(|s| runs_in.get(&*s.runner));
            runs.map(|n| n.copied().unwrap_or(0)).min()
        };
        recommendations.sort_by(|a, b| {
            b.completes_missing_factor_overlap
                .cmp(&a.completes_missing_factor_overlap)
                .then_with(|| {
                    b.contrasts_per_unit_cost
                        .total_cmp(&a.contrasts_per_unit_cost)
                })
                .then_with(|| rarest(a).cmp(&rarest(b)))
                .then_with(|| a.slots.cmp(&b.slots))
        });
        recommendations.truncate(MOST_RECOMMENDED);

        let gap = link_agents(self.agents, met).gap();
        let status = match (&gap, missing.is_empty()) {
            (Some(_), _) => CoverageStatus::ConfoundedNoOverlap,
            (None, true) if tasks > 0 => CoverageStatus::Crossed,
            (None, _) => CoverageStatus::Collect,
        };
        let first_task = missing.chunk_by(|a, b| a.block_id == b.block_id).next();
        CollectionPlan {
            status,
            blocks: tasks,
            complete_blocks: tasks - incomplete,
            missing_count: missing.len(),
            has_cross_runner_overlap: gap.is_none(),
            next_block_missing: first_task.unwrap_or_default().to_vec(),
            missing_slots: missing,
            recommendations,
            warning: gap.map(|gap| {
                format!("{gap}, so a difference between them could come from the runner")
            }),
        }
    }
}

/// How many of the runs of its task a missing run could be compared with: runs of other agents
/// under the same runner, and runs of the same agent under other runners.
fn comparisons_with(missing: &MissingSlot, of_task: &[&Cell]) -> (usize, usize) {
    let alike = of_task.iter().filter(|run| run.3 == missing.condition);
    let agents = alike.clone().filter(|run| run.2 == missing.runner);
    let runners = alike.clone().filter(|run| run.1 == missing.candidate);
    (agents.count(), runners.count())
}
