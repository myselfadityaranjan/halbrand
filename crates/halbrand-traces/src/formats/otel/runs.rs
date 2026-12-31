//! Finds the runs of agents among the spans of a file, and which calls each of them made.

use std::collections::{HashMap, HashSet};
use std::mem;

use super::names::{
    Agent, Name, Sign, AGENTS, AGENT_NAME, CHAINS, CONVERSATION, LONGEST_NAME, MCP_CALL, MCP_CALLS,
    MODEL_CALLS, NO_TOOLS, NO_TOOL_CALLS, OF_SUBAGENT, OPERATION, OPERATIONS, REPEATED_CALLS,
    STARTS_SUBAGENT, TOOL_CALLS, TRACE_OF_SUBAGENT,
};
use super::span::Span;
use crate::trace::TraceError;

const SAME_IDS: &str = "several of its runs have the same ids, which happens if a program starts \
     with the same seed for random numbers each time. Write each run into a file of its own, and \
     say with {run} in the layout where the path numbers them";

/// What was found in a file.
pub(super) struct Found<'a> {
    /// In the order in which their traces begin in the file.
    pub runs: Vec<Run>,
    /// What each span is.
    pub roles: Vec<Role<'a>>,
    /// How many calls were made in traces of subagents, which are no runs.
    pub of_subagents: usize,
    /// How many calls belong to no agent.
    pub outside: usize,
    /// How many traces hold only one question to a model that a server passed on.
    pub questions: usize,
}

/// One run, as places in the list of spans.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Run {
    /// The span of its agent, if there is one.
    pub agent: Option<usize>,
    /// The calls that the agent made itself, in the order of the file.
    pub calls: Vec<usize>,
    /// How many calls its subagents made.
    pub of_subagents: usize,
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
    /// A step around others. As soon as these are known, it is a runner, a step or nothing special.
    Chain,
    /// The topmost step around others, without an agent. The last one says how the run ended.
    Step,
    /// A question to a model that something else asked. A program that writes nothing around its
    /// questions writes nothing around its runs either.
    Model,
    /// Work of a kind that Halbrand does not know.
    Unknown(&'a str),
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
    /// Whether it stands below another call, with no agent in between. That depends on its place.
    pub is_nested: bool,
    id: Option<&'a str>,
    written_by: Option<&'a str>,
    repeats: Repeats,
    is_of_subagent: bool,
    is_over_mcp: bool,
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
        let is_named = |names: &[Name], name: &str| names.iter().any(|(known, _)| *known == name);
        let shows_any = |signs: &[(Sign, &str)]| signs.iter().any(|(sign, _)| span.shows(*sign));
        let Some(row) = TOOL_CALLS.iter().find(|row| span.shows(row.sign)) else {
            let mut agents = AGENTS.iter();
            let agent = agents.find(|(sign, ..)| span.shows(*sign));
            let is_known = |name: &str| name.contains("memory") || is_named(OPERATIONS, name);
            let unknown = span.text(OPERATION).filter(|name| !is_known(name));
            return match agent {
                Some((_, agent, _)) => Self::Agent(*agent),
                None if shows_any(CHAINS) => Self::Chain,
                None if span.parent.is_some() && shows_any(MODEL_CALLS) => Self::Model,
                None => unknown.map_or(Self::Other, Self::Unknown),
            };
        };
        let tool = span.tool(row);
        if is_named(NO_TOOL_CALLS, span.name) || tool.is_some_and(|tool| is_named(NO_TOOLS, tool)) {
            return Self::Other;
        }
        let mut marked = OF_SUBAGENT.iter();
        let mut starting = STARTS_SUBAGENT.iter();
        Self::Call(Call {
            tool,
            tools: row.tools,
            is_nested: false,
            id: span.call_id(),
            written_by: span.written_by,
            repeats: if shows_any(REPEATED_CALLS) {
                Repeats::Always
            } else if shows_any(MCP_CALLS) {
                Repeats::IfSameTool
            } else {
                Repeats::IfSameCall
            },
            is_of_subagent: marked
                .any(|(sign, mark, _)| span.shows(*sign) && span.text(mark).is_some()),
            is_over_mcp: span.shows(MCP_CALL.0),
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
                // A model can have chosen the tool in which it was asked.
                _ if outer.starts_subagent => false,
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
    /// The same from the span above.
    outer: Option<usize>,
    /// Whether an agent that starts below would be a subagent.
    is_in_agent: bool,
    /// Whether a call that starts below would be nested. This and the one above also hold across a
    /// lost span.
    is_in_call: bool,
    is_in_step: bool,
    /// Whether a server wrote this span or one above.
    is_in_server: bool,
    /// Whether this span belongs to a subagent.
    is_of_subagent: bool,
    /// Whether what stands below it does.
    starts_subagent: bool,
    /// Whether a span above is missing.
    is_cut_off: bool,
    /// Whether this is a call that a server of MCP wrote, or something below it, and the span is
    /// missing that links it to an agent.
    is_unlinked: bool,
}

impl Place {
    /// The place of a span below this one.
    fn below(self, at: usize, role: Role, span: &Span) -> Self {
        let place = Self {
            outer: self.nearest,
            is_in_server: self.is_in_server || span.is_of_server,
            is_of_subagent: self.is_of_subagent || self.starts_subagent,
            ..self
        };
        match role {
            Role::Agent(agent) => {
                let is_of_subagent = place.is_of_subagent || self.is_in_agent;
                Self {
                    top: self.top.or((!is_of_subagent).then_some(at)),
                    nearest: Some(at),
                    is_in_agent: agent == Agent::Agent,
                    is_of_subagent,
                    ..place
                }
            }
            // Only an agent calls a tool, also if its own span is not there.
            Role::Call(call) => Self {
                nearest: Some(at),
                is_in_agent: true,
                is_in_call: true,
                is_of_subagent: place.is_of_subagent || call.is_of_subagent,
                starts_subagent: call.starts_subagent,
                is_unlinked: self.is_unlinked
                    || (self.is_cut_off
                        && self.nearest.is_none()
                        && call.is_over_mcp
                        && span.is_of_server),
                ..place
            },
            Role::Step => Self {
                is_in_step: true,
                ..place
            },
            Role::Chain | Role::Model | Role::Unknown(_) | Role::Other => place,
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

/// Finds the runs in all traces. In each trace, the topmost span of an agent is a run with
/// everything below it, unless it stands below a call. If it has no such span, or if the span
/// around all of them seems to be lost, the whole trace is one run, or one for each conversation in
/// it.
pub(super) fn find_runs<'a>(spans: &[Span<'a>]) -> Result<Found<'a>, TraceError> {
    // Of a span that is there several times, the first one that has ended counts.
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
    let mut roles: Vec<Role> = spans.iter().map(Role::of).collect();
    let sessions = sessions(&traces, spans, &mut roles, &parents);
    let mut roles = settled(&roles, &parents);
    let places = places(spans, &mut roles, &parents);

    let is_of_subagent = |trace: &Vec<usize>| {
        let mut spans = trace.iter().map(|at| &spans[*at]);
        spans.any(|span| span.first(TRACE_OF_SUBAGENT).is_some())
    };
    let are_of_crew = |runs: &[Run]| are_of_lost_crew(runs, spans, &parents);
    let (mut runs, mut of_subagents, mut outside, mut questions) = (Vec::new(), 0, 0, 0);
    for trace in &traces {
        let (mut of_trace, beside) = runs_in(trace, &roles, &places, &sessions, are_of_crew);
        if matches!(&of_trace[..], [run] if is_question(run, &roles, &places)) {
            of_trace.clear();
            questions += 1;
        }
        if is_of_subagent(trace) {
            let calls = of_trace
                .iter()
                .map(|run| run.calls.len() + run.of_subagents);
            of_subagents += calls.sum::<usize>() + beside;
        } else {
            runs.extend(of_trace);
            outside += beside;
        }
    }
    Ok(Found {
        runs,
        roles,
        of_subagents,
        outside,
        questions,
    })
}

/// Finds the traces that hold several conversations, as a job writes that starts one after the
/// other. For each of their spans, it gives the first one of its conversation. The job itself is no
/// agent.
fn sessions(
    traces: &[Vec<usize>],
    spans: &[Span],
    roles: &mut [Role],
    parents: &[Parent],
) -> Vec<Option<usize>> {
    let conversation = |at: usize| spans[at].first(CONVERSATION);
    // The topmost span that names one, from each span up.
    let topmost = from_above(
        parents,
        |top| top,
        |top: Option<usize>, at| top.or_else(|| conversation(at).map(|_| at)),
    );
    let mut sessions = vec![None; spans.len()];
    for trace in traces {
        let named = trace.iter().copied().filter(|at| topmost[*at] == Some(*at));
        let named = named.filter_map(|at| Some((at, conversation(at)?)));
        let named: Vec<(usize, (&str, &str))> = named.collect();
        let mut first: HashMap<&str, usize> = HashMap::new();
        for (at, (_, id)) in &named {
            first.entry(id).or_insert(*at);
        }
        // Two attributes can name one conversation in two ways. An agent is a run by itself.
        let attributes: HashSet<&str> = named.iter().map(|(_, (name, _))| *name).collect();
        let is_of_agent = |(at, _): &(usize, _)| matches!(roles[*at], Role::Agent(_));
        // Then the conversations are those of helpers.
        let is_beside = |at: &usize| match roles[*at] {
            // A server does not know the conversation.
            Role::Call(_) => topmost[*at].is_none() && !spans[*at].is_of_server,
            Role::Agent(Agent::Agent) | Role::Model => topmost[*at].is_none(),
            _ => false,
        };
        if first.len() < 2
            || attributes.len() > 1
            || named.iter().any(is_of_agent)
            || trace.iter().any(is_beside)
        {
            continue;
        }
        for (at, (_, id)) in &named {
            sessions[*at] = Some(first[id]);
        }
        for at in trace.iter().copied() {
            match (topmost[at], roles[at]) {
                (Some(top), _) => sessions[at] = sessions[top],
                (None, Role::Chain) => roles[at] = Role::Other,
                _ => {}
            }
        }
    }
    sessions
}

/// What the spans are, seen from what stands right inside them.
fn settled<'a>(roles: &[Role<'a>], parents: &[Parent]) -> Vec<Role<'a>> {
    // Marks all spans from each of these up to the nearest agent or call around it.
    let around = |is_it: fn(&Role) -> bool| {
        let mut is_around = vec![false; roles.len()];
        let these = roles.iter().zip(parents).filter(|(role, _)| is_it(role));
        for (_, parent) in these {
            let mut next = *parent;
            while let Parent::Span(at) = next {
                let was_here = mem::replace(&mut is_around[at], true);
                if was_here || matches!(roles[at], Role::Agent(_) | Role::Call(_)) {
                    break;
                }
                next = parents[at];
            }
        }
        is_around
    };
    let agents = around(|role| matches!(role, Role::Agent(_)));
    let calls = around(|role| matches!(role, Role::Call(_)));
    let models = around(|role| matches!(role, Role::Model));
    let roles = roles.iter().enumerate().map(|(at, role)| match *role {
        // Such as a crew, a pipeline or the span of the program that asked for the agent.
        Role::Agent(_) if agents[at] && !calls[at] => Role::Agent(Agent::Runner),
        Role::Chain if !agents[at] && !matches!(parents[at], Parent::Nothing) => Role::Step,
        // The model chose what else is called there, and not the agent that made this call.
        Role::Call(call) if calls[at] && models[at] => Role::Call(Call {
            starts_subagent: true,
            ..call
        }),
        role => role,
    });
    roles.collect()
}

/// Finds the place of each span. What a chain, a step or a call is depends on that, so it gets the
/// rest of its role here.
fn places(spans: &[Span], roles: &mut [Role], parents: &[Parent]) -> Vec<Place> {
    let cut = |place| Place {
        nearest: None,
        is_cut_off: true,
        ..place
    };
    from_above(parents, cut, |above: Place, at| {
        let around = above.nearest.map(|nearest| roles[nearest]);
        match roles[at] {
            // It is a step of that agent.
            Role::Chain if matches!(around, Some(Role::Agent(_))) => roles[at] = Role::Other,
            Role::Chain => roles[at] = Role::Agent(Agent::Runner),
            Role::Step if around.is_some() || above.is_in_step => roles[at] = Role::Other,
            Role::Call(ref mut call) => call.is_nested = above.is_in_call,
            _ => {}
        }
        above.below(at, roles[at], &spans[at])
    })
}

/// Works out something for each span from the same for the span above it, without going any way
/// twice. What stands below a lost span gets it from the only first span of its trace, as far as
/// `cut` leaves it.
fn from_above<T: Copy + Default>(
    parents: &[Parent],
    cut: impl Fn(T) -> T,
    mut below: impl FnMut(T, usize) -> T,
) -> Vec<T> {
    let mut found: Vec<Option<T>> = vec![None; parents.len()];
    let mut was_on_way = vec![false; parents.len()];
    for start in 0..parents.len() {
        let mut way = Vec::new();
        let mut next = Parent::Span(start);
        let mut above = loop {
            match next {
                Parent::Nothing => break T::default(),
                Parent::Span(at) => match found[at] {
                    Some(above) => break above,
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
                        let of_root = &mut found[root];
                        *of_root.get_or_insert_with(|| below(T::default(), root))
                    });
                    break cut(of_root.unwrap_or_default());
                }
            }
        };
        for at in way.into_iter().rev() {
            above = below(above, at);
            found[at] = Some(above);
        }
    }
    found.into_iter().map(Option::unwrap_or_default).collect()
}

/// The runs in one trace, and how many of its calls belong to no agent.
fn runs_in(
    trace: &[usize],
    roles: &[Role],
    places: &[Place],
    sessions: &[Option<usize>],
    are_of_crew: impl Fn(&[Run]) -> bool,
) -> (Vec<Run>, usize) {
    let of_agents = trace.iter().filter(|at| places[**at].top.is_some());
    let with_agents: HashSet<usize> = of_agents.filter_map(|at| sessions[*at]).collect();
    let without_agent = |at: usize| sessions[at].filter(|session| !with_agents.contains(session));
    let owner = |at: usize| places[at].top.or_else(|| without_agent(at));
    let (runs, outside) = runs_of(owner, trace, roles, places);
    // As in a graph whose own span was never written.
    let calls_are_beside = outside > 0 && runs.iter().all(|run| run.calls.is_empty());
    if calls_are_beside || are_of_crew(&runs) {
        let whole = runs_of(|at| sessions[at], trace, roles, places);
        if !whole.0.is_empty() {
            return whole;
        }
    }
    (runs, outside)
}

/// Whether these are the agents of a crew whose own span was never written, so that all of them
/// stand right below the same lost span. If that one is of another program, or if the agents name
/// different conversations, each of them is a run that something else started. So is an agent that
/// is there several times, unless all of it was one conversation.
fn are_of_lost_crew(runs: &[Run], spans: &[Span], parents: &[Parent]) -> bool {
    let lost_parent = |run: &Run| {
        let agent = run.agent?;
        let is_lost = matches!(parents[agent], Parent::Missing(None));
        let parent = spans[agent].parent;
        parent.filter(|_| is_lost && !spans[agent].has_remote_parent)
    };
    let around: HashSet<Option<u64>> = runs.iter().map(lost_parent).collect();
    if runs.len() < 2 || around.len() > 1 || around.contains(&None) {
        return false;
    }
    let name = |run: &Run| Some(spans[run.agent?].first(AGENT_NAME)?.1);
    let conversation = |run: &Run| {
        let mut spans = run.spans.iter().map(|at| &spans[*at]);
        spans.find_map(|span| Some(span.first(CONVERSATION)?.1))
    };
    let names: HashSet<Option<&str>> = runs.iter().map(name).collect();
    let conversations: HashSet<Option<&str>> = runs.iter().map(conversation).collect();
    let have_one_conversation = !conversations.contains(&None);
    conversations.iter().flatten().count() < 2 && (have_one_conversation || names.len() > 1)
}

/// The runs in a trace, each with the agent or the first span of the conversation that owns it. If
/// there are none, everything in the trace is one run.
fn runs_of(
    owner: impl Fn(usize) -> Option<usize>,
    trace: &[usize],
    roles: &[Role],
    places: &[Place],
) -> (Vec<Run>, usize) {
    let is_call = |at: usize| match (roles[at], places[at].outer.map(|outer| roles[outer])) {
        (Role::Call(call), Some(Role::Call(outer))) => !call.repeats(&outer),
        (role, _) => matches!(role, Role::Call(_)),
    };
    let is_recorded = |at: &usize| is_call(*at) && !places[*at].is_unlinked;
    let has_recorded = trace.iter().any(is_recorded);
    let owners = trace.iter().copied().filter(|at| owner(*at) == Some(*at));
    let number: HashMap<usize, usize> = owners.clone().zip(0..).collect();
    let is_agent = |at: &usize| matches!(roles[*at], Role::Agent(_));
    let agents: Vec<Option<usize>> = match number.is_empty() {
        true => vec![None],
        false => owners.map(|at| Some(at).filter(is_agent)).collect(),
    };
    let lacks_spans = trace.iter().any(|at| places[*at].is_cut_off);
    let new = |agent| Run {
        agent,
        lacks_spans,
        ..Run::default()
    };
    let mut runs: Vec<Run> = agents.into_iter().map(new).collect();
    let mut outside = 0;
    for at in trace.iter().copied() {
        let place = places[at];
        let run = match owner(at) {
            // The agent has recorded its calls, so it has this one as well.
            _ if place.is_unlinked && has_recorded => None,
            _ if number.is_empty() => Some(0),
            Some(owner) => number.get(&owner).copied(),
            // Nothing says whose work this is, unless there is only one agent.
            None => (place.is_cut_off && runs.len() == 1).then_some(0),
        };
        match run {
            _ if place.is_of_subagent => {
                runs[run.unwrap_or(0)].of_subagents += usize::from(is_call(at));
            }
            Some(run) => {
                runs[run].spans.push(at);
                if is_call(at) {
                    runs[run].calls.push(at);
                }
            }
            None => outside += usize::from(is_call(at)),
        }
    }
    let around = |at: &usize| places[*at].outer.map(|outer| roles[outer]);
    // What stands below the call that a server wrote is its work as well.
    let is_of_server = |at: &usize| match (around(at), roles[*at]) {
        (Some(outer), _) => matches!(outer, Role::Call(_)),
        (None, Role::Call(call)) => call.is_over_mcp && places[*at].is_in_server,
        _ => false,
    };
    let is_question = |at: &usize| {
        matches!(roles[*at], Role::Model) && !matches!(around(at), Some(Role::Call(_)))
    };
    runs.retain(|run| {
        let calls = run.calls.len() + run.of_subagents;
        // The agent has these calls in another trace, or it is not in the file. If it was here, it
        // would have asked a model.
        let is_of_server = !run.calls.is_empty() && run.calls.iter().all(is_of_server);
        if run.agent.is_none() && is_of_server && !run.spans.iter().any(is_question) {
            outside += calls;
            return false;
        }
        // An agent can have done nothing but talk. Without any of this, something else was traced.
        let is_other = |at: &usize| matches!(roles[*at], Role::Step | Role::Other);
        run.of_subagents > 0 || !run.spans.iter().all(is_other)
    });
    (runs, outside)
}

/// Whether all that this trace holds is one question to a model that a server passed on. A gateway
/// writes this for each question of an agent.
fn is_question(run: &Run, roles: &[Role], places: &[Place]) -> bool {
    let is_work = |at: &&usize| !matches!(roles[**at], Role::Other);
    let mut work = run.spans.iter().filter(is_work);
    let is_passed_on = |at: &usize| matches!(roles[*at], Role::Model) && places[*at].is_in_server;
    run.of_subagents == 0 && work.next().is_some_and(is_passed_on) && work.next().is_none()
}

/// Whether an agent calls a tool of an MCP server by this name. It can have that of the server in
/// front, as in `mcp__shop__buy`. Only letters and digits are compared, because programs change the
/// rest: `admin.tools.list` becomes `admin_tools_list`, and `getUser` becomes `get_user`. Some also
/// take out every letter that is not of ASCII.
fn is_tool_over_mcp(name: &str, tool: &str) -> bool {
    if name.len() > LONGEST_NAME {
        return false;
    }
    let is_ascii = name.is_ascii();
    let is_plain = |c: &char| c.is_alphanumeric() && (c.is_ascii() || !is_ascii);
    let mut name = name.chars().rev();
    let mut tool = tool.chars().rev().filter(is_plain).peekable();
    let has_letters = tool.peek().is_some();
    let is_end = tool.all(|c| {
        let of_name = name.find(is_plain);
        of_name.is_some_and(|other| other.to_lowercase().eq(c.to_lowercase()))
    });
    has_letters && is_end && !name.next().is_some_and(|before| is_plain(&before))
}
