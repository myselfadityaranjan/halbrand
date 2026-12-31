//! How the spans of a file hang together, and what each of them is at its place.

use std::collections::{HashMap, HashSet};

use super::names::{
    Name, AGENTS, ANY_MCP_TOOL, CHAINS, CONVERSATION, KINDS, MARKS_BY_NAME, MCP_CALL, MEMBERS,
    MODEL_CALLS, NOT_RUN, NO_TOOL_CALLS, OF_SUBAGENT, OPERATION, OPERATIONS, TOOL_CALLS,
    TRACE_OF_SUBAGENT,
};
use super::span::Span;
use crate::trace::TraceError;

const SAME_IDS: &str = "several of its runs have the same ids, which happens if a program starts \
     with the same seed for random numbers each time. Write each run into a file of its own, and \
     say with {run} in the layout where the path numbers them";
const LACKS_SPANS: &str = "a span of its trace is missing or has no end, so calls can be missing \
     as well. The program was stopped, its last spans were not sent, or something left them out. \
     End the program so that all spans are sent, and export all spans of the trace";
const LACKS_ATTRIBUTES: &str = "a span lost attributes, so nothing says whether it was a call, an \
     agent or something else. Raise OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT";

/// What a span is, as far as it matters for a run.
#[derive(Clone, Copy)]
pub(super) enum Role<'a> {
    /// An agent, or something that starts agents.
    Agent,
    /// An agent that always works for a team or a conversation.
    Member,
    /// A step around others. The topmost one is an agent if it asks a model.
    Chain,
    Call(Call<'a>),
    /// What a server recorded about the call of an agent, and the name of the tool.
    Record(Option<&'a str>),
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
        if let Some(row) = TOOL_CALLS.iter().find(|row| span.shows(row.sign)) {
            let tool = span.tool(row);
            return match span.is_of_server {
                _ if is_named(NO_TOOL_CALLS, span.name) => Self::Other,
                true => Self::Record(tool),
                false => Self::Call(Call {
                    tool,
                    tools: row.tools,
                    never_ran: span.shows_any(NOT_RUN),
                }),
            };
        }
        let is_marked_by_name = span.written_by == Some(MARKS_BY_NAME.0);
        let operation = span.text(OPERATION);
        let is_known = |name: &str| name.contains("memory") || is_named(OPERATIONS, name);
        match operation {
            _ if span.shows_any(MEMBERS) => Self::Member,
            _ if span.shows_any(AGENTS) && is_marked_by_name => Self::Chain,
            _ if span.shows_any(AGENTS) => Self::Agent,
            _ if span.shows_any(CHAINS) => Self::Chain,
            _ if span.shows_any(MODEL_CALLS) => Self::Question,
            Some(name) if !is_known(name) => Self::Unknown(name),
            None if span.has_lost_attributes && span.is_of_model() => Self::Question,
            None if span.has_lost_attributes && span.first(KINDS).is_none() => Self::Unclear,
            _ => Self::Other,
        }
    }

    const fn is_agent(&self) -> bool {
        matches!(self, Self::Agent | Self::Member)
    }

    pub const fn is_question(&self) -> bool {
        matches!(self, Self::Question | Self::Unknown(_))
    }

    const fn is_call(&self) -> bool {
        matches!(self, Self::Call(_) | Self::Record(_))
    }

    /// Whether only an agent does this. A call that never ran is left out.
    pub const fn is_work(&self) -> bool {
        let is_ran = matches!(
            self,
            Self::Call(Call {
                never_ran: false,
                ..
            })
        );
        is_ran || self.is_question()
    }
}

/// Where a span stands among the others of its trace.
#[derive(Clone, Copy, Default)]
pub(super) struct Place<'a> {
    /// The topmost agent around this span, or the span itself if it is that one.
    pub run: Option<usize>,
    /// The nearest agent around it, if no call stands in between.
    pub agent: Option<usize>,
    /// The outermost call around it. A span that a subagent marked as its own stands in itself.
    pub call: Option<usize>,
    /// The conversation that it names, or the nearest span around it.
    pub conversation: Option<&'a str>,
}

/// The spans of one trace.
#[derive(Default)]
pub(super) struct Trace {
    /// Each comes after the one above it.
    pub spans: Vec<usize>,
    /// Why nothing proves which calls were made in it.
    pub defect: Option<&'static str>,
    pub is_of_subagent: bool,
}

/// The spans of a file, and how they hang together.
pub(super) struct Tree<'s, 'a> {
    pub spans: &'s [Span<'a>],
    pub traces: Vec<Trace>,
    pub roles: Vec<Role<'a>>,
    pub places: Vec<Place<'a>>,
}

impl<'s, 'a> Tree<'s, 'a> {
    pub fn new(spans: &'s [Span<'a>]) -> Result<Self, TraceError> {
        let at_id = without_copies(spans)?;
        let above = spans.iter().map(|span| {
            let parent = span.parent?;
            at_id.get(&(span.trace, parent)).copied()
        });
        let mut above = Vec::from_iter(above);
        let mut order = sorted(&mut above);
        order.retain(|at| at_id[&(spans[*at].trace, spans[*at].id)] == *at);

        let mut tree = Self {
            spans,
            traces: Vec::new(),
            roles: spans.iter().map(Role::of).collect(),
            places: vec![Place::default(); spans.len()],
        };
        let mut trace_of: HashMap<u128, usize> = HashMap::new();
        for at in order.iter().copied() {
            let number = *trace_of.entry(spans[at].trace).or_insert(tree.traces.len());
            if number == tree.traces.len() {
                tree.traces.push(Trace::default());
            }
            let defect = tree.defect(at, above[at]);
            let trace = &mut tree.traces[number];
            trace.spans.push(at);
            trace.defect = trace.defect.or(defect);
            trace.is_of_subagent |= spans[at].first(TRACE_OF_SUBAGENT).is_some();
        }
        tree.find_places(&order, &above);
        tree.find_lost_links(&above);
        Ok(tree)
    }

    /// Looks for work of another program whose request is missing. It can be the only sign of a call.
    /// A run can stand below a program that is not in the file, together with all beside it.
    fn find_lost_links(&mut self, above: &[Option<usize>]) {
        for trace in &mut self.traces {
            let (mut tops, mut with_agent) = (HashMap::new(), HashSet::new());
            for at in trace.spans.iter().copied() {
                let top = above[at].map_or(at, |above| tops[&above]);
                tops.insert(at, top);
                if self.places[at].run == Some(at) {
                    with_agent.insert(self.spans[top].parent);
                }
            }
            let mut parents = trace.spans.iter().filter(|at| above[**at].is_none());
            let mut parents = parents.by_ref().map(|at| self.spans[*at].parent).peekable();
            if with_agent.is_empty() {
                with_agent.extend(parents.peek());
            }
            if parents.any(|parent| parent.is_some() && !with_agent.contains(&parent)) {
                trace.defect = trace.defect.or(Some(LACKS_SPANS));
            }
        }
    }

    fn defect(&self, at: usize, above: Option<usize>) -> Option<&'static str> {
        let span = &self.spans[at];
        let lacks_parent = span.parent.is_some() && above.is_none() && !span.is_from_outside;
        match self.roles[at] {
            _ if lacks_parent || span.end.is_none() => Some(LACKS_SPANS),
            Role::Unclear => Some(LACKS_ATTRIBUTES),
            _ => None,
        }
    }

    /// Finds the place of each span, and which of the steps are agents.
    fn find_places(&mut self, order: &[usize], above: &[Option<usize>]) {
        // Whether an agent or a question to a model stands in a span, with no call in between.
        let mut asks = vec![false; self.spans.len()];
        for at in order.iter().copied().rev() {
            let role = &self.roles[at];
            asks[at] |= role.is_agent() || role.is_question();
            if let Some(above) = above[at].filter(|_| !role.is_call()) {
                asks[above] |= asks[at];
            }
        }
        for at in order.iter().copied() {
            let span = &self.spans[at];
            let mut place = above[at].map_or_else(Place::default, |above| self.inside(above));
            if let Some((_, conversation)) = span.first(CONVERSATION) {
                place.conversation = Some(conversation);
            }
            let is_agent = match self.roles[at] {
                Role::Chain => asks[at],
                role => role.is_agent(),
            };
            if is_agent && place.call.is_none() {
                place.run = place.run.or(Some(at));
            }
            let mut marks = OF_SUBAGENT.iter();
            if marks.any(|(sign, mark, _)| span.shows(*sign) && span.text(mark).is_some()) {
                place.call = place.call.or(Some(at));
            }
            if let Some(outer) = place.call.filter(|_| self.is_of_mcp(at)) {
                self.name_after(outer, at);
            }
            self.places[at] = place;
        }
    }

    /// The place of a span right below this one.
    fn inside(&self, above: usize) -> Place<'a> {
        let place = self.places[above];
        Place {
            agent: match self.is_agent(above) {
                true => Some(above),
                false => place.agent,
            },
            call: place.call.or(self.roles[above].is_call().then_some(above)),
            ..place
        }
    }

    /// Gives a call that can be of any tool of MCP the name that a client or a server recorded in it.
    fn name_after(&mut self, call: usize, record: usize) {
        let name = self.tool(record);
        if let Role::Call(call) = &mut self.roles[call] {
            if call.tool == Some(ANY_MCP_TOOL.0) {
                call.tool = name.or(call.tool);
            }
        }
    }

    pub fn is_agent(&self, at: usize) -> bool {
        self.roles[at].is_agent() || self.places[at].run == Some(at)
    }

    /// Whether a client or a server of MCP recorded this, and not the agent.
    pub fn is_of_mcp(&self, at: usize) -> bool {
        self.spans[at].is_from_mcp || self.spans[at].shows(MCP_CALL.0)
    }

    /// The tool of a call, whoever recorded it.
    pub fn tool(&self, at: usize) -> Option<&'a str> {
        match self.roles[at] {
            Role::Call(call) => call.tool,
            Role::Record(tool) => tool,
            _ => None,
        }
    }
}

/// The place of each span by its ids. A span can be there several times, if an exporter sent it once
/// more. The first one that has ended counts.
fn without_copies(spans: &[Span]) -> Result<HashMap<(u128, u64), usize>, TraceError> {
    let mut at_id: HashMap<(u128, u64), usize> = HashMap::new();
    for (at, span) in spans.iter().enumerate() {
        let kept = at_id.entry((span.trace, span.id)).or_insert(at);
        if spans[*kept].start != span.start {
            return Err(SAME_IDS.to_owned().into());
        }
        if spans[*kept].end.is_none() && span.end.is_some() {
            *kept = at;
        }
    }
    Ok(at_id)
}

/// Finds an order in which every span comes after the one above it. Spans that stand above each other
/// in a circle have no first one, so one of them loses what is above it.
fn sorted(above: &mut [Option<usize>]) -> Vec<usize> {
    let mut was_on_way = vec![false; above.len()];
    let mut order = Vec::with_capacity(above.len());
    for start in 0..above.len() {
        let mut way: Vec<usize> = Vec::new();
        let mut next = Some(start);
        while let Some(at) = next.filter(|at| !was_on_way[*at]) {
            was_on_way[at] = true;
            way.push(at);
            next = above[at];
        }
        if let Some(last) = way
            .last()
            .filter(|_| next.is_some_and(|at| way.contains(&at)))
        {
            above[*last] = None;
        }
        order.extend(way.into_iter().rev());
    }
    order
}
