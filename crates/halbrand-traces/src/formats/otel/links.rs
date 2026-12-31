//! How the spans of a file hang together, and what each of them is at its place.

use std::collections::{HashMap, HashSet};

use super::names::{
    Agent, Name, Sign, AGENTS, CHAINS, CONVERSATION, GRAPHS, KINDS, MCP_CALL, MODEL_CALLS, NOT_RUN,
    NO_TOOLS, NO_TOOL_CALLS, OF_SUBAGENT, OPERATION, OPERATIONS, SERVER, TOOL_CALLS,
};
use super::same::is_tool_over_mcp;
use super::span::Span;
use crate::trace::TraceError;

const SAME_IDS: &str = "several of its runs have the same ids, which happens if a program starts \
     with the same seed for random numbers each time. Write each run into a file of its own, and \
     say with {run} in the layout where the path numbers them";

/// What a span is, as far as it matters for a run.
#[derive(Clone, Copy)]
pub(super) enum Role<'a> {
    Agent(Agent),
    Call(Call<'a>),
    /// What a server recorded about the call of an agent, and the name of the tool.
    Record(Option<&'a str>),
    /// A step around others. The first one of a trace can be anything.
    Chain,
    /// A step around agents.
    Graph,
    /// It has questions, calls and agents right below it, so it does what an agent does.
    Loop,
    /// A graph that asks a model and calls tools, but that nothing marks as an agent.
    Subgraph,
    /// The topmost step around others, without an agent. The last one says how the run ended.
    Step,
    /// A question to a model.
    Question,
    /// Work of a kind that Halbrand does not know.
    Unknown(&'a str),
    /// It lost attributes, so it can have been anything.
    Unclear,
    Other,
}

/// The call of a tool.
#[derive(Clone, Copy)]
pub(super) struct Call<'a> {
    /// The name of the tool, if the span has it.
    pub tool: Option<&'a str>,
    /// The harness whose tools these are.
    pub tools: &'static str,
    /// Whether the agent asked for it, but it never ran.
    pub never_ran: bool,
}

impl<'a> Role<'a> {
    fn of(span: &Span<'a>) -> Self {
        let is_named = |names: &[Name], name: &str| names.iter().any(|(known, _)| *known == name);
        let shows_any = |signs: &[(Sign, &str)]| signs.iter().any(|(sign, _)| span.shows(*sign));
        if let Some(row) = TOOL_CALLS.iter().find(|row| span.shows(row.sign)) {
            let tool = span.tool(row);
            let is_beside = is_named(NO_TOOL_CALLS, span.name)
                || tool.is_some_and(|tool| is_named(NO_TOOLS, tool));
            return match is_beside {
                true => Self::Other,
                false if span.is_of_server && span.shows(MCP_CALL.0) => {
                    Self::Record(tool.or(Some("unknown")))
                }
                false => Self::Call(Call {
                    tool,
                    tools: row.tools,
                    never_ran: span.shows(NOT_RUN.0),
                }),
            };
        }
        let mut agents = AGENTS.iter();
        let agent = agents.find(|(sign, ..)| span.shows(*sign));
        let operation = span.text(OPERATION);
        let is_known = |name: &str| name.contains("memory") || is_named(OPERATIONS, name);
        match agent {
            _ if span.shows(SERVER.0) => Self::Record(None),
            Some((_, agent, _)) => Self::Agent(*agent),
            None if shows_any(CHAINS) => Self::Chain,
            None if shows_any(MODEL_CALLS) => Self::Question,
            None if operation.is_some_and(is_known) => Self::Other,
            None if span.has_lost_attributes && span.is_of_model() => Self::Question,
            None if span.has_lost_attributes && span.first(KINDS).is_none() => Self::Unclear,
            None => operation.map_or(Self::Other, Self::Unknown),
        }
    }

    /// Whether what stands inside is no work of what stands around it.
    fn is_closed(&self) -> bool {
        matches!(
            self,
            Self::Agent(_) | Self::Loop | Self::Subgraph | Self::Call(_)
        )
    }

    /// Whether only an agent does this.
    pub fn is_work(&self) -> bool {
        matches!(self, Self::Call(_) | Self::Question | Self::Unknown(_))
    }
}

/// A span that is not there, or that says nothing because it lost its attributes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Missing {
    pub id: u64,
    pub is_there: bool,
}

/// What stands above a span.
#[derive(Clone, Copy)]
enum Above {
    Nothing,
    /// The id of a span that is not there.
    Missing(u64),
    Span(usize),
}

/// Where a span stands among the others of its trace. It says nothing about what stands above a
/// missing span.
#[derive(Clone, Copy, Default)]
pub(super) struct Place {
    /// The topmost span above this one that is there.
    pub top: usize,
    /// The missing span above that one.
    pub below: Option<Missing>,
    /// The topmost agent around this span.
    pub agent: Option<usize>,
    /// Whether an agent stands around it that does more than to start others.
    pub is_in_agent: bool,
    /// The nearest call around it with no agent in between, also if a server recorded that one.
    pub call: Option<usize>,
    /// Whether a call stands around it, another program did it for an agent, or it was marked as the
    /// work of a subagent.
    pub is_apart: bool,
    /// Whether it belongs to a subagent, or stands inside a call.
    pub is_of_others: bool,
    /// The topmost step around it, if no agent stands around it.
    pub step: Option<usize>,
    /// The nearest span around it that another program asked for.
    pub request: Option<usize>,
    /// Whether something around it has no end, up to its topmost agent.
    pub is_open: bool,
}

impl Place {
    /// Whether it belongs to no agent.
    pub fn is_loose(&self) -> bool {
        self.agent.is_none() && !self.is_of_others
    }

    /// The place of a span right below the one at this place.
    fn inside(self, at: usize, role: &Role, span: &Span) -> Self {
        let is_call = matches!(role, Role::Call(_) | Role::Record(_));
        let step = matches!(role, Role::Step).then_some(at);
        let request = span.is_from_outside().then_some(at);
        Self {
            is_in_agent: self.is_in_agent || matches!(role, Role::Agent(Agent::Worker)),
            call: match role {
                Role::Agent(_) => None,
                _ if is_call => Some(at),
                _ => self.call,
            },
            is_apart: self.is_apart || is_call,
            is_of_others: self.is_of_others || is_call,
            step: self.step.or(step),
            request: request.or(self.request),
            is_open: self.is_open || (span.end.is_none() && !role.is_work()),
            ..self
        }
    }
}

/// Where a time comes from: the program, and the request that it answered if nothing says which of
/// its instances did that. Two of them can run on machines with different clocks.
pub(super) type Clock = (usize, Option<usize>);
/// A time by its clock, if it is known.
pub(super) type Moment = Option<(Clock, u64)>;

/// What a span holds.
#[derive(Clone, Copy, Default)]
struct Holds {
    agent: bool,
    subgraph: bool,
    question: bool,
    call: bool,
    /// A step of a graph that is marked as an agent.
    marked: bool,
}

impl Holds {
    fn add(&mut self, other: Self) {
        self.agent |= other.agent;
        self.subgraph |= other.subgraph;
        self.question |= other.question;
        self.call |= other.call;
        self.marked |= other.marked;
    }
}

/// The spans of a file, and how they hang together.
pub(super) struct Links<'s, 'a> {
    pub spans: &'s [Span<'a>],
    /// The spans of each trace, without copies.
    pub traces: Vec<Vec<usize>>,
    pub roles: Vec<Role<'a>>,
    pub places: Vec<Place>,
    /// The conversation that each span belongs to, if all work in its trace names one.
    pub conversations: Vec<Option<&'a str>>,
    /// Whether each span stands in a step of a graph, with no call and no other agent in between.
    pub is_in_graph: Vec<bool>,
    above: Vec<Above>,
    /// Every span after the one above it.
    order: Vec<usize>,
}

impl<'s, 'a> Links<'s, 'a> {
    pub fn new(spans: &'s [Span<'a>]) -> Result<Self, TraceError> {
        // Of a span that is there several times, the first one that has ended counts.
        let mut at_id: HashMap<(u128, u64), usize> = HashMap::new();
        for (at, span) in spans.iter().enumerate() {
            let kept = at_id.entry((span.trace, span.id)).or_insert(at);
            let starts = spans[*kept].start.zip(span.start);
            if starts.is_some_and(|(one, other)| one != other) {
                return Err(SAME_IDS.to_owned().into());
            }
            if spans[*kept].end.is_none() && span.end.is_some() {
                *kept = at;
            }
        }
        let mut traces: Vec<Vec<usize>> = Vec::new();
        let mut trace_of: HashMap<u128, usize> = HashMap::new();
        let mut roles = vec![Role::Other; spans.len()];
        for (at, span) in spans.iter().enumerate() {
            if at_id[&(span.trace, span.id)] != at {
                continue;
            }
            roles[at] = Role::of(span);
            let trace = *trace_of.entry(span.trace).or_insert(traces.len());
            if trace == traces.len() {
                traces.push(Vec::new());
            }
            traces[trace].push(at);
        }
        let above = spans.iter().map(|span| match span.parent {
            None => Above::Nothing,
            Some(parent) => match at_id.get(&(span.trace, parent)) {
                Some(at) => Above::Span(*at),
                None => Above::Missing(parent),
            },
        });
        let mut links = Self {
            spans,
            traces,
            roles,
            places: vec![Place::default(); spans.len()],
            conversations: vec![None; spans.len()],
            is_in_graph: vec![false; spans.len()],
            above: above.collect(),
            order: Vec::with_capacity(spans.len()),
        };
        links.sort();
        links.settle_roles();
        let settled = links.roles.clone();
        links.find_places();
        let jobs = links.find_conversations(&settled);
        links.roles = settled;
        jobs.into_iter()
            .for_each(|at| links.roles[at] = Role::Other);
        links.find_places();
        links.mark_calls_around_invalid_ones();
        Ok(links)
    }

    /// Finds an order in which every span comes after the one above it. Spans that stand above each
    /// other in a circle have no first one, so one of them counts as missing.
    fn sort(&mut self) {
        let mut was_on_way = vec![false; self.spans.len()];
        let mut is_sorted = vec![false; self.spans.len()];
        for start in 0..self.spans.len() {
            let mut way = Vec::new();
            let mut next = Above::Span(start);
            while let Above::Span(at) = next {
                if was_on_way[at] {
                    if let (false, Some(last)) = (is_sorted[at], way.last()) {
                        self.above[*last] = Above::Missing(self.spans[at].id);
                    }
                    break;
                }
                was_on_way[at] = true;
                way.push(at);
                next = self.above[at];
            }
            for at in way.into_iter().rev() {
                is_sorted[at] = true;
                self.order.push(at);
            }
        }
    }

    /// Settles what depends on the spans around each one and right inside it.
    fn settle_roles(&mut self) {
        let is_step = |links: &Self, at: usize| {
            let role = links.roles[at];
            links.spans[at].is_written_by(GRAPHS) && matches!(role, Role::Agent(_) | Role::Chain)
        };
        for at in self.order.iter().copied() {
            if let Above::Span(above) = self.above[at] {
                let is_open = self.is_in_graph[above] && !self.roles[above].is_closed();
                self.is_in_graph[at] = is_open || is_step(self, above);
            }
        }
        // What each span is the parent of, and what stands in it with no agent and no call in between.
        let mut below = vec![Holds::default(); self.spans.len()];
        let mut inside = below.clone();
        for at in self.order.iter().copied().rev() {
            let within = inside[at];
            let is_step = is_step(self, at);
            let is_agent = matches!(self.roles[at], Role::Agent(_));
            let is_marked = is_step && (is_agent || within.marked);
            let asks_and_calls = |holds: Holds| holds.question && holds.call;
            let is_first = self.spans[at].parent.is_none() || self.spans[at].has_remote_parent;
            let role = match self.roles[at] {
                _ if is_step && self.is_in_graph[at] => Role::Other,
                _ if is_step && within.agent && asks_and_calls(within) => {
                    Role::Agent(Agent::Worker)
                }
                _ if is_step && within.agent => Role::Graph,
                _ if is_marked => Role::Agent(Agent::Worker),
                // Such as the span of the program that asked for the agent.
                Role::Agent(_)
                    if (within.agent || within.subgraph) && !within.question && !within.call =>
                {
                    Role::Agent(Agent::Runner)
                }
                Role::Other | Role::Chain if below[at].agent && asks_and_calls(below[at]) => {
                    Role::Loop
                }
                Role::Chain if within.agent => Role::Graph,
                Role::Chain if is_first && within.question => Role::Chain,
                Role::Chain if is_step && asks_and_calls(within) => Role::Subgraph,
                Role::Chain => Role::Step,
                role => role,
            };
            self.roles[at] = role;
            let Above::Span(above) = self.above[at] else {
                continue;
            };
            if let (Role::Record(None), Role::Call(call)) = (self.roles[above], role) {
                self.roles[above] = Role::Record(call.tool);
            }
            let this = Holds {
                agent: matches!(role, Role::Agent(_) | Role::Loop),
                subgraph: matches!(role, Role::Subgraph),
                question: matches!(role, Role::Question | Role::Unknown(_)),
                call: matches!(role, Role::Call(_)),
                marked: is_marked,
            };
            below[above].add(this);
            below[above].agent |= matches!(role, Role::Graph);
            inside[above].add(this);
            if !role.is_closed() {
                inside[above].add(within);
            }
        }
    }

    /// Finds the place of each span, and what a chain is there.
    fn find_places(&mut self) {
        for at in self.order.iter().copied() {
            let first = |below: Option<(u64, bool)>| Place {
                top: at,
                below: below.map(|(id, is_there)| Missing { id, is_there }),
                ..Place::default()
            };
            let mut place = match self.above[at] {
                Above::Nothing => first(None),
                Above::Missing(id) => first(Some((id, false))),
                Above::Span(above) => match (&self.roles[above], self.places[above]) {
                    (Role::Unclear, place) if place.is_loose() => {
                        first(Some((self.spans[above].id, true)))
                    }
                    (role, place) => place.inside(above, role, &self.spans[above]),
                },
            };
            let span = &self.spans[at];
            place.is_apart |= place.is_in_agent && span.is_from_outside();
            self.roles[at] = match self.roles[at] {
                Role::Loop if !place.is_in_agent => Role::Agent(Agent::Worker),
                Role::Subgraph if place.is_in_agent || place.top == at => Role::Agent(Agent::First),
                Role::Graph if place.is_loose() => Role::Agent(Agent::Runner),
                Role::Chain if place.is_loose() => Role::Agent(Agent::First),
                Role::Step | Role::Subgraph if place.is_loose() && place.step.is_none() => {
                    Role::Step
                }
                Role::Loop | Role::Subgraph | Role::Graph | Role::Chain | Role::Step => Role::Other,
                role => role,
            };
            match self.roles[at] {
                Role::Agent(_) if place.is_loose() => {
                    place.agent = Some(at);
                    place.is_open = false;
                }
                Role::Agent(_) => place.is_of_others |= place.is_in_agent,
                Role::Call(_) => {
                    let mut marks = OF_SUBAGENT.iter();
                    let is_marked =
                        marks.any(|(sign, mark, _)| span.shows(*sign) && span.text(mark).is_some());
                    place.is_apart |= is_marked;
                    place.is_of_others |= is_marked;
                }
                _ => {}
            }
            self.places[at] = place;
        }
    }

    /// Finds the traces in which all work names a conversation with the same attribute. The topmost
    /// name counts for everything below it. Gives the steps that only stand around several of them,
    /// as those of a job do that starts one after the other.
    fn find_conversations(&mut self, settled: &[Role]) -> Vec<usize> {
        let mut jobs = Vec::new();
        let mut traces: Vec<&Vec<usize>> = self.traces.iter().collect();
        for (name, _) in CONVERSATION {
            let mut named: Vec<Option<&str>> = vec![None; self.spans.len()];
            for at in self.order.iter().copied() {
                let above = match self.above[at] {
                    Above::Span(above) => named[above],
                    _ => None,
                };
                named[at] = above.or_else(|| self.spans[at].text(name));
            }
            // The conversations inside each span. If there are several, there is no name.
            let mut inside: Vec<Option<Option<&str>>> = vec![None; self.spans.len()];
            let join = |all: &mut Option<Option<&'a str>>, one: Option<Option<&'a str>>| match all {
                Some(all) if one.is_some_and(|one| one != *all) => *all = None,
                Some(_) => {}
                None => *all = one,
            };
            for at in self.order.iter().copied().rev() {
                if !self.places[at].is_of_others {
                    join(&mut inside[at], named[at].map(Some));
                }
                if let Above::Span(above) = self.above[at] {
                    let of_this = inside[at];
                    join(&mut inside[above], of_this);
                }
            }
            let conversation = |at: usize| named[at].or(inside[at].flatten());
            let is_beside = |at: usize| {
                let place = self.places[at];
                !place.is_in_agent && !place.is_of_others
            };
            let is_work = |at: usize| {
                let role = &self.roles[at];
                is_beside(at) && (role.is_work() || matches!(role, Role::Agent(Agent::Worker)))
            };
            let is_undecided =
                |at: usize| matches!(settled[at], Role::Chain | Role::Step | Role::Subgraph);
            let is_step = |at: usize| {
                let is_agent = matches!(settled[at], Role::Agent(_) | Role::Graph);
                is_beside(at) && (is_agent || is_undecided(at))
            };
            traces.retain(|trace| {
                let mut work = trace.iter().filter(|at| is_work(**at)).peekable();
                if work.peek().is_none() || work.any(|at| conversation(*at).is_none()) {
                    return true;
                }
                let all = trace.iter().filter(|at| is_work(**at) || is_step(**at));
                let all: HashSet<&str> = all.filter_map(|at| conversation(*at)).collect();
                let only = all.iter().copied().next().filter(|_| all.len() == 1);
                for at in trace.iter().copied() {
                    self.conversations[at] = only.or(conversation(at));
                    if is_undecided(at) && inside[at] == Some(None) {
                        jobs.push(at);
                    }
                }
                false
            });
        }
        jobs
    }

    /// If a call never ran because its arguments were not valid, what another library wrote around
    /// it is the same call.
    fn mark_calls_around_invalid_ones(&mut self) {
        for at in self.order.iter().copied().rev() {
            let around = self.places[at]
                .call
                .map(|around| (around, self.roles[around]));
            if let (Role::Call(call), Some((around, Role::Call(outer)))) = (self.roles[at], around)
            {
                if call.never_ran && call.tool == outer.tool {
                    self.roles[around] = Role::Call(Call {
                        never_ran: true,
                        ..outer
                    });
                }
            }
        }
    }

    /// Whether a client of MCP recorded this call.
    pub fn is_of_client(&self, at: usize) -> bool {
        self.spans[at].is_of_client && self.spans[at].shows(MCP_CALL.0)
    }

    /// Whether this is a call that the one right around it does not stand for as well.
    pub fn is_another_call(&self, at: usize) -> bool {
        let Role::Call(call) = self.roles[at] else {
            return false;
        };
        let around = self.places[at].call.and_then(|at| self.tool(at));
        !around
            .zip(call.tool)
            .is_some_and(|(around, tool)| is_tool_over_mcp(around, tool))
    }

    /// The tool of a call, whoever recorded it.
    pub fn tool(&self, at: usize) -> Option<&'a str> {
        match self.roles[at] {
            Role::Call(call) => call.tool,
            Role::Record(tool) => tool,
            _ => None,
        }
    }

    /// When a span began and ended. What is not known counts as the first or the last moment.
    pub fn period(&self, at: usize) -> (u64, u64) {
        let span = &self.spans[at];
        (span.start.unwrap_or(0), span.end.unwrap_or(u64::MAX))
    }

    pub fn clock(&self, at: usize) -> Clock {
        let span = &self.spans[at];
        let request = span.is_from_outside().then_some(at);
        let request = request.or(self.places[at].request);
        (span.program, request.filter(|_| !span.names_instance))
    }

    /// When a span began.
    pub fn moment(&self, at: usize) -> Moment {
        let start = self.spans[at].start;
        start.map(|start| (self.clock(at), start))
    }

    /// The request or the step that a span without an agent around it belongs to.
    pub fn step(&self, at: usize) -> Option<usize> {
        let place = &self.places[at];
        place.request.or(place.step).or(match self.above[at] {
            Above::Span(above) => Some(above),
            _ => None,
        })
    }

    /// Whether another program asked for all that hangs together with this span.
    pub fn is_from_outside(&self, at: usize) -> bool {
        self.spans[self.places[at].top].is_from_outside()
    }

    /// Whether no other of these spans stands right above this one.
    pub fn is_first_of_conversation(&self, at: usize) -> bool {
        match self.above[at] {
            Above::Span(above) => self.conversations[above] != self.conversations[at],
            _ => true,
        }
    }
}
