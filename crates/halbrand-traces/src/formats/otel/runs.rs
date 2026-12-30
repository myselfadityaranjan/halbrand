//! Finds the runs of agents among the spans of a file, and which calls each of them made.

use std::collections::HashMap;

use super::names::{
    Agent, ToolCall, AGENTS, AGENT_NAME, MCP_CALL, NO_TOOLS, NO_TOOL_CALLS, OF_SUBAGENT,
    REPEATED_CALLS, STARTS_SUBAGENT, TOOL_CALLS, TRACE_OF_SUBAGENT, UNNAMED_RUNNER,
};
use super::span::Span;

/// One run, as places in the list of spans.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Run {
    /// The span of its agent, if there is one.
    pub agent: Option<usize>,
    /// The calls that the agent made itself, in the order of the file.
    pub calls: Vec<usize>,
    /// How many calls its subagents made.
    pub of_subagents: usize,
    /// How many calls of its trace belong to no agent.
    pub outside: usize,
    /// Whether spans of its trace are missing, because others name them as their parent.
    pub lacks_spans: bool,
    /// All of its spans, besides those of its subagents.
    pub spans: Vec<usize>,
}

/// What a span is, as far as it matters for a run.
#[derive(Clone, Copy)]
pub(super) enum Role {
    Agent(Agent),
    Call(&'static ToolCall),
    Other,
}

impl Role {
    pub fn of(span: &Span) -> Self {
        let is_named = |names: &[(&str, &str)], name| names.iter().any(|(known, _)| *known == name);
        let call = TOOL_CALLS.iter().find(|call| span.shows(call.sign));
        let is_call = |call: &&ToolCall| {
            let tool = span.tool(call).unwrap_or_default();
            !is_named(NO_TOOL_CALLS, span.name) && !is_named(NO_TOOLS, tool)
        };
        if let Some(call) = call {
            return Some(call).filter(is_call).map_or(Self::Other, Self::Call);
        }
        let mut agents = AGENTS.iter();
        let agent = agents.find(|(sign, ..)| span.shows(*sign));
        agent.map_or(Self::Other, |(_, agent, _)| Self::Agent(*agent))
    }
}

/// Where a span stands among the others of its trace.
#[derive(Clone, Copy, Default)]
struct Place {
    /// The topmost span of an agent, from this span up.
    top: Option<usize>,
    /// The nearest agent or call from this span up.
    nearest: Option<usize>,
    /// The same for the span above, if this one is an agent or a call.
    outer: Option<usize>,
    /// Whether an agent that starts below would be a subagent.
    is_in_agent: bool,
    /// Whether this span belongs to a subagent.
    is_of_subagent: bool,
    /// Whether a span above is missing.
    is_cut_off: bool,
}

impl Place {
    /// The place of a span below this one.
    fn below(self, at: usize, span: &Span, role: Role) -> Self {
        match role {
            Role::Agent(agent) => {
                // Below a call of an agent whose own span is missing, there are only its helpers.
                let is_of_missing = self.is_cut_off && self.nearest.is_some();
                let is_top = self.top.is_none() && !is_of_missing;
                Self {
                    top: self.top.or(is_top.then_some(at)),
                    nearest: Some(at),
                    outer: self.nearest,
                    is_in_agent: agent == Agent::Agent,
                    is_of_subagent: (self.is_of_subagent || self.is_in_agent) && !is_top,
                    ..self
                }
            }
            Role::Call(_) => Self {
                nearest: Some(at),
                outer: self.nearest,
                is_in_agent: true,
                is_of_subagent: self.is_of_subagent || span.first(OF_SUBAGENT).is_some(),
                ..self
            },
            Role::Other => Self {
                outer: None,
                ..self
            },
        }
    }

    /// The same for what a call leads to, which can be the work of a subagent.
    fn within(self, span: &Span, role: Role) -> Self {
        let Role::Call(call) = role else { return self };
        let starts_agent = STARTS_SUBAGENT.iter().any(|(sign, tools, _)| {
            span.shows(*sign) && span.tool(call).is_some_and(|tool| tools.contains(&tool))
        });
        Self {
            is_of_subagent: self.is_of_subagent || starts_agent,
            ..self
        }
    }
}

/// What stands above a span.
#[derive(Clone, Copy)]
enum Parent {
    Nothing,
    /// A span that is not in the file. It stands below the only span of its trace without a parent,
    /// if that one is there.
    Missing(Option<usize>),
    Span(usize),
}

/// Finds the runs in all traces, in the order in which their traces begin in the file, and how many
/// calls were made in traces of subagents, which are no runs. In each trace, the topmost span of an
/// agent is a run with everything below it. Without such a span, all calls of the trace are one run.
pub(super) fn find_runs(spans: &[Span], roles: &[Role]) -> (Vec<Run>, usize) {
    // Of a span that is there several times, the first one that has ended counts.
    let mut at_id: HashMap<(u128, u64), usize> = HashMap::new();
    for (at, span) in spans.iter().enumerate() {
        let kept = at_id.entry((span.trace, span.id)).or_insert(at);
        if spans[*kept].end.is_none() && span.end.is_some() {
            *kept = at;
        }
    }
    let mut traces: Vec<Vec<usize>> = Vec::new();
    let mut trace_of: HashMap<u128, usize> = HashMap::new();
    for (at, span) in spans.iter().enumerate() {
        if at_id[&(span.trace, span.id)] != at {
            continue;
        }
        let trace = *trace_of.entry(span.trace).or_insert(traces.len());
        if trace == traces.len() {
            traces.push(Vec::new());
        }
        traces[trace].push(at);
    }
    let roots = traces.iter().map(|trace| {
        let mut roots = trace.iter().filter(|at| spans[**at].parent.is_none());
        roots.next().copied().filter(|_| roots.next().is_none())
    });
    let roots: Vec<Option<usize>> = roots.collect();
    let parents = spans.iter().map(|span| match span.parent {
        None => Parent::Nothing,
        Some(parent) => match at_id.get(&(span.trace, parent)) {
            Some(at) => Parent::Span(*at),
            None => Parent::Missing(roots[trace_of[&span.trace]]),
        },
    });
    let parents: Vec<Parent> = parents.collect();
    let roles = with_runners(spans, roles, &places(spans, roles, &parents));
    let places = places(spans, &roles, &parents);

    let is_of_subagent = |trace: &Vec<usize>| {
        let mut spans = trace.iter().map(|at| &spans[*at]);
        spans.any(|span| span.first(TRACE_OF_SUBAGENT).is_some())
    };
    let (of_subagents, own): (Vec<_>, Vec<_>) = traces.into_iter().partition(is_of_subagent);
    let runs_in = |trace: Vec<usize>| runs_in(&trace, spans, &roles, &places);
    let of_subagents = of_subagents.into_iter().flat_map(runs_in);
    let of_subagents = of_subagents.map(|run| run.calls.len() + run.of_subagents + run.outside);
    let of_subagents = of_subagents.sum();
    (own.into_iter().flat_map(runs_in).collect(), of_subagents)
}

/// Turns the agents into runners that called no tool and only stand around the agent itself, such
/// as the span of the program that asked for it.
fn with_runners(spans: &[Span], roles: &[Role], places: &[Place]) -> Vec<Role> {
    let is_around = |outer: usize, at: usize| {
        let name = |at: usize| spans[at].first(AGENT_NAME).map(|(_, name)| name);
        let is_same = match name(outer) {
            Some(outer) => name(at) == Some(outer),
            None => spans[outer].shows(UNNAMED_RUNNER.0),
        };
        is_same && matches!(roles[at], Role::Agent(_))
    };
    let mut only_around: HashMap<usize, bool> = HashMap::new();
    for (at, place) in places.iter().enumerate() {
        if let Some(outer) = place.outer {
            *only_around.entry(outer).or_insert(true) &= is_around(outer, at);
        }
    }
    let roles = roles.iter().enumerate().map(|(at, role)| match role {
        Role::Agent(_) if only_around.get(&at) == Some(&true) => Role::Agent(Agent::Runner),
        _ => *role,
    });
    roles.collect()
}

/// Follows the parents of each span, without going any way twice.
fn places(spans: &[Span], roles: &[Role], parents: &[Parent]) -> Vec<Place> {
    let mut places: Vec<Option<Place>> = vec![None; spans.len()];
    let mut was_on_way = vec![false; spans.len()];
    for start in 0..spans.len() {
        let mut way = Vec::new();
        let mut next = Parent::Span(start);
        let mut place = loop {
            match next {
                Parent::Nothing => break Place::default(),
                Parent::Span(at) => match places[at] {
                    Some(place) => break place.within(&spans[at], roles[at]),
                    None if !was_on_way[at] => {
                        was_on_way[at] = true;
                        way.push(at);
                        next = parents[at];
                    }
                    // Spans that stand above each other in a circle have no beginning either.
                    None => next = Parent::Missing(None),
                },
                Parent::Missing(root) => {
                    let of_root = root.map(|root| {
                        let (span, role) = (&spans[root], roles[root]);
                        Place::default().below(root, span, role).within(span, role)
                    });
                    break Place {
                        nearest: None,
                        is_cut_off: true,
                        ..of_root.unwrap_or_default()
                    };
                }
            }
        };
        for at in way.into_iter().rev() {
            let of_span = place.below(at, &spans[at], roles[at]);
            places[at] = Some(of_span);
            place = of_span.within(&spans[at], roles[at]);
        }
    }
    places.into_iter().map(Option::unwrap_or_default).collect()
}

/// The runs in one trace.
fn runs_in(trace: &[usize], spans: &[Span], roles: &[Role], places: &[Place]) -> Vec<Run> {
    let is_call = |at: usize| {
        let Role::Call(call) = roles[at] else {
            return false;
        };
        let is_repeat = |outer: usize| match roles[outer] {
            Role::Call(around) => repeats((&spans[outer], around), (&spans[at], call)),
            _ => false,
        };
        !places[at].outer.is_some_and(is_repeat)
    };
    let is_top = |at: &usize| places[*at].top == Some(*at);
    let tops: Vec<usize> = trace.iter().copied().filter(is_top).collect();
    let number: HashMap<usize, usize> = tops.iter().copied().zip(0..).collect();
    let agents = match tops.is_empty() {
        true => vec![None],
        false => tops.into_iter().map(Some).collect(),
    };
    let lacks_spans = trace.iter().any(|at| places[*at].is_cut_off);
    let new = |agent| Run {
        agent,
        lacks_spans,
        ..Run::default()
    };
    let mut runs: Vec<Run> = agents.into_iter().map(new).collect();
    for at in trace.iter().copied() {
        let place = places[at];
        let run = match place.top {
            Some(top) => number.get(&top).copied(),
            // Nothing says whose work this is, unless there is only one agent.
            None => (number.is_empty() || (place.is_cut_off && runs.len() == 1)).then_some(0),
        };
        match run {
            _ if place.is_of_subagent => {
                runs[run.unwrap_or(0)].of_subagents += usize::from(is_call(at));
            }
            Some(run) => {
                runs[run].spans.push(at);
                runs[run].calls.extend(Some(at).filter(|at| is_call(*at)));
            }
            None => runs[0].outside += usize::from(is_call(at)),
        }
    }
    // Something else was traced.
    runs.retain(|run| run.agent.is_some() || !run.calls.is_empty() || run.of_subagents > 0);
    runs
}

/// Whether a call inside another one is the same call once more, as another library saw it.
fn repeats(outer: (&Span, &ToolCall), inner: (&Span, &ToolCall)) -> bool {
    let id = inner.0.call_id();
    let has_same_id = id.is_some() && id == outer.0.call_id();
    let is_same_tool = || match (outer.0.tool(outer.1), inner.0.tool(inner.1)) {
        (Some(outer), Some(inner)) => is_tool_over_mcp(outer, inner),
        _ => false,
    };
    let mut repeated = REPEATED_CALLS.iter();
    has_same_id
        || (inner.0.shows(MCP_CALL) && is_same_tool())
        || repeated.any(|(name, _)| *name == inner.0.name)
}

/// Whether an agent calls a tool of an MCP server by this name, which can have that of the server
/// in front, as in `mcp__shop__buy` or `shop.buy`.
fn is_tool_over_mcp(name: &str, tool: &str) -> bool {
    let server = name.strip_suffix(tool);
    server.is_some_and(|server| !server.ends_with(char::is_alphanumeric))
}
