//! Keeps the agents behind the test outsiders unseen until the test.

use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::sha256_hex;

use crate::splits::{SplitRole, TrialSplitRow};

/// The roles that the runs of each outsider agent may have.
pub type AgentRoles = BTreeMap<String, BTreeSet<SplitRole>>;

/// With fewer outsider agents, some have to serve twice or the test has none.
pub const ENOUGH_AGENTS: usize = 3;
/// Why an outsider trial is left out: nothing says which agent it was.
pub const AGENT_UNKNOWN: &str = "outsider_agent_unknown";
/// Why an outsider trial is left out: its agent and its task belong to different parts.
pub const AGENT_RESERVED: &str = "outsider_agent_reserved_for_another_split";

const TURNS: [SplitRole; 3] = [
    SplitRole::OutsiderTest,
    SplitRole::OutsiderDev,
    SplitRole::OutsiderCalibration,
];

/// Gives a role to every agent in `agents` that has none, without changing any other.
pub fn give_roles(roles: &mut AgentRoles, agents: &BTreeSet<&str>, seed: u64) {
    let mut new: Vec<&str> = agents
        .iter()
        .copied()
        .filter(|agent| !roles.contains_key(*agent))
        .collect();
    new.sort_by_cached_key(|agent| sha256_hex(format!("{seed}:{agent}").as_bytes()));
    if roles.is_empty() && new.len() < ENOUGH_AGENTS {
        // Development and calibration both come before the test, so they may share an agent.
        // With a single agent there is no unfamiliar one left to test.
        let before_test = BTreeSet::from([SplitRole::OutsiderDev, SplitRole::OutsiderCalibration]);
        if new.len() == 2 {
            roles.insert(new.remove(0).to_owned(), [SplitRole::OutsiderTest].into());
        }
        roles.extend(new.into_iter().map(|a| (a.to_owned(), before_test.clone())));
        return;
    }
    for agent in new {
        // An agent that serves twice counts as half an agent in each role.
        let agents_in = |role: &SplitRole| -> usize {
            let of_role = roles.values().filter(|r| r.contains(role));
            of_role.map(|r| TURNS.len() - r.len()).sum()
        };
        let fewest = TURNS.into_iter().min_by_key(agents_in);
        roles.insert(agent.to_owned(), fewest.into_iter().collect());
    }
}

/// The roles that agents had in splits from a version that did not store them.
///
/// They follow from the agents and the seed. If the rows say otherwise, for example because all
/// runs of an agent were withdrawn since, an agent keeps only the roles that its runs show.
pub fn roles_in_use(
    rows: &[TrialSplitRow],
    agents: &BTreeMap<&str, &str>,
    seed: u64,
) -> AgentRoles {
    let of_outsiders = rows.iter().filter(|row| {
        row.role == row.role.for_outsiders()
            && row.excluded_reason.as_deref() != Some(AGENT_UNKNOWN)
    });
    let placed: Vec<(&TrialSplitRow, &str)> = of_outsiders
        .filter_map(|row| Some((row, *agents.get(row.trial_id.as_str())?)))
        .collect();

    let mut roles = AgentRoles::new();
    give_roles(&mut roles, &placed.iter().map(|p| p.1).collect(), seed);
    let used = |row: &TrialSplitRow| row.excluded_reason.is_none();
    if placed
        .iter()
        .all(|(row, agent)| roles[*agent].contains(&row.role) == used(row))
    {
        return roles;
    }
    let mut seen = AgentRoles::new();
    for (row, agent) in placed {
        let of_agent = seen.entry(agent.to_owned()).or_default();
        of_agent.extend(used(row).then_some(row.role));
    }
    seen
}

/// Why an outsider trial in `role` cannot be used, if that is so.
pub fn why_excluded(
    agent: Option<&str>,
    role: SplitRole,
    roles: &AgentRoles,
) -> Option<&'static str> {
    match agent.map(|agent| roles.get(agent)) {
        None => Some(AGENT_UNKNOWN),
        Some(Some(allowed)) if allowed.contains(&role) => None,
        Some(_) => Some(AGENT_RESERVED),
    }
}
