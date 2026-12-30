use std::fmt;

use serde::{Deserialize, Serialize};

/// What one step of an agent does, in terms that all harnesses share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Read,
    Search,
    Edit,
    Run,
    Test,
    Other,
}

impl Action {
    pub const ALL: [Self; 6] = [
        Self::Read,
        Self::Search,
        Self::Edit,
        Self::Run,
        Self::Test,
        Self::Other,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Search => "search",
            Self::Edit => "edit",
            Self::Run => "run",
            Self::Test => "test",
            Self::Other => "other",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What an agent did, as (step number, name) pairs counted from 1.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actions {
    /// Every step, under the harness's own name for the tool.
    pub tools: Vec<(u32, String)>,
    /// Every step that touches the code or the machine. Planning is left out, so numbers can skip.
    pub shared: Vec<(u32, Action)>,
    /// Everything the agent asked for in the harness's format, including what the harness refused.
    /// If it is zero, the trace is probably in another format.
    pub requests: usize,
    /// The version of the harness, if the trace says so.
    #[serde(default)]
    pub harness_version: Option<String>,
}

impl Actions {
    pub(crate) fn add(&mut self, tool: &str, action: Option<Action>) {
        let step = self.tools.last().map_or(1, |(last, _)| last + 1);
        self.tools.push((step, tool.to_owned()));
        self.shared.extend(action.map(|action| (step, action)));
    }
}
