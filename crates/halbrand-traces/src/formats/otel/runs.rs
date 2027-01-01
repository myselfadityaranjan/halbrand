//! Finds the runs of agents among the spans of a file, and which calls each of them made. A run
//! whose spans do not prove that gets a doubt, and is not used.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::iter::successors;

use halbrand_anor::shortened;

use super::names::{ASKED, TALK, TOOL};
use super::tree::{Role, Tree};
use crate::spans::SHOWN;
use crate::trace::TraceError;

const IS_PART: &str = "its agent works for a team, a crew or a conversation whose span is not \
     around it, so this can be only a part of the run. Keep the whole run in one trace with all of \
     its spans, or write a span with gen_ai.operation.name = invoke_workflow around it";
const NO_AGENT: &str =
    "no span says that an agent made its calls, so they can be one run, several \
     or a part of one. Write a span of the agent (gen_ai.operation.name = invoke_agent) around \
     each run, or name its conversation (gen_ai.conversation.id)";
const NOT_IN_CALL: &str = "an agent that works itself has another one inside it that made calls, \
     but no call started that one, so nothing says whether it is a subagent or a part of the run. \
     Start subagents in the call of a tool, and put agents that work together side by side below a \
     span with gen_ai.operation.name = invoke_workflow";
const BESIDE_CALL: &str =
    "an agent began while a call of another one went on, but does not stand in \
     it, so nothing says whether it is a subagent or a part of the run. Trace with a library that \
     puts subagents into the call that started them";
const SEVERAL_CONVERSATIONS: &str =
    "its spans name several conversations, but no span of an agent \
     stands around them, so they can be several runs. Write a span of the agent \
     (gen_ai.operation.name = invoke_agent) around each run";
const SAME_CONVERSATION: &str = "another run in the file names the same conversation, and nothing \
     shows that one was over before the other began, so they can be one run. Keep the whole run \
     in one trace, or write a file for each run";
const ENDS_WITH_CALL: &str =
    "it ends with the call of a tool and not with an answer of the model, \
     so it was stopped or its last spans were not sent. End the program so that all spans are sent";
const LACKS_ASKED: &str = "the model asked for more calls than there are spans of calls, so the \
     program was stopped or could not send some of them. End the program so that all spans are \
     sent, and export all of them";
const SEVERAL_PROGRAMS: &str = "several programs recorded it, and their clocks can differ, so \
     nothing shows the order of its calls. Record the agent and all of its calls in one program, \
     for example with a span with gen_ai.operation.name = execute_tool around each request";
const SEVERAL_LIBRARIES: &str = "several libraries recorded its calls, so one call can be there \
     twice. Trace the calls of tools with one library";
const ONLY_OF_MCP: &str = "a client of MCP recorded its calls and not the library that traced the \
     agent, so calls of other tools can be missing. Trace with a library that records all calls";

/// What was found in a file.
#[derive(Default)]
pub(super) struct Found {
    pub runs: Vec<Run>,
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
    /// The calls that the agent made itself.
    pub calls: Vec<usize>,
    /// How many calls its subagents made.
    pub of_subagents: usize,
    /// All of its spans, besides those inside its calls.
    pub spans: Vec<usize>,
    /// Why its spans do not prove that these are its calls.
    pub doubt: Option<TraceError>,
}

impl Run {
    /// The first doubt counts.
    fn refuse(&mut self, problem: impl Into<String>) {
        let problem = problem.into();
        self.doubt.get_or_insert(TraceError::NotProven { problem });
    }

    fn refuse_if(&mut self, is_doubtful: bool, problem: &str) {
        if is_doubtful {
            self.refuse(problem);
        }
    }
}

/// What makes spans one run.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
    /// They stand in the same topmost agent.
    Agent(usize),
    /// No agent stands around them, but they name the same conversation.
    Conversation(&'a str),
    /// Nothing but their trace holds them together.
    Trace(usize),
}

/// How long something went on, by the clock of a program.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Period {
    program: usize,
    start: u64,
    end: u64,
}

/// Finds the runs in all traces. Each topmost agent is a run with everything inside it. What stands
/// in no agent is a run if it names a conversation.
pub(super) fn find_runs(tree: &Tree) -> Found {
    let mut found = Found::default();
    let mut agents: BTreeSet<&str> = BTreeSet::new();
    let mut others = Vec::new();
    let mut can_be_of_any = Vec::new();
    for (key, mut run) in collect(tree, &mut found) {
        let records = run.spans.iter().copied();
        let records = records.filter(|at| matches!(tree.roles[*at], Role::Record(_)));
        found.outside += records.clone().count();
        can_be_of_any.extend(records);
        match key {
            Key::Agent(agent) => {
                run.agent = Some(agent);
                agents.extend(conversations(&run, tree));
                if matches!(tree.roles[agent], Role::Member) {
                    run.refuse(IS_PART);
                    can_be_of_any.extend(&run.calls);
                }
                found.runs.push(run);
            }
            _ => others.push((key, run)),
        }
    }
    for (key, mut run) in others {
        let asks = run.spans.iter().any(|at| tree.roles[*at].is_question());
        let is_of_agent = matches!(key, Key::Conversation(name) if agents.contains(name));
        if run.calls.is_empty() {
            let is_part = |at: &usize| matches!(tree.roles[*at], Role::Chain | Role::Unclear);
            found.without_calls += usize::from(asks || run.spans.iter().any(is_part));
        } else if is_of_agent || !(asks || run.doubt.is_some()) {
            found.outside += run.calls.len();
            can_be_of_any.extend(run.calls);
        } else {
            if matches!(key, Key::Trace(_)) {
                run.refuse(NO_AGENT);
                can_be_of_any.extend(&run.calls);
            }
            found.runs.push(run);
        }
    }
    for run in &mut found.runs {
        check(run, tree);
    }
    check_conversations(&mut found.runs, tree);
    check_outside(&mut found.runs, can_be_of_any, tree);
    found
}

/// Sorts the spans of each trace into runs.
fn collect<'a>(tree: &Tree<'_, 'a>, found: &mut Found) -> BTreeMap<Key<'a>, Run> {
    let mut runs: BTreeMap<Key, Run> = BTreeMap::new();
    for (number, trace) in tree.traces.iter().enumerate() {
        for at in trace.spans.iter().copied() {
            let place = &tree.places[at];
            let is_call = matches!(tree.roles[at], Role::Call(_));
            let key = match (place.run, place.conversation) {
                (Some(agent), _) => Key::Agent(agent),
                (None, Some(name)) => Key::Conversation(name),
                (None, None) => Key::Trace(number),
            };
            if trace.is_of_subagent || place.call.is_some() {
                let of_run = match key {
                    Key::Agent(_) if !trace.is_of_subagent => {
                        &mut runs.entry(key).or_default().of_subagents
                    }
                    _ => &mut found.of_subagents,
                };
                *of_run += usize::from(is_call && !tree.is_of_mcp(at));
                continue;
            }
            let run = runs.entry(key).or_default();
            run.spans.push(at);
            run.calls.extend(is_call.then_some(at));
            if let Some(defect) = trace.defect {
                run.refuse(defect);
            }
        }
    }
    runs
}

fn conversations<'a>(run: &Run, tree: &Tree<'_, 'a>) -> BTreeSet<&'a str> {
    let names = run.spans.iter();
    names
        .filter_map(|at| tree.places[*at].conversation)
        .collect()
}

/// When a span began and ended. What is not known counts as the first or the last moment.
fn period(at: usize, tree: &Tree) -> Period {
    let span = &tree.spans[at];
    Period {
        program: span.program,
        start: span.start.unwrap_or(0),
        end: span.end.unwrap_or(u64::MAX),
    }
}

/// From the first start to the last end. The agent can answer before its work is over.
fn period_of(run: &Run, tree: &Tree) -> Option<Period> {
    let periods = run.spans.iter().map(|at| period(*at, tree));
    periods.reduce(|all, one| Period {
        start: all.start.min(one.start),
        end: all.end.max(one.end),
        ..all
    })
}

/// Looks for what the spans of a run leave open by themselves.
fn check(run: &mut Run, tree: &Tree) {
    check_agents(run, tree);
    let unknown_call = run.spans.iter().find_map(|at| match tree.roles[*at] {
        Role::Unknown(name) if tree.spans[*at].first(TOOL).is_some() => Some(name),
        _ => None,
    });
    if let Some(name) = unknown_call {
        let name = shortened(name, SHOWN);
        run.doubt.get_or_insert(TraceError::UnknownCall { name });
    }
    let has_several = conversations(run, tree).len() > 1;
    let is_chain = |at: usize| matches!(tree.roles[at], Role::Chain);
    run.refuse_if(
        has_several && run.agent.is_some_and(is_chain),
        SEVERAL_CONVERSATIONS,
    );
    let work = run.spans.iter().copied();
    let work = work.filter(|at| tree.roles[*at].is_work());
    let last = work.clone().max_by_key(|at| tree.spans[*at].start);
    let ends_with_call = last.is_some_and(|at| matches!(tree.roles[at], Role::Call(_)));
    let talk = TALK.iter();
    let talk = talk.filter_map(|(name, _)| tree.spans[last?].text(name));
    let asked: usize = talk.map(|text| text.matches(ASKED.0).count()).sum();
    let programs: HashSet<usize> = run
        .agent
        .into_iter()
        .chain(work.clone())
        .map(|at| tree.spans[at].program)
        .collect();
    let library = |at: usize| tree.spans[at].library;
    let libraries: HashSet<usize> = run.calls.iter().map(|at| library(*at)).collect();
    let first = run.agent.or_else(|| {
        let mut work = work;
        work.find(|at| tree.roles[*at].is_question())
    });
    let is_of_client = |at: &usize| {
        let same = tree.spans[*at].written_by.is_some()
            && first.is_some_and(|f| library(f) == library(*at));
        tree.is_of_mcp(*at) && !same
    };
    let is_of_client = run.calls.iter().any(is_of_client);
    run.refuse_if(run.agent.is_none() && ends_with_call, ENDS_WITH_CALL);
    run.refuse_if(asked > run.calls.len(), LACKS_ASKED);
    run.refuse_if(programs.len() > 1, SEVERAL_PROGRAMS);
    run.refuse_if(libraries.len() > 1, SEVERAL_LIBRARIES);
    run.refuse_if(is_of_client, ONLY_OF_MCP);
}

/// Refuses a run if one of its agents can be the subagent of another one.
fn check_agents(run: &mut Run, tree: &Tree) {
    let agent_of = |at: usize| tree.places[at].agent;
    let work = run.spans.iter().filter(|at| tree.roles[**at].is_work());
    let working: HashSet<usize> = work.filter_map(|at| agent_of(*at)).collect();
    let calls = run.calls.iter().copied();
    let calls = calls.filter(|at| tree.roles[*at].is_work());
    let callers: BTreeSet<usize> = calls.clone().filter_map(agent_of).collect();

    let mut seen = HashSet::new();
    let is_in_other = callers.iter().any(|caller| {
        let around = successors(agent_of(*caller), |at| agent_of(*at));
        let mut around = around.take_while(|at| seen.insert(*at));
        around.any(|at| working.contains(&at))
    });

    // The last end of all calls that began before each one, in the order of their start.
    let times = |at: usize| Some((tree.spans[at].start?, tree.spans[at].end?));
    let mut calls: Vec<(u64, u64)> = calls.filter_map(times).collect();
    calls.sort_unstable();
    let mut last_end = 0;
    for (_, end) in &mut calls {
        last_end = last_end.max(*end);
        *end = last_end;
    }
    let is_beside_call = callers.iter().any(|caller| {
        let start = tree.spans[*caller].start.unwrap_or(0);
        let before = calls.partition_point(|(call, _)| *call < start);
        before > 0 && calls[before - 1].1 > start
    });
    run.refuse_if(is_in_other, NOT_IN_CALL);
    run.refuse_if(is_beside_call, BESIDE_CALL);
}

/// Refuses runs that name the same conversation, unless one was over before the next began. They can
/// be parts of one run whose threads lost the context of the trace.
fn check_conversations(runs: &mut [Run], tree: &Tree) {
    let mut named: BTreeMap<&str, Vec<(Period, usize)>> = BTreeMap::new();
    for (number, run) in runs.iter().enumerate() {
        // One without a call can be a question for a title or the like.
        let during = period_of(run, tree).filter(|_| !run.calls.is_empty());
        for name in conversations(run, tree) {
            let same = named.entry(name).or_default();
            same.extend(during.map(|during| (during, number)));
        }
    }
    for mut same in named.into_values() {
        same.sort_unstable();
        let programs: HashSet<usize> = same.iter().map(|(during, _)| during.program).collect();
        let mut last_end = None;
        for (at, (during, number)) in same.iter().enumerate() {
            let next = same.get(at + 1);
            let is_before_next = next.is_none_or(|(next, _)| during.end < next.start);
            let is_alone = is_before_next && last_end < Some(during.start);
            runs[*number].refuse_if(programs.len() > 1 || !is_alone, SAME_CONVERSATION);
            last_end = last_end.max(Some(during.end));
        }
    }
}

/// Refuses the runs that can have made one of these calls, which stand in no other run. That can be a
/// run in another trace: a client of MCP can keep the context in which it was started, and a thread
/// can lose that of its trace. Two programs can have different clocks, so what another one recorded
/// can have happened at any time.
fn check_outside(runs: &mut [Run], calls: Vec<usize>, tree: &Tree) {
    let mut of_program: BTreeMap<usize, BTreeMap<u64, usize>> = BTreeMap::new();
    for at in calls {
        let Period { program, start, .. } = period(at, tree);
        of_program.entry(program).or_default().insert(start, at);
    }
    for run in runs {
        let Some(during) = period_of(run, tree) else {
            continue;
        };
        let call = of_program.iter().find_map(|(program, calls)| {
            let times = match *program == during.program {
                true => during.start..=during.end,
                false => 0..=u64::MAX,
            };
            calls.range(times).next()
        });
        if let Some((_, at)) = call {
            run.refuse(format!(
                "a call of '{}' was recorded that can be one of its own, but nothing links it to \
                 one. Pass the context of the trace on to threads and servers, so that what a \
                 server records stands below the call, or leave out the spans of MCP",
                shortened(tree.tool(*at).unwrap_or("unknown"), SHOWN)
            ));
        }
    }
}
