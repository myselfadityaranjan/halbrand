//! Traces of OpenTelemetry in OTLP JSON, which many tools can write.

mod links;
mod names;
mod runs;
mod same;
mod span;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use halbrand_anor::shortened;
use serde::de::IgnoredAny;
use serde_json::Value;

use self::links::Role;
use self::names::{
    AGENT_NAME, ANY_TOOLS, CONVERSATION, KINDS, MODEL, OPERATION, SERVICE, TOOL_CALLS,
};
use self::runs::{find_runs, Found, Run};
use self::span::{read_spans, Programs, Span};
use super::outage::{refuse_outage, refuse_outage_code};
use super::Traces;
use crate::action::Actions;
use crate::json::parse_json;
use crate::recorder::{Recorder, Step};
use crate::spans::{Spans, NAMES_SHOWN, SHOWN};
use crate::tools::is_name;
use crate::trace::{Context, Origin, Outcome, Trace, TraceError};

/// What an export can hold.
const SIGNALS: [&str; 3] = ["resourceSpans", "resourceLogs", "resourceMetrics"];
const NANOSECONDS_PER_MS: u64 = 1_000_000;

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
    let (mut programs, mut spans) = (Programs::new(), Vec::new());
    for line in lines {
        read_spans(line, &mut programs, &mut spans)?;
    }
    if spans.is_empty() {
        return Err(TraceError::NoSpans);
    }
    let Found {
        mut runs,
        roles,
        of_subagents,
        outside,
        without_calls,
    } = find_runs(&spans)?;
    let file = File {
        spans: &spans,
        roles: &roles,
        of_subagents,
        outside,
        context,
    };
    if runs.is_empty() {
        return Err(file.no_calls(0, 0..spans.len()));
    }
    runs.sort_by_cached_key(|run| {
        let starts = run.spans.iter().filter_map(|at| spans[*at].start);
        starts.min()
    });
    let traces = runs.iter().zip(1..).map(|(run, number)| {
        let mut trace = file.read(run);
        trace.origin.repeat = (number > 1).then(|| number.to_string());
        trace
    });
    let mut traces: Vec<Trace> = traces.collect();
    if let Some(first) = traces.first_mut().and_then(|t| t.origin.spans.as_mut()) {
        let others = lines.iter().filter(|line| line.get(SIGNALS[0]).is_none());
        first.skipped_lines = others.count();
        first.traces_without_calls = without_calls;
        first.calls_of_subagents += of_subagents;
        first.calls_outside = outside;
        first.unknown_operations = file.unknown_operations();
    }
    Ok(traces)
}

/// The spans of a file, and what each of them is.
struct File<'a> {
    spans: &'a [Span<'a>],
    roles: &'a [Role<'a>],
    /// How many calls were made in traces of subagents.
    of_subagents: usize,
    /// How many calls belong to no agent.
    outside: usize,
    context: Context<'a>,
}

impl File<'_> {
    fn read(&self, run: &Run) -> Trace {
        let agent = run.agent.map(|at| &self.spans[at]);
        let all = || agent.into_iter().chain(self.of(&run.spans));
        let first = |names| all().find_map(|span| span.first(names));
        let conversation = first(CONVERSATION);
        let service = all().find_map(|span| span.service);
        let last_agents = self.last_agents(run);
        let named = |agent: &&Span| agent.first(AGENT_NAME).is_some();
        let agents = self.agents(run).filter(named);
        let outermost = agents.min_by_key(|agent| (agent.start, Reverse(agent.end)));
        let names = [
            outermost.and_then(|agent| agent.first(AGENT_NAME)),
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
            lacks_spans: run.lacks_spans,
            calls_of_subagents: run.of_subagents,
            ..Spans::default()
        };
        let actions = self.read_actions(run, &last_agents, &mut found);
        Trace {
            origin: Origin {
                model: first(MODEL).map(|(_, model)| model.to_owned()),
                // The convention asks for the error that ended the work of an agent. Others leave
                // it out. An error that is left here is not known.
                says_end: !last_agents.is_empty()
                    && last_agents.iter().all(|agent| {
                        let operation = agent.text(OPERATION).unwrap_or_default();
                        operation.starts_with("invoke_") && agent.error().is_none()
                    }),
                spans: Some(found),
                ..Origin::default()
            },
            actions,
            outcome: Outcome::default(),
        }
    }

    fn of<'s>(&'s self, places: &'s [usize]) -> impl Iterator<Item = &'s Span<'s>> {
        places.iter().map(|at| &self.spans[*at])
    }

    /// The agents of a run, without its subagents. That is more than one only if the topmost one
    /// started the others.
    fn agents<'s>(&'s self, run: &'s Run) -> impl Iterator<Item = &'s Span<'s>> {
        let is_agent = |at: &&usize| matches!(self.roles[**at], Role::Agent(_));
        let agents = run.spans.iter().filter(is_agent);
        agents.map(|at| &self.spans[*at])
    }

    /// Those of them that say how the run ended, or the steps if no agent stands around it. If
    /// another one started after one had ended, the run went on, whatever happened to the first.
    fn last_agents<'s>(&'s self, run: &'s Run) -> Vec<&'s Span<'s>> {
        let is_step = |at: &&usize| matches!(self.roles[**at], Role::Step);
        let steps = run.spans.iter().filter(is_step);
        let steps = steps.map(|at| &self.spans[*at]);
        let all: Vec<_> = self.agents(run).chain(steps).collect();
        let last_start = all.iter().filter_map(|agent| agent.start).max();
        let is_last = |agent: &&Span| {
            agent.start >= last_start || agent.end.is_none_or(|end| Some(end) > last_start)
        };
        all.into_iter().filter(is_last).collect()
    }

    fn read_actions(
        &self,
        run: &Run,
        last_agents: &[&Span],
        found: &mut Spans,
    ) -> Result<Actions, TraceError> {
        if let Some(doubt) = &run.doubt {
            return Err(doubt.clone());
        }
        for error in last_agents.iter().map(|agent| agent.error()) {
            refuse_outage(error)?;
            refuse_outage_code(error)?;
        }
        if run.calls.is_empty() {
            return Err(self.no_calls(run.of_subagents, run.spans.iter().copied()));
        }
        let mut calls = Vec::new();
        for at in &run.calls {
            let Role::Call(call) = self.roles[*at] else {
                continue;
            };
            let span = &self.spans[*at];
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
            found.lacks_ends |= span.end.is_none();
            if call.never_ran {
                recorder.request();
                found.calls_not_run += 1;
                continue;
            }
            let arguments = span.arguments();
            found.calls += 1;
            found.calls_without_arguments += usize::from(arguments.is_none());
            let library = span.written_by.map(|name| shortened(name, SHOWN));
            found.written_by.extend(library);
            times.push((start, span.end.unwrap_or(start)));
            let step = recorder.read(tool, &arguments.map_or(Value::Null, Value::Object));
            steps.push((start, step, tool, span.end));
        }
        // Spans are written when they end. Some clocks count only milliseconds, so calls at the same
        // time can have the same start.
        steps.sort_unstable();
        for at_once in steps.chunk_by(|one, other| one.0 == other.0) {
            let is_over = |call: &(u64, Step, &str, Option<u64>)| call.3 == Some(call.0);
            let ends = at_once.first().zip(at_once.last());
            let others = ends.filter(|(one, other)| (one.1, one.2) != (other.1, other.2));
            if let Some((one, other)) = others.filter(|_| at_once.iter().any(is_over)) {
                return Err(TraceError::NotProven {
                    problem: format!(
                        "two calls began in the same moment and one ended in it, so nothing says \
                         which came first: '{}' and '{}'. Record the times of spans more exactly",
                        shortened(one.2, SHOWN),
                        shortened(other.2, SHOWN)
                    ),
                });
            }
            for (start, step, tool, _) in at_once {
                let ms = i64::try_from(start / NANOSECONDS_PER_MS).ok();
                recorder.add((*tool).to_owned(), *step, ms);
            }
        }
        times.sort_unstable();
        found.overlapping_calls = overlapping(&times);
        Ok(recorder.finish(None))
    }

    /// Operations that Halbrand does not know, one of which could be the call of a tool.
    fn unknown_operations(&self) -> BTreeSet<String> {
        let unknown = self.roles.iter().filter_map(|role| match role {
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
        let of_subagents = of_subagents + self.of_subagents;
        if of_subagents + self.outside > 0 {
            return TraceError::OnlyOthers {
                of_subagents,
                outside: self.outside,
            };
        }
        let spans = || places.clone().map(|at| &self.spans[at]);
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
        let of_javascript = entry.get("spanId").is_some() || entry.get("_spanContext").is_some();
        (of_python && entry.get("start_time").is_some())
            || (of_javascript && entry.get("startTime").is_some())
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
