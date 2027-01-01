//! Traces of OpenTelemetry in OTLP JSON, which many tools can write.

mod names;
mod runs;
mod span;
mod tree;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::iter::successors;

use halbrand_anor::shortened;
use serde::de::IgnoredAny;
use serde_json::Value;

use self::names::{
    AGENT_NAME, ANY_TOOLS, CONVERSATION, KINDS, MODEL, OPERATION, SERVICE, TOOL_CALLS,
};
use self::runs::{find_runs, Found, Run};
use self::span::{read_spans, Libraries, Programs, Span};
use self::tree::{Role, Tree};
use super::outage::{refuse_outage, refuse_outage_code};
use super::Traces;
use crate::action::Actions;
use crate::json::parse_json;
use crate::recorder::Recorder;
use crate::spans::{Spans, NAMES_SHOWN, SHOWN};
use crate::tools::is_name;
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

/// What an export can hold.
const SIGNALS: [&str; 3] = ["resourceSpans", "resourceLogs", "resourceMetrics"];
const NANOSECONDS_PER_MS: u64 = 1_000_000;
/// What the names of errors hold with which a model refuses what an agent sent. Any other error of
/// its last question ended the run from outside.
const OWN_ERRORS: [&str; 3] = ["BadRequest", "ContextWindow", "ContextLength"];

/// Whether these are the lines of an export, which can hold logs and metrics between the spans.
pub(super) fn is_export(lines: &[Value]) -> bool {
    let is_signal = |line: &Value| SIGNALS.iter().any(|signal| line.get(signal).is_some());
    lines.iter().any(is_signal)
}

/// Whether a file with this start is an export, which can go on in another file. Deeper inside,
/// these names can be something that an agent read or wrote.
pub(crate) fn is_export_start(start: &str) -> bool {
    let is_bracket = |c: char| c.is_whitespace() || matches!(c, '[' | '{' | '}');
    let first = start.trim_start_matches(is_bracket);
    let is_first = |signal| first.starts_with(&format!("\"{signal}\""));
    SIGNALS.into_iter().any(is_first)
}

/// Reads the lines of an export, which always holds a run or an error.
pub(crate) fn read(lines: &[Value], context: Context) -> Traces {
    let (mut programs, mut libraries, mut spans) = (Programs::new(), Libraries::new(), Vec::new());
    for line in lines {
        read_spans(line, &mut programs, &mut libraries, &mut spans)?;
    }
    if spans.is_empty() {
        return Err(TraceError::NoSpans);
    }
    let tree = Tree::new(&spans)?;
    let mut found = find_runs(&tree);
    let mut runs = std::mem::take(&mut found.runs);
    let file = File {
        tree,
        found,
        context,
    };
    if runs.is_empty() {
        return Err(file.no_calls(0, 0..spans.len()));
    }
    runs.sort_by_cached_key(|run| run.spans.iter().filter_map(|at| spans[*at].start).min());
    let traces = runs.iter().zip(1..).map(|(run, number)| {
        let mut trace = file.read(run);
        trace.origin.repeat = (number > 1).then(|| number.to_string());
        trace
    });
    let mut traces: Vec<Trace> = traces.collect();
    if let Some(first) = traces.first_mut().and_then(|t| t.origin.spans.as_mut()) {
        let others = lines.iter().filter(|line| line.get(SIGNALS[0]).is_none());
        first.skipped_lines = others.count();
        first.traces_without_calls = file.found.without_calls;
        first.calls_of_subagents += file.found.of_subagents;
        first.calls_outside = file.found.outside;
        first.unknown_operations = file.unknown_operations();
    }
    Ok(traces)
}

/// The spans of a file, and what was found in them besides the runs.
struct File<'s, 'a> {
    tree: Tree<'s, 'a>,
    found: Found,
    context: Context<'a>,
}

impl<'a> File<'_, 'a> {
    fn of<'t>(&'t self, places: &'t [usize]) -> impl Iterator<Item = &'t Span<'a>> {
        places.iter().map(|at| &self.tree.spans[*at])
    }

    fn read(&self, run: &Run) -> Trace {
        let agent = run.agent.map(|at| &self.tree.spans[at]);
        let first = |names| self.of(&run.spans).find_map(|span| span.first(names));
        let conversation = first(CONVERSATION);
        let service = self.of(&run.spans).find_map(|span| span.service);
        let mut agents = run.spans.iter().filter(|at| self.tree.is_agent(**at));
        let names = [
            agents.find_map(|at| self.tree.spans[*at].first(AGENT_NAME)),
            service.map(|service| (SERVICE, service)),
            conversation,
        ];
        let mut found = Spans {
            names: names
                .into_iter()
                .flatten()
                .map(|(name, value)| (name.to_owned(), shortened(value, SHOWN)))
                .collect(),
            conversation: conversation.map(|(_, id)| id.to_owned()),
            has_agent: agent.is_some(),
            calls_of_subagents: run.of_subagents,
            ..Spans::default()
        };
        let actions = self.read_actions(run, &mut found);
        // The convention asks for the error that ended the work of an agent. Others leave it out. An
        // error that is left here is not known.
        let says_end = |agent: &Span| {
            let operation = agent.text(OPERATION).unwrap_or_default();
            operation.starts_with("invoke_") && self.agent_errors(run).next().is_none()
        };
        Trace {
            origin: Origin {
                model: first(MODEL).map(|(_, model)| model.to_owned()),
                says_end: agent.is_some_and(says_end),
                spans: Some(found),
                ..Origin::default()
            },
            actions,
            outcome: Outcome::default(),
        }
    }

    /// The last thing that an agent of the run did.
    fn last_work(&self, run: &Run) -> Option<usize> {
        let work = run.spans.iter().copied();
        let work = work.filter(|at| self.tree.roles[*at].is_work());
        work.max_by_key(|at| self.tree.spans[*at].start)
    }

    /// The errors of the agent that worked last and of those around it. One that worked before can
    /// have handed over to it, whatever its error was.
    fn agent_errors(&self, run: &Run) -> impl Iterator<Item = &'a str> + '_ {
        let around = |at: usize| self.tree.places[at].agent;
        let last = self.last_work(run).and_then(around).or(run.agent);
        successors(last, move |at| around(*at)).filter_map(|at| self.tree.spans[at].error())
    }

    /// Refuses a run that an error of the model's service ended.
    fn check_end(&self, run: &Run) -> Result<(), TraceError> {
        for error in self.agent_errors(run) {
            refuse_outage(Some(error))?;
            refuse_outage_code(Some(error))?;
        }
        let last = self.last_work(run);
        let question = last.filter(|at| matches!(self.tree.roles[*at], Role::Question));
        let question = question.map(|at| &self.tree.spans[at]);
        let error = question.and_then(|span| span.error().or_else(|| span.exception()));
        let is_own = |error: &&str| OWN_ERRORS.iter().any(|name| error.contains(name));
        match error.filter(|error| !is_own(error)) {
            Some(error) => Err(TraceError::CutShort {
                reason: Some(match error {
                    "" => "an error of the model".to_owned(),
                    error => shortened(error, SHOWN),
                }),
            }),
            None => Ok(()),
        }
    }

    fn read_actions(&self, run: &Run, found: &mut Spans) -> Result<Actions, TraceError> {
        if let Some(doubt) = &run.doubt {
            return Err(doubt.clone());
        }
        self.check_end(run)?;
        if run.calls.is_empty() {
            return Err(self.no_calls(run.of_subagents, run.spans.iter().copied()));
        }
        let mut calls = Vec::new();
        for at in &run.calls {
            let Role::Call(call) = self.tree.roles[*at] else {
                continue;
            };
            let span = &self.tree.spans[*at];
            let lacks = |what| TraceError::Structure {
                problem: format!("the span of a tool call has no {what}"),
            };
            let tool = call.tool.ok_or_else(|| lacks("name of its tool"))?;
            let start = span.start.ok_or_else(|| lacks("usable start time"))?;
            calls.push((start, tool, span, call));
        }

        let mut tables = calls.iter().map(|(.., call)| call.tools);
        let table = tables.next().filter(|first| tables.all(|t| t == *first));
        let Context { tools, harness } = self.context;
        let tables = [table.unwrap_or(ANY_TOOLS), ANY_TOOLS];
        let mut recorder = Recorder::new(tools.of(harness, &tables));
        let (mut times, mut steps) = (Vec::new(), Vec::new());
        for (start, tool, span, call) in calls {
            if call.never_ran {
                recorder.request();
                found.calls_not_run += 1;
                continue;
            }
            let arguments = span.arguments();
            found.calls += 1;
            found.calls_without_arguments += usize::from(arguments.is_none());
            if found.written_by.is_none() {
                found.written_by = span.written_by.map(|name| shortened(name, SHOWN));
            }
            times.push((start, span.end.unwrap_or(start)));
            let step = recorder.read(tool, &arguments.map_or(Value::Null, Value::Object));
            steps.push((start, step, tool));
        }
        // Spans are written when they end. Some clocks count only milliseconds, so two calls can have
        // the same start.
        steps.sort_unstable();
        for (start, step, tool) in steps {
            let ms = i64::try_from(start / NANOSECONDS_PER_MS).ok();
            recorder.add(tool.to_owned(), step, ms);
        }
        times.sort_unstable();
        found.overlapping_calls = overlapping(&times);
        Ok(recorder.finish(None))
    }

    /// Operations that Halbrand does not know, one of which could be the call of a tool.
    fn unknown_operations(&self) -> BTreeSet<String> {
        let unknown = self.tree.roles.iter().filter_map(|role| match role {
            Role::Unknown(name) if is_name(name) => Some(*name),
            // It can be a text that somebody wrote.
            Role::Unknown(_) => Some("one that is no plain name"),
            _ => None,
        });
        unknown.map(str::to_owned).collect()
    }

    /// Says who made the calls instead of an agent with these spans, or what the spans are if there
    /// are no calls.
    fn no_calls(
        &self,
        of_subagents: usize,
        places: impl Iterator<Item = usize> + Clone,
    ) -> TraceError {
        let of_subagents = of_subagents + self.found.of_subagents;
        if of_subagents + self.found.outside > 0 {
            return TraceError::OnlyOthers {
                of_subagents,
                outside: self.found.outside,
            };
        }
        let spans = || places.clone().map(|at| &self.tree.spans[at]);
        let kinds = KINDS
            .iter()
            .flat_map(|(kind, _)| spans().filter_map(|span| span.text(kind)));
        let seen = [
            (
                "operations",
                most_common(spans().filter_map(|span| span.text(OPERATION))),
            ),
            ("kinds", most_common(kinds)),
            // A whole name can be a text that somebody wrote.
            (
                "names",
                most_common(spans().filter_map(|span| span.name.split(' ').next())),
            ),
        ];
        let seen = seen.iter().filter(|(_, names)| !names.is_empty());
        let seen: Vec<String> = seen
            .map(|(what, names)| format!("the {what} {}", names.join(", ")))
            .collect();
        let known: BTreeSet<&str> = TOOL_CALLS.iter().map(|call| call.read_from).collect();
        TraceError::NoToolSpans {
            seen: seen.join(" and "),
            known: Vec::from_iter(known).join(", "),
        }
    }
}

/// The most common of these names, without texts that are something else.
fn most_common<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for name in names.filter(|name| is_name(name)) {
        *counts.entry(name).or_default() += 1;
    }
    let mut names: Vec<_> = counts.into_iter().collect();
    names.sort_by_key(|(_, count)| Reverse(*count));
    names
        .into_iter()
        .take(NAMES_SHOWN)
        .map(|(name, _)| name)
        .collect()
}

/// How many calls ran at the same time as another one, so that nothing says which one the agent
/// asked for first. The calls are pairs of a start and an end, sorted by their start.
fn overlapping(calls: &[(u64, u64)]) -> usize {
    let mut count = 0;
    let mut group = 0;
    let mut last = (0, 0);
    for (start, end) in calls {
        if group > 0 && (*start < last.1 || *start == last.0) {
            group += 1;
            count += if group == 2 { 2 } else { 1 };
        } else {
            group = 1;
        }
        last = (*start, last.1.max(*end));
    }
    count
}

/// Why a file cannot be read that holds spans in another form.
pub(super) fn refuse_other_forms(entries: &[Value]) -> Result<(), TraceError> {
    let is_span = |entry: &Value| {
        let of_python = entry.pointer("/context/trace_id").is_some();
        (of_python && entry.get("start_time").is_some())
            || (entry.get("spanId").is_some() && entry.get("startTime").is_some())
            || entry.get("instrumentationScope").is_some()
    };
    match entries.iter().any(is_span) {
        true => Err(other_form(
            "the output of a console exporter or a span object",
        )),
        false => Ok(()),
    }
}

/// The same for a text that is not JSON as a whole, such as one object after another.
pub(super) fn refuse_other_text(text: &str) -> Result<(), TraceError> {
    // The values of a damaged text would fill the memory for nothing.
    let mut values = serde_json::Deserializer::from_str(text).into_iter::<IgnoredAny>();
    if let Some(Ok(_)) = values.next() {
        let first = parse_json(&text[..values.byte_offset()]);
        refuse_other_forms(first.as_slice())?;
    }
    // JavaScript shows an object as it stands in code.
    let mut lines = text.lines().take(100).map(str::trim_start);
    match lines.any(|line| line.starts_with("traceId: '")) {
        true => Err(other_form("the output of a console exporter")),
        false => Ok(()),
    }
}

/// Why a file with this start cannot be read if it is a binary export.
pub(crate) fn refuse_binary(start: &[u8]) -> Result<(), TraceError> {
    // Protobuf writes the length of a name before it, which JSON cannot hold in this form.
    let name = b"\x0a\x0cservice.name";
    match start.windows(name.len()).any(|part| part == name) {
        true => Err(other_form("OTLP in its binary form")),
        false => Ok(()),
    }
}

fn other_form(what: &'static str) -> TraceError {
    TraceError::Unsupported {
        what,
        instead: "Export the spans of OpenTelemetry as OTLP JSON, for example with the file \
                  exporter of the collector",
    }
}
