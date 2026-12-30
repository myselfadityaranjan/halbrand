//! Looks at some of the recorded runs only.

use std::collections::BTreeSet;

use halbrand_anor::text::list_some;

use crate::error::{Error, Result};

/// How many names an error lists.
const MOST_NAMES: usize = 10;

/// Which runs to look at. An empty list stands for all agents or all harnesses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// The agents to look at.
    pub agents: Vec<String>,
    /// The harnesses to look at.
    pub harnesses: Vec<String>,
}

impl Selection {
    /// Whether it leaves nothing out.
    pub fn is_everything(&self) -> bool {
        self.agents.is_empty() && self.harnesses.is_empty()
    }

    pub(crate) fn has_agent(&self, agent: &str) -> bool {
        self.agents.is_empty() || self.agents.iter().any(|a| a == agent)
    }

    pub(crate) fn has(&self, agent: &str, harness: &str) -> bool {
        let harnesses = &self.harnesses;
        self.has_agent(agent) && (harnesses.is_empty() || harnesses.iter().any(|h| h == harness))
    }

    /// Fails if a name is wrong, or if nothing is left. `runs` are the agent and the harness of
    /// every run.
    pub(crate) fn check<'a>(
        &self,
        runs: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<()> {
        let runs: BTreeSet<(&str, &str)> = runs.into_iter().collect();
        known("agent", &self.agents, runs.iter().map(|(agent, _)| *agent))?;
        known(
            "harness",
            &self.harnesses,
            runs.iter().map(|(_, harness)| *harness),
        )?;
        if !self.is_everything() && !runs.iter().any(|(agent, harness)| self.has(agent, harness)) {
            return Err(Error::Setting(
                "these agents have no run in these harnesses; choose others".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Fails if one of the `chosen` names is not among those that are `there`.
pub(crate) fn known<'a, 'b>(
    what: &str,
    chosen: impl IntoIterator<Item = &'a String>,
    there: impl IntoIterator<Item = &'b str>,
) -> Result<()> {
    let there: BTreeSet<&str> = there.into_iter().collect();
    let mut chosen = chosen.into_iter();
    let Some(wrong) = chosen.find(|name| !there.contains(name.as_str())) else {
        return Ok(());
    };
    let there: Vec<&str> = there.into_iter().collect();
    Err(Error::Setting(format!(
        "no run has the {what} '{wrong}'; choose among {}",
        list_some(&there, MOST_NAMES)
    )))
}
