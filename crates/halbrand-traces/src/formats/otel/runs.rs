//! Finds the runs of agents among the spans of a file, and which calls each of them made. A run
//! whose spans do not prove that gets a doubt, and is not used.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

use halbrand_anor::shortened;

use super::links::{Links, Missing, Moment, Place, Role};
use super::names::{Agent, Name, CONVERSATION, PARTS, TOOL, TRACE_OF_SUBAGENT};
use super::same::recorded_twice;
use super::span::Span;
use crate::spans::SHOWN;
use crate::trace::TraceError;

const STOPPED: &str = "the span of its agent is missing or has no end, so it was stopped or its \
     last spans were not sent, and calls can be missing. End the program so that all spans are \
     sent, or write a span of the agent (invoke_agent)";
const LACKS_SPANS: &str = "spans are missing that can have stood in it, so a call can be missing. \
     Export all spans of its trace, also those that say nothing about an agent";
const IS_PART: &str =
    "its agent is only a part of a graph, a crew or a conversation, and the span \
     around that is missing. A thread can have lost the context of the trace, or the program was \
     stopped. Keep the whole run in one trace, or write a span invoke_workflow around it";
const LACKS_ATTRIBUTES: &str = "a span lost attributes, so nothing says whether it was a call, an \
     agent or something else. Raise OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT";
const SEVERAL_AGENTS: &str = "the span above several of its agents is missing, so they can be one \
     run or several. Export that span, or write a trace for each run";
const SEVERAL_STEPS: &str = "several steps of its trace made calls and none is marked as an \
     agent, so they can be one run or several. Write a span of the agent (invoke_agent) around \
     each run, or name its conversation (gen_ai.conversation.id)";
const CAN_BE_SUBAGENT: &str = "it began below a missing span while something else in its trace \
     went on, so it can be a subagent. Export all spans, or write a trace for each run";
const NOT_IN_CALL: &str = "an agent in another one made calls, but no call started it, so nothing \
     says whether it is a subagent or a part of the run. Start subagents in the call of a tool, \
     and put agents that work together side by side below a span invoke_workflow";
const BY_REQUEST: &str = "another program made calls for its agent, but no call or agent stands \
     around them, so nothing says whose they are. Write a span execute_tool around the request, or \
     a span invoke_agent in the other program";
const SEVERAL_PROGRAMS: &str = "several programs recorded its calls, and their clocks can differ, \
     so nothing shows the order. Record all calls of an agent in one program, for example with a \
     span execute_tool around each request";
const SEVERAL_CONVERSATIONS: &str = "its spans name several conversations, but not all of them \
     say which. Name the conversation in all spans (gen_ai.conversation.id)";

/// What was found in a file.
#[derive(Default)]
pub(super) struct Found<'a> {
    pub runs: Vec<Run>,
    /// What each span is.
    pub roles: Vec<Role<'a>>,
    /// How many calls outside of the runs were made by subagents or inside another call.
    pub of_subagents: usize,
    /// How many calls belong to no agent, or were recorded by a server.
    pub outside: usize,
    /// How many traces, or parts of them, hold work but neither an agent nor a call.
    pub without_calls: usize,
}

/// One run, as places in the list of spans.
#[derive(Default)]
pub(super) struct Run {
    /// The span of its agent, if there is one.
    pub agent: Option<usize>,
    /// The calls that the agent made itself, in the order of the file.
    pub calls: Vec<usize>,
    /// How many calls its subagents made.
    pub of_subagents: usize,
    /// All of its spans, besides those of its subagents.
    pub spans: Vec<usize>,
    /// Whether the span above its agent is missing.
    pub lacks_spans: bool,
    /// Why its spans do not prove that these are its calls.
    pub doubt: Option<TraceError>,
}

impl Run {
    /// The first doubt counts.
    fn refuse(&mut self, problem: impl Into<String>) {
        self.doubt.get_or_insert_with(|| not_proven(problem));
    }
}

fn not_proven(problem: impl Into<String>) -> TraceError {
    let problem = problem.into();
    TraceError::NotProven { problem }
}

/// A run, or work that belongs to no agent.
struct Work<'a> {
    run: Run,
    conversation: Option<&'a str>,
    /// When it went on, if this is known.
    during: Option<Period<'a>>,
    /// The missing spans right above it.
    below: BTreeSet<Missing>,
}

impl<'a> Work<'a> {
    /// Work with no agent around it.
    fn without_agent(
        conversation: Option<&'a str>,
        spans: Vec<usize>,
        during: Option<Period<'a>>,
        links: &Links,
    ) -> Self {
        let calls = calls(&spans, links);
        let run = Run {
            calls,
            spans,
            ..Run::default()
        };
        Self {
            run,
            conversation,
            during,
            below: BTreeSet::new(),
        }
    }

    /// Refuses it because of something that is missing right above it.
    fn refuse_below(&mut self, problem: &str) {
        self.run.refuse(because_of(&self.below, problem));
    }
}

/// The problem with these missing spans, or that they are there but say nothing.
fn because_of<'m>(missing: impl IntoIterator<Item = &'m Missing>, problem: &str) -> &str {
    match missing.into_iter().any(|missing| missing.is_there) {
        true => LACKS_ATTRIBUTES,
        false => problem,
    }
}

/// A time by the clock of a program.
#[derive(Clone, Copy)]
struct Period<'a> {
    program: Option<&'a str>,
    start: u64,
    end: u64,
}

impl<'a> Period<'a> {
    /// From the first start to the last end of these spans, if all are of one program.
    fn of(first: &[usize], last: &[usize], links: &Links<'_, 'a>) -> Option<Self> {
        let program = links.spans[*first.first()?].service;
        let mut all = first.iter().chain(last);
        let is_same = all.all(|at| links.spans[*at].service == program);
        let starts = first.iter().map(|at| links.period(*at).0);
        let ends = last.iter().map(|at| links.period(*at).1);
        is_same.then_some(Self {
            program,
            start: starts.min()?,
            end: ends.max().unwrap_or(u64::MAX),
        })
    }
}

/// What happened at some time, sorted by the clocks. What has no time comes first.
struct Moments<'a, T>(Vec<(Moment<'a>, T)>);

impl<'a, T: Ord> Moments<'a, T> {
    fn new(moments: impl IntoIterator<Item = (Moment<'a>, T)>) -> Self {
        let mut moments = Vec::from_iter(moments);
        moments.sort_unstable();
        Self(moments)
    }

    /// The places of all that can have happened in this period. The clocks of two programs can
    /// differ, so this is everything besides what the same program did before or after.
    fn within(&self, period: Option<Period>) -> [Range<usize>; 3] {
        let all = self.0.len();
        let Some(Period {
            program,
            start,
            end,
        }) = period
        else {
            return [0..all, all..all, all..all];
        };
        let before = |time| {
            self.0
                .partition_point(|(at, _)| *at < Some((program, time)))
        };
        let until = |time| {
            self.0
                .partition_point(|(at, _)| *at <= Some((program, time)))
        };
        let start = before(start);
        [
            0..before(0),
            start..until(end).max(start),
            until(u64::MAX)..all,
        ]
    }
}

/// Finds the runs in all traces. Each topmost agent is a run with everything inside it. If a trace,
/// or one of several conversations in it, has none, then all of it is one run.
pub(super) fn find_runs<'a>(spans: &[Span<'a>]) -> Result<Found<'a>, TraceError> {
    let links = Links::new(spans)?;
    let mut found = Found::default();
    let mut runs = Vec::new();
    let mut of_nobody = HashSet::new();
    for trace in &links.traces {
        let is_of_subagent = |at: &usize| spans[*at].first(TRACE_OF_SUBAGENT).is_some();
        if trace.iter().any(is_of_subagent) {
            let is_call = |at: &&usize| links.is_another_call(**at);
            let calls = trace.iter().filter(is_call).count();
            found.of_subagents += calls;
            found.without_calls += usize::from(calls == 0);
            continue;
        }
        let (mut of_trace, others) = runs_in(trace, &links, &mut found);
        check_missing(trace, &links, &mut of_trace, &others);
        runs.extend(of_trace);
        of_nobody.extend(others.into_iter().flat_map(|work| work.run.calls));
    }
    found.outside = check_outside(&links, &mut runs, &of_nobody);
    found.runs.extend(runs.into_iter().map(|work| work.run));
    found.roles = links.roles;
    Ok(found)
}

/// The runs in a trace, and the work in it that belongs to no agent.
fn runs_in<'a>(
    trace: &[usize],
    links: &Links<'_, 'a>,
    found: &mut Found,
) -> (Vec<Work<'a>>, Vec<Work<'a>>) {
    let mut of_agents: BTreeMap<usize, Run> = BTreeMap::new();
    let mut with_agent = HashSet::new();
    let mut loose: BTreeMap<Option<&str>, Vec<usize>> = BTreeMap::new();
    for at in trace.iter().copied() {
        let place = &links.places[at];
        let conversation = links.conversations[at];
        let is_call = links.is_another_call(at);
        let is_left_out = place.is_of_others && is_call;
        let Some(agent) = place.agent else {
            found.of_subagents += usize::from(is_left_out);
            if !place.is_of_others {
                loose.entry(conversation).or_default().push(at);
            }
            continue;
        };
        let run = of_agents.entry(agent).or_default();
        run.of_subagents += usize::from(is_left_out);
        if is_call && place.is_of_others != place.is_apart {
            run.refuse(if place.is_apart {
                BY_REQUEST
            } else {
                NOT_IN_CALL
            });
        }
        if !place.is_of_others {
            run.spans.push(at);
            with_agent.insert(conversation);
        }
    }

    let (mut runs, mut others, mut cut) = (Vec::new(), Vec::new(), Vec::new());
    for (agent, run) in of_agents {
        let work = of_agent(agent, run, links);
        match work.below.is_empty() {
            true => runs.push(work),
            false => cut.push(work),
        }
    }
    for (conversation, spans) in loose {
        let has_agent = with_agent.contains(&conversation);
        let mut parts: BTreeMap<(Option<Missing>, Option<usize>), Vec<usize>> = BTreeMap::new();
        for at in spans {
            let Place { top, below, .. } = links.places[at];
            let request = below.and(links.is_from_outside(at).then_some(top));
            parts.entry((below, request)).or_default().push(at);
        }
        let mut own = Vec::new();
        for ((below, request), spans) in parts {
            if !spans.iter().any(|at| is_of_program(*at, links)) {
                continue;
            }
            let is_run = is_of_agent(&spans, links);
            let is_cut = below.is_some() && (request.is_none() || (is_run && has_agent));
            if is_run && !is_cut && !has_agent {
                own.push((below, spans));
                continue;
            }
            let mut first = spans.clone();
            first.retain(|at| is_of_program(*at, links));
            // What hangs below a missing span can go on for longer than its own spans say.
            let last = match is_cut && request.is_none() {
                true => Vec::new(),
                false => tops(&spans, links),
            };
            let during = Period::of(&first, &last, links);
            let mut work = Work::without_agent(conversation, spans, during, links);
            work.below.extend(below);
            if is_cut {
                cut.push(work);
                continue;
            }
            let is_part = below.is_none() && has_agent;
            found.without_calls += usize::from(work.run.calls.is_empty() && !is_part);
            if work.run.spans.iter().any(|at| links.roles[*at].is_work()) {
                others.push(work);
            }
        }
        if !own.is_empty() {
            runs.push(without_agent(conversation, own, links));
        }
    }
    let (of_cut, of_nobody) = join_cut(cut, links);
    let without_calls = of_nobody.iter().filter(|work| work.run.calls.is_empty());
    found.without_calls += without_calls.map(|work| work.below.len()).sum::<usize>();
    runs.extend(of_cut);
    others.extend(of_nobody);
    (runs, others)
}

/// Settles what hangs below missing spans. A single agent is a run. Several, or one beside other
/// work, can be one run or several, so they are refused, unless other programs asked for them, each
/// in a conversation of its own. Gives the runs, and the work that belongs to no agent.
fn join_cut<'a>(cut: Vec<Work<'a>>, links: &Links) -> (Vec<Work<'a>>, Vec<Work<'a>>) {
    // Such as an agent that finds a title. It is another run, or changes nothing.
    let is_idle = |Work { run, .. }: &Work| {
        run.agent.is_some() && run.calls.is_empty() && run.doubt.is_none()
    };
    let (mut runs, cut): (Vec<_>, Vec<_>) = cut.into_iter().partition(is_idle);
    let is_alone = cut.len() == 1;
    let mut joined: BTreeMap<Option<&str>, Work> = BTreeMap::new();
    for part in cut {
        let Some(all) = joined.get_mut(&part.conversation) else {
            joined.insert(part.conversation, part);
            continue;
        };
        all.during = None;
        all.below.extend(part.below);
        all.run.agent = all.run.agent.or(part.run.agent);
        all.run.spans.extend(part.run.spans);
        all.run.calls.extend(part.run.calls);
        all.run.of_subagents += part.run.of_subagents;
        all.run.doubt = all.run.doubt.take().or(part.run.doubt);
    }
    let mut of_nobody = Vec::new();
    for mut work in joined.into_values() {
        let has_lost_attributes = work.below.iter().any(|missing| missing.is_there);
        let is_run = has_lost_attributes || is_of_agent(&work.run.spans, links);
        if work.run.agent.is_some() {
            // The time is known if another program asked for this agent, and for nothing else.
            let is_run_of_its_own = work.during.is_some() && work.conversation.is_some();
            if !is_alone && !is_run_of_its_own {
                work.refuse_below(SEVERAL_AGENTS);
            }
        } else if is_run && !work.run.calls.is_empty() {
            work.refuse_below(STOPPED);
        } else {
            of_nobody.push(work);
            continue;
        }
        runs.push(work);
    }
    (runs, of_nobody)
}

fn calls(spans: &[usize], links: &Links) -> Vec<usize> {
    let is_call = |at: &usize| matches!(links.roles[*at], Role::Call(_));
    spans.iter().copied().filter(is_call).collect()
}

/// Whether a program wrote this span about an agent or its work, as far as anything says so.
fn is_of_program(at: usize, links: &Links) -> bool {
    !matches!(links.roles[at], Role::Other | Role::Record(_))
}

/// Whether something in these spans shows that an agent made the calls in them. A gateway or a
/// server writes calls as well.
fn is_of_agent(spans: &[usize], links: &Links) -> bool {
    let is_call = |at: usize| matches!(links.roles[at], Role::Call(_));
    let is_more = |at: usize| is_of_program(at, links) && !is_call(at);
    spans.iter().any(|at| is_call(*at)) && spans.iter().any(|at| is_more(*at))
}

/// The topmost spans above these.
fn tops(spans: &[usize], links: &Links) -> Vec<usize> {
    spans.iter().map(|at| links.places[*at].top).collect()
}

/// The run of a topmost agent.
fn of_agent<'a>(agent: usize, mut run: Run, links: &Links<'_, 'a>) -> Work<'a> {
    let (top, below) = (&links.spans[agent], links.places[agent].below);
    run.agent = Some(agent);
    run.calls = calls(&run.spans, links);
    run.lacks_spans = below.is_some() && !links.is_from_outside(agent);
    let is_named = |(name, _): &Name| *name == top.name;
    if links.is_node(agent) || (below.is_some() && PARTS.iter().any(is_named)) {
        run.refuse(because_of(&below, IS_PART));
    }
    check_spans(&mut run, links);
    // The span of an agent can end before its calls do. What it did not wait for can lack an end.
    let can_be_last =
        |span: &Span| span.service == top.service && (span.end.is_some() || span.start > top.end);
    let mut last = run.spans.clone();
    last.retain(|at| can_be_last(&links.spans[*at]));
    let during = Period::of(&[agent], &last, links).filter(|_| !run.lacks_spans);
    Work {
        run,
        conversation: links.conversations[agent],
        during,
        below: below.into_iter().collect(),
    }
}

/// The run that is all of a trace, or all of a conversation in it.
fn without_agent<'a>(
    conversation: Option<&'a str>,
    parts: Vec<(Option<Missing>, Vec<usize>)>,
    links: &Links<'_, 'a>,
) -> Work<'a> {
    let below = parts.iter().filter_map(|(below, _)| *below).collect();
    let mut spans: Vec<usize> = parts.into_iter().flat_map(|(_, spans)| spans).collect();
    spans.sort_unstable();
    let mut first = spans.clone();
    first.retain(|at| links.is_first_of_conversation(*at));
    let during = match first.len() {
        1 => Period::of(&first, &first, links),
        // Nothing says when such a conversation was over.
        _ => Period::of(&first, &tops(&spans, links), links),
    };
    let mut work = Work::without_agent(conversation, spans, during, links);
    work.below = below;
    check_spans(&mut work.run, links);
    let steps: HashSet<_> = work.run.calls.iter().map(|at| links.step(*at)).collect();
    if steps.len() > 1 && conversation.is_none() {
        work.run.refuse(SEVERAL_STEPS);
    }
    work
}

/// Looks for what the spans of a run leave open by themselves.
fn check_spans(run: &mut Run, links: &Links) {
    let has_no_end = |at: usize| {
        let can_hold_calls = matches!(links.roles[at], Role::Agent(_) | Role::Step);
        links.places[at].is_open || (can_hold_calls && links.spans[at].end.is_none())
    };
    if run.spans.iter().any(|at| has_no_end(*at)) {
        run.refuse(STOPPED);
    }
    let can_be_call = run.spans.iter().find_map(|at| match links.roles[*at] {
        Role::Unclear => Some(not_proven(LACKS_ATTRIBUTES)),
        Role::Unknown(name) if links.spans[*at].first(TOOL).is_some() => {
            let name = shortened(name, SHOWN);
            Some(TraceError::UnknownCall { name })
        }
        _ => None,
    });
    run.doubt = run.doubt.take().or(can_be_call);
    // An agent, or what starts agents, is one run whatever these talk about.
    let is_agent = |at| !matches!(links.roles[at], Role::Agent(Agent::First));
    let has_several = CONVERSATION.iter().any(|(name, _)| {
        let mut named = run
            .spans
            .iter()
            .filter_map(|at| links.spans[*at].text(name));
        let first = named.next();
        named.any(|other| Some(other) != first)
    });
    if has_several && !run.agent.is_some_and(is_agent) {
        run.refuse(SEVERAL_CONVERSATIONS);
    }
    let programs = run.calls.iter().map(|at| links.spans[*at].service);
    if programs.collect::<HashSet<_>>().len() > 1 {
        run.refuse(SEVERAL_PROGRAMS);
    }
    if let Some((one, other)) = recorded_twice(&run.calls, links) {
        let tool = |at| shortened(links.tool(at).unwrap_or("unknown"), SHOWN);
        run.refuse(format!(
            "two calls at the same time can be one that was recorded twice: '{}' and '{}'. Trace \
             the calls with one library, or link the span of a client of MCP below the call of the \
             agent",
            tool(one),
            tool(other)
        ));
    }
}

/// Refuses the runs that can lack a call because of a missing span, and those that can be subagents.
/// Whatever can have held the missing span lacks it, and what hangs below that can belong to it.
fn check_missing<'a>(
    trace: &[usize],
    links: &Links<'_, 'a>,
    runs: &mut [Work<'a>],
    others: &[Work<'a>],
) {
    // When the first span right below each missing one was written, at the latest. That is not known
    // if several programs wrote them.
    let mut first: BTreeMap<Missing, Moment> = BTreeMap::new();
    for at in trace {
        let place = &links.places[*at];
        if let Some(below) = place.below.filter(|_| place.top == *at) {
            let moment = links.moment(*at);
            let first = first.entry(below).or_insert(moment);
            let both = first.zip(moment);
            let both = both.filter(|((one, _), (other, _))| one == other);
            *first = both.map(|(first, other)| first.min(other));
        }
    }
    let first = first.into_iter();
    let missing = Moments::new(first.map(|(missing, moment)| (moment, missing)));
    let places = missing.0.iter().enumerate();
    let places: HashMap<Missing, usize> = places.map(|(at, (_, missing))| (*missing, at)).collect();
    let above = |work: &Work| -> Vec<usize> {
        let places = work.below.iter().filter_map(|missing| places.get(missing));
        places.copied().collect()
    };
    // How many can have held each missing span, as the difference to the one before.
    let mut holders = vec![0_isize; missing.0.len() + 1];
    for work in runs.iter().chain(others) {
        let held = missing.within(work.during);
        for at in above(work) {
            if held.iter().any(|range| range.contains(&at)) {
                holders[at] -= 1;
                holders[at + 1] += 1;
            }
        }
        for range in held {
            holders[range.start] += 1;
            holders[range.end] -= 1;
        }
    }
    let mut count = 0;
    for holders in &mut holders {
        count += *holders;
        *holders = count;
    }
    for work in runs {
        if above(work).iter().any(|at| holders[*at] > 0) {
            work.refuse_below(CAN_BE_SUBAGENT);
        }
        let mut held = missing.within(work.during).into_iter().flatten();
        let held = held.find(|at| !work.below.contains(&missing.0[*at].1));
        if let Some(at) = held {
            let problem = because_of([&missing.0[at].1], LACKS_SPANS);
            work.run.refuse(problem);
        }
    }
}

/// Where the call of a server has to be among those of an agent, as far as this is known.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Scope {
    Run(usize),
    Trace(u128),
    File,
}

/// Looks for calls that a server recorded or that stand below no agent. Nothing shows whose they are,
/// so the runs that can have made them can lack them. Gives their number.
fn check_outside(links: &Links, runs: &mut [Work], of_nobody: &HashSet<usize>) -> usize {
    let agents: HashSet<usize> = runs.iter().filter_map(|work| work.run.agent).collect();
    let trace = |run: &Run| run.spans.first().map(|at| links.spans[*at].trace);
    let traces: HashSet<u128> = runs.iter().filter_map(|work| trace(&work.run)).collect();
    let is_outside = |at: &usize| match links.roles[*at] {
        Role::Record(tool) => tool.is_some() && !links.places[*at].is_of_others,
        _ => of_nobody.contains(at),
    };
    let outside: Vec<usize> = (0..links.spans.len()).filter(is_outside).collect();
    let scopes = outside.iter().map(|at| match links.places[*at].agent {
        Some(agent) if agents.contains(&agent) => Scope::Run(agent),
        _ if traces.contains(&links.spans[*at].trace) => Scope::Trace(links.spans[*at].trace),
        _ => Scope::File,
    });
    // A part of a crew that lost the context of its trace can belong to any other run.
    let is_lost = |work: &&Work| {
        work.below.is_empty() && work.run.agent.is_some_and(|agent| links.is_node(agent))
    };
    let lost = runs.iter().filter(is_lost).flat_map(|work| &work.run.calls);
    let lost = lost.map(|at| (Scope::File, at));

    let mut recorded: BTreeMap<Scope, Vec<(Moment, &str)>> = BTreeMap::new();
    for (scope, at) in scopes.zip(&outside).chain(lost) {
        let call = (links.moment(*at), links.tool(*at).unwrap_or("unknown"));
        recorded.entry(scope).or_default().push(call);
    }
    let recorded = recorded.into_iter();
    let recorded: BTreeMap<Scope, Moments<&str>> = recorded
        .map(|(scope, calls)| (scope, Moments::new(calls)))
        .collect();
    for Work { run, during, .. } in runs {
        let of_run = run.agent.map(|agent| (Scope::Run(agent), None));
        let of_trace = trace(run).map(|trace| (Scope::Trace(trace), *during));
        let scopes = [of_run, of_trace, Some((Scope::File, *during))];
        for (scope, during) in scopes.into_iter().flatten() {
            let calls = recorded.get(&scope);
            let at = calls.and_then(|calls| calls.within(during).into_iter().flatten().next());
            if let Some((calls, at)) = calls.zip(at) {
                run.refuse(format!(
                    "a call of '{}' was recorded that can be one of its own, but nothing links it \
                     to one. Pass the context of the trace on to threads and servers, so that what \
                     a server records stands below the call, or leave out the spans of MCP",
                    shortened(calls.0[at].1, SHOWN)
                ));
            }
        }
    }
    outside.len()
}
