//! Collects what an agent did, one request at a time.

use serde_json::{Map, Value};

use crate::action::{Action, Actions, Calls, Known};
use crate::json::parse_json;
use crate::shell::Script;
use crate::tools::{is_name, Meaning, Rule, Tools};

/// What a call counts as.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    Does(Action),
    /// Planning and the like, which has a number but no action.
    Planning,
    /// The call that hands in the result is no step.
    Finish,
}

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
        let step = self.read(tool, arguments);
        self.add(tool.to_owned(), step, at);
    }

    /// A call whose meaning the trace itself gives.
    pub(crate) fn explained_call(&mut self, tool: &str, meaning: Meaning, at: Option<i64>) {
        let step = self.explain(tool, meaning);
        self.add(tool.to_owned(), step, at);
    }

    /// Counts a call of a tool, whose step can be added later.
    pub(crate) fn read(&mut self, tool: &str, arguments: &Value) -> Step {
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
        self.step(meaning)
    }

    /// Counts a call whose meaning the trace itself gives.
    pub(crate) fn explain(&mut self, tool: &str, meaning: Meaning) -> Step {
        self.calls(tool.to_owned(), Known::FromTrace);
        self.step(meaning)
    }

    fn step(&mut self, meaning: Meaning) -> Step {
        match meaning {
            Meaning::Finish => Step::Finish,
            Meaning::Does(action) => Step::Does(action),
            Meaning::Shell(script) => {
                self.count_programs(&script);
                Step::Does(script.action)
            }
            Meaning::Missing | Meaning::Typed => Step::Does(Action::Other),
            Meaning::Ignore | Meaning::Unknown => Step::Planning,
        }
    }

    /// Adds the next step of the agent.
    pub(crate) fn add(&mut self, tool: String, step: Step, at: Option<i64>) {
        let action = match step {
            Step::Finish => return,
            Step::Planning => None,
            Step::Does(action) => Some(action),
        };
        let actions = &mut self.actions;
        let number = actions.tools.last().map_or(1, |(last, _)| last + 1);
        actions.tools.push((number, tool));
        actions.shared.extend(action.map(|action| (number, action)));
        actions.times_ms.extend(at.map(|at| (number, at)));
    }

    fn calls(&mut self, name: String, known: Known) -> &mut Calls {
        self.request();
        let calls = self.actions.calls.entry(name).or_default();
        calls.known = match calls.count {
            0 => known,
            _ => std::mem::take(&mut calls.known).and(known),
        };
        calls.count += 1;
        calls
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
