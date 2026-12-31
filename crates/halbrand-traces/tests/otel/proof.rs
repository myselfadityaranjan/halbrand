//! Runs count only if their spans prove which calls the agent made.

use halbrand_traces::{read_traces, Spans, ToolMap, Trace, TraceError};
use serde_json::{json, Value};

use crate::build::{
    agent, and, call, export, in_trace, named, of_instance, of_program, span, with, written_by,
};

const LACKS_SPANS: &str = "a span of its trace is missing or has no end";
const LACKS_ATTRIBUTES: &str = "a span lost attributes";
const LACKS_ASKED: &str = "the model asked for more calls than there are spans of calls";
const ENDS_WITH_CALL: &str = "it ends with the call of a tool and not with an answer";
const NO_AGENT: &str = "no span says that an agent made its calls";
const PART: &str = "its agent works for a team, a crew or a conversation";
const NOT_IN_CALL: &str = "an agent that works itself has another one inside it that made calls";
const BESIDE_CALL: &str = "an agent began while a call of another one went on";
const CONVERSATIONS: &str = "its spans name several conversations";
const SAME_CONVERSATION: &str = "another run in the file names the same conversation";
const PROGRAMS: &str = "several programs recorded it";
const LIBRARIES: &str = "several libraries recorded its calls";
const ONLY_OF_MCP: &str = "a client of MCP recorded its calls";
const OUTSIDE: &str = "a call of 'buy' was recorded that can be one of its own";
/// All reasons why the spans of a run do not prove its calls.
const REASONS: [&str; 14] = [
    LACKS_SPANS,
    LACKS_ATTRIBUTES,
    LACKS_ASKED,
    ENDS_WITH_CALL,
    NO_AGENT,
    PART,
    NOT_IN_CALL,
    BESIDE_CALL,
    CONVERSATIONS,
    SAME_CONVERSATION,
    PROGRAMS,
    LIBRARIES,
    ONLY_OF_MCP,
    OUTSIDE,
];
/// The library of OpenInference that writes a span for each step of LangGraph.
const LANGCHAIN: &str = "openinference.instrumentation.langchain";

fn read(text: &str) -> Vec<Trace> {
    let tools: ToolMap = "[otel]\nx = \"other\"".parse().unwrap();
    read_traces(text, &tools, None).unwrap()
}

/// The tools of each run in order, or the start of the reason why it is not used.
fn runs(text: &str) -> Vec<String> {
    let traces = read(text);
    let runs = traces.iter().map(|trace| match &trace.actions {
        Ok(actions) => {
            let tools = actions.tools.iter().map(|(_, tool)| &**tool);
            tools.collect::<Vec<_>>().join(" ")
        }
        Err(TraceError::NotProven { problem }) => {
            let known = REASONS.iter().find(|known| problem.starts_with(**known));
            known.map_or(problem.clone(), |known| (*known).to_owned())
        }
        Err(other) => other.to_string(),
    });
    runs.collect()
}

fn runs_of(parts: &[&[Value]]) -> Vec<String> {
    runs(&export(&parts.concat()))
}

/// What the first run says about its whole file.
fn of_file(text: &str) -> Spans {
    read(text).remove(0).origin.spans.unwrap()
}

fn tool(id: u64, parent: u64, name: &str) -> Value {
    call(id, parent, (id, id), name, json!({}))
}

fn chat(id: u64, parent: u64) -> Value {
    let fields = json!({"gen_ai.operation.name": "chat"});
    span(id, parent, "chat", (id, id), fields)
}

fn chain(id: u64, parent: u64, times: (u64, u64)) -> Value {
    let fields = json!({"openinference.span.kind": "CHAIN"});
    span(id, parent, "step", times, fields)
}

/// The call that a server of MCP recorded.
fn on_server(id: u64, parent: u64, at: u64, name: &str) -> Value {
    let fields = json!({"mcp.method.name": "tools/call", "gen_ai.tool.name": name});
    with(span(id, parent, "tools/call", (at, at), fields), "kind", 2)
}

/// The same span below a parent in another program.
fn from_outside(span: Value) -> Value {
    with(span, "flags", 0x301)
}

fn open(span: Value) -> Value {
    with(span, "endTimeUnixNano", "0")
}

/// The span of a program that starts agents.
fn job() -> Value {
    span(60, 0, "job", (0, 99), json!({}))
}

fn in_conversation<const N: usize>(name: &str, spans: [Value; N]) -> [Value; N] {
    spans.map(|span| and(span, "session.id", name))
}

#[test]
fn a_trace_that_lacks_a_span_proves_none_of_its_runs() {
    let of = |id| [agent(id, 60, (id, id + 9)), tool(id + 1, id, "a")];
    let all = [&[job()][..], &of(10), &of(20)];
    assert_eq!(runs_of(&all), ["a", "a"]);
    // Nothing says what the missing span was, so it can have been a part of each of them.
    let query = span(5, 70, "SELECT", (5, 5), json!({}));
    let beside = [&[query][..], &all.concat()].concat();
    assert_eq!(runs(&export(&beside)), [LACKS_SPANS; 2]);
    assert_eq!(runs_of(&all[1..]), [LACKS_SPANS; 2]);
    // A span that never ended comes from a program that was stopped.
    for at in 0..5 {
        let mut stopped = all.concat();
        stopped[at] = open(stopped[at].clone());
        assert_eq!(runs(&export(&stopped)), [LACKS_SPANS; 2], "{at}");
    }
    // Another trace has nothing to do with it.
    let apart = [agent(30, 0, (30, 39)), tool(31, 30, "a")].map(|span| in_trace(span, 2));
    assert_eq!(
        runs(&export(&[&beside[..], &apart].concat())),
        [LACKS_SPANS, LACKS_SPANS, "a"]
    );
}

#[test]
fn a_run_can_stand_below_a_program_that_is_not_in_the_file() {
    let own = [agent(1, 70, (0, 9)), tool(2, 1, "a")];
    let [top, step] = own.clone();
    assert_eq!(runs(&export(&own)), [LACKS_SPANS]);
    // A flag says so, or the kind of a span that answers a request.
    let flagged = from_outside(top.clone());
    let served = with(top, "kind", 2);
    for top in [&flagged, &served] {
        assert_eq!(runs(&export(&[top.clone(), step.clone()])), ["a"]);
    }
    // Several programs can have asked for runs in one trace, and for something else beside one.
    let other = [
        from_outside(agent(11, 71, (0, 9))),
        tool(12, 11, "b"),
        from_outside(span(13, 71, "SELECT", (3, 3), json!({}))),
    ];
    let own = [flagged, step];
    assert_eq!(runs_of(&[&own, &other]), ["a", "b"]);
    // What stands below another missing span can be all that is left of a call.
    let query = from_outside(span(3, 72, "SELECT", (3, 3), json!({})));
    assert_eq!(runs_of(&[&own, &other, &[query]]), [LACKS_SPANS; 2]);
}

#[test]
fn a_span_that_lost_its_attributes_can_have_been_a_call() {
    let lossy = |parent, more: Value| {
        let span = span(5, parent, "x", (5, 6), more);
        with(span, "droppedAttributesCount", 2)
    };
    let own = [agent(1, 0, (0, 9)), tool(2, 1, "a")];
    let found = |lossy: Value| runs(&export(&[&own[..], &[lossy]].concat()));
    assert_eq!(found(lossy(1, json!({"x": "y"}))), [LACKS_ATTRIBUTES]);
    // These still say that it was no call.
    for more in [
        json!({"openinference.span.kind": "RETRIEVER"}),
        json!({"llm.model_name": "x"}),
        json!({"gen_ai.operation.name": "chat"}),
    ] {
        assert_eq!(found(lossy(1, more)), ["a"]);
    }
}

#[test]
fn a_member_of_a_team_alone_is_only_a_part_of_a_run() {
    let kind = |kind: &str| json!({"openinference.span.kind": kind});
    let members = [
        span(2, 1, "Writer._execute_core", (0, 9), kind("AGENT")),
        span(2, 1, "conversation.run", (0, 9), json!({})),
        span(2, 1, "autogen process writer_1", (0, 9), json!({})),
    ];
    for member in members {
        let step = tool(3, 2, "a");
        let whole = [agent(1, 0, (0, 9)), member.clone(), step.clone()];
        assert_eq!(runs(&export(&whole)), ["a"]);
        let alone = [with(member, "parentSpanId", ""), step];
        assert_eq!(runs(&export(&alone)), [PART]);
        // The rest of its run can stand in another trace, whatever the trace is called.
        let whole = whole.map(|span| in_trace(span, 2));
        assert_eq!(
            runs_of(&[&alone, &whole]),
            [
                PART,
                "a call of 'a' was recorded that can be one of its own, but nothing links it \
              to one. Pass the context of the trace on to threads and servers, so that what a \
              server records stands below the call, or leave out the spans of MCP"
            ]
        );
    }
}

#[test]
fn an_agent_in_another_one_is_a_subagent_only_in_a_call() {
    let team = [
        agent(1, 0, (0, 30)),
        named(2, 1, (1, 9), "one"),
        tool(3, 2, "a"),
        named(12, 1, (11, 19), "two"),
        tool(13, 12, "b"),
    ];
    assert_eq!(runs(&export(&team)), ["a b"]);
    // One that works itself can have handed over to the others, or can have asked them for help.
    assert_eq!(runs_of(&[&team, &[chat(10, 1)]]), [NOT_IN_CALL]);
    assert_eq!(runs_of(&[&team, &[tool(10, 1, "c")]]), [NOT_IN_CALL]);
    // The same if it is the topmost step of a graph, or stands around it without working itself.
    let graph = [chain(1, 0, (0, 30)), chat(10, 1)];
    assert_eq!(runs_of(&[&graph, &team[1..]]), [NOT_IN_CALL]);
    let around = [agent(40, 0, (0, 40)), agent(1, 40, (0, 30)), chat(10, 1)];
    assert_eq!(runs_of(&[&around, &team[1..]]), [NOT_IN_CALL]);

    let helper = |parent| [named(21, parent, (21, 28), "helper"), tool(22, 21, "b")];
    let own = [
        agent(1, 0, (0, 30)),
        chat(10, 1),
        call(20, 1, (20, 29), "ask", json!({})),
    ];
    let helped = export(&[&own[..], &helper(20)].concat());
    assert_eq!(runs(&helped), ["ask"]);
    assert_eq!(of_file(&helped).calls_of_subagents, 1);
    // One that made no call changes nothing.
    assert_eq!(runs_of(&[&own, &helper(1)[..1], &[chat(22, 21)]]), ["ask"]);
}

#[test]
fn an_agent_that_began_beside_a_call_can_be_a_subagent() {
    let team = |end| {
        [
            span(
                1,
                0,
                "x",
                (0, 30),
                json!({"traceloop.span.kind": "workflow"}),
            ),
            named(2, 1, (1, 12), "one"),
            call(3, 2, (3, end), "ask", json!({})),
            named(5, 1, (5, 8), "two"),
            tool(6, 5, "b"),
        ]
    };
    // OpenLLMetry puts a subagent beside the agent, although a call started it.
    assert_eq!(runs(&export(&team(10))), [BESIDE_CALL]);
    assert_eq!(runs(&export(&team(5))), ["ask b"]);
    // Two agents of a team can work at the same time.
    let mut both = team(4);
    both[2] = tool(9, 2, "a");
    assert_eq!(runs(&export(&both)), ["b a"]);
}

#[test]
fn a_graph_that_names_several_conversations_can_be_several_runs() {
    let of = |id: u64, name: &str| {
        let steps = [chat(id, 1), tool(id + 1, 1, name)];
        in_conversation(name, steps)
    };
    let around = |top: Value| runs_of(&[&[top], &of(10, "a"), &of(20, "b")]);
    assert_eq!(around(chain(1, 0, (0, 30))), [CONVERSATIONS]);
    assert_eq!(around(agent(1, 0, (0, 30))), ["a b"]);
    // Without anything that marks an agent, each conversation is one run. This one stops the first.
    let done = in_conversation("a", [chat(15, 1)]);
    let two = [
        &[span(1, 0, "x", (0, 30), json!({}))][..],
        &of(10, "a"),
        &done,
        &of(20, "b"),
    ];
    assert_eq!(runs_of(&two), ["a", ENDS_WITH_CALL]);
}

#[test]
fn runs_of_one_conversation_at_the_same_time_can_be_one() {
    let of = |trace, times: (u64, u64), name: &str| {
        let own = [agent(1, 0, times), call(2, 1, times, "a", json!({}))];
        in_conversation(name, own).map(|span| in_trace(span, trace))
    };
    let first = of(1, (0, 9), "x");
    let found = |others: &[[Value; 2]]| runs_of(&[&first, &others.concat()]);
    // Threads of one workflow can lose the context of its trace.
    let both = [SAME_CONVERSATION; 2];
    assert_eq!(found(&[of(2, (3, 5), "x")]), both);
    assert_eq!(found(&[of(2, (9, 12), "x")]), both);
    assert_eq!(found(&[of(2, (3, 5), "y")]), ["a", "a"]);
    // Two turns of a conversation come one after the other.
    let turns = [
        of(2, (10, 30), "x"),
        of(3, (12, 15), "x"),
        of(4, (20, 21), "x"),
    ];
    assert_eq!(found(&turns[..1]), ["a", "a"]);
    assert_eq!(found(&turns), ["a", both[0], both[0], both[0]]);
    // Two programs can have two clocks, and one agent can lack its start.
    let later = of(2, (10, 30), "x");
    let two = [export(&first), of_instance("x", &later)].join("\n");
    assert_eq!(runs(&two), both);
    let [top, tool] = later;
    let unknown = [with(top, "startTimeUnixNano", "0"), tool];
    assert_eq!(found(&[unknown]), both);
    // One that called nothing looked for a title or the like.
    let [top, _] = of(2, (3, 5), "x");
    let title = [top, in_trace(chat(2, 1), 2)];
    assert_eq!(runs_of(&[&first, &title])[0], "a");
}

/// A program without the span of an agent, each of whose steps is a trace of its own.
fn spread(name: &str, last_talk: &str) -> Vec<Value> {
    let asked = |id, talk: &str| {
        let fields = json!({"gen_ai.operation.name": "llm_call", "gen_ai.input.messages": talk});
        span(id, 0, "llm_call", (id, id), fields)
    };
    let own = [
        asked(1, ""),
        tool(2, 0, "a"),
        tool(3, 0, "b"),
        asked(4, last_talk),
    ];
    let own = own.into_iter().zip(1..);
    let own = own.map(|(step, trace)| in_trace(step, trace));
    own.map(|step| and(step, "gen_ai.conversation.id", name))
        .collect()
}

#[test]
fn what_names_one_conversation_and_stands_in_no_agent_is_one_run() {
    let twice = r#"{"functionCall":{}} {"functionCall":{}}"#;
    let own = spread("x", twice);
    assert_eq!(runs(&export(&own)), ["a b"]);
    assert!(!of_file(&export(&own)).has_agent);
    let other: Vec<Value> = spread("y", twice)
        .into_iter()
        .map(|span| with(span, "traceId", "a".repeat(32)))
        .collect();
    assert_eq!(runs_of(&[&own, &other]), ["a b", "a b"]);
    // It was stopped, or could not send what came then.
    assert_eq!(runs(&export(&own[..3])), [ENDS_WITH_CALL]);
    assert_eq!(runs_of(&[&own[..2], &own[3..]]), [LACKS_ASKED]);
    // The agent can forget a part of a long talk.
    assert_eq!(runs(&export(&spread("x", ""))), ["a b"]);
    // Without the conversation, only their trace holds calls and questions together.
    let request = |name: &str| {
        let top = with(span(1, 0, "POST /run", (0, 9), json!({})), "kind", 2);
        let own = [top, chat(2, 1), tool(3, 1, "a"), chat(4, 1)];
        own.map(|span| and(span, name, "x"))
    };
    assert_eq!(runs(&export(&request("user.id"))), [NO_AGENT]);
    assert_eq!(runs(&export(&request("session.id"))), ["a"]);
    // An agent that names the same conversation can have made these calls.
    let of_agent = [agent(1, 0, (20, 29)), tool(22, 1, "c")];
    let of_agent = of_agent.map(|span| in_trace(and(span, "session.id", "x"), 9));
    let both = export(&[&own[..], &of_agent].concat());
    assert_eq!(runs(&both), ["c"]);
    assert_eq!(of_file(&both).calls_outside, 2);
}

#[test]
fn calls_that_several_programs_recorded_have_no_order() {
    let workflow = span(1, 0, "workflow.run", (0, 30), json!({}));
    let member = |id| {
        let top = from_outside(agent(id, 1, (id, id + 8)));
        [top, tool(id + 1, id, "a")]
    };
    let text = |first: Value, second: Value, last: &[Value]| {
        let workflow = [&[workflow.clone()][..], &member(2)].concat();
        [
            of_program(first, "", &workflow),
            of_program(second, "", last),
        ]
        .join("\n")
    };
    let named = |name: &str| json!({"service.name": name});
    let found = |first, second| runs(&text(first, second, &member(12)));
    assert_eq!(found(named("a"), named("b")), [PROGRAMS]);
    // Two programs of the same name can run on two machines.
    for name in ["service.instance.id", "host.id"] {
        let instance = |id: &str| json!({"service.name": "a", name: id});
        assert_eq!(found(instance("1"), instance("2")), [PROGRAMS], "{name}");
        assert_eq!(found(instance("1"), instance("1")), ["a a"], "{name}");
    }
    // One that made no call does not matter.
    let idle = text(named("a"), named("b"), &member(12)[..1]);
    assert_eq!(runs(&idle), ["a"]);
}

#[test]
fn calls_that_several_libraries_recorded_can_be_the_same() {
    let top = |library| written_by(library, &[agent(1, 0, (0, 9))]);
    let step = |library, step: Value| written_by(library, &[step]);
    let over_mcp = json!({"mcp.method.name": "tools/call"});
    let of_client = |id, parent| {
        let name = "MCP send tools/call search";
        with(
            span(id, parent, name, (id, id), over_mcp.clone()),
            "kind",
            3,
        )
    };
    let search = || tool(2, 1, "web_search");
    let found = |lines: &[String]| runs(&lines.join("\n"));
    let both = [top("x"), step("x", search()), step("mcp", of_client(3, 1))];
    assert_eq!(found(&both), [LIBRARIES]);
    let inside = [top("x"), step("x", search()), step("mcp", of_client(3, 2))];
    assert_eq!(found(&inside), ["web_search"]);
    // Alone, the client does not show the calls of other tools, unless the agent has the same author.
    let alone = [top("x"), step("mcp", of_client(3, 1))];
    assert_eq!(found(&alone), [ONLY_OF_MCP]);
    let same = [top("x"), step("x", of_client(3, 1))];
    assert_eq!(found(&same), ["search"]);
    // Nothing says who wrote these.
    assert_eq!(found(&[top(""), step("", of_client(3, 1))]), [ONLY_OF_MCP]);
}

#[test]
fn a_call_of_nobody_speaks_against_every_run_that_can_have_made_it() {
    let of = |trace, end| {
        let own = [agent(1, 0, (0, end)), tool(2, 1, "a")];
        own.map(|span| in_trace(span, trace))
    };
    let own = [of(1, 9), of(2, 3)].concat();
    // A client of MCP can keep the context in which it was started, so the trace says nothing.
    for (trace, parent) in [(1, 1), (2, 1), (3, 0)] {
        let buy = in_trace(on_server(5, parent, 5, "buy"), trace);
        let spans = [&own[..], std::slice::from_ref(&buy)].concat();
        let expected = match trace {
            // It went on for as long as something stands in it.
            2 => [OUTSIDE, OUTSIDE],
            _ => [OUTSIDE, "a"],
        };
        assert_eq!(runs(&export(&spans)), expected, "{trace}");
        assert_eq!(of_file(&export(&spans)).calls_outside, 1);
        // Another program can have another clock.
        let apart = [of_instance("x", &own), of_instance("y", &[buy])].join("\n");
        assert_eq!(runs(&apart)[1], OUTSIDE);
    }
    // Inside a call, it is a record of that call.
    let linked = on_server(5, 2, 2, "buy");
    assert_eq!(runs_of(&[&own, &[linked]]), ["a", "a"]);
    // The server can leave out the name of the tool.
    let unnamed = json!({"mcp.method.name": "tools/call"});
    let unnamed = with(span(5, 0, "tools/call", (5, 5), unnamed), "kind", 2);
    let text = export(&[&own[..], &[in_trace(unnamed, 3)]].concat());
    let reason = "a call of 'unknown' was recorded that can be one of its own";
    assert!(runs(&text)[0].starts_with(reason));
}

#[test]
fn work_of_an_unknown_kind_that_names_a_tool_can_be_a_call() {
    let own = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 4), "ask", json!({})),
        named(3, 2, (2, 3), "helper"),
    ];
    let found = |parent, name: &str| {
        let fields = json!({"gen_ai.operation.name": "use_it", name: "buy"});
        let odd = span(5, parent, "x", (3, 3), fields);
        runs_of(&[&own, &[odd]])
    };
    for name in [
        "gen_ai.tool.name",
        "tool.name",
        "tool_name",
        "ai.toolCall.name",
    ] {
        let refused = found(1, name);
        assert!(refused[0].contains("use_it"), "{refused:?}");
        // Inside a call or a subagent, it is no work of the agent.
        assert_eq!(found(2, name), ["ask"]);
        assert_eq!(found(3, name), ["ask"]);
    }
    // Steps of all kinds have such a name.
    assert_eq!(found(1, "traceloop.entity.name"), ["ask"]);
}

#[test]
fn a_node_of_a_graph_is_a_step_also_if_its_name_marks_it_as_an_agent() {
    let step = |id, parent, name: &str, times| {
        let is_marked = name.contains("agent");
        let kind = if is_marked { "AGENT" } else { "CHAIN" };
        let fields = json!({"openinference.span.kind": kind});
        span(id, parent, name, times, fields)
    };
    let graph = |first: u64, parent, name: &str| {
        let of = |id| first + id;
        [
            step(first, parent, name, (first, of(8))),
            step(of(1), first, "test_agent", (of(1), of(3))),
            chat(of(2), of(1)),
            step(of(4), first, "tools", (of(4), of(6))),
            tool(of(5), of(4), "a"),
            chat(of(7), first),
        ]
    };
    let found = |spans: &[Value]| runs(&written_by(LANGCHAIN, spans));
    for name in ["swe_agent", "LangGraph"] {
        assert_eq!(found(&graph(10, 0, name)), ["a"]);
        // Nodes can start other graphs.
        let inner = [&graph(10, 0, name)[..], &graph(30, 11, name)].concat();
        assert_eq!(found(&inner), ["a a"]);
        // A job can start several graphs.
        let several = [&[job()][..], &graph(10, 60, name), &graph(30, 60, name)].concat();
        assert_eq!(found(&several), ["a", "a"]);
    }
    // Another library can write an agent of its own around it.
    let around = [
        written_by("x", &[agent(1, 0, (0, 99))]),
        written_by(LANGCHAIN, &graph(10, 1, "swe_agent")),
    ];
    assert_eq!(runs(&around.join("\n")), ["a"]);
}

#[test]
fn what_is_left_beside_the_runs_is_counted() {
    let own = [agent(1, 0, (0, 9)), tool(2, 1, "a")];
    let found = |left: &[Value]| {
        let left = left.iter().map(|span| in_trace(span.clone(), 2));
        let text = export(&[&own[..], &Vec::from_iter(left)].concat());
        let file = of_file(&text);
        let counts = [
            file.traces_without_calls,
            file.calls_outside,
            file.calls_of_subagents,
        ];
        (runs(&text), counts)
    };
    let run = || vec!["a".to_owned()];
    // It asked a model and called nothing.
    assert_eq!(found(&[chat(31, 0)]), (run(), [1, 0, 0]));
    assert_eq!(found(&[chain(31, 0, (31, 32))]), (run(), [1, 0, 0]));
    // Only its call is left, which a gateway can have written.
    assert_eq!(found(&[tool(32, 0, "b")]), (run(), [0, 1, 0]));
    // The trace of a subagent.
    let mark = "lmnr.association.properties.metadata.delegate.parent_trace_id";
    let helper = [and(agent(31, 0, (31, 39)), mark, "x"), tool(32, 31, "b")];
    assert_eq!(found(&helper), (run(), [0, 0, 1]));
    // It says nothing about an agent.
    let other = span(31, 0, "GET /health", (31, 31), json!({}));
    assert_eq!(found(&[other]), (run(), [0, 0, 0]));
}

#[test]
fn numbers_can_be_written_as_names() {
    let failed = |code: Value| {
        let error = json!({"key": "exception.type",
            "value": {"stringValue": "openai.RateLimitError"}});
        let event = json!({"name": "exception", "attributes": [error]});
        let top = with(agent(1, 0, (0, 9)), "events", vec![event]);
        let top = with(top, "status", json!({"code": code}));
        runs(&export(&[top, tool(2, 1, "a")]))
    };
    let refused = ["the run did not end by itself: openai.RateLimitError"];
    assert_eq!(failed(json!(2)), refused);
    assert_eq!(failed(json!("STATUS_CODE_ERROR")), refused);
    assert_eq!(failed(json!("STATUS_CODE_OK")), ["a"]);
    let own = [agent(1, 0, (0, 9)), tool(2, 1, "a")];
    let served = with(on_server(3, 1, 2, "buy"), "kind", "SPAN_KIND_SERVER");
    assert_eq!(runs_of(&[&own, &[served]]), [OUTSIDE]);
}

#[test]
fn a_copy_of_a_span_from_before_its_end_changes_nothing() {
    let own = [agent(1, 0, (0, 9)), tool(2, 1, "a")];
    let copies = own.clone().map(open);
    assert_eq!(runs_of(&[&copies, &own]), ["a"]);
    assert_eq!(runs_of(&[&own, &copies]), ["a"]);
}

#[test]
fn the_docs_explain_each_refusal() {
    let docs = include_str!("../../../../docs/data-contract.md");
    let refusals = docs.split("##### What is refused").nth(1).unwrap();
    for reason in REASONS {
        let reason = reason.trim_start_matches("a call of 'buy' was recorded ");
        assert!(refusals.contains(reason), "{reason}");
    }
}
