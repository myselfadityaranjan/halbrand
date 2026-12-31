//! Runs count only if their spans prove which calls the agent made.

use std::slice;

use halbrand_traces::{read_traces, Spans, ToolMap, Trace, TraceError};
use serde_json::{json, Value};

use crate::build::{
    agent, and, call, export, in_trace, named, of_instance, of_program, span, with, written_by,
};

const STOPPED: &str = "the span of its agent is missing or has no end";
const LOST: &str = "spans are missing that can have stood in it";
const SEVERAL: &str = "the span above several of its agents is missing";
const SUBAGENT: &str = "it began below a missing span while something else in its trace went on";
const OUTSIDE: &str = "a call of 'buy' was recorded that can be one of its own";
const ATTRIBUTES: &str = "a span lost attributes, so nothing says whether it was a call";
const NOT_IN_CALL: &str = "an agent or a graph in another agent made calls, but no call started it";
const STEPS: &str = "several steps of its trace made calls and none is marked as an agent";
const CONVERSATIONS: &str = "its spans name several conversations, but not all of them say which";
const COPIES: &str = "two calls at the same time can be one that was recorded twice";
const PART: &str = "its agent can be only a part of a graph, a crew or a conversation";
const BY_REQUEST: &str = "another program made calls for its agent";
const PROGRAMS: &str = "several programs recorded its calls";
const SAME_MOMENT: &str = "two calls began in the same moment and one ended in it";
const SAME_CONVERSATION: &str = "another run in the file names the same conversation";
const JOB: u64 = 60;
/// The span of a program that starts agents, up to this second. Everything in its trace hangs below it.
fn job(end: u64) -> Value {
    span(JOB, 0, "job", (0, end), json!({}))
}

/// The library of OpenInference that writes a span for each step of LangGraph.
const LANGCHAIN: &str = "openinference.instrumentation.langchain";
/// All reasons why the spans of a run do not prove its calls.
const REASONS: [&str; 15] = [
    STOPPED,
    LOST,
    SEVERAL,
    SUBAGENT,
    OUTSIDE,
    ATTRIBUTES,
    NOT_IN_CALL,
    STEPS,
    CONVERSATIONS,
    COPIES,
    PART,
    BY_REQUEST,
    PROGRAMS,
    SAME_MOMENT,
    SAME_CONVERSATION,
];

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

/// What the first run says about its whole file.
fn of_file(text: &str) -> Spans {
    read(text).remove(0).origin.spans.unwrap()
}

/// The id of a span as text.
fn id(number: u64) -> String {
    format!("{number:016x}")
}

fn tool(id: u64, parent: u64, name: &str) -> Value {
    call(id, parent, (id, id), name, json!({}))
}

fn chat(id: u64, parent: u64) -> Value {
    let fields = json!({"gen_ai.operation.name": "chat"});
    span(id, parent, "chat", (id, id), fields)
}

/// The call that a server of MCP recorded.
fn on_server(id: u64, parent: u64, times: (u64, u64), name: &str) -> Value {
    let fields = json!({"mcp.method.name": "tools/call", "gen_ai.tool.name": name});
    with(span(id, parent, "tools/call", times, fields), "kind", 2)
}

/// The call that a client of MCP recorded.
fn of_client(id: u64, parent: u64, times: (u64, u64), name: &str) -> Value {
    let fields = json!({"mcp.method.name": "tools/call", "gen_ai.tool.name": name});
    with(span(id, parent, "tools/call", times, fields), "kind", 3)
}

/// The same span below a parent in another program.
fn from_outside(span: Value) -> Value {
    with(span, "flags", 0x301)
}

fn chain(id: u64, parent: u64, times: (u64, u64)) -> Value {
    let fields = json!({"openinference.span.kind": "CHAIN"});
    span(id, parent, "step", times, fields)
}

#[test]
fn a_call_that_only_a_client_of_mcp_recorded_is_a_step() {
    let client = |id, name: &str, fields: Value| {
        let mut fields = fields;
        fields["mcp.method.name"] = "tools/call".into();
        with(span(id, 1, name, (id, id + 1), fields), "kind", 3)
    };
    let own = [agent(1, 0, (0, 9)), tool(2, 1, "read"), tool(6, 1, "edit")];
    for client in [
        client(4, "tools/call", json!({"gen_ai.tool.name": "search_docs"})),
        // This is all that the library of MCP for Python writes.
        client(4, "MCP send tools/call search_docs", json!({})),
        client(4, "tools/call search_docs", json!({})),
        with(
            client(4, "tools/call search_docs", json!({})),
            "kind",
            "SPAN_KIND_CLIENT",
        ),
    ] {
        let spans = [&own[..], slice::from_ref(&client)].concat();
        assert_eq!(runs(&export(&spans)), ["read search_docs edit"], "{client}");
        // Inside the call of the agent, it is the same one.
        let around = call(3, 1, (3, 6), "docs_search_docs", json!({}));
        let inside = with(client, "parentSpanId", id(3));
        let spans = [&own[..], &[around, inside]].concat();
        assert_eq!(runs(&export(&spans)), ["read docs_search_docs edit"]);
    }
    // Later, it is another call.
    let later = client(7, "tools/call edit", json!({}));
    assert_eq!(
        runs(&export(&[&own[..], &[later]].concat())),
        ["read edit edit"]
    );
}

#[test]
fn only_a_link_shows_which_call_a_server_recorded() {
    let own = |parent| {
        [
            agent(1, 0, (0, 9)),
            call(2, 1, (1, 6), "shop_buy", json!({})),
            on_server(5, parent, (3, 4), "buy"),
        ]
    };
    assert_eq!(runs(&export(&own(2))), ["shop_buy"]);
    // The same name at the same time can stand for a call that the agent lost.
    assert_eq!(runs(&export(&own(1))), [OUTSIDE]);
    let [top, buy, served] = own(0);
    let apart = |served: &Value| export(&[top.clone(), buy.clone(), in_trace(served.clone(), 2)]);
    assert_eq!(runs(&apart(&served)), [OUTSIDE]);
    // So can one that lost the link to the agent and the name of its tool with it.
    assert_eq!(
        runs(&apart(&call(5, 0, (3, 4), "buy", json!({})))),
        [OUTSIDE]
    );
    assert_eq!(runs(&apart(&of_client(5, 0, (3, 4), "buy"))), [OUTSIDE]);
    // The link to the agent counts, whatever the clock of the server says.
    let [_, buy, served] = own(1);
    let late = [
        agent(1, 0, (5, 9)),
        buy,
        with(served, "startTimeUnixNano", "1"),
    ];
    assert_eq!(runs(&export(&late)), [OUTSIDE]);
    // The call of a subagent is no step of the agent. But a client that the subagent started can
    // serve the agent as well, and the server then still names the subagent.
    let helped = |parent| {
        [
            agent(1, 0, (0, 9)),
            call(2, 1, (1, 8), "ask", json!({})),
            agent(3, 2, (2, 7)),
            call(4, 3, (3, 6), "shop_buy", json!({})),
            on_server(5, parent, (4, 4), "buy"),
        ]
    };
    assert_eq!(runs(&export(&helped(4))), ["ask"]);
    assert_eq!(runs(&export(&helped(3))), [OUTSIDE]);
}

#[test]
fn a_call_that_nobody_made_can_be_of_another_agent_of_a_crew_whose_span_is_missing() {
    let read = call(2, 1, (3, 4), "shop_read", json!({}));
    let read_there = on_server(5, 2, (3, 3), "read");
    let found = |top: Value, buy: Value| {
        runs(&of_instance(
            "x",
            &[top, read.clone(), read_there.clone(), buy],
        ))
    };
    let of_crew = with(agent(1, 0, (2, 5)), "parentSpanId", "0000000000000046");
    // The one that bought came before or later, and nothing of it is left.
    for (parent, at) in [(70, 8), (70, 1), (0, 8), (0, 1)] {
        let buy = on_server(6, parent, (at, at), "buy");
        assert_eq!(found(of_crew.clone(), buy.clone()), [OUTSIDE]);
        assert_eq!(found(of_crew.clone(), in_trace(buy.clone(), 2)), [OUTSIDE]);
        // Another program started this one, so it was no crew.
        assert_eq!(found(from_outside(of_crew.clone()), buy), ["shop_read"]);
    }
    // Below another missing span, it can be a part of whatever that one was.
    let query = |parent, at| span(6, parent, "SELECT", (at, at), json!({}));
    let query = |parent, at| from_outside(query(parent, at));
    for at in [1, 8] {
        assert_eq!(found(of_crew.clone(), query(71, at)), [LOST]);
        assert_eq!(
            found(from_outside(of_crew.clone()), query(71, at)),
            ["shop_read"]
        );
        assert_eq!(found(of_crew.clone(), query(70, at)), ["shop_read"]);
    }
    // The same if it names another conversation, because agents of one crew can do that.
    let own = [of_crew.clone(), read.clone()].map(|span| and(span, "session.id", "a"));
    let beside = [tool(8, 0, "x"), chat(9, 0)].map(|span| in_trace(span, 2));
    let other = [&[query(71, 1)][..], &beside].concat();
    let named = other.into_iter().map(|span| and(span, "session.id", "b"));
    let other = Vec::from_iter(named);
    let found = |spans: &[Value]| runs(&of_instance("x", &[&own[..], spans].concat()));
    assert_eq!(found(&other[1..]), ["shop_read", "x"]);
    assert_eq!(found(&other), [LOST, "x"]);
    // An agent without a call shows no more than that.
    let idle = with(agent(8, 0, (7, 9)), "parentSpanId", "0000000000000046");
    let buy = on_server(6, 0, (8, 8), "buy");
    let both = runs(&export(&[of_crew, read, read_there, idle, buy]));
    assert_eq!(both, [OUTSIDE, OUTSIDE]);
}

#[test]
fn a_server_of_openllmetry_is_no_agent() {
    let server = |id, parent, times| {
        let fields =
            json!({"traceloop.span.kind": "server", "traceloop.entity.name": "mcp.server"});
        span(id, parent, "mcp.server", times, fields)
    };
    let own = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 3), "shop_buy", json!({})),
    ];
    // The name of its tool stands in the call inside it.
    let at = |start| {
        let inner = call(12, 11, (start, start), "buy", json!({}));
        [server(11, 0, (start, start)), inner].map(|span| in_trace(span, 2))
    };
    let later = export(&[&own[..], &at(10)].concat());
    assert_eq!(runs(&later), ["shop_buy"]);
    assert_eq!(of_file(&later).calls_outside, 1);
    assert_eq!(runs(&export(&[&own[..], &at(5)].concat())), [OUTSIDE]);
    // Without one, it is no record of a call.
    let listed = export(&[&own[..], &at(5)[..1]].concat());
    assert_eq!(runs(&listed), ["shop_buy"]);
    assert_eq!(of_file(&listed).calls_outside, 0);
}

#[test]
fn a_killed_run_in_the_trace_of_a_job_leaves_the_others_as_they_are() {
    let claude = |id, parent, session: &str, fields: Value| {
        let name = match fields.get("tool_name") {
            Some(_) => "claude_code.tool",
            None => "claude_code.interaction",
        };
        let times = if parent == 70 { (id, id + 9) } else { (id, id) };
        and(span(id, parent, name, times, fields), "session.id", session)
    };
    let of = |first: u64, session: &str| {
        let top = from_outside(claude(first, 70, session, json!({})));
        let read = claude(first + 1, first, session, json!({"tool_name": "Read"}));
        let edit = claude(first + 2, first, session, json!({"tool_name": "Edit"}));
        [top, read, edit]
    };
    let (one, two, killed) = (of(10, "a"), of(20, "b"), of(30, "c"));
    let root = span(70, 0, "job", (0, 99), json!({}));
    let job = |runs: &[&[Value]]| export(&[slice::from_ref(&root), &runs.concat()[..]].concat());
    // Nothing shows whose calls these are, but in one program, the time does.
    let left = [slice::from_ref(&root), &one[..], &killed[1..]].concat();
    assert_eq!(runs(&of_instance("x", &left)), ["Read Edit"]);
    let question = and(
        span(33, 30, "claude_code.llm_request", (33, 33), json!({})),
        "session.id",
        "c",
    );
    let killed = [&killed[1..], &[question]].concat();
    assert_eq!(runs(&job(&[&one, &killed])), ["Read Edit", STOPPED]);
    assert_eq!(
        runs(&job(&[&one, &two, &killed])),
        ["Read Edit", "Read Edit", STOPPED]
    );
    // It can have left only the calls of a subagent.
    let of_helper = json!({"tool_name": "Read", "agent_id": "x"});
    let of_helper = [claude(31, 30, "c", of_helper)];
    let text = job(&[&one, &of_helper]);
    assert_eq!(runs(&text), ["Read Edit"]);
    assert_eq!(of_file(&text).calls_of_subagents, 1);
}

#[test]
fn a_stopped_run_of_codex_does_not_join_the_others_of_its_job() {
    let codex = |id, parent, name: &str, times, fields| span(id, parent, name, times, fields);
    let exec = |first: u64| {
        let thread = format!("thread-{first}");
        let of_thread = json!({"thread.id": thread});
        let dispatch = |id| {
            let fields = json!({"codex.tool.phase": "dispatch", "thread.id": thread,
                "conversation.id": thread});
            codex(id, first + 1, &format!("t{id}"), (id, id), fields)
        };
        let times = (first, first + 9);
        [
            codex(first, 1, "codex.exec", times, of_thread.clone()),
            codex(first + 1, first, "session_task.turn", times, of_thread),
            dispatch(first + 2),
            dispatch(first + 3),
        ]
    };
    let job = [span(1, 0, "job", (0, 99), json!({}))];
    let [one, two, last] = [10, 20, 30].map(exec);
    let asked = json!({"thread.id": "thread-30"});
    let asked = [codex(34, 31, "run_sampling_request", (31, 31), asked)];
    let spans = [&job[..], &one, &two, &last[2..], &asked].concat();
    assert_eq!(runs(&export(&spans)), ["t12 t13", "t22 t23", STOPPED]);
    // The number of a thread of the machine can stand under the same name.
    let number = json!({"key": "thread.id", "value": {"intValue": "7"}});
    let numbered = [&job[..], &one, &two].concat().into_iter().map(|mut span| {
        let attributes = span["attributes"].as_array_mut().unwrap();
        attributes.insert(0, number.clone());
        span
    });
    let numbered = Vec::from_iter(numbered);
    assert_eq!(runs(&export(&numbered)), ["t12 t13", "t22 t23"]);
    // The turns are one run, and a session that is not part of `codex exec` as well.
    let session = [
        codex(10, 0, "session_loop", (10, 40), json!({})),
        codex(11, 10, "session_task.turn", (10, 19), json!({})),
        tool(12, 11, "a"),
        codex(21, 10, "session_task.turn", (20, 29), json!({})),
        tool(22, 21, "b"),
    ];
    assert_eq!(runs(&export(&session)), ["a b"]);
}

#[test]
fn one_lost_span_changes_only_the_conversation_that_it_belongs_to() {
    let graph = |id: u64, name: &str| {
        let spans = [
            chain(id, 1, (id, id + 9)),
            chain(id + 1, id, (id + 1, id + 2)),
            chat(id + 2, id + 1),
            tool(id + 3, id, name),
        ];
        spans.map(|span| and(span, "session.id", name))
    };
    let job = [span(1, 0, "job", (0, 99), json!({}))];
    let (a, b, c) = (graph(10, "a"), graph(20, "b"), graph(30, "c"));
    let text = export(&[&job[..], &a, &b[1..], &c].concat());
    assert_eq!(runs(&text), ["a", STOPPED, "c"]);
    let lacks = read(&text);
    let lacks = lacks.iter().map(|t| t.origin.spans.as_ref().unwrap());
    assert!(lacks.into_iter().all(|spans| !spans.lacks_spans));
}

#[test]
fn an_unknown_question_to_a_model_shows_an_agent_as_well() {
    let request = |trace, more: &[Value]| {
        let server = span(1, 0, "POST /run", (0, 9), json!({}));
        let asked = json!({"gen_ai.operation.name": "acompletion"});
        let mcp = json!({"mcp.method.name": "tools/call"});
        let own = [
            with(server, "kind", 2),
            span(2, 1, "litellm_request", (1, 2), asked),
            with(call(3, 1, (3, 4), "buy", mcp), "kind", 3),
        ];
        let spans = [&own[..], more].concat().into_iter();
        spans
            .map(|span| in_trace(span, trace))
            .collect::<Vec<Value>>()
    };
    let text = export(
        &[
            request(2, &[]),
            request(3, &[tool(5, 1, "read")]),
            request(4, &[]),
        ]
        .concat(),
    );
    assert_eq!(runs(&text), ["buy", "buy read", "buy"]);
    let file = of_file(&text);
    assert!(file.unknown_operations.contains("acompletion"));
    assert_eq!((file.calls_outside, file.traces_without_calls), (0, 0));
}

/// A service without the span of an agent that answers a request.
fn request(id: u64, parent: u64) -> [Value; 5] {
    let top = span(id, parent, "POST /run", (id, id + 9), json!({}));
    [
        with(top, "kind", 2),
        chat(id + 1, id),
        tool(id + 2, id, "a"),
        chat(id + 3, id),
        tool(id + 4, id, "b"),
    ]
}

#[test]
fn a_service_without_an_agent_is_one_run_for_each_request() {
    assert_eq!(runs(&export(&request(10, 0))), ["a b"]);
    // What sent the request can stand in another file.
    assert_eq!(runs(&export(&request(10, 70))), ["a b"]);
    let mut remote = request(10, 70);
    remote[0] = from_outside(with(remote[0].clone(), "kind", 1));
    assert_eq!(runs(&export(&remote)), ["a b"]);
    // Something else in its trace can have gone on, and can have asked for it.
    let beside = [&remote[..], &[chat(5, 80)]].concat();
    assert_eq!(runs(&of_instance("x", &beside)), [SUBAGENT]);
    // Without that, it can be a part of anything.
    let mut unknown = request(10, 70);
    unknown[0] = with(unknown[0].clone(), "kind", 1);
    assert_eq!(runs(&export(&unknown)), [STOPPED]);
    // Several requests in one trace can be the turns of one run or several runs.
    for parent in [1, 70] {
        let bench = span(1, 0, "bench", (0, 99), json!({}));
        let two = [&[bench][..], &request(10, parent), &request(20, parent)].concat();
        assert_eq!(runs(&export(&two)), [STEPS], "{parent}");
        let named =
            |id: u64, name: &str| request(id, parent).map(|span| and(span, "session.id", name));
        let apart = [named(10, "x"), named(20, "y")].concat();
        assert_eq!(runs(&export(&apart)), ["a b", "a b"], "{parent}");
        // Two of the same conversation are one run, if they came to the same instance.
        let same = [named(10, "x"), named(20, "x")].concat();
        assert_eq!(runs(&of_instance("x", &same)), ["a b a b"], "{parent}");
        assert_eq!(runs(&export(&same)), [PROGRAMS], "{parent}");
    }
}

#[test]
fn steps_of_one_conversation_are_one_run() {
    let step = |id, name: &str| {
        let fields = json!({"openinference.span.kind": "CHAIN"});
        [
            span(id, 1, "step", (id, id + 5), fields),
            chat(id + 1, id),
            tool(id + 2, id, name),
        ]
    };
    let steps = [step(10, "a"), step(20, "b")].concat();
    let root = span(1, 0, "main", (0, 99), json!({}));
    let found = |root: Value| runs(&export(&[&[root][..], &steps].concat()));
    assert_eq!(found(root.clone()), [STEPS]);
    for name in ["gen_ai.conversation.id", "session.id"] {
        assert_eq!(found(and(root.clone(), name, "x")), ["a b"]);
    }
    let marked = and(root.clone(), "gen_ai.operation.name", "invoke_agent");
    assert_eq!(found(marked), ["a b"]);
    // The steps can be spans that say nothing about an agent.
    let mut plain = steps.clone();
    for step in [0, 3] {
        plain[step]["attributes"] = json!([]);
    }
    assert_eq!(
        runs(&export(&[&[root.clone()][..], &plain].concat())),
        [STEPS]
    );
    // A step inside another one is a part of that one.
    let below = |span: &Value, parent| with(span.clone(), "parentSpanId", id(parent));
    let mut inner = steps.clone();
    for step in [0, 3] {
        inner[step] = below(&steps[step], 5);
    }
    let graph = [root.clone(), chain(5, 1, (5, 40))];
    assert_eq!(runs(&export(&[&graph[..], &inner].concat())), ["a b"]);
    // All that a service did for one request is one run.
    let request = |id, parent| with(span(id, parent, "POST", (0, 99), json!({})), "kind", 2);
    assert_eq!(found(request(1, 0)), ["a b"]);
    inner[0] = steps[0].clone();
    let requests = [request(1, 0), request(5, 1)];
    assert_eq!(runs(&export(&[&requests[..], &inner].concat())), [STEPS]);
    // One without an end can have made more calls, also if it names no conversation.
    let open = with(chain(30, 1, (30, 31)), "endTimeUnixNano", "0");
    let named = steps.into_iter().map(|span| and(span, "session.id", "x"));
    let named: Vec<Value> = named.chain([root]).collect();
    assert_eq!(runs(&export(&named)), ["a b"]);
    assert_eq!(runs(&export(&[&named[..], &[open]].concat())), [STOPPED]);
}

#[test]
fn a_step_without_an_end_can_lack_calls() {
    let open = |span| with(span, "endTimeUnixNano", "0");
    let step = |id, parent| span(id, parent, "loop", (1, 8), json!({}));
    let own = |step: Value| [agent(1, 0, (0, 9)), step, chat(3, 2), tool(4, 2, "a")];
    assert_eq!(runs(&export(&own(step(2, 1)))), ["a"]);
    assert_eq!(runs(&export(&own(open(step(2, 1))))), [STOPPED]);
    // Nothing has to stand in it.
    let request = with(span(1, 0, "POST /run", (0, 9), json!({})), "kind", 2);
    let service = [request, chain(2, 1, (1, 5)), chat(3, 2), tool(4, 2, "a")];
    assert_eq!(runs(&export(&service)), ["a"]);
    let tools = open(chain(6, 1, (6, 8)));
    assert_eq!(runs(&export(&[&service[..], &[tools]].concat())), [STOPPED]);
    // What stands around the agent can go on, such as the program that asked for it.
    let request = open(service[0].clone());
    let asked = [request, agent(5, 1, (1, 8)), tool(6, 5, "a")];
    assert_eq!(runs(&export(&asked)), ["a"]);
    // A tool that the service of the model ran stands in the question.
    let asked = [
        agent(1, 0, (0, 9)),
        open(chat(2, 1)),
        tool(3, 2, "web_search"),
    ];
    assert_eq!(runs(&export(&asked)), ["web_search"]);
}

#[test]
fn a_graph_is_a_run_wherever_its_spans_stand() {
    // OpenInference marks a step of LangGraph as an agent if its name contains this word.
    let node = |id, parent, name: &str| {
        let kind = if name == "agent" { "AGENT" } else { "CHAIN" };
        let fields = json!({"openinference.span.kind": kind});
        span(id, parent, name, (id, id + 1), fields)
    };
    let export = |spans: &[Value]| written_by(LANGCHAIN, spans);
    let job = span(1, 0, "job", (0, 99), json!({}));
    let wrapped = |id: u64| {
        [
            chain(id, 1, (id, id + 9)),
            chain(id + 1, id, (id, id + 9)),
            node(id + 2, id + 1, "agent"),
            chat(id + 3, id + 2),
            node(id + 4, id + 1, "tools"),
            tool(id + 5, id + 4, "a"),
        ]
    };
    assert_eq!(
        runs(&export(
            &[&[job.clone()][..], &wrapped(10), &wrapped(20)].concat()
        )),
        ["a", "a"]
    );
    // What the graph does beside its nodes belongs to it as well.
    let more = [&[job.clone()][..], &wrapped(10), &[tool(16, 10, "b")]].concat();
    assert_eq!(runs(&export(&more)), ["a b"]);
    // Only what it does itself says which conversation it belongs to.
    let talks = |id: u64, name: &str| {
        let ask = call(id + 3, id + 1, (id + 3, id + 5), "ask", json!({}));
        let own = [chain(id, 1, (id, id + 9)), node(id + 1, id, "agent"), ask];
        let helper = [
            agent(id + 4, id + 3, (id + 4, id + 5)),
            tool(id + 5, id + 4, "b"),
        ];
        let helper = helper.map(|span| and(span, "session.id", "helper"));
        let asked = and(chat(id + 2, id + 1), "session.id", name);
        [&own[..], &helper, &[asked]].concat()
    };
    let text = export(&[&[job.clone()][..], &talks(10, "x"), &talks(20, "y")].concat());
    assert_eq!(runs(&text), ["ask", "ask"]);
    let spans = read(&text)
        .into_iter()
        .map(|trace| trace.origin.spans.unwrap());
    assert!(spans.into_iter().all(|spans| spans.has_agent));
    // The span of the graph is missing, so its nodes stand below the job. One is a graph as well.
    let cut = [
        job,
        node(10, 1, "sub"),
        node(11, 10, "x"),
        chat(13, 11),
        tool(12, 11, "a"),
        node(20, 1, "tools"),
        tool(21, 20, "b"),
    ];
    assert_eq!(runs(&export(&cut)), [STEPS]);
}

#[test]
fn a_run_goes_on_as_long_as_what_stands_around_it() {
    let named = |span, name: &str| and(span, "session.id", name);
    let job = |end| span(1, 0, "job", (0, end), json!({}));
    let one = [chat(10, 1), tool(11, 1, "a")].map(|span| named(span, "x"));
    let other = [agent(60, 70, (60, 69)), tool(61, 60, "b")].map(|span| named(span, "y"));
    let third = [chat(20, 1), tool(21, 1, "c")].map(|span| named(span, "z"));
    let found = |end| runs(&export(&[&[job(end)][..], &one, &other, &third].concat()));
    // The conversations of the job can have gone on, and have started the other one.
    assert_eq!(found(99), [LOST, LOST, SUBAGENT]);
    assert_eq!(found(50), ["a", "c", "b"]);
    // Nobody knows the time if two programs took part in it.
    let two = [
        written_by("app", &one[..1]),
        export(&[&[job(50)][..], &one[1..], &other, &third].concat()),
    ];
    assert_eq!(runs(&two.join("\n")), [LOST, "c", SUBAGENT]);
    let apart = [
        written_by("app", &[&one[..], &other].concat()),
        export(&[&[job(50)][..], &third].concat()),
    ];
    assert_eq!(runs(&apart.join("\n")), [LOST, LOST, SUBAGENT]);
}

#[test]
fn what_is_left_of_a_killed_run_is_counted_beside_others() {
    let job = span(1, 0, "job", (0, 99), json!({}));
    let own = [job, agent(10, 1, (10, 19)), tool(11, 10, "a")];
    let found = |left: &[Value]| {
        let text = of_instance("x", &[&own[..], left].concat());
        let file = of_file(&text);
        (runs(&text), file.traces_without_calls, file.calls_outside)
    };
    let run = || "a".to_owned();
    // It asked a model and called nothing.
    assert_eq!(found(&[chat(31, 30)]), (vec![run()], 1, 0));
    assert_eq!(found(&[chat(31, 30), chat(41, 40)]), (vec![run()], 2, 0));
    assert_eq!(found(&[chat(31, 30), chat(32, 30)]), (vec![run()], 1, 0));
    // It called a tool as well.
    let stopped = vec![run(), STOPPED.to_owned()];
    assert_eq!(found(&[chat(31, 30), tool(32, 30, "b")]), (stopped, 0, 0));
    // Only its call is left, which a gateway can have written.
    assert_eq!(found(&[tool(32, 30, "b")]), (vec![run()], 0, 1));
    // The same for requests to a service. Two of them are not one run.
    let [asked, question, call, ..] = request(30, 70);
    let called = with(
        request(40, 70)[0].clone(),
        "startTimeUnixNano",
        asked["startTimeUnixNano"].clone(),
    );
    let call = with(call, "parentSpanId", id(40));
    assert_eq!(
        found(&[asked.clone(), question.clone()]),
        (vec![run()], 1, 0)
    );
    let alone = [asked, question, called, call];
    let problem = read_traces(&export(&alone), &"".parse().unwrap(), None).unwrap_err();
    assert_eq!(
        problem,
        TraceError::OnlyOthers {
            of_subagents: 0,
            outside: 1
        }
    );
}

#[test]
fn what_is_left_of_several_runs_is_one_failed_run() {
    let crew = |id, parent| {
        let ask = call(id + 1, id, (id + 1, id + 8), "ask", json!({}));
        [
            agent(id, parent, (id, id + 9)),
            ask,
            agent(id + 2, id + 1, (id + 2, id + 7)),
            tool(id + 3, id + 2, "a"),
        ]
    };
    let text = export(&[crew(10, 70), crew(20, 70)].concat());
    assert_eq!(runs(&text), [SEVERAL]);
    assert_eq!(of_file(&text).calls_of_subagents, 2);
    // What another program ran can be a part of it as well.
    let left = [chat(20, 70), tool(21, 70, "a"), chat(5, 71)];
    let asked = [from_outside(agent(10, 72, (10, 19))), tool(11, 10, "b")];
    assert_eq!(runs(&export(&[&left[..], &asked].concat())), [SEVERAL]);
}

#[test]
fn the_trace_of_a_subagent_without_calls_is_counted() {
    let mark = "lmnr.association.properties.metadata.delegate.parent_trace_id";
    let helper = [agent(1, 0, (0, 9)), chat(2, 1)];
    let helper = helper.map(|span| in_trace(and(span, mark, "x"), 2));
    let text = export(&[&[agent(1, 0, (0, 9)), tool(2, 1, "a")][..], &helper].concat());
    assert_eq!(runs(&text), ["a"]);
    assert_eq!(of_file(&text).traces_without_calls, 1);
}

#[test]
fn a_span_around_agents_that_lost_its_attributes_is_the_reason() {
    let lossy = |id, parent, times| {
        let span = span(id, parent, "x", times, json!({"a": "b"}));
        with(span, "droppedAttributesCount", 2)
    };
    let of = |id| [agent(id, 1, (id, id + 9)), tool(id + 1, id, "a")];
    let around = lossy(1, 0, (0, 99));
    let several = [&[around.clone()][..], &of(10), &of(20)].concat();
    assert_eq!(runs(&export(&several)), [ATTRIBUTES]);
    assert_eq!(
        runs(&export(&[&[around.clone()][..], &of(10)].concat())),
        ["a"]
    );
    // It can have been the agent itself.
    let alone = [around, chat(2, 1), tool(3, 1, "a")];
    assert_eq!(runs(&export(&alone)), [ATTRIBUTES]);
    assert_eq!(
        runs(&export(&[&alone[..1], &alone[2..]].concat())),
        [ATTRIBUTES]
    );
    // Inside a call, it is no step of the agent, and some kinds of spans are never calls.
    let inside = [
        agent(1, 0, (0, 9)),
        tool(2, 1, "ask"),
        lossy(3, 2, (2, 2)),
        tool(4, 3, "b"),
    ];
    assert_eq!(runs(&export(&inside)), ["ask"]);
    let kinds = [
        ("openinference.span.kind", "RETRIEVER"),
        ("llm.model_name", "x"),
    ];
    for (name, kind) in kinds {
        let other = and(lossy(3, 1, (3, 3)), name, kind);
        assert_eq!(runs(&export(&[&inside[..2], &[other]].concat())), ["ask"]);
    }
    // Beside an agent, it can have been a part of its run.
    let beside = [&of(10)[..], &[lossy(5, 0, (12, 13)), tool(12, 5, "b")]].concat();
    let beside = beside
        .into_iter()
        .map(|span| match span["parentSpanId"] == id(10) {
            true => span,
            false => from_outside(span),
        });
    let beside = beside.collect::<Vec<_>>();
    assert_eq!(runs(&of_instance("x", &beside)), [ATTRIBUTES]);
}

#[test]
fn a_run_with_work_of_a_kind_that_names_a_tool_is_refused() {
    let odd = |parent, fields: Value| {
        let mut fields = fields;
        fields["gen_ai.operation.name"] = "use_it".into();
        span(5, parent, "x", (5, 6), fields)
    };
    let own = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 4), "ask", json!({})),
        named(3, 2, (2, 3), "helper"),
    ];
    let found = |odd: Value| runs(&export(&[&own[..], &[odd]].concat()));
    for name in [
        "gen_ai.tool.name",
        "tool.name",
        "tool_name",
        "ai.toolCall.name",
    ] {
        let refused = found(odd(1, json!({name: "buy"})));
        assert!(refused[0].contains("use_it"), "{refused:?}");
        // Inside a call or a subagent, it is no work of the agent.
        assert_eq!(found(odd(2, json!({name: "buy"}))), ["ask"]);
        assert_eq!(found(odd(3, json!({name: "buy"}))), ["ask"]);
    }
    // Steps of all kinds have such a name.
    assert_eq!(
        found(odd(1, json!({"traceloop.entity.name": "x"}))),
        ["ask"]
    );
    // The same for a span that lost its attributes.
    let lost = |parent| {
        let span = span(5, parent, "x", (5, 6), json!({"a": "b"}));
        with(span, "droppedAttributesCount", 2)
    };
    assert_eq!(found(lost(1)), [ATTRIBUTES]);
    assert_eq!(found(lost(2)), ["ask"]);
    assert_eq!(found(lost(3)), ["ask"]);
}

#[test]
fn numbers_can_be_written_as_names() {
    let limit = json!({"gen_ai.operation.name": "invoke_agent",
        "error.type": "ValueError"});
    let failed = |code: Value| {
        let top = span(
            1,
            0,
            "invoke_agent",
            (0, 9),
            json!({"gen_ai.operation.name": "invoke_agent"}),
        );
        let error = json!({"key": "exception.type",
            "value": {"stringValue": "openai.RateLimitError"}});
        let event = json!({"name": "exception", "attributes": [error]});
        let top = with(
            with(top, "events", vec![event]),
            "status",
            json!({"code": code}),
        );
        runs(&export(&[top, tool(2, 1, "a")]))
    };
    let refused = ["the run did not end by itself: openai.RateLimitError"];
    assert_eq!(failed(json!(2)), refused);
    assert_eq!(failed(json!("STATUS_CODE_ERROR")), refused);
    assert_eq!(failed(json!("STATUS_CODE_OK")), ["a"]);
    assert_eq!(
        runs(&export(&[span(1, 0, "x", (0, 9), limit), tool(2, 1, "a")])),
        ["a"]
    );
    let own = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 3), "shop_buy", json!({})),
    ];
    let on_server = with(on_server(3, 1, (2, 2), "buy"), "kind", "SPAN_KIND_SERVER");
    assert_eq!(runs(&export(&[&own[..], &[on_server]].concat())), [OUTSIDE]);
}

#[test]
fn a_copy_of_a_span_can_lack_its_start() {
    let own = [agent(1, 0, (0, 9)), tool(2, 1, "a")];
    for copy in [
        with(own[1].clone(), "startTimeUnixNano", "0"),
        with(own[1].clone(), "startTimeUnixNano", Value::Null),
    ] {
        let copy = with(copy, "endTimeUnixNano", "0");
        let before = [slice::from_ref(&copy), &own[..]].concat();
        assert_eq!(runs(&export(&before)), ["a"]);
        assert_eq!(runs(&export(&[&own[..], &[copy]].concat())), ["a"]);
    }
}

#[test]
fn a_run_lacks_every_missing_span_that_can_have_stood_in_it() {
    let own = [
        job(99),
        agent(1, JOB, (0, 9)),
        call(2, 1, (1, 4), "shop_buy", json!({})),
        with(
            chat(3, 1),
            "endTimeUnixNano",
            chat(8, 1)["endTimeUnixNano"].clone(),
        ),
    ];
    let below = |name: &str, times| span(12, 70, name, times, json!({}));
    let found = |below: Value| runs(&export(&[&own[..], &[below]].concat()));
    // A call or a question at the same time says nothing about it, because an agent can call
    // several tools at once, and call one before the model has ended its answer.
    for times in [(2, 3), (6, 7), (0, 0), (9, 10)] {
        assert_eq!(found(below("SELECT", times)), [LOST], "{times:?}");
    }
    assert_eq!(found(below("SELECT", (10, 11))), ["shop_buy"]);
    // All of a trace stands below its first span, also if that one ended before.
    let top = with(own[1].clone(), "parentSpanId", "");
    let all = [top, own[2].clone(), below("SELECT", (10, 11))];
    assert_eq!(runs(&export(&all)), [LOST]);
    let unknown = with(below("SELECT", (20, 21)), "startTimeUnixNano", "0");
    assert_eq!(found(unknown), [LOST]);
    // What a server did can be the work of a call, whatever its method is.
    for method in ["tools/list", "resources/read", "prompts/get"] {
        let served = and(below(method, (6, 7)), "mcp.method.name", method);
        assert_eq!(found(with(served, "kind", 2)), [LOST], "{method}");
    }
    // A call of the same program that hangs below the missing span is one that the run lacks.
    assert_eq!(found(tool(7, 70, "read")), [LOST]);
    // Another program can have another clock.
    let other = below("SELECT", (50, 51));
    assert_eq!(found(other.clone()), ["shop_buy"]);
    let other = [written_by("agent", &own), export(&[other])];
    assert_eq!(runs(&other.join("\n")), [LOST]);
}

#[test]
fn a_missing_span_is_looked_for_in_every_run_that_went_on() {
    let of = |first, end| {
        [
            named(first, JOB, (0, end), "coder"),
            tool(first + 1, first, "a"),
        ]
    };
    let own = [&[job(99)][..], &of(1, 90), &of(11, 30)].concat();
    let query = |at| span(20, 70, "SELECT", (at, at), json!({}));
    let found = |at| runs(&export(&[&own[..], &[query(at)]].concat()));
    assert_eq!(found(20), [LOST, LOST]);
    assert_eq!(found(50), [LOST, "a"]);
    assert_eq!(found(95), ["a", "a"]);
    // The first span below the missing one counts, wherever it stands in the file.
    let later = with(query(50), "spanId", id(21));
    for below in [[query(20), later.clone()], [later, query(20)]] {
        assert_eq!(runs(&export(&[&own[..], &below].concat())), [LOST, LOST]);
    }
    // If several programs wrote these spans, their clocks do not show which one came first.
    let other = with(query(5), "spanId", id(22));
    let other = [
        export(&[&own[..], &[query(95)]].concat()),
        written_by("b", &[other]),
    ];
    assert_eq!(runs(&other.join("\n")), [LOST, LOST]);
    // What another program did for a run does not hide when the run was over.
    let asked = export(&[span(23, 11, "POST", (12, 13), json!({}))]);
    let own_and_missing = [&of(11, 30)[..], &[job(99), query(95)]].concat();
    let both = [written_by("b", &own_and_missing), asked];
    assert_eq!(runs(&both.join("\n")), ["a"]);
    // A run without a start can have begun at any time.
    let mut unknown = of(11, 30);
    unknown[0] = with(unknown[0].clone(), "startTimeUnixNano", "0");
    assert_eq!(runs(&export(&[&unknown[..], &[query(5)]].concat())), [LOST]);
}

#[test]
fn an_agent_below_a_missing_span_is_a_run_if_nothing_else_went_on() {
    let own = [agent(2, 70, (10, 19)), tool(11, 2, "a")];
    assert_eq!(runs(&export(&own)), ["a"]);
    // Something that asked a model can have started it.
    let before = |end| {
        let step = span(1, 0, "x", (0, end), json!({}));
        [&own[..], &[step, chat(5, 1)]].concat()
    };
    assert_eq!(runs(&export(&before(9))), ["a"]);
    assert_eq!(runs(&export(&before(10))), [SUBAGENT]);
    // The call of nobody can be one of its own.
    let beside = [&before(9)[..], &[tool(6, 1, "buy")]].concat();
    assert_eq!(runs(&export(&beside)), [OUTSIDE]);
}

#[test]
fn what_other_programs_did_below_one_missing_span_can_be_one_run() {
    let asked = |id| {
        [
            from_outside(agent(id, 70, (id, id + 9))),
            tool(id + 1, id, "a"),
        ]
    };
    assert_eq!(runs(&export(&asked(10))), ["a"]);
    // One of the programs has no span of its agent.
    let both = [&asked(10)[..], &request(30, 70)].concat();
    assert_eq!(runs(&export(&both)), [SEVERAL]);
    // The agents of one workflow can have conversations of their own.
    let named = |id, name: &str| asked(id).map(|span| and(span, "session.id", name));
    let both = [named(10, "x"), named(40, "y")].concat();
    assert_eq!(runs(&export(&both)), [SEVERAL, SEVERAL]);
    let job = [&both[..], &[span(70, 0, "job", (0, 99), json!({}))]].concat();
    assert_eq!(runs(&export(&job)), ["a", "a"]);
}

#[test]
fn a_part_of_a_crew_or_a_graph_is_no_run() {
    let node = |id, parent, times| {
        let fields = json!({"openinference.span.kind": "AGENT", "graph.node.id": "agent"});
        span(id, parent, "agent", times, fields)
    };
    // The node of a graph with a present graph is a step of it.
    let graph = [
        chain(2, 70, (0, 30)),
        node(3, 2, (1, 9)),
        chat(4, 3),
        tool(10, 2, "a"),
    ];
    assert_eq!(runs(&export(&graph)), ["a"]);
    // Alone below a missing span, nothing says what else the graph did.
    let cut = [node(3, 2, (1, 9)), chat(4, 3), tool(5, 3, "a")];
    assert_eq!(runs(&export(&cut)), [PART]);
    // The same for the part of a conversation of OpenHands. Its first span marks a subagent.
    let part = |parent| {
        let fields = json!({"lmnr.span.input": "x"});
        let top = span(2, parent, "conversation.run", (0, 9), fields);
        runs(&export(&[top, tool(3, 2, "a")]))
    };
    assert_eq!(part(0), ["a"]);
    assert_eq!(part(1), [PART]);
}

#[test]
fn a_workflow_is_one_run_with_all_of_its_agents() {
    let step = |id, times| span(id, 1, "executor.process", times, json!({}));
    let spans = [
        span(1, 0, "workflow.run", (0, 30), json!({})),
        step(2, (1, 9)),
        agent(3, 2, (2, 8)),
        tool(4, 3, "a"),
        step(12, (11, 19)),
        agent(13, 12, (12, 18)),
        tool(14, 13, "b"),
    ];
    assert_eq!(runs(&export(&spans)), ["a b"]);
    // Without it, nothing shows whether these are one run.
    assert_eq!(runs(&export(&spans[1..])), [SEVERAL]);
}

#[test]
fn an_agent_in_another_one_is_a_subagent_only_in_a_call() {
    let crew = [
        agent(1, 0, (0, 30)),
        named(2, 1, (1, 9), "one"),
        tool(3, 2, "a"),
        named(12, 1, (11, 19), "two"),
        tool(13, 12, "b"),
    ];
    assert_eq!(runs(&export(&crew)), ["a b"]);
    // One that works itself can have handed over to the others, or can have asked them for help.
    let asked = [&crew[..], &[chat(10, 1)]].concat();
    assert_eq!(runs(&export(&asked)), [NOT_IN_CALL]);
    let handed = [&crew[..], &[tool(10, 1, "transfer_to_agent")]].concat();
    assert_eq!(runs(&export(&handed)), [NOT_IN_CALL]);
    let helper = |id, parent| [named(id, parent, (20, 29), "helper"), tool(id + 1, id, "b")];
    let ask = call(20, 1, (20, 29), "ask", json!({}));
    let own = [agent(1, 0, (0, 30)), chat(10, 1), ask];
    let helped = export(&[&own[..], &helper(21, 20)].concat());
    assert_eq!(runs(&helped), ["ask"]);
    assert_eq!(of_file(&helped).calls_of_subagents, 1);
    // One that made no call changes nothing, such as the node of a graph.
    let idle = export(&[&own[..], &helper(21, 1)[..1], &[chat(22, 21)]].concat());
    assert_eq!(runs(&idle), ["ask"]);
    // It does not matter that another program asked for the first one.
    let first = from_outside(with(own[0].clone(), "parentSpanId", id(70)));
    let asked = export(&[&[first][..], &own[1..], &helper(21, 1)].concat());
    assert_eq!(runs(&asked), [NOT_IN_CALL]);
    // Another program can have asked for one, such as the server of a tool.
    let [top, step] = helper(21, 1);
    let served = export(&[&own[..], &[with(top, "kind", 2), step]].concat());
    assert_eq!(runs(&served), ["ask"]);
    assert_eq!(of_file(&served).calls_of_subagents, 1);
}

#[test]
fn calls_that_another_program_made_for_an_agent_are_not_its_own() {
    let request = |parent| {
        let request = span(5, parent, "POST /ask", (3, 8), json!({}));
        with(request, "kind", 2)
    };
    let own = [agent(1, 0, (0, 9)), tool(2, 1, "a")];
    let with_own = |spans: &[Value]| runs(&export(&[&own[..], spans].concat()));
    let helper = [request(1), chat(6, 5), tool(7, 5, "b")];
    assert_eq!(with_own(&helper), [BY_REQUEST]);
    assert_eq!(with_own(&helper[..2]), ["a"]);
    // The parent of a span can be in another program without the span of a request.
    assert_eq!(with_own(&[from_outside(tool(7, 1, "b"))]), [BY_REQUEST]);
    // A call around it, or an agent in it, says what it is.
    let ask = call(4, 1, (3, 9), "ask", json!({}));
    let in_call = [ask, request(4), chat(6, 5), tool(7, 5, "b")];
    assert_eq!(with_own(&in_call), ["a ask"]);
    let of_agent = [request(1), agent(6, 5, (3, 8)), tool(7, 6, "b")];
    assert_eq!(with_own(&of_agent), ["a"]);
    // A span that only starts agents can ask other programs to run them.
    let crew = [
        agent(1, 0, (0, 9)),
        request(1),
        agent(6, 5, (3, 8)),
        tool(7, 6, "b"),
    ];
    assert_eq!(runs(&export(&crew)), ["b"]);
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
    assert_eq!(found(named("a"), named("a")), [PROGRAMS]);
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
fn a_member_of_a_crew_that_lost_its_context_is_no_run() {
    let member = |id: u64, parent| {
        let fields = json!({"openinference.span.kind": "AGENT", "graph.node.id": "writer"});
        span(id, parent, "Task._execute_core", (id, id + 5), fields)
    };
    let crew = [chain(1, 0, (0, 20)), member(2, 1), tool(3, 2, "a")];
    assert_eq!(runs(&export(&crew)), ["a"]);
    // A thread started a trace of its own. The crew lacks the calls in it.
    let lost = [member(5, 0), tool(6, 5, "buy")].map(|span| in_trace(span, 2));
    let both = export(&[&crew[..], &lost].concat());
    assert_eq!(runs(&both), [OUTSIDE, PART]);
    assert_eq!(of_file(&both).calls_outside, 0);
    assert_eq!(
        runs(&export(&[&crew[..], &lost[..1]].concat())),
        ["a", PART]
    );
    // The same in the trace of a job. Another crew was over before.
    let job = span(9, 0, "job", (0, 99), json!({}));
    let late = [job, member(30, 9), tool(31, 30, "b")].map(|span| in_trace(span, 2));
    assert_eq!(runs(&export(&[&crew[..], &late].concat())), ["a", PART]);
}

#[test]
fn an_agent_that_could_stand_in_a_crew_can_stand_alone() {
    let writer = |name: &str, more: &str| {
        let fields = json!({"openinference.span.kind": "AGENT", "graph.node.id": "writer"});
        let top = and(span(2, 0, name, (0, 9), fields), more, "x");
        [top, chat(3, 2), tool(4, 2, "a")]
    };
    let request = with(span(1, 0, "POST /run", (0, 9), json!({})), "kind", 2);
    for name in ["Agent.run", "Writer.kickoff", "invoke_agent writer"] {
        let mut own = writer(name, "agent.name");
        assert_eq!(runs(&export(&own)), ["a"], "{name}");
        own[0] = with(own[0].clone(), "parentSpanId", id(1));
        assert_eq!(runs(&export(&own)), [PART], "{name}");
        let asked = [&[request.clone()][..], &own].concat();
        assert_eq!(runs(&export(&asked)), ["a"], "{name}");
    }
    // These say that there is more.
    let before = writer("Agent.run", "graph.node.parent_id");
    assert_eq!(runs(&export(&before)), [PART]);
    let of_crew = writer("Writer._execute_core", "agent.name");
    assert_eq!(runs(&export(&of_crew)), [PART]);
}

#[test]
fn a_graph_or_an_agent_is_one_run_whatever_its_conversations_are() {
    let named = |span, name: &str| and(span, "session.id", name);
    let job = span(1, 0, "job", (0, 99), json!({}));
    // A node can start a graph with a thread of its own.
    let graph = [
        named(chain(10, 1, (10, 30)), "x"),
        named(chain(11, 10, (11, 12)), "x"),
        named(tool(12, 11, "a"), "x"),
        named(chain(14, 10, (14, 20)), "y"),
        named(chat(15, 14), "y"),
        named(tool(16, 14, "b"), "y"),
    ];
    let graph = [&[job.clone()][..], &graph].concat();
    assert_eq!(runs(&written_by(LANGCHAIN, &graph)), ["a b"]);
    // Other libraries write such a span around anything, also around several runs.
    assert_eq!(runs(&export(&graph)), [CONVERSATIONS]);
    let crew = [
        chain(10, 1, (10, 30)),
        named(agent(11, 10, (11, 15)), "x"),
        tool(12, 11, "a"),
        named(agent(21, 10, (21, 25)), "y"),
        tool(22, 21, "b"),
    ];
    assert_eq!(runs(&export(&[&[job][..], &crew].concat())), ["a b"]);
}

/// A graph of LangGraph whose name and one of its nodes contain `agent`.
fn graph(first: u64, parent: u64, tool: &str) -> [Value; 6] {
    let step = |id, parent, name: &str, times| {
        let kind = if name.contains("agent") {
            "AGENT"
        } else {
            "CHAIN"
        };
        let fields = json!({"openinference.span.kind": kind});
        span(id, parent, name, times, fields)
    };
    let of = |id| first + id;
    [
        step(first, parent, "swe_agent", (first, of(8))),
        step(of(1), first, "test_agent", (of(1), of(3))),
        chat(of(2), of(1)),
        step(of(4), first, "tools", (of(4), of(6))),
        self::tool(of(5), of(4), tool),
        chat(of(7), first),
    ]
}

#[test]
fn a_node_of_a_graph_is_a_step_also_if_its_name_marks_it_as_an_agent() {
    let found = |spans: &[Value]| runs(&written_by(LANGCHAIN, spans));
    assert_eq!(found(&graph(10, 0, "a")), ["a"]);
    // Nodes can start other graphs.
    let inner = [&graph(10, 0, "a")[..], &graph(30, 11, "b")].concat();
    assert_eq!(found(&inner), ["a b"]);
    let around = span(20, 11, "prepare", (11, 40), json!({}));
    let apart = [&graph(10, 0, "a")[..], &[around], &graph(30, 20, "b")].concat();
    assert_eq!(found(&apart), ["a b"]);
    // Stopped, it leaves only nodes, and one of them can be complete.
    assert_eq!(found(&inner[1..]), [PART]);
    let node = [&[chain(11, 10, (11, 40))][..], &graph(30, 11, "b")].concat();
    assert_eq!(found(&node), [PART]);
    // Below a missing span, a graph is as good as an agent, also if no name marks it.
    assert_eq!(found(&graph(30, 11, "b")), ["b"]);
    let unmarked = |text: String| text.replace("AGENT", "CHAIN");
    let alone = written_by(LANGCHAIN, &graph(30, 11, "b"));
    assert_eq!(runs(&unmarked(alone)), ["b"]);
    // Another library can write an agent of its own around it, or inside it.
    let own = agent(1, 0, (0, 99));
    let wrapped = |more: &[Value]| {
        let agents = export(&[&[own.clone()][..], more].concat());
        [agents, written_by(LANGCHAIN, &graph(10, 1, "b"))].join("\n")
    };
    let working = [chat(2, 1), tool(3, 1, "a")];
    for (idle, working) in [
        (wrapped(&[]), wrapped(&working)),
        (unmarked(wrapped(&[])), unmarked(wrapped(&working))),
    ] {
        assert_eq!(runs(&idle), ["b"]);
        assert_eq!(runs(&working), [NOT_IN_CALL]);
    }
    // A node can start such an agent. If the graph asks and calls as well, that can be a subagent.
    let nodes = |more: &[Value]| {
        let helpers = [agent(50, 11, (12, 13)), tool(51, 50, "b")];
        let helpers = [&helpers[..], &[agent(60, 14, (14, 16)), tool(61, 60, "c")]].concat();
        let graph = graph(10, 0, "a");
        let steps = [&[0, 1, 3].map(|at| graph[at].clone())[..], more].concat();
        [written_by(LANGCHAIN, &steps), export(&helpers)].join("\n")
    };
    // A graph inside such an agent is one of its own again.
    let working = [agent(20, 11, (11, 40)), chat(21, 20), tool(22, 20, "c")];
    let nested = [&graph(10, 0, "a")[..2], &graph(30, 20, "b")].concat();
    let nested = [export(&working), written_by(LANGCHAIN, &nested)].join("\n");
    assert_eq!(runs(&nested), [NOT_IN_CALL]);
    let asks = [chat(12, 10), tool(15, 10, "a")];
    for (pipeline, working) in [
        (nodes(&[]), nodes(&asks)),
        (unmarked(nodes(&[])), unmarked(nodes(&asks))),
    ] {
        assert_eq!(runs(&pipeline), ["b c"]);
        assert_eq!(runs(&working), [NOT_IN_CALL]);
    }
    let ask = call(1, 40, (9, 20), "ask", json!({}));
    let top = agent(40, 0, (0, 99));
    let in_call = export(&[top, chat(41, 40), ask]);
    let in_call = [in_call, written_by(LANGCHAIN, &graph(10, 1, "b"))];
    assert_eq!(runs(&in_call.join("\n")), ["ask"]);
    // What asks no model or calls no tool is a piece of the agent around it.
    let pieces = [
        chain(20, 1, (20, 21)),
        chat(21, 20),
        chain(23, 1, (23, 25)),
        tool(24, 23, "b"),
    ];
    let pieces = [
        export(slice::from_ref(&own)),
        written_by(LANGCHAIN, &pieces),
    ];
    assert_eq!(runs(&pieces.join("\n")), ["b"]);
}

#[test]
fn a_run_lasts_until_its_last_span_has_ended() {
    let query = |at| span(20, 70, "SELECT", (at, at), json!({}));
    // The agent handed out a stream, and its span ended before the calls.
    let own = [
        agent(1, JOB, (0, 2)),
        tool(2, 1, "a"),
        call(3, 1, (5, 8), "b", json!({})),
    ];
    let found = |at| runs(&export(&[&[job(99)][..], &own, &[query(at)]].concat()));
    assert_eq!(found(7), [LOST]);
    // After that, nothing says when the run was over.
    assert_eq!(found(9), [LOST]);
    // The same for a request that was answered before the work began.
    let request = with(span(1, 0, "POST /run", (0, 2), json!({})), "kind", 2);
    let service = [request, chat(4, 1), own[2].clone()];
    for at in [1, 7, 9] {
        let lost = [&service[..], &[query(at)]].concat();
        assert_eq!(runs(&export(&lost)), [LOST], "{at}");
    }
    // The same for a call that began in time, but went on for longer.
    let found = |end| {
        let last = call(3, 1, (1, end), "b", json!({}));
        runs(&export(&[&own[..2], &[job(99), last, query(9)]].concat()))
    };
    assert_eq!(found(8), [LOST]);
    assert_eq!(found(2), ["b a"]);
    // One that has no end can have gone on for any time.
    let open = with(call(3, 1, (5, 8), "b", json!({})), "endTimeUnixNano", "0");
    let open = [&own[..2], &[job(99), open, query(9)]].concat();
    assert_eq!(runs(&export(&open)), [LOST]);
}

#[test]
fn a_question_for_a_title_below_the_same_missing_span_changes_nothing() {
    // The AI SDK writes the same span around every question.
    let text = |id, times| span(id, 70, "ai.generateText", times, json!({}));
    let asked = |id, parent| {
        span(
            id,
            parent,
            "ai.generateText.doGenerate",
            (id, id),
            json!({}),
        )
    };
    let spans = [
        text(1, (0, 3)),
        asked(2, 1),
        text(4, (4, 9)),
        asked(5, 4),
        tool(6, 4, "a"),
    ];
    let found = runs(&export(&spans));
    assert_eq!(found.len(), 2);
    assert!(found[0].starts_with("none of its spans is the call of a tool"));
    assert_eq!(found[1], "a");
    // Two with calls can be two halves of one run.
    let both = [&spans[..], &[tool(3, 1, "b")]].concat();
    assert_eq!(runs(&export(&both)), [SEVERAL]);
}

#[test]
fn a_conversation_around_all_others_does_not_tell_them_apart() {
    let named_by = |span, name: &str| and(span, "session.id", name);
    let bench = named_by(span(1, 0, "bench", (0, 99), json!({})), "bench");
    let graph = |id: u64, name: &str| {
        let spans = [
            chain(id, 1, (id, id + 9)),
            chat(id + 1, id),
            tool(id + 2, id, name),
        ];
        spans.map(|span| named_by(span, name))
    };
    let spans = [
        slice::from_ref(&bench),
        &graph(10, "s1")[..],
        &graph(20, "s2"),
    ]
    .concat();
    let found = runs(&export(&spans));
    assert!(found[0].starts_with("its spans name several conversations"));
    assert_eq!(found.len(), 1);
    // Agents are runs of their own whatever stands around them.
    let of = |id: u64, name: &str| {
        let top = named_by(agent(id, 1, (id, id + 9)), name);
        [top, tool(id + 1, id, name)]
    };
    let spans = [&[bench], &of(10, "s1")[..], &of(20, "s2")].concat();
    assert_eq!(runs(&export(&spans)), ["s1", "s2"]);
    // What a subagent talks about does not change the conversation of the graph that called it.
    let helper = [
        named_by(call(15, 10, (15, 18), "ask", json!({})), "s1"),
        named_by(agent(16, 15, (16, 17)), "s3"),
        named_by(tool(17, 16, "b"), "s3"),
    ];
    let job = span(1, 0, "job", (0, 99), json!({}));
    let spans = [&[job], &graph(10, "s1")[..], &helper, &graph(20, "s2")].concat();
    assert_eq!(runs(&export(&spans)), ["s1 ask", "s2"]);
}

#[test]
fn a_client_beside_the_call_of_an_agent_can_have_recorded_the_same_one() {
    let found = |spans: &[Value]| runs(&export(&[&[agent(1, 0, (0, 9))], spans].concat()));
    let own = |name: &str| call(2, 1, (1, 3), name, json!({}));
    let client = |start, name: &str| of_client(4, 1, (start, start + 1), name);
    for (name, tool) in [
        ("web_search", "search"),
        ("mcp__shop__search", "search"),
        ("fetch", "fetch"),
        ("search", "web.search"),
        ("MCPToolAction", "search"),
        ("mcp__shop__größe", "größe"),
        ("mcp__shop__gr__e", "größe"),
    ] {
        assert_eq!(found(&[own(name), client(2, tool)]), [COPIES], "{name}");
        // Later, it is another call.
        let both = [format!("{name} {tool}")];
        assert_eq!(found(&[own(name), client(3, tool)]), both);
        // Without an end, the first one can have gone on.
        let open = with(own(name), "endTimeUnixNano", "0");
        assert_eq!(found(&[open, client(3, tool)]), [COPIES], "{name}");
    }
    assert_eq!(found(&[own("buy"), client(2, "search")]), ["buy search"]);
    assert_eq!(
        found(&[own("research"), client(2, "search")]),
        ["research search"]
    );
    // The client called the tool twice at once.
    let twice = [client(2, "search"), of_client(5, 1, (2, 3), "search")];
    assert_eq!(found(&twice), ["search search"]);
    // Another library than that of the agent can know a tool by another name.
    let alias = |library: &str| {
        let of_agent = [agent(1, 0, (0, 9)), own("search")];
        let of_client = written_by(library, &[client(2, "find")]);
        runs(&[written_by("agents", &of_agent), of_client].join("\n"))
    };
    assert_eq!(alias("mcp"), [COPIES]);
    assert_eq!(alias("agents"), ["search find"]);
    // The message names both of them.
    let text = export(&[agent(1, 0, (0, 9)), own("web_search"), client(2, "search")]);
    let problem = read(&text)[0].actions.clone().unwrap_err().to_string();
    assert!(problem.contains("'web_search' and 'search'"), "{problem}");
}

#[test]
fn a_call_that_nobody_made_speaks_against_every_run_that_can_have_made_it() {
    let of = |trace, end| {
        let own = [agent(1, 0, (0, end)), tool(2, 1, "a")];
        own.map(|span| in_trace(span, trace))
    };
    let own = [of(1, 9), of(2, 3)].concat();
    // A client of MCP can keep the context in which it was started, so the trace says nothing.
    for (trace, parent) in [(1, 1), (1, 0), (2, 0), (3, 0)] {
        let buy = in_trace(on_server(5, parent, (5, 5), "buy"), trace);
        let spans = [&own[..], slice::from_ref(&buy)].concat();
        assert_eq!(runs(&export(&spans)), [OUTSIDE, OUTSIDE], "{trace}");
        // In the program of the agents, the time says more.
        assert_eq!(runs(&of_instance("x", &spans)), [OUTSIDE, "a"], "{trace}");
    }
    // Whatever a server writes about a call, it did not make it.
    let served = with(tool(5, 1, "buy"), "kind", 2);
    let spans = [&own[..], &[served]].concat();
    assert_eq!(runs(&export(&spans)), [OUTSIDE, OUTSIDE]);
    assert_eq!(of_file(&export(&spans)).calls_outside, 1);
    // The server can leave out the name of the tool.
    let unnamed = json!({"mcp.method.name": "tools/call"});
    let unnamed = with(span(5, 0, "tools/call", (5, 5), unnamed), "kind", 2);
    let text = export(&[&own[..], &[in_trace(unnamed, 3)]].concat());
    let reason = "a call of 'unknown' was recorded that can be one of its own";
    assert!(runs(&text).iter().all(|run| run.starts_with(reason)));
    assert_eq!(of_file(&text).calls_outside, 1);
}

#[test]
fn runs_of_one_conversation_at_the_same_time_can_be_one() {
    let of = |trace, times: (u64, u64), name: &str| {
        let own = [agent(1, 0, times), tool(2, 1, "a")];
        own.map(|span| in_trace(and(span, "session.id", name), trace))
    };
    let first = of(1, (0, 9), "x");
    let found = |others: &[[Value; 2]]| runs(&export(&[&first[..], &others.concat()].concat()));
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
    // Each request to a service can be such a turn.
    let asked = |trace, start| {
        let turn = request(start, 70).map(|span| and(span, "session.id", "x"));
        turn.map(|span| in_trace(span, trace))
    };
    let apart = export(&[asked(1, 10), asked(2, 20)].concat());
    assert_eq!(runs(&apart), ["a b", "a b"]);
    let beside = export(&[asked(1, 10), asked(2, 15)].concat());
    assert_eq!(runs(&beside), both);
    // Two programs can have two clocks, and one agent can lack its start.
    let later = of(2, (10, 30), "x");
    let two = [export(&first), of_instance("x", &later)].join("\n");
    assert_eq!(runs(&two), both);
    let [top, tool] = later;
    let unknown = [with(top, "startTimeUnixNano", "0"), tool];
    assert_eq!(found(&[unknown]), both);
    // One that called nothing looked for a title or the like, if it asked a model at all.
    let [top, _] = of(2, (3, 5), "x");
    let title = export(&[&first[..], &[top.clone(), in_trace(chat(2, 1), 2)]].concat());
    assert_eq!(runs(&title)[0], "a");
    assert_eq!(runs(&export(&[&first[..], &[top]].concat())), both);
    // One that starts others can have started this one, whatever its other agents did.
    let workflow = json!({"gen_ai.operation.name": "invoke_workflow", "session.id": "x"});
    let workflow = span(1, 0, "invoke_workflow", (0, 20), workflow);
    let left = [workflow, agent(2, 1, (11, 19)), chat(12, 2)].map(|span| in_trace(span, 2));
    assert_eq!(runs(&export(&[&first[..], &left].concat())), both);
}

#[test]
fn a_loop_without_the_span_of_an_agent_is_one_all_the_same() {
    let helper = [named(5, 1, (5, 8), "helper"), tool(6, 5, "b")];
    let found = |own: &[Value]| {
        let top = with(span(1, 0, "POST /run", (0, 9), json!({})), "kind", 2);
        runs(&export(&[&[top][..], own, &helper].concat()))
    };
    // It asks a model, calls a tool and starts an agent, so that one can be a helper.
    assert_eq!(found(&[chat(2, 1), tool(3, 1, "a")]), [NOT_IN_CALL]);
    assert_eq!(found(&[chat(2, 1)]), ["b"]);
    // The same for a crew, whose own span only starts its agents.
    let [member, step] = helper.clone();
    let crew = [
        chain(8, 1, (4, 9)),
        with(member, "parentSpanId", id(8)),
        step,
    ];
    let top = span(1, 0, "main", (0, 9), json!({}));
    let own = [&[top, chat(2, 1), tool(3, 1, "a")][..], &crew].concat();
    assert_eq!(runs(&export(&own)), [NOT_IN_CALL]);
    let ask = call(4, 1, (4, 9), "ask", json!({}));
    let inside = [named(5, 4, (5, 8), "helper"), tool(6, 5, "b")];
    let top = span(1, 0, "main", (0, 9), json!({}));
    let own = [&[top, chat(2, 1), ask][..], &inside].concat();
    assert_eq!(runs(&export(&own)), ["ask"]);
}

#[test]
fn the_clock_of_a_server_can_differ_from_that_of_the_agent() {
    let own = |times| {
        [
            agent(1, 0, (0, 9)),
            call(2, 1, times, "shop_buy", json!({})),
        ]
    };
    let found = |own: &[Value], at| {
        let served = in_trace(on_server(12, 0, (at, at), "buy"), 2);
        runs(&[written_by("agent", own), export(&[served])].join("\n"))
    };
    // Somebody else can have asked for it before or after the run, or the clock is wrong.
    assert_eq!(found(&own((2, 5)), 3), [OUTSIDE]);
    assert_eq!(found(&own((2, 5)), 50), [OUTSIDE]);
    // The same program has one clock, if it says that it is the same.
    let served = in_trace(on_server(12, 0, (50, 50), "buy"), 2);
    let same = [&own((2, 5))[..], &[served]].concat();
    assert_eq!(runs(&of_instance("x", &same)), ["shop_buy"]);
    assert_eq!(runs(&export(&same)), [OUTSIDE]);
}

#[test]
fn an_agent_without_a_call_can_show_that_a_run_lacks_one() {
    let of_crew = |id, times| with(agent(id, 0, times), "parentSpanId", "0000000000000046");
    let spans = [
        of_crew(1, (0, 9)),
        chat(2, 1),
        of_crew(11, (10, 19)),
        tool(12, 11, "a"),
    ];
    let found = runs(&export(&spans));
    assert!(found[0].starts_with("none of its spans"), "{found:?}");
    assert_eq!(found[1], "a");
    // The first one lost a call, so nothing says that the other is all of the run.
    let lost = [&spans[..], &[span(3, 71, "x", (5, 6), json!({}))]].concat();
    assert_eq!(runs(&export(&lost)), [LOST, LOST]);
}

#[test]
fn what_is_left_of_a_crew_does_not_only_speak_against_the_run_beside_it() {
    let of_crew = with(agent(1, 0, (1, 5)), "parentSpanId", "0000000000000046");
    let own = [of_crew, tool(2, 1, "a")];
    let beside = [job(99), agent(3, JOB, (3, 50)), tool(4, 3, "b")];
    let left = [chat(6, 71), tool(7, 71, "c")];
    let found = |parts: &[&[Value]]| runs(&export(&parts.concat()));
    assert_eq!(found(&[&own, &beside]), ["a", "b"]);
    assert_eq!(found(&[&own, &left]), [SEVERAL]);
    assert_eq!(found(&[&own, &beside, &left]), [SEVERAL, LOST]);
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
