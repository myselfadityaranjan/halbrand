//! Finds the runs of agents among the spans of a file, and which calls each of them made. A run
//! whose spans do not prove that gets a doubt, and is not used.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem;

use halbrand_anor::shortened;

use super::links::{is_tool_over_mcp, Links, Place, Role};
use super::names::{
    Agent, CONVERSATION, MCP_CALL, MCP_METHOD, NODE, PARTS, TOOL, TRACE_OF_SUBAGENT,
};
use super::span::Span;
use crate::spans::SHOWN;
use crate::trace::TraceError;

const STOPPED: &str = "the span of its agent is missing or has no end, so it was stopped or its \
     last spans were not sent, and calls can be missing. End the program so that all spans are \
     sent, or write a span of the agent (invoke_agent)";
const LACKS_SPANS: &str = "spans are missing that can have stood in it, so a call can be missing. \
     Export all spans of its trace";
const LACKS_ATTRIBUTES: &str = "one of its spans lost attributes, so it can have been a call. \
     Raise OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT";
const SEVERAL_AGENTS: &str = "the span above several of its agents is missing, so they can be one \
     run or several. Export that span, write a trace for each run, or name the conversation of \
     each (gen_ai.conversation.id)";
const SEVERAL_STEPS: &str =
    "several steps of its trace made calls and none is marked as an agent, \
     so they can be one run or several. Write a trace for each run, or name the conversation of \
     each (gen_ai.conversation.id)";
const CAN_BE_SUBAGENT: &str = "it began below a missing span while something else in its trace \
     went on, so it can be a subagent. Export all spans, or write a trace for each run";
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
    /// How many traces, or conversations in them, hold work but neither an agent nor a call.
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

/// Something that went on for a while: a run, or work that belongs to no agent.
struct Work<'a> {
    run: Run,
    conversation: Option<&'a str>,
    start: u64,
    end: u64,
    /// The missing span above it.
    below: Option<u64>,
    is_from_outside: bool,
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
        let (of_trace, others) = works_in(trace, &links, &mut found);
        let (of_trace, calls) = check_missing(trace, &links, of_trace, others, &mut found);
        runs.extend(of_trace);
        of_nobody.extend(calls);
    }
    found.outside = check_outside(&links, &mut runs, &of_nobody);
    let runs = runs.into_iter().map(|work| work.run);
    found.runs = runs.map(|run| without_copies(run, &links)).collect();
    found.roles = links.roles;
    Ok(found)
}

/// The runs in a trace, and the work in it that belongs to no agent.
fn works_in<'a>(
    trace: &[usize],
    links: &Links<'_, 'a>,
    found: &mut Found,
) -> (Vec<Work<'a>>, Vec<Work<'a>>) {
    let mut of_agents: BTreeMap<usize, Run> = BTreeMap::new();
    let mut loose: BTreeMap<Option<&str>, Vec<usize>> = BTreeMap::new();
    for at in trace.iter().copied() {
        let place = &links.places[at];
        let run = place.agent.map(|agent| of_agents.entry(agent).or_default());
        match run {
            Some(run) if place.is_of_others => {
                run.of_subagents += usize::from(links.is_another_call(at));
            }
            Some(run) => run.spans.push(at),
            None if place.is_of_others => {
                found.of_subagents += usize::from(links.is_another_call(at));
            }
            None => loose.entry(links.conversations[at]).or_default().push(at),
        }
    }
    let runs = of_agents.into_iter();
    let runs = runs.map(|(agent, run)| of_agent(agent, run, links));
    let mut runs: Vec<Work> = runs.collect();
    let with_agent: HashSet<_> = runs.iter().map(|run| run.conversation).collect();
    let mut others = Vec::new();
    for (conversation, spans) in loose {
        let has_agent = with_agent.contains(&conversation);
        let is_nothing = |at: &usize| matches!(links.roles[*at], Role::Other | Role::Record(_));
        if spans.iter().all(is_nothing) {
            continue;
        }
        found.without_calls += usize::from(!has_agent && calls(&spans, links).is_empty());
        // What hangs below a missing span can go on for longer than its own spans say.
        let mut parts: BTreeMap<(Option<u64>, bool), Vec<usize>> = BTreeMap::new();
        for at in spans {
            let below = links.places[at].below;
            let is_from_outside = below.is_some() && links.is_from_outside(at);
            let below = below.filter(|_| !is_from_outside);
            parts.entry((below, is_from_outside)).or_default().push(at);
        }
        for ((below, is_from_outside), spans) in parts {
            let is_whole = below.is_none() && !is_from_outside;
            if is_whole && !has_agent && is_of_agent(&spans, links) {
                runs.push(without_agent(conversation, spans, links));
                continue;
            }
            let work = spans.iter().filter(|at| links.roles[**at].is_work());
            let Some(start) = work.map(|at| links.period(*at).0).min() else {
                continue;
            };
            let end = match below {
                Some(_) => u64::MAX,
                None => last_end(&spans, links),
            };
            others.push(Work {
                run: Run {
                    calls: calls(&spans, links),
                    spans,
                    ..Run::default()
                },
                conversation,
                start,
                end,
                below,
                is_from_outside,
            });
        }
    }
    (runs, others)
}

fn calls(spans: &[usize], links: &Links) -> Vec<usize> {
    let is_call = |at: &usize| matches!(links.roles[*at], Role::Call(_));
    spans.iter().copied().filter(is_call).collect()
}

/// Whether something in these spans shows that an agent made the calls in them. A gateway or a
/// server writes calls as well.
fn is_of_agent(spans: &[usize], links: &Links) -> bool {
    let has = |is: fn(&Role) -> bool| spans.iter().any(|at| is(&links.roles[*at]));
    has(|role| matches!(role, Role::Call(_)))
        && has(|role| !matches!(role, Role::Call(_) | Role::Record(_) | Role::Other))
}

/// When the last one of the topmost spans above these ended.
fn last_end(spans: &[usize], links: &Links) -> u64 {
    let ends = spans.iter().map(|at| links.period(links.places[*at].top).1);
    ends.max().unwrap_or(u64::MAX)
}

/// The run of a topmost agent.
fn of_agent<'a>(agent: usize, mut run: Run, links: &Links<'_, 'a>) -> Work<'a> {
    let (span, place) = (&links.spans[agent], &links.places[agent]);
    let (start, mut end) = links.period(agent);
    let is_from_outside = place.below.is_some() && links.is_from_outside(agent);
    run.agent = Some(agent);
    run.calls = calls(&run.spans, links);
    run.lacks_spans = place.below.is_some() && !is_from_outside;
    // Then the span is missing that says what else belongs to the run, and whose it is.
    let is_part = PARTS.iter().any(|(name, _)| *name == span.name);
    if place.below.is_some() && (is_part || span.text(NODE.0).is_some()) {
        run.refuse(STOPPED);
        end = u64::MAX;
    }
    check_spans(&mut run, links);
    Work {
        run,
        conversation: links.conversations[agent],
        start,
        end,
        below: place.below,
        is_from_outside,
    }
}

/// The run that is all of a trace, or all of a conversation in it.
fn without_agent<'a>(
    conversation: Option<&'a str>,
    spans: Vec<usize>,
    links: &Links<'_, 'a>,
) -> Work<'a> {
    let first = spans.iter().copied();
    let first = first.filter(|at| links.is_first_of_conversation(*at));
    let first: Vec<(u64, u64)> = first.map(|at| links.period(at)).collect();
    let end = match &first[..] {
        [(_, end)] => *end,
        // Nothing says when such a conversation was over.
        _ => last_end(&spans, links),
    };
    let mut run = Run {
        calls: calls(&spans, links),
        spans,
        ..Run::default()
    };
    check_spans(&mut run, links);
    let steps = run.calls.iter().filter_map(|at| links.places[*at].step);
    if steps.collect::<HashSet<_>>().len() > 1 {
        run.refuse(SEVERAL_STEPS);
    }
    Work {
        run,
        conversation,
        start: first.iter().map(|(start, _)| *start).min().unwrap_or(0),
        end,
        below: None,
        is_from_outside: false,
    }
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
    // Whatever an agent talked about while it worked, that is one run.
    let beside = run
        .spans
        .iter()
        .filter(|at| !links.places[**at].is_in_agent);
    let beside = beside.filter(|at| !matches!(links.roles[**at], Role::Agent(Agent::Agent)));
    let beside: Vec<&Span> = beside.map(|at| &links.spans[*at]).collect();
    let has_several = CONVERSATION.iter().any(|(name, _)| {
        let mut named = beside.iter().filter_map(|span| span.text(name));
        let first = named.next();
        named.any(|other| Some(other) != first)
    });
    if has_several {
        run.refuse(SEVERAL_CONVERSATIONS);
    }
}

/// Periods of time, sorted by their start, each with the latest end up to there.
struct Times(Vec<(u64, u64)>);

impl Times {
    fn new(mut periods: Vec<(u64, u64)>) -> Self {
        periods.sort_unstable();
        let mut latest = 0;
        for (_, end) in &mut periods {
            latest = latest.max(*end);
            *end = latest;
        }
        Self(periods)
    }

    fn overlap(&self, (start, end): (u64, u64)) -> bool {
        let started = self.0.partition_point(|(other, _)| *other <= end);
        started > 0 && self.0[started - 1].1 >= start
    }
}

/// What hangs below a span that is missing.
#[derive(Default)]
struct Gap<'a> {
    start: Option<u64>,
    /// The spans right below it.
    parts: BTreeMap<usize, Part>,
    conversation: Option<&'a str>,
    /// Whether an agent or its work hangs below it, and not only what other programs did.
    has_work: bool,
}

/// What hangs together below a missing span.
#[derive(Default)]
struct Part {
    /// Whether it holds more than questions to a model, so that it cannot stand in one.
    holds_more: bool,
    /// Whether a session of MCP asked for something else than the call of a tool.
    is_of_session: bool,
}

/// What a run did, and when.
struct Doing<'a> {
    programs: HashSet<Option<&'a str>>,
    calls: Times,
    calls_and_questions: Times,
}

impl<'a> Doing<'a> {
    fn of(run: &Run, links: &Links<'_, 'a>) -> Self {
        let is_other = |at: &&usize| matches!(links.roles[**at], Role::Other);
        let of_agent = run.spans.iter().filter(|at| !is_other(at));
        let work = run.spans.iter().filter(|at| links.roles[**at].is_work());
        let periods = |spans: &mut dyn Iterator<Item = &usize>| {
            Times::new(spans.filter_map(|at| links.known_period(*at)).collect())
        };
        Self {
            programs: of_agent.map(|at| links.spans[*at].service).collect(),
            calls: periods(&mut run.calls.iter()),
            calls_and_questions: periods(&mut work.into_iter()),
        }
    }

    /// Whether the missing span was no call of this run. It was none if another program wrote
    /// everything below it while the run waited for a call, or for a question to a model.
    fn explains(&self, gap: &Gap, links: &Links) -> bool {
        gap.parts.iter().all(|(top, part)| {
            let is_own = self.programs.contains(&links.spans[*top].service);
            let waited = match part.holds_more {
                true => &self.calls,
                false => &self.calls_and_questions,
            };
            let is_meanwhile = links
                .known_period(*top)
                .is_some_and(|period| waited.overlap(period));
            (!is_own || links.is_from_outside(*top)) && (part.is_of_session || is_meanwhile)
        })
    }
}

/// Finds the runs that can lack a call because of a missing span, and those that can be subagents
/// or parts of another run. Gives the runs, and the calls that belong to no agent.
fn check_missing<'a>(
    trace: &[usize],
    links: &Links<'_, 'a>,
    mut runs: Vec<Work<'a>>,
    others: Vec<Work<'a>>,
    found: &mut Found,
) -> (Vec<Work<'a>>, Vec<usize>) {
    let mut gaps: BTreeMap<u64, Gap<'a>> = BTreeMap::new();
    for at in trace {
        let Place { top, below, .. } = links.places[*at];
        let Some(below) = below else { continue };
        let gap = gaps.entry(below).or_default();
        let start = links.spans[*at].start;
        gap.start = gap.start.into_iter().chain(start).min();
        gap.conversation = gap.conversation.or(links.conversations[*at]);
        gap.has_work |= !matches!(links.roles[*at], Role::Other | Role::Record(_));
        let part = gap.parts.entry(top).or_default();
        let role = links.roles[*at];
        part.holds_more |= !matches!(role, Role::Question | Role::Step | Role::Other);
        let span = &links.spans[*at];
        part.is_of_session |= span.text(MCP_METHOD.0).is_some() && !span.shows(MCP_CALL.0);
    }
    let explained = check_gaps(&gaps, links, &mut runs, &others);
    let mut refused: HashMap<Option<&str>, Vec<(u64, u64)>> = HashMap::new();
    for run in runs.iter().filter(|run| run.run.doubt.is_some()) {
        let of_conversation = refused.entry(run.conversation).or_default();
        of_conversation.push((run.start, run.end));
    }
    let refused: HashMap<_, Times> = refused
        .into_iter()
        .map(|(conversation, periods)| (conversation, Times::new(periods)))
        .collect();

    let mut of_nobody = Vec::new();
    let mut cut: BTreeMap<Option<&str>, [Vec<Work>; 2]> = BTreeMap::new();
    let mut kept = Vec::new();
    for run in runs {
        match run.below {
            Some(_) if !run.is_from_outside => {
                cut.entry(run.conversation).or_default()[0].push(run)
            }
            _ => kept.push(run),
        }
    }
    for work in others {
        let went_on = refused.get(&work.conversation);
        let is_of_refused = |start| went_on.is_some_and(|runs| runs.overlap((start, start)));
        match work.below {
            // It happened inside a call of a run.
            Some(below) if explained.contains(&below) => {
                found.of_subagents += work.run.calls.len();
            }
            // It can be a part of a run that is refused already.
            Some(below)
                if !cut.contains_key(&work.conversation)
                    && gaps[&below].start.is_some_and(is_of_refused) => {}
            Some(_) => cut.entry(work.conversation).or_default()[1].push(work),
            None => of_nobody.extend(work.run.calls),
        }
    }
    for [agents, beside] in cut.into_values() {
        let with_calls = agents.iter().filter(|agent| !agent.run.calls.is_empty());
        let with_calls: HashSet<_> = with_calls.map(|agent| agent.below).collect();
        // Such as an agent that finds a title. It is another run, or changes nothing.
        let is_title = |Work { run, below, .. }: &Work| {
            run.calls.is_empty() && run.doubt.is_none() && with_calls.contains(below)
        };
        let (titles, agents): (Vec<_>, Vec<_>) = agents.into_iter().partition(is_title);
        kept.extend(titles);
        if beside.is_empty() && agents.len() < 2 {
            kept.extend(agents);
            continue;
        }
        let problem = if agents.is_empty() {
            STOPPED
        } else {
            SEVERAL_AGENTS
        };
        let mut parts = agents.into_iter().chain(beside);
        let Some(mut all) = parts.next() else {
            continue;
        };
        for part in parts {
            all.start = all.start.min(part.start);
            all.end = all.end.max(part.end);
            all.run.spans.extend(part.run.spans);
            all.run.calls.extend(part.run.calls);
            all.run.of_subagents += part.run.of_subagents;
            all.run.doubt = all.run.doubt.or(part.run.doubt);
        }
        if all.run.agent.is_none() && !is_of_agent(&all.run.spans, links) {
            of_nobody.extend(all.run.calls);
            continue;
        }
        all.run.refuse(problem);
        kept.push(all);
    }
    (kept, of_nobody)
}

/// The work that went on for longest up to a time, and the same below another missing span.
#[derive(Default)]
struct Latest(Vec<(u64, Option<u64>)>);

impl Latest {
    fn add(&mut self, end: u64, below: Option<u64>) {
        match self.0.iter_mut().find(|(_, other)| *other == below) {
            Some((latest, _)) => *latest = end.max(*latest),
            None => self.0.push((end, below)),
        }
        self.0.sort_unstable_by_key(|(end, _)| Reverse(*end));
        self.0.truncate(2);
    }
}

/// Looks at what went on when the first span below a missing one began. The missing one can have
/// stood in that. Gives the missing spans that were steps inside a call of a run.
fn check_gaps(
    gaps: &BTreeMap<u64, Gap>,
    links: &Links,
    runs: &mut [Work],
    others: &[Work],
) -> HashSet<u64> {
    let mut runs_below: HashMap<u64, Vec<usize>> = HashMap::new();
    for (number, run) in runs.iter().enumerate() {
        if let Some(id) = run.below {
            runs_below.entry(id).or_default().push(number);
        }
    }
    let numbers = (0..runs.len()).map(Some);
    let all = runs
        .iter()
        .zip(numbers)
        .chain(others.iter().zip([None].into_iter().cycle()));
    let mut all: Vec<_> = all
        .map(|(work, run)| (work.start, work.end, work.below, run))
        .collect();
    all.sort_unstable();
    let mut all = all.into_iter().peekable();
    let mut gaps: Vec<(u64, &Gap)> = gaps.iter().map(|(id, gap)| (*id, gap)).collect();
    gaps.sort_by_key(|(_, gap)| gap.start);

    let mut latest = Latest::default();
    let mut going_on: Vec<usize> = Vec::new();
    let mut doing: HashMap<usize, Doing> = HashMap::new();
    let mut explained = HashSet::new();
    for (id, gap) in gaps.iter().copied() {
        let Some(start) = gap.start else {
            runs.iter_mut()
                .for_each(|work| work.run.refuse(LACKS_SPANS));
            continue;
        };
        while let Some((_, end, below, run)) = all.next_if(|(other, ..)| *other <= start) {
            latest.add(end, below);
            going_on.extend(run);
        }
        let mut others = latest.0.iter().filter(|(_, below)| *below != Some(id));
        if others.any(|(end, _)| *end >= start) {
            for run in runs_below.get(&id).into_iter().flatten() {
                runs[*run].run.refuse(CAN_BE_SUBAGENT);
            }
        }
        going_on.retain(|number| {
            let Work {
                run, end, below, ..
            } = &mut runs[*number];
            if *below == Some(id) {
                return true;
            }
            if run.doubt.is_some() || *end < start {
                return false;
            }
            let doing = doing
                .entry(*number)
                .or_insert_with(|| Doing::of(run, links));
            let is_explained = doing.explains(gap, links);
            if is_explained {
                explained.insert(id);
            } else {
                run.refuse(LACKS_SPANS);
            }
            is_explained
        });
    }
    // Nothing says when a run was over if the span above its agent is missing.
    let is_lost = |(id, gap): &(u64, &Gap)| {
        let is_call = gap.parts.values().any(|part| !part.is_of_session);
        is_call && !gap.has_work && !explained.contains(id)
    };
    let lost: Vec<_> = gaps.iter().filter(|gap| is_lost(gap)).collect();
    for work in runs.iter_mut().filter(|work| work.run.lacks_spans) {
        let mut others = lost.iter().filter(|(id, _)| Some(*id) != work.below);
        let conversation = work.conversation;
        if others.any(|(_, gap)| {
            gap.conversation
                .zip(conversation)
                .is_none_or(|(a, b)| a == b)
        }) {
            work.run.refuse(LACKS_SPANS);
        }
    }
    explained
}

/// Calls that an agent recorded, by the name that it has for the tool.
#[derive(Default)]
struct Recorded<'a> {
    by_name: HashMap<&'a str, Vec<(u64, u64)>>,
    /// The same by the name that a server has for the tool, as far as it was asked for.
    by_tool: HashMap<&'a str, Times>,
}

impl<'a> Recorded<'a> {
    fn add(&mut self, at: usize, period: Option<(u64, u64)>, links: &Links<'_, 'a>) {
        if let (Some(name), Some(period)) = (links.tool(at), period) {
            self.by_name.entry(name).or_default().push(period);
        }
    }

    /// Whether the agent recorded the same call.
    fn has(&mut self, at: usize, links: &Links<'_, 'a>) -> bool {
        let Some(tool) = links.tool(at) else {
            return false;
        };
        let by_name = &self.by_name;
        let times = self.by_tool.entry(tool).or_insert_with(|| {
            let calls = by_name
                .iter()
                .filter(|(name, _)| is_tool_over_mcp(name, tool));
            Times::new(calls.flat_map(|(_, periods)| periods).copied().collect())
        });
        let period = links.known_period(at);
        period.is_some_and(|period| times.overlap(period))
    }
}

/// Where the call of a server has to be among those of an agent, as far as this is known.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Scope {
    Run(usize),
    Trace(u128),
    File,
}

/// Looks for calls that a server or nobody recorded, while no agent did. The runs that went on then
/// can lack them. If the span above an agent is missing, nothing says when its run began and ended.
/// Gives the number of all calls that belong to no agent.
fn check_outside(links: &Links, runs: &mut [Work], of_nobody: &HashSet<usize>) -> usize {
    let agents: HashSet<usize> = runs.iter().filter_map(|work| work.run.agent).collect();
    let trace = |run: &Run| run.spans.first().map(|at| links.spans[*at].trace);
    let traces: HashSet<u128> = runs.iter().filter_map(|work| trace(&work.run)).collect();
    let is_outside = |at: &usize| match links.roles[*at] {
        Role::Record(tool) => tool.is_some() && !links.places[*at].is_of_others,
        _ => of_nobody.contains(at),
    };
    let scope = |at: usize| match links.places[at].agent {
        Some(agent) if agents.contains(&agent) => Scope::Run(agent),
        _ if traces.contains(&links.spans[at].trace) => Scope::Trace(links.spans[at].trace),
        _ => Scope::File,
    };
    let outside: Vec<usize> = (0..links.spans.len()).filter(is_outside).collect();
    let mut recorded: HashMap<Scope, Recorded> = HashMap::new();
    for at in &outside {
        recorded.entry(scope(*at)).or_default();
    }
    for (at, place) in links.places.iter().enumerate() {
        let is_call = matches!(links.roles[at], Role::Call(_));
        if !is_call || place.is_in_record || of_nobody.contains(&at) {
            continue;
        }
        let scopes = [Scope::Trace(links.spans[at].trace), Scope::File];
        for scope in place.agent.map(Scope::Run).into_iter().chain(scopes) {
            if let Some(recorded) = recorded.get_mut(&scope) {
                recorded.add(at, links.known_period(at), links);
            }
        }
    }
    let mut alone: HashMap<Scope, Vec<(u64, &str)>> = HashMap::new();
    for at in &outside {
        let scope = scope(*at);
        if !recorded.entry(scope).or_default().has(*at, links) {
            let call = (links.period(*at).0, links.tool(*at).unwrap_or("unknown"));
            alone.entry(scope).or_default().push(call);
        }
    }
    alone.values_mut().for_each(|calls| calls.sort_unstable());
    for Work {
        run, start, end, ..
    } in runs
    {
        let (start, end) = match run.lacks_spans {
            true => (0, u64::MAX),
            false => (*start, *end),
        };
        let of_run = run.agent.map(Scope::Run);
        let of_trace = trace(run).map(Scope::Trace);
        let scopes = [of_run, of_trace, Some(Scope::File)];
        let scopes = scopes.into_iter().flatten();
        for calls in scopes.filter_map(|scope| alone.get(&scope)) {
            let next = calls.partition_point(|(other, _)| *other < start);
            if let Some((_, tool)) = calls.get(next).filter(|(other, _)| *other <= end) {
                run.refuse(format!(
                    "a call of '{}' was recorded that can be one of its own, but its agent did \
                     not record it. Trace the calls of the agent, or leave the spans of the server \
                     out",
                    shortened(tool, SHOWN)
                ));
            }
        }
    }
    outside.len()
}

/// Leaves out what a client of MCP recorded about the other calls of a run. If two other libraries
/// recorded the same calls side by side, nothing says which of them are the same.
fn without_copies(mut run: Run, links: &Links) -> Run {
    let is_of_client = |at: &usize| {
        let span = &links.spans[*at];
        span.is_of_client && span.shows(MCP_CALL.0)
    };
    // A call without an end can be the same as each later one.
    let (mut recorded, mut open) = (Recorded::default(), Recorded::default());
    for at in run.calls.iter().filter(|at| !is_of_client(at)) {
        recorded.add(*at, links.known_period(*at), links);
        open.add(*at, Some(links.period(*at)), links);
    }
    run.calls
        .retain(|at| !is_of_client(at) || !recorded.has(*at, links));
    let mut of_client = run.calls.iter().filter(|at| is_of_client(at));
    if of_client.any(|at| open.has(*at, links)) {
        run.refuse(LACKS_SPANS);
    }

    let calls = run
        .calls
        .iter()
        .map(|at| (links.tool(*at), links.period(*at), *at));
    let mut calls: Vec<_> = calls.collect();
    calls.sort_unstable();
    let mut last: HashMap<&str, u64> = HashMap::new();
    let mut last_tool = None;
    for (tool, (start, end), at) in calls {
        if mem::replace(&mut last_tool, tool) != tool {
            last.clear();
        }
        let Some(library) = links.spans[at].written_by else {
            continue;
        };
        if last
            .iter()
            .any(|(other, end)| *other != library && *end > start)
        {
            run.refuse(format!(
                "two libraries recorded calls of '{}' at the same time, which can be the same \
                 calls. Trace with only one of them",
                shortened(tool.unwrap_or("unknown"), SHOWN)
            ));
            break;
        }
        let latest = last.entry(library).or_default();
        *latest = end.max(*latest);
    }
    run
}
