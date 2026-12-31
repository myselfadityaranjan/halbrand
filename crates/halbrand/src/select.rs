//! Looks at some of the recorded runs only.

use std::collections::BTreeSet;

use halbrand_anor::text::{list_some, printable};

use crate::error::{Error, Result};

/// How many names an error lists.
const MOST_NAMES: usize = 10;

/// Which runs to look at. An empty list stands for all agents or all harnesses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// The agents to look at.
    pub agents: Vec<String>,
    /// The harnesses to look at, and with them the agents that ran there.
    pub harnesses: Vec<String>,
}

impl Selection {
    /// Whether it leaves nothing out.
    pub(crate) fn is_everything(&self) -> bool {
        self.agents.is_empty() && self.harnesses.is_empty()
    }

    pub(crate) fn has_agent(&self, agent: &str) -> bool {
        self.agents.is_empty() || self.agents.iter().any(|a| a == agent)
    }

    pub(crate) fn has(&self, agent: &str, harness: &str) -> bool {
        let harnesses = &self.harnesses;
        self.has_agent(agent) && (harnesses.is_empty() || harnesses.iter().any(|h| h == harness))
    }

    /// Whether an agent is looked at. One that only ran in other harnesses is left out with them.
    /// `runs` are the agent and the harness of every run.
    pub(crate) fn keeps<'a>(
        &self,
        agent: &str,
        runs: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> bool {
        let mut own = runs.into_iter().filter(|(a, _)| *a == agent).peekable();
        self.has_agent(agent) && (own.peek().is_none() || own.any(|(a, h)| self.has(a, h)))
    }

    /// Fails if there are no runs, if a name is wrong, or if one of the named agents has no run in
    /// the chosen harnesses.
    pub(crate) fn check<'a>(
        &self,
        runs: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<()> {
        let runs: BTreeSet<(&str, &str)> = runs.into_iter().collect();
        if runs.is_empty() {
            return Err(Error::NothingToCheck);
        }
        known("agent", &self.agents, runs.iter().map(|(agent, _)| *agent))?;
        known(
            "harness",
            &self.harnesses,
            runs.iter().map(|(_, harness)| *harness),
        )?;
        let is_left_out = |agent: &&String| !self.keeps(agent, runs.iter().copied());
        let Some(agent) = self.agents.iter().find(is_left_out) else {
            return Ok(());
        };
        let elsewhere = runs.iter().filter(|(a, _)| a == agent);
        let elsewhere: Vec<&str> = elsewhere.map(|(_, harness)| *harness).collect();
        Err(Error::Setting(format!(
            "the agent '{}' has no run in the chosen harnesses, only in {}; choose others",
            printable(agent),
            list_some(&elsewhere, MOST_NAMES)
        )))
    }
}

/// Fails if one of the `chosen` names is not among those that are `there`.
fn known<'a>(
    what: &str,
    chosen: &[String],
    there: impl IntoIterator<Item = &'a str>,
) -> Result<()> {
    let there: BTreeSet<&str> = there.into_iter().collect();
    let Some(wrong) = chosen.iter().find(|name| !there.contains(name.as_str())) else {
        return Ok(());
    };
    let there: Vec<&str> = there.into_iter().collect();
    Err(Error::Setting(format!(
        "no run has the {what} '{}'; choose among {}",
        printable(wrong),
        list_some(&there, MOST_NAMES)
    )))
}
