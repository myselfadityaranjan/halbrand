//! The tools that a set of runs used, as a file that says what they do.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use halbrand_anor::text::{count, first_of, is_invisible};
use serde::{Deserialize, Serialize};

use super::ANY;
use crate::action::{Actions, Known};
use crate::trace::Origin;

/// How many names of arguments are shown as a hint.
const HINTS: usize = 4;

/// One tool of a harness, and how the runs used it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolUse {
    /// The harness.
    pub harness: String,
    /// The name that a tool map uses.
    pub tool: String,
    /// How often it was called.
    pub calls: usize,
    /// How many runs called it.
    pub runs: usize,
    /// Where its meaning comes from.
    pub known: Known,
    /// Calls without the argument that the rule looks at. They count as `other`.
    pub incomplete: usize,
    /// Why the rule does not fit, although there is one.
    pub problem: Option<String>,
    /// The names of the arguments of calls that could not be understood.
    pub arguments: BTreeSet<String>,
}

impl ToolUse {
    /// Whether nothing says what this tool does.
    #[must_use]
    pub fn is_unknown(&self) -> bool {
        self.known == Known::Nowhere || self.problem.is_some()
    }

    /// The names of some arguments, as the end of a sentence.
    pub(crate) fn hints(&self) -> String {
        let first: Vec<&String> = self.arguments.iter().take(HINTS).collect();
        match first[..] {
            [] => String::new(),
            _ => format!(", with {}", first_of(self.arguments.len(), &first)),
        }
    }
}

/// Lists the tools of all runs, given with the names of their harnesses.
pub(crate) fn tools_used<'a>(
    runs: impl IntoIterator<Item = (&'a str, &'a Actions)>,
) -> Vec<ToolUse> {
    let mut used: BTreeMap<(&str, &str), (ToolUse, usize)> = BTreeMap::new();
    for (harness, actions) in runs {
        for (tool, calls) in &actions.calls {
            let (tool, typed) = used.entry((harness, tool)).or_insert_with(|| {
                let tool = ToolUse {
                    harness: harness.to_owned(),
                    tool: tool.clone(),
                    calls: 0,
                    runs: 0,
                    known: calls.known.clone(),
                    incomplete: 0,
                    problem: None,
                    arguments: BTreeSet::new(),
                };
                (tool, 0)
            });
            tool.known = std::mem::take(&mut tool.known).and(calls.known.clone());
            tool.calls += calls.count;
            tool.runs += 1;
            tool.incomplete += calls.incomplete;
            tool.arguments.extend(calls.arguments.iter().cloned());
            *typed += calls.typed;
        }
    }
    let tools = used.into_values().map(|(mut tool, typed)| {
        tool.problem = problem(&tool, tool.calls - typed);
        tool
    });
    tools.collect()
}

/// Why the rule for a tool does not fit the `calls` that it looked at. A few incomplete calls are
/// slips of the agent. If most are, the harness names its arguments in another way.
fn problem(tool: &ToolUse, calls: usize) -> Option<String> {
    let incomplete = tool.incomplete;
    let (rule, fits) = match &tool.known {
        Known::BuiltIn(rule) => (rule, incomplete <= calls / 2),
        // Whoever wrote the rule was told how many calls lack the argument.
        Known::FromUser(rule) => (rule, incomplete == 0 || incomplete < calls),
        Known::Nowhere | Known::FromTrace => return None,
    };
    if fits {
        return None;
    }
    Some(if incomplete == tool.calls {
        format!("no call has what the rule {rule} asks for")
    } else {
        format!("{incomplete} of them lack what the rule {rule} asks for")
    })
}

/// Tools, printed as a file for `halbrand import --tools`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolList {
    /// The tools, by harness.
    pub tools: Vec<ToolUse>,
    /// Sections of the user's own file that fit no harness.
    pub unused_sections: Vec<String>,
}

impl fmt::Display for ToolList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut section = None;
        for tool in &self.tools {
            if section != Some(&tool.harness) {
                let start = if section.is_some() { "\n\n" } else { "" };
                write!(f, "{start}[{}]", key(&tool.harness))?;
                section = Some(&tool.harness);
            }
            let used = format!(
                "{} in {}",
                count(tool.calls, "call"),
                count(tool.runs, "run")
            );
            let name = key(&tool.tool);
            match &tool.known {
                Known::FromTrace => {
                    write!(f, "\n# {name}: the traces say what each call does. {used}")?;
                    continue;
                }
                Known::BuiltIn(rule) | Known::FromUser(rule) if !tool.is_unknown() => {
                    write!(f, "\n{name} = {rule}  # {used}")?;
                    if tool.incomplete > 0 {
                        write!(f, "; {} without what it asks for", tool.incomplete)?;
                        f.write_str(&tool.hints())?;
                    }
                    continue;
                }
                _ => write!(f, "\n{name} = \"?\"  # {used}")?,
            }
            if let Some(problem) = &tool.problem {
                write!(f, "; {problem}")?;
            }
            f.write_str(&tool.hints())?;
        }
        if !self.unused_sections.is_empty() {
            let names = self.unused_sections.iter().map(|name| key(name));
            let names = Vec::from_iter(names).join(", ");
            write!(
                f,
                "\n\n# Not used, because no harness here has this name: {names}"
            )?;
        }
        Ok(())
    }
}

/// Tools of which nothing says what they do. The text form asks the user to say it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownTools(ToolList);

impl UnknownTools {
    pub(crate) fn among(list: &ToolList) -> Option<Self> {
        let unknown = list.tools.iter().filter(|tool| tool.is_unknown());
        let unknown: Vec<ToolUse> = unknown.cloned().collect();
        (!unknown.is_empty()).then(|| {
            Self(ToolList {
                tools: unknown,
                unused_sections: list.unused_sections.clone(),
            })
        })
    }

    /// The unknown tools in a single trace.
    #[doc(hidden)]
    #[must_use]
    pub fn in_trace(origin: &Origin, actions: &Actions) -> Option<Self> {
        let harness = origin.harness.as_deref().unwrap_or(ANY);
        Self::among(&ToolList {
            tools: tools_used([(harness, actions)]),
            unused_sections: Vec::new(),
        })
    }
}

impl fmt::Display for UnknownTools {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Halbrand does not know what some tools in these traces do, so it cannot say how the \
             agents worked. Put these lines into a file such as tools.toml, replace each question \
             mark by what the tool does, and give this file as 'tools' (--tools tools.toml on the \
             command line):\n\n{}\n\n\
             A tool can be read, search, edit, run, test or other. Use ignore for planning, finish \
             for the call that hands in the result, and {{ shell = \"command\" }} for a tool that \
             runs the shell command in its argument 'command'",
            self.0
        )
    }
}

/// A name as TOML writes it before the equals sign.
fn key(name: &str) -> String {
    let is_bare = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if !name.is_empty() && name.chars().all(is_bare) {
        return name.to_owned();
    }
    let mut quoted = String::from("\"");
    for c in name.chars() {
        match c {
            '"' | '\\' => quoted.extend(['\\', c]),
            c if is_invisible(c) => quoted.push_str(&match u32::from(c) {
                code @ ..=0xFFFF => format!("\\u{code:04X}"),
                code => format!("\\U{code:08X}"),
            }),
            c => quoted.push(c),
        }
    }
    quoted + "\""
}
