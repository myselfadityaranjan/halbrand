use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::splits::{WestfoldError, WestfoldResult};

/// An observed known-candidate experimental slot in a matched task block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedSlot {
    pub block_id: String,
    pub candidate: String,
    pub runner: String,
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
    pub block_id: String,
    pub candidate: String,
    pub runner: String,
    pub condition: String,
}

/// Ranked collection repair bundle (single trial or 2-trial contrast repair, Blueprint p. 18).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepairRecommendation {
    pub slots: Vec<MissingSlot>,
    pub newly_completed_agent_contrasts: usize,
    pub newly_completed_runner_contrasts: usize,
    pub total_new_contrasts: usize,
    pub estimated_cost: f64,
    pub contrasts_per_unit_cost: f64,
    pub completes_missing_factor_overlap: bool,
}

/// Overall coverage status of a study's crossed design.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageStatus {
    Crossed,
    Collect,
    ConfoundedNoOverlap,
}

/// Complete coverage audit and ranked collection plan (Blueprint pp. 8, 18, 40).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionPlan {
    pub status: CoverageStatus,
    pub blocks: usize,
    pub complete_blocks: usize,
    pub missing_count: usize,
    pub has_cross_runner_overlap: bool,
    pub missing_slots: Vec<MissingSlot>,
    pub next_block_missing: Vec<MissingSlot>,
    pub recommendations: Vec<RepairRecommendation>,
    pub warning: Option<String>,
}

fn count_contrasts(
    block_slots: &BTreeSet<(String, String, String)>,
    candidates: &[String],
    runners: &[String],
    conditions: &[String],
) -> (usize, usize) {
    let mut agent_contrasts = 0usize;
    let mut runner_contrasts = 0usize;

    for cond in conditions {
        // Agent contrasts: hold runner & condition fixed, vary candidate pairs
        for r in runners {
            let present = candidates
                .iter()
                .filter(|c| block_slots.contains(&((*c).clone(), r.clone(), cond.clone())))
                .count();
            if present >= 2 {
                agent_contrasts += present * (present - 1) / 2;
            }
        }
        // Runner contrasts: hold candidate & condition fixed, vary runner pairs
        for c in candidates {
            let present = runners
                .iter()
                .filter(|r| block_slots.contains(&(c.clone(), (*r).clone(), cond.clone())))
                .count();
            if present >= 2 {
                runner_contrasts += present * (present - 1) / 2;
            }
        }
    }
    (agent_contrasts, runner_contrasts)
}

/// Whether every pair of candidates can be compared, directly or through a chain of candidates
/// that ran on a common runner. Otherwise runner and candidate effects cannot be separated.
fn linked_by_shared_runners(candidate_runners: &BTreeMap<String, BTreeSet<String>>) -> bool {
    let mut remaining: Vec<&BTreeSet<String>> = candidate_runners.values().collect();
    let Some(first) = remaining.pop() else {
        return true;
    };
    let mut reached = first.clone();
    while let Some(i) = remaining.iter().position(|rs| !rs.is_disjoint(&reached)) {
        reached.extend(remaining.swap_remove(i).iter().cloned());
    }
    remaining.is_empty()
}

/// Analyzes crossed-factor coverage across `candidates × runners × conditions` per block,
/// detects confounded no-overlap designs (e.g., diagonal A/X & B/Y), and ranks single-run
/// and two-run repair bundles by newly completed contrasts per unit cost (Blueprint p. 18).
pub fn analyze_coverage(
    observed: &[ObservedSlot],
    candidates: &[String],
    runners: &[String],
    conditions: &[String],
    unit_cost: f64,
) -> WestfoldResult<CollectionPlan> {
    if observed.is_empty() {
        return Err(WestfoldError::InvalidConfig {
            detail: "observed slot list cannot be empty".to_string(),
        });
    }
    if candidates.len() < 2 || runners.is_empty() || conditions.is_empty() {
        return Err(WestfoldError::InvalidConfig {
            detail: "require >=2 candidates, >=1 runner, and >=1 condition".to_string(),
        });
    }
    let cost = if unit_cost > 0.0 { unit_cost } else { 1.0 };

    let cand_set: BTreeSet<&str> = candidates.iter().map(String::as_str).collect();
    let runner_set: BTreeSet<&str> = runners.iter().map(String::as_str).collect();
    let cond_set: BTreeSet<&str> = conditions.iter().map(String::as_str).collect();

    let mut by_block: BTreeMap<String, BTreeSet<(String, String, String)>> = BTreeMap::new();
    let mut runner_counts: BTreeMap<String, usize> =
        runners.iter().map(|r| (r.clone(), 0)).collect();
    let mut candidate_runners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for slot in observed {
        if !cand_set.contains(slot.candidate.as_str())
            || !runner_set.contains(slot.runner.as_str())
            || !cond_set.contains(slot.condition.as_str())
        {
            return Err(WestfoldError::InvalidConfig {
                detail: format!(
                    "undeclared factor level in slot ({}, {}, {}, {})",
                    slot.block_id, slot.candidate, slot.runner, slot.condition
                ),
            });
        }
        let key = (
            slot.candidate.clone(),
            slot.runner.clone(),
            slot.condition.clone(),
        );
        let entry = by_block.entry(slot.block_id.clone()).or_default();
        if !slot.completed {
            continue;
        }
        if !entry.insert(key) {
            return Err(WestfoldError::DuplicateSlot {
                block_id: slot.block_id.clone(),
                candidate: slot.candidate.clone(),
                runner: slot.runner.clone(),
                condition: slot.condition.clone(),
            });
        }
        *runner_counts.entry(slot.runner.clone()).or_insert(0) += 1;
        candidate_runners
            .entry(slot.candidate.clone())
            .or_default()
            .insert(slot.runner.clone());
    }

    let has_cross_runner_overlap = linked_by_shared_runners(&candidate_runners);

    let mut missing_slots = Vec::new();
    let mut complete_blocks = 0usize;
    let mut recommendations = Vec::new();

    for (block_id, present) in &by_block {
        let mut block_missing = Vec::new();
        for c in candidates {
            for r in runners {
                for cond in conditions {
                    let key = (c.clone(), r.clone(), cond.clone());
                    if !present.contains(&key) {
                        block_missing.push(MissingSlot {
                            block_id: block_id.clone(),
                            candidate: c.clone(),
                            runner: r.clone(),
                            condition: cond.clone(),
                        });
                    }
                }
            }
        }
        if block_missing.is_empty() {
            complete_blocks += 1;
            continue;
        }

        let (base_ac, base_rc) = count_contrasts(present, candidates, runners, conditions);

        // Evaluate 1-run additions
        for ms in &block_missing {
            let mut next = present.clone();
            next.insert((
                ms.candidate.clone(),
                ms.runner.clone(),
                ms.condition.clone(),
            ));
            let (new_ac, new_rc) = count_contrasts(&next, candidates, runners, conditions);
            let dac = new_ac - base_ac;
            let drc = new_rc - base_rc;
            let total = dac + drc;
            let fixes_overlap = !candidate_runners
                .get(&ms.candidate)
                .is_some_and(|rs| rs.contains(&ms.runner));

            recommendations.push(RepairRecommendation {
                slots: vec![ms.clone()],
                newly_completed_agent_contrasts: dac,
                newly_completed_runner_contrasts: drc,
                total_new_contrasts: total,
                estimated_cost: cost,
                contrasts_per_unit_cost: total as f64 / cost,
                completes_missing_factor_overlap: fixes_overlap,
            });
        }

        // Evaluate 2-run repair bundles when no single run adds a contrast (Blueprint p. 18)
        let max_single = recommendations
            .iter()
            .filter(|r| r.slots.len() == 1 && r.slots[0].block_id == *block_id)
            .map(|r| r.total_new_contrasts)
            .max()
            .unwrap_or(0);
        if max_single == 0 && block_missing.len() >= 2 && block_missing.len() <= 12 {
            for i in 0..block_missing.len() {
                for j in (i + 1)..block_missing.len() {
                    let mut next = present.clone();
                    next.insert((
                        block_missing[i].candidate.clone(),
                        block_missing[i].runner.clone(),
                        block_missing[i].condition.clone(),
                    ));
                    next.insert((
                        block_missing[j].candidate.clone(),
                        block_missing[j].runner.clone(),
                        block_missing[j].condition.clone(),
                    ));
                    let (new_ac, new_rc) = count_contrasts(&next, candidates, runners, conditions);
                    let dac = new_ac - base_ac;
                    let drc = new_rc - base_rc;
                    let total = dac + drc;
                    if total > 0 {
                        let bundle_cost = 2.0 * cost;
                        recommendations.push(RepairRecommendation {
                            slots: vec![block_missing[i].clone(), block_missing[j].clone()],
                            newly_completed_agent_contrasts: dac,
                            newly_completed_runner_contrasts: drc,
                            total_new_contrasts: total,
                            estimated_cost: bundle_cost,
                            contrasts_per_unit_cost: total as f64 / bundle_cost,
                            completes_missing_factor_overlap: true,
                        });
                    }
                }
            }
        }

        missing_slots.extend(block_missing);
    }

    // Priority rule (Blueprint p. 18):
    // 1. Required missing factor overlap
    // 2. Contrasts completed per unit cost (descending)
    // 3. Least-represented runner environment (ascending count)
    // 4. Stable block ID & slot order
    recommendations.sort_by(|a, b| {
        b.completes_missing_factor_overlap
            .cmp(&a.completes_missing_factor_overlap)
            .then_with(|| {
                b.contrasts_per_unit_cost
                    .total_cmp(&a.contrasts_per_unit_cost)
            })
            .then_with(|| {
                let min_a = a
                    .slots
                    .iter()
                    .map(|s| *runner_counts.get(&s.runner).unwrap_or(&0))
                    .min()
                    .unwrap_or(0);
                let min_b = b
                    .slots
                    .iter()
                    .map(|s| *runner_counts.get(&s.runner).unwrap_or(&0))
                    .min()
                    .unwrap_or(0);
                min_a.cmp(&min_b)
            })
            .then_with(|| a.slots.cmp(&b.slots))
    });

    let next_block_missing = if let Some(first_missing) = missing_slots.first() {
        let first_block = &first_missing.block_id;
        missing_slots
            .iter()
            .filter(|m| &m.block_id == first_block)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };

    let (status, warning) = if missing_slots.is_empty() {
        (CoverageStatus::Crossed, None)
    } else if !has_cross_runner_overlap {
        (
            CoverageStatus::ConfoundedNoOverlap,
            Some(
                "Some candidates share no runner with the others, so agent and runner effects cannot be separated; unqualified model attribution is forbidden until missing crossed slots are collected."
                    .to_string(),
            ),
        )
    } else {
        (CoverageStatus::Collect, None)
    };

    Ok(CollectionPlan {
        status,
        blocks: by_block.len(),
        complete_blocks,
        missing_count: missing_slots.len(),
        has_cross_runner_overlap,
        missing_slots,
        next_block_missing,
        recommendations,
        warning,
    })
}
