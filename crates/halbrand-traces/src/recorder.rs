//! Collects what an agent did, one request at a time.

use serde_json::{Map, Value};

use crate::action::{Action, Actions, Calls, Known};
use crate::json::parse_json;
use crate::shell::Script;
use crate::tools::{is_name, Meaning, Rule, Tools};

pub(crate) struct Recorder<'a> {
    tools: Tools<'a>,
    actions: Actions,
}

impl<'a> Recorder<'a> {
    pub(crate) fn new(tools: Tools<'a>) -> Self {
        let sections = tools.names.clone();
        Self {
            tools,
            actions: Actions {
                sections,
                ..Actions::default()
            },
        }
    }

    /// The rule that says what this tool does.
    pub(crate) fn rule(&self, tool: &str) -> Option<&'a Rule> {
        self.tools.rule(tool).map(|(rule, _)| rule)
    }

    /// Whether the agent asked for nothing so far.
    pub(crate) const fn is_empty(&self) -> bool {
        self.actions.requests == 0
    }

    /// A request that led to no step: a reply without a call, or a call that the harness refused.
    pub(crate) fn request(&mut self) {
        self.actions.requests += 1;
    }

    /// A call of a tool. The arguments are an object, or text that holds one.
    pub(crate) fn call(&mut self, tool: &str, arguments: &Value, at: Option<i64>) {
        let parsed;
        let arguments = match arguments {
            Value::String(text) => {
                parsed = parse_json(text);
                parsed.as_ref()
            }
            other => Some(other),
        };
        let nothing = Map::new();
        // An agent can write broken arguments. They count as none.
        let arguments = arguments.and_then(Value::as_object).unwrap_or(&nothing);
        let (name, meaning) = self.tools.read(tool, arguments);

        let rule = self.tools.rule(&name).or_else(|| self.tools.rule(tool));
        let known = match rule {
            _ if meaning == Meaning::Unknown => Known::Nowhere,
            None => Known::Nowhere,
            Some((rule, true)) => Known::FromUser(rule.to_string()),
            Some((rule, false)) => Known::BuiltIn(rule.to_string()),
        };
        let calls = self.calls(name, known);
        if matches!(meaning, Meaning::Unknown | Meaning::Missing) {
            let names = arguments.keys().filter(|name| is_name(name));
            calls.arguments.extend(names.cloned());
        }
        calls.incomplete += usize::from(meaning == Meaning::Missing);
        calls.typed += usize::from(meaning == Meaning::Typed);
        self.record(tool, meaning, at);
    }

    /// A call whose meaning the trace itself gives.
    pub(crate) fn explained_call(&mut self, tool: &str, meaning: Meaning, at: Option<i64>) {
        self.calls(tool.to_owned(), Known::FromTrace);
        self.record(tool, meaning, at);
    }

    fn calls(&mut self, name: String, known: Known) -> &mut Calls {
        let calls = self.actions.calls.entry(name).or_default();
        calls.known = match calls.count {
            0 => known,
            _ => std::mem::take(&mut calls.known).and(known),
        };
        calls.count += 1;
        calls
    }

    fn record(&mut self, tool: &str, meaning: Meaning, at: Option<i64>) {
        self.request();
        let action = match meaning {
            Meaning::Finish => return,
            Meaning::Does(action) => Some(action),
            Meaning::Shell(script) => {
                self.count_programs(&script);
                Some(script.action)
            }
            Meaning::Missing | Meaning::Typed => Some(Action::Other),
            Meaning::Ignore | Meaning::Unknown => None,
        };
        let step = self.actions.tools.last().map_or(1, |(last, _)| last + 1);
        self.actions.tools.push((step, tool.to_owned()));
        self.actions
            .shared
            .extend(action.map(|action| (step, action)));
        self.actions.times_ms.extend(at.map(|at| (step, at)));
    }

    fn count_programs(&mut self, script: &Script) {
        let shell = &mut self.actions.shell;
        shell.commands += 1;
        shell.unclear += usize::from(!script.unknown.is_empty());
        for program in &script.unknown {
            // Anything else is a piece of text that a broken command left behind.
            if is_name(program) {
                *shell.programs.entry(program.clone()).or_default() += 1;
            }
        }
    }

    pub(crate) fn finish(self, harness_version: Option<String>) -> Actions {
        Actions {
            harness_version,
            ..self.actions
        }
    }
}
