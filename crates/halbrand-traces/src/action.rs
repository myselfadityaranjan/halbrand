use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

/// What one step of an agent does, in terms that all harnesses share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// It looks at a file.
    Read,
    /// It looks for files or for text in them.
    Search,
    /// It changes a file.
    Edit,
    /// It runs a program.
    Run,
    /// It runs tests.
    Test,
    /// Anything else, or something that nobody could tell.
    Other,
}

impl Action {
    /// Every action.
    pub const ALL: [Self; 6] = [
        Self::Read,
        Self::Search,
        Self::Edit,
        Self::Run,
        Self::Test,
        Self::Other,
    ];

    /// The name, as studies and tool maps write it.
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

    pub(crate) fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.as_str() == word)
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
    /// When a step began, in milliseconds since 1970, for the steps whose time the trace records.
    #[serde(default)]
    pub times_ms: Vec<(u32, i64)>,
    /// How each tool was used, by the name that a tool map gives it.
    #[serde(default)]
    pub calls: BTreeMap<String, Calls>,
    /// How far the shell commands could be understood.
    #[serde(default)]
    pub shell: ShellUse,
    /// The names of the sections that a tool map can have for this run.
    #[serde(skip)]
    pub sections: Vec<String>,
}

/// The calls of one tool.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calls {
    /// How many calls there are.
    pub count: usize,
    /// Where the meaning of the tool comes from.
    pub known: Known,
    /// Calls without the argument that says what the tool should do, such as a command.
    pub incomplete: usize,
    /// Calls that typed text into a program that already ran, which is no command.
    #[serde(default)]
    pub typed: usize,
    /// The names of the arguments of calls that could not be understood.
    pub arguments: BTreeSet<String>,
}

/// Where the meaning of a tool comes from. A rule has the form that a tool map writes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Known {
    /// Nothing says what the tool does.
    #[default]
    Nowhere,
    /// Halbrand knows the tool.
    BuiltIn(String),
    /// The user's own tool map has a rule for it.
    FromUser(String),
    /// The trace says for each call what it does.
    FromTrace,
}

impl Known {
    /// What holds for two calls together. The one that is known least counts, so that a call that
    /// nobody explained cannot hide behind one that was.
    pub(crate) fn and(self, other: Self) -> Self {
        let rank = |known: &Self| match known {
            Self::Nowhere => 0,
            Self::FromUser(_) => 1,
            Self::BuiltIn(_) => 2,
            Self::FromTrace => 3,
        };
        if rank(&other) < rank(&self) {
            other
        } else {
            self
        }
    }
}

/// How far the shell commands of a run could be understood.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellUse {
    /// How many shell commands there are.
    pub commands: usize,
    /// Commands that start at least one program that Halbrand does not know.
    pub unclear: usize,
    /// In how many commands each of those programs was started.
    pub programs: BTreeMap<String, usize>,
}
