//! Finds the runs of agents among the spans of a file, and which calls each of them made.

use std::collections::HashMap;

use super::names::{
    Agent, Sign, AGENTS, MCP_CALLS, NO_TOOLS, NO_TOOL_CALLS, OF_SUBAGENT, REPEATED_CALLS,
    STARTS_SUBAGENT, TOOL_CALLS, TRACE_OF_SUBAGENT,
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
pub(super) enum Role<'a> {
    Agent(Agent),
    Call(Call<'a>),
    Other,
}

/// The call of a tool, with all that is compared with other spans. A span can have any number of
/// attributes, so nobody should look for them once more for each span below it.
#[derive(Clone, Copy)]
pub(super) struct Call<'a> {
    /// The name of the tool, if the span has it.
    pub tool: Option<&'a str>,
    /// The harness whose tools these are.
    pub tools: &'static str,
    id: Option<&'a str>,
    written_by: Option<&'a str>,
    repeats: Repeats,
    is_of_subagent: bool,
    /// Whether what stands below it is the work of a subagent.
    starts_subagent: bool,
}

/// Whether a call can be the one right around it once more, as another library saw it.
#[derive(Clone, Copy)]
enum Repeats {
    Always,
    IfSameTool,
    /// By its id. If one of the two has none, by its tool, but only if another library wrote it.
    IfSameCall,
}

impl<'a> Role<'a> {
    pub fn of(span: &Span<'a>) -> Self {
        let is_named = |names: &[(&str, &str)], name| names.iter().any(|(known, _)| *known == name);
        let shows_any = |signs: &[(Sign, &str)]| signs.iter().any(|(sign, _)| span.shows(*sign));
        let Some(row) = TOOL_CALLS.iter().find(|row| span.shows(row.sign)) else {
            let mut agents = AGENTS.iter();
            let agent = agents.find(|(sign, ..)| span.shows(*sign));
            return agent.map_or(Self::Other, |(_, agent, _)| Self::Agent(*agent));
        };
        let tool = span.tool(row);
        if is_named(NO_TOOL_CALLS, span.name) || tool.is_some_and(|tool| is_named(NO_TOOLS, tool)) {
            return Self::Other;
        }
        let mut starting = STARTS_SUBAGENT.iter();
        Self::Call(Call {
            tool,
            tools: row.tools,
            id: span.call_id(),
            written_by: span.written_by,
            repeats: if shows_any(REPEATED_CALLS) {
                Repeats::Always
            } else if shows_any(MCP_CALLS) {
                Repeats::IfSameTool
            } else {
                Repeats::IfSameCall
            },
            is_of_subagent: span.first(OF_SUBAGENT).is_some(),
            starts_subagent: starting.any(|(sign, tools, _)| {
                span.shows(*sign) && tool.is_some_and(|tool| tools.contains(&tool))
            }),
        })
    }
}

impl Call<'_> {
    /// Whether this call inside another one is the same call once more.
    fn repeats(&self, outer: &Self) -> bool {
        let ids = outer.id.zip(self.id);
        let tools = outer.tool.zip(self.tool);
        let libraries = outer.written_by.zip(self.written_by);
        ids.is_some_and(|(outer, id)| outer == id)
            || match self.repeats {
                Repeats::Always => true,
                Repeats::IfSameTool => {
                    tools.is_some_and(|(outer, tool)| is_tool_over_mcp(outer, tool))
                }
                Repeats::IfSameCall => {
                    ids.is_none()
                        && tools.is_some_and(|(outer, tool)| outer == tool)
                        && libraries.is_some_and(|(outer, library)| outer != library)
                }
            }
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
    fn below(self, at: usize, role: Role) -> Self {
        match role {
            Role::Agent(agent) => {
                let is_of_subagent = self.is_of_subagent || self.is_in_agent;
                Self {
                    top: self.top.or((!is_of_subagent).then_some(at)),
                    nearest: Some(at),
                    outer: self.nearest,
                    is_in_agent: agent == Agent::Agent,
                    is_of_subagent,
                    ..self
                }
            }
            // Only an agent calls a tool, also if its own span is not there.
            Role::Call(call) => Self {
                nearest: Some(at),
                outer: self.nearest,
                is_in_agent: true,
                is_of_subagent: self.is_of_subagent || call.is_of_subagent,
                ..self
            },
            Role::Other => Self {
                outer: None,
                ..self
            },
        }
    }

    /// The same for what a call leads to, which can be the work of a subagent.
    fn within(self, role: Role) -> Self {
        let starts_subagent = matches!(role, Role::Call(call) if call.starts_subagent);
        Self {
            is_of_subagent: self.is_of_subagent || starts_subagent,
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
/// agent is a run with everything below it, unless it stands below a call. Without such a span, all
/// calls of the trace are one run.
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
    let roles = with_runners(roles, &places(roles, &parents));
    let places = places(&roles, &parents);

    let is_of_subagent = |trace: &Vec<usize>| {
        let mut spans = trace.iter().map(|at| &spans[*at]);
        spans.any(|span| span.first(TRACE_OF_SUBAGENT).is_some())
    };
    let (of_subagents, own): (Vec<_>, Vec<_>) = traces.into_iter().partition(is_of_subagent);
    let runs_in = |trace: Vec<usize>| runs_in(&trace, &roles, &places);
    let of_subagents = of_subagents.into_iter().flat_map(runs_in);
    let of_subagents = of_subagents.map(|run| run.calls.len() + run.of_subagents + run.outside);
    let of_subagents = of_subagents.sum();
    (own.into_iter().flat_map(runs_in).collect(), of_subagents)
}

/// Turns the agents into runners that called no tool and only stand around other agents, such as a
/// crew, a pipeline or the span of the program that asked for the agent.
fn with_runners<'a>(roles: &[Role<'a>], places: &[Place]) -> Vec<Role<'a>> {
    let mut only_around: HashMap<usize, bool> = HashMap::new();
    for (role, place) in roles.iter().zip(places) {
        if let Some(outer) = place.outer {
            *only_around.entry(outer).or_insert(true) &= matches!(role, Role::Agent(_));
        }
    }
    let roles = roles.iter().enumerate().map(|(at, role)| match role {
        Role::Agent(_) if only_around.get(&at) == Some(&true) => Role::Agent(Agent::Runner),
        _ => *role,
    });
    roles.collect()
}

/// Follows the parents of each span, without going any way twice.
fn places(roles: &[Role], parents: &[Parent]) -> Vec<Place> {
    let mut places: Vec<Option<Place>> = vec![None; roles.len()];
    let mut was_on_way = vec![false; roles.len()];
    for start in 0..roles.len() {
        let mut way = Vec::new();
        let mut next = Parent::Span(start);
        let mut place = loop {
            match next {
                Parent::Nothing => break Place::default(),
                Parent::Span(at) => match places[at] {
                    Some(place) => break place.within(roles[at]),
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
                        let role = roles[root];
                        Place::default().below(root, role).within(role)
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
            let of_span = place.below(at, roles[at]);
            places[at] = Some(of_span);
            place = of_span.within(roles[at]);
        }
    }
    places.into_iter().map(Option::unwrap_or_default).collect()
}

/// The runs in one trace.
fn runs_in(trace: &[usize], roles: &[Role], places: &[Place]) -> Vec<Run> {
    let is_call = |at: usize| match (roles[at], places[at].outer.map(|outer| roles[outer])) {
        (Role::Call(call), Some(Role::Call(outer))) => !call.repeats(&outer),
        (role, _) => matches!(role, Role::Call(_)),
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

/// Whether an agent calls a tool of an MCP server by this name. It can have that of the server in
/// front, as in `mcp__shop__buy`. Only letters and digits are compared, because programs change the
/// rest: `admin.tools.list` becomes `admin_tools_list`, and `getUser` becomes `get_user`.
fn is_tool_over_mcp(name: &str, tool: &str) -> bool {
    let is_plain = |c: &char| c.is_ascii_alphanumeric();
    let mut name = name.chars().rev();
    let mut tool = tool.chars().rev().filter(is_plain);
    let is_end = tool.all(|c| {
        let of_name = name.find(is_plain);
        of_name.is_some_and(|other| other.eq_ignore_ascii_case(&c))
    });
    is_end && !name.next().is_some_and(|before| is_plain(&before))
}
