//! What the tools of each harness do, as shared actions.

mod used;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::OnceLock;

use serde_json::{Map, Value};
use thiserror::Error;
use toml::Table;

use crate::action::Action;
use crate::folder::composed;
use crate::read::text_of;
use crate::shell::{python_action, read_script, read_words, Script};

pub(crate) use used::tools_used;
pub use used::{ToolList, ToolUse, UnknownTools};

/// What one kind of call means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// Every call is this action.
    Does(Action),
    /// Planning and other steps that touch neither the code nor the machine.
    Ignore,
    /// The call that hands in the result. It is not a step.
    Finish,
    /// A shell command in the first of these arguments that is there.
    Shell {
        /// The names of the arguments, the most important one first.
        arguments: Vec<String>,
        /// An argument that is true if the text is typed into a program that already runs.
        typed: Option<String>,
    },
    /// Python code in this argument.
    Python {
        /// The name of the argument.
        argument: String,
    },
    /// It depends on the value of an argument.
    By {
        /// The name of the argument.
        argument: String,
        /// What a call means for each value.
        values: BTreeMap<String, Rule>,
    },
}

/// What the only argument of a call is called if the trace does not say it. A rule looks at an
/// argument that every call has, so this is the one.
pub(crate) const UNNAMED: &str = "";

fn argument<'a>(arguments: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    arguments.get(name).or_else(|| arguments.get(UNNAMED))
}

/// What one call means, now that its arguments are known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Meaning {
    Does(Action),
    Shell(Script),
    /// The call lacks the argument that says what the tool should do.
    Missing,
    /// The call typed text into a program that already ran.
    Typed,
    Ignore,
    Finish,
    Unknown,
}

/// A mistake in a file that says what tools do.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ToolMapError {
    /// The file cannot be used.
    #[error("the tools file {file} cannot be used: {problem}")]
    File {
        /// The file.
        file: String,
        /// What is wrong with it.
        problem: String,
    },
    /// The text is not valid TOML, for this reason.
    #[error("it is not valid TOML: {0}")]
    NotToml(String),
    /// A tool should count as something that is no action.
    #[error(
        "it says [{harness}] {tool} = {found}, which is not an action. Use {}, ignore or \
         finish",
        Action::ALL.map(Action::as_str).join(", ")
    )]
    NotAnAction {
        /// The section.
        harness: String,
        /// The tool.
        tool: String,
        /// What it should count as.
        found: String,
    },
    /// A tool still has a question mark.
    #[error(
        "it says [{harness}] {tool} = \"?\". Replace the question mark by what the tool \
         does: {}, or ignore for planning",
        Action::ALL.map(Action::as_str).join(", ")
    )]
    NotFilledIn {
        /// The section.
        harness: String,
        /// The tool.
        tool: String,
    },
    /// The rule for a tool is not valid.
    #[error("its rule for [{harness}] {tool} cannot be used: {problem}")]
    Rule {
        /// The section.
        harness: String,
        /// The tool.
        tool: String,
        /// What is wrong with it.
        problem: String,
    },
    /// A harness has neither a list of tools nor the name of another harness.
    #[error(
        "it says {harness} = {found}. Write a section [{harness}] with a line for each \
         tool, or the name of another harness with the same tools in quotes"
    )]
    NotASection {
        /// The harness.
        harness: String,
        /// What it has instead.
        found: String,
    },
    /// A harness should have the tools of another one that nobody knows.
    #[error(
        "it says that {harness} has the tools of {other}, but it has no section [{other}], and \
         Halbrand knows only the tools of {}",
        Vec::from_iter(known().names()).join(", ")
    )]
    NoSuchHarness {
        /// The harness.
        harness: String,
        /// The other one.
        other: String,
    },
}

/// The tools of all harnesses: those that Halbrand knows, and those from a file of the user, which
/// count first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolMap {
    own: Sections,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Sections {
    tools: BTreeMap<String, BTreeMap<String, Rule>>,
    /// Harnesses that have the tools of another one.
    same: BTreeMap<String, String>,
}

/// The section whose rules hold for every harness.
const ANY: &str = "*";
/// How many harnesses can point to each other in a row.
const LONGEST_CHAIN: usize = 4;

impl std::str::FromStr for ToolMap {
    type Err = ToolMapError;

    fn from_str(text: &str) -> Result<Self, ToolMapError> {
        let own: Sections = text.parse()?;
        let exists = |name: &str| {
            own.names()
                .chain(known().names())
                .any(|other| other == name)
        };
        match own.same.iter().find(|(_, other)| !exists(other)) {
            Some((harness, other)) => Err(ToolMapError::NoSuchHarness {
                harness: harness.clone(),
                other: other.clone(),
            }),
            None => Ok(Self { own }),
        }
    }
}

impl ToolMap {
    /// Reads the file of a user, which can have the same encodings as a trace.
    pub fn from_file(path: &Path) -> Result<Self, ToolMapError> {
        let map = text_of(&Ok(path.to_owned()))
            .and_then(|text| text.parse().map_err(|e: ToolMapError| e.to_string()));
        map.map_err(|problem| ToolMapError::File {
            file: path.display().to_string(),
            problem,
        })
    }

    /// The rules that the user gave, with the same content as the file that held them.
    #[must_use]
    pub fn own_rules(&self) -> BTreeMap<String, Value> {
        let tools = self.own.tools.iter().map(|(harness, rules)| {
            let rules = rules
                .iter()
                .map(|(tool, rule)| (tool.clone(), rule.to_json()));
            (harness.clone(), Value::Object(rules.collect()))
        });
        let same = self.own.same.iter();
        let same = same.map(|(harness, other)| (harness.clone(), other.clone().into()));
        tools.chain(same).collect()
    }

    /// The tools of one run. `harness` is its name in the study, and `tables` are the names that the
    /// trace itself stands for.
    pub(crate) fn of(&self, harness: Option<&str>, tables: &[&str]) -> Tools<'_> {
        let names = harness.into_iter().chain(tables.iter().copied());
        let names: Vec<String> = names.flat_map(|name| self.sections_for(name)).collect();
        let own = names.iter().filter_map(|name| self.own.tools.get(name));
        let own: Vec<_> = own.chain(self.own.tools.get(ANY)).collect();
        let known = names.iter().filter_map(|name| known().tools.get(name));
        Tools {
            from_user: own.len(),
            sections: own.into_iter().chain(known).collect(),
            names,
        }
    }

    /// The names of the sections that hold for a harness, with the most important one first.
    pub(crate) fn sections_for(&self, harness: &str) -> impl Iterator<Item = String> + '_ {
        let same = |name: &String| {
            let other = self.own.same.get(name).or_else(|| known().same.get(name));
            other.cloned()
        };
        std::iter::successors(Some(composed(harness)), same).take(LONGEST_CHAIN)
    }

    /// The sections of the user's file besides those with these names.
    pub(crate) fn sections_besides(&self, names: &BTreeSet<String>) -> Vec<String> {
        let own = self.own.names().filter(|name| *name != ANY);
        own.filter(|name| !names.contains(*name))
            .map(str::to_owned)
            .collect()
    }
}

impl Sections {
    fn names(&self) -> impl Iterator<Item = &str> {
        self.tools
            .keys()
            .chain(self.same.keys())
            .map(String::as_str)
    }
}

/// The rules for the tools of one run.
#[derive(Debug, Clone)]
pub(crate) struct Tools<'a> {
    /// The most important section comes first.
    sections: Vec<&'a BTreeMap<String, Rule>>,
    /// How many of the sections come from the user's file.
    from_user: usize,
    /// The names under which there can be a section, whether or not there is one.
    pub names: Vec<String>,
}

impl<'a> Tools<'a> {
    /// The rule for a tool, and whether it comes from the user's file. A full name counts before a
    /// name with `*`.
    pub(crate) fn rule(&self, tool: &str) -> Option<(&'a Rule, bool)> {
        let find = |rule_in: &dyn Fn(&'a BTreeMap<String, Rule>) -> Option<&'a Rule>| {
            let mut sections = self.sections.iter().enumerate();
            sections.find_map(|(at, section)| Some((rule_in(section)?, at < self.from_user)))
        };
        find(&|section| section.get(tool)).or_else(|| {
            find(&|section| {
                let fitting = section
                    .iter()
                    .filter(|(pattern, _)| pattern.contains('*') && fits(pattern, tool));
                Some(fitting.max_by_key(|(pattern, _)| pattern.len())?.1)
            })
        })
    }

    /// Reads one call, and gives the name under which a tool map can say what it does.
    pub(crate) fn read(&self, tool: &str, arguments: &Map<String, Value>) -> (String, Meaning) {
        let Some((rule, _)) = self.rule(tool) else {
            return (tool.to_owned(), Meaning::Unknown);
        };
        let Rule::By { argument, values } = rule else {
            return (tool.to_owned(), rule.read(arguments));
        };
        let value = self::argument(arguments, argument).and_then(Value::as_str);
        let Some(value) = value.filter(|value| is_name(value)) else {
            return (tool.to_owned(), Meaning::Missing);
        };
        let name = format!("{tool}:{value}");
        match (self.rule(&name), values.get(value)) {
            (Some((rule, _)), _) => (name, rule.read(arguments)),
            (None, Some(rule)) => (tool.to_owned(), rule.read(arguments)),
            (None, None) => (name, Meaning::Unknown),
        }
    }
}

/// Whether a text from a trace is a plain name and not something that an agent wrote.
pub(crate) fn is_name(text: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/');
    (1..=64).contains(&text.len()) && text.chars().all(plain)
}

impl Rule {
    fn read(&self, arguments: &Map<String, Value>) -> Meaning {
        match self {
            Self::Does(action) => Meaning::Does(*action),
            Self::Ignore => Meaning::Ignore,
            Self::Finish => Meaning::Finish,
            Self::Shell {
                arguments: names,
                typed,
            } => {
                let typed = typed.as_ref().and_then(|name| arguments.get(name));
                if typed.is_some_and(is_true) {
                    return Meaning::Typed;
                }
                match names.iter().find_map(|name| argument(arguments, name)) {
                    Some(Value::String(script)) => Meaning::Shell(read_script(script)),
                    Some(Value::Array(words)) => {
                        let words = words.iter().filter_map(Value::as_str);
                        let words: Vec<String> = words.map(str::to_owned).collect();
                        Meaning::Shell(read_words(&words))
                    }
                    _ => Meaning::Missing,
                }
            }
            Self::Python { argument: name } => match argument(arguments, name) {
                Some(Value::String(code)) => Meaning::Does(python_action(code)),
                _ => Meaning::Missing,
            },
            Self::By { .. } => Meaning::Unknown,
        }
    }
}

/// Harnesses write a true value in more than one way.
fn is_true(value: &Value) -> bool {
    match value {
        Value::Bool(is_true) => *is_true,
        Value::String(text) => text.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

/// Whether a name fits a pattern in which `*` stands for any text.
fn fits(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    rest.is_empty()
}

/// The tools that Halbrand knows by itself.
fn known() -> &'static Sections {
    static KNOWN: OnceLock<Sections> = OnceLock::new();
    KNOWN.get().unwrap_or_else(|| {
        let known = include_str!("known.toml").parse();
        debug_assert!(known.is_ok(), "{known:?}");
        // A process that is forked while another thread is in here waits for it for ever, so the
        // slow part comes first.
        KNOWN.get_or_init(|| known.unwrap_or_default())
    })
}

impl std::str::FromStr for Sections {
    type Err = ToolMapError;

    fn from_str(text: &str) -> Result<Self, ToolMapError> {
        let file: Table = text
            .parse()
            .map_err(|e| ToolMapError::NotToml(toml_problem(text, &e)))?;
        let mut sections = Self::default();
        for (harness, section) in file {
            // The study writes the names of harnesses in this way too.
            let harness = composed(&harness);
            match section {
                toml::Value::String(other) => _ = sections.same.insert(harness, composed(&other)),
                toml::Value::Table(tools) => {
                    let rules = tools.into_iter().map(|(tool, rule)| {
                        let rule = Parser::new(&harness, &tool).rule(&rule)?;
                        Ok((tool, rule))
                    });
                    let rules = rules.collect::<Result<_, ToolMapError>>()?;
                    sections.tools.insert(harness, rules);
                }
                other => {
                    return Err(ToolMapError::NotASection {
                        harness,
                        found: other.to_string(),
                    })
                }
            }
        }
        Ok(sections)
    }
}

/// Reads the rule for one tool.
struct Parser<'a> {
    harness: &'a str,
    tool: &'a str,
}

impl<'a> Parser<'a> {
    const fn new(harness: &'a str, tool: &'a str) -> Self {
        Self { harness, tool }
    }

    fn rule(&self, rule: &toml::Value) -> Result<Rule, ToolMapError> {
        match rule {
            toml::Value::String(word) => self.word(word),
            toml::Value::Table(table) => self.table(table),
            other => Err(self.not_an_action(other.to_string())),
        }
    }

    fn word(&self, word: &str) -> Result<Rule, ToolMapError> {
        match (word, Action::parse(word)) {
            (_, Some(action)) => Ok(Rule::Does(action)),
            ("ignore", _) => Ok(Rule::Ignore),
            ("finish", _) => Ok(Rule::Finish),
            ("?", _) => Err(ToolMapError::NotFilledIn {
                harness: self.harness.to_owned(),
                tool: self.tool.to_owned(),
            }),
            _ => Err(self.not_an_action(format!("\"{word}\""))),
        }
    }

    fn table(&self, table: &Table) -> Result<Rule, ToolMapError> {
        let allowed: &[&str] = if table.contains_key("shell") {
            &["shell", "typed"]
        } else if table.contains_key("python") {
            &["python"]
        } else if table.contains_key("by") {
            &["by", "values"]
        } else {
            return Err(self.problem("it needs one of shell, python and by"));
        };
        if let Some(extra) = table.keys().find(|key| !allowed.contains(&key.as_str())) {
            let allowed = allowed.join(" and ");
            return Err(self.problem(format!("{extra} does not belong there, only {allowed}")));
        }
        if let Some(shell) = table.get("shell") {
            let arguments = match shell {
                toml::Value::Array(names) if !names.is_empty() => names
                    .iter()
                    .map(|name| self.text("shell", name))
                    .collect::<Result<_, _>>()?,
                name => vec![self.text("shell", name)?],
            };
            let typed = table.get("typed").map(|name| self.text("typed", name));
            return Ok(Rule::Shell {
                arguments,
                typed: typed.transpose()?,
            });
        }
        if let Some(name) = table.get("python") {
            return Ok(Rule::Python {
                argument: self.text("python", name)?,
            });
        }
        let by = table
            .get("by")
            .ok_or_else(|| self.problem("by is missing"))?;
        let Some(toml::Value::Table(values)) = table.get("values") else {
            return Err(self.problem("by needs values = { ... } with a rule for each value"));
        };
        let values = values.iter().map(|(value, rule)| {
            let tool = format!("{}:{value}", self.tool);
            match Parser::new(self.harness, &tool).rule(rule)? {
                Rule::By { .. } => Err(self.problem("a rule inside values cannot use by again")),
                rule => Ok((value.clone(), rule)),
            }
        });
        Ok(Rule::By {
            argument: self.text("by", by)?,
            values: values.collect::<Result<_, ToolMapError>>()?,
        })
    }

    fn text(&self, key: &str, value: &toml::Value) -> Result<String, ToolMapError> {
        let text = value.as_str().filter(|text| !text.is_empty());
        text.map(str::to_owned)
            .ok_or_else(|| self.problem(format!("{key} must be the name of an argument")))
    }

    fn not_an_action(&self, found: String) -> ToolMapError {
        ToolMapError::NotAnAction {
            harness: self.harness.to_owned(),
            tool: self.tool.to_owned(),
            found,
        }
    }

    fn problem(&self, problem: impl Into<String>) -> ToolMapError {
        ToolMapError::Rule {
            harness: self.harness.to_owned(),
            tool: self.tool.to_owned(),
            problem: problem.into(),
        }
    }
}

/// The rule as a tool map writes it.
impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_toml().to_string())
    }
}

impl Rule {
    /// Rules hold only texts, lists and tables, which are the same in JSON.
    fn to_json(&self) -> Value {
        serde_json::to_value(self.to_toml()).unwrap_or_default()
    }

    fn to_toml(&self) -> toml::Value {
        let text = |text: &String| toml::Value::String(text.clone());
        let table = |pairs: Vec<(&str, toml::Value)>| {
            let pairs = pairs
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value));
            toml::Value::Table(pairs.collect())
        };
        match self {
            Self::Does(action) => toml::Value::String(action.to_string()),
            Self::Ignore => toml::Value::String("ignore".to_owned()),
            Self::Finish => toml::Value::String("finish".to_owned()),
            Self::Shell { arguments, typed } => {
                let names = match &arguments[..] {
                    [one] => text(one),
                    several => toml::Value::Array(several.iter().map(text).collect()),
                };
                let typed = typed.iter().map(|name| ("typed", text(name)));
                table([("shell", names)].into_iter().chain(typed).collect())
            }
            Self::Python { argument } => table(vec![("python", text(argument))]),
            Self::By { argument, values } => {
                let values = values
                    .iter()
                    .map(|(value, rule)| (value.clone(), rule.to_toml()));
                let values = toml::Value::Table(values.collect());
                table(vec![("by", text(argument)), ("values", values)])
            }
        }
    }
}

/// What is wrong with a TOML file, on one line.
fn toml_problem(src: &str, error: &toml::de::Error) -> String {
    let message = error.message().replace('\n', ", ");
    match error.span().and_then(|span| src.get(..span.start)) {
        Some(before) => format!("line {}: {message}", before.matches('\n').count() + 1),
        None => message,
    }
}
