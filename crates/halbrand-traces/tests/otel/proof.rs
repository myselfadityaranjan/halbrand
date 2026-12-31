//! Runs count only if their spans prove which calls the agent made.

use std::slice;

use halbrand_traces::{read_traces, Spans, ToolMap, Trace, TraceError};
use serde_json::{json, Value};

use crate::build::{agent, and, call, export, in_trace, named, span, with, written_by};

const STOPPED: &str = "the span of its agent is missing or has no end";
const LOST: &str = "spans are missing that can have stood in it";
const SEVERAL: &str = "the span above several of its agents is missing";
const SUBAGENT: &str = "it began below a missing span while something else in its trace went on";
const OUTSIDE: &str = "a call of 'buy' was recorded that can be one of its own";
const ATTRIBUTES: &str = "a span lost attributes, so nothing says whether it was a call";
const NOT_IN_CALL: &str = "an agent in another one made calls, but no call started it";
const STEPS: &str = "several steps of its trace made calls and none is marked as an agent";
const CONVERSATIONS: &str = "its spans name several conversations, but not all of them say which";
const COPIES: &str = "two libraries recorded calls";
/// All reasons why the spans of a run do not prove its calls.
const REASONS: [&str; 10] = [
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
        // The agent recorded the same call beside it.
        let twice = call(3, 1, (3, 6), "docs_search_docs", json!({}));
        let spans = [&spans[..], &[twice]].concat();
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
fn a_call_that_a_server_recorded_beside_that_of_the_agent_counts_once() {
    let request = with(span(20, 1, "POST /mcp", (0, 9), json!({})), "kind", 2);
    let spans = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 3), "shop_search", json!({})),
        call(3, 1, (4, 6), "shop_buy", json!({})),
        request,
        on_server(21, 20, (2, 2), "search"),
        on_server(22, 20, (5, 5), "buy"),
    ];
    assert_eq!(runs(&export(&spans)), ["shop_search shop_buy"]);
    assert_eq!(of_file(&export(&spans)).calls_outside, 2);
    // The call of a subagent is no step of the agent, whoever recorded it.
    let helped = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 8), "ask", json!({})),
        agent(3, 2, (2, 7)),
        call(4, 3, (3, 5), "shop_buy", json!({})),
        on_server(5, 1, (4, 4), "buy"),
    ];
    assert_eq!(runs(&export(&helped)), ["ask"]);
    // Without a call of the same tool at that time, the agent did not record all of its calls.
    let lacks = [&spans[..1], &spans[1..2], &spans[3..]].concat();
    assert_eq!(runs(&export(&lacks)), [OUTSIDE]);
}

#[test]
fn a_call_that_nobody_made_can_be_of_another_agent_of_a_crew_whose_span_is_missing() {
    let read = call(2, 1, (3, 4), "shop_read", json!({}));
    let read_there = on_server(5, 70, (3, 3), "read");
    let found =
        |top: Value, buy: Value| runs(&export(&[top, read.clone(), read_there.clone(), buy]));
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
    let other = [query(71, 1), tool(8, 0, "x"), chat(9, 0)];
    let other = other.map(|span| and(span, "session.id", "b"));
    assert_eq!(
        runs(&export(&[&own[..], &other[1..]].concat())),
        ["shop_read", "x"]
    );
    assert_eq!(runs(&export(&[&own[..], &other].concat())), [LOST, "x"]);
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
    let recorded = export(&[&own[..], &at(2)].concat());
    assert_eq!(runs(&recorded), ["shop_buy"]);
    assert_eq!(of_file(&recorded).calls_outside, 1);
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
    let job = |runs: &[&[Value]]| export(&runs.concat());
    assert_eq!(runs(&job(&[&one, &killed[1..]])), ["Read Edit"]);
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
        let same = [named(10, "x"), named(20, "x")].concat();
        assert_eq!(runs(&export(&same)), ["a b a b"], "{parent}");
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
    let node = |id, parent, name: &str| {
        let fields = json!({"openinference.span.kind": "CHAIN", "graph.node.id": name});
        span(id, parent, name, (id, id + 1), fields)
    };
    let job = span(1, 0, "job", (0, 99), json!({}));
    let wrapped = |id: u64| {
        [
            chain(id, 1, (id, id + 9)),
            chain(id + 1, id, (id, id + 9)),
            node(id + 2, id + 1, "tools"),
            tool(id + 3, id + 2, "a"),
        ]
    };
    assert_eq!(
        runs(&export(
            &[&[job.clone()][..], &wrapped(10), &wrapped(20)].concat()
        )),
        ["a", "a"]
    );
    // What the graph does beside its nodes belongs to it as well.
    let more = [&[job.clone()][..], &wrapped(10), &[tool(15, 10, "b")]].concat();
    assert_eq!(runs(&export(&more)), ["a b"]);
    // Only what it does itself says which conversation it belongs to.
    let talks = |id: u64, name: &str| {
        let ask = call(id + 3, id + 1, (id + 3, id + 5), "ask", json!({}));
        let own = [chain(id, 1, (id, id + 9)), node(id + 1, id, "tools"), ask];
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
        tool(12, 11, "a"),
        node(20, 1, "tools"),
        tool(21, 20, "b"),
    ];
    assert_eq!(runs(&export(&cut)), [STEPS]);
    // Another program asked for each of these.
    let asked = |id: u64| {
        [
            from_outside(chain(id, 70, (id, id + 9))),
            tool(id + 1, id, "a"),
        ]
    };
    assert_eq!(runs(&export(&[asked(10), asked(20)].concat())), ["a", "a"]);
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
    let part = |id| {
        let [top, .., last] = request(id, 0);
        [top, chat(id + 1, id), last].map(|span| named(span, "x"))
    };
    let query = span(50, 71, "SELECT", (50, 51), json!({}));
    let same = [&part(10)[..], &part(20), std::slice::from_ref(&query)].concat();
    assert_eq!(runs(&export(&same)), ["b b"]);
    let two = [
        export(&[&part(10)[..], &[query]].concat()),
        written_by("app", &part(20)),
    ];
    assert_eq!(runs(&two.join("\n")), [LOST]);
}

#[test]
fn what_is_left_of_a_killed_run_is_counted_beside_others() {
    let job = span(1, 0, "job", (0, 99), json!({}));
    let own = [job, agent(10, 1, (10, 19)), tool(11, 10, "a")];
    let found = |left: &[Value]| {
        let text = export(&[&own[..], left].concat());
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
    // It can have begun with any of its parts, and have started what another program ran then.
    let left = [chat(20, 70), tool(21, 70, "a"), chat(5, 71)];
    let asked = [from_outside(agent(10, 72, (10, 19))), tool(11, 10, "b")];
    let found = |left: &[Value]| runs(&export(&[left, &asked].concat()));
    assert_eq!(found(&left), [STOPPED, SUBAGENT]);
    assert_eq!(found(&left[..2]), ["b", STOPPED]);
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
    let kind = and(lossy(3, 1, (3, 3)), "openinference.span.kind", "RETRIEVER");
    assert_eq!(runs(&export(&[&inside[..2], &[kind]].concat())), ["ask"]);
    // Beside an agent, it can have been a part of its run.
    let beside = [&of(10)[..], &[lossy(5, 0, (12, 13)), tool(12, 5, "b")]].concat();
    let beside = beside.into_iter().map(|span| with(span, "flags", 0x301));
    assert_eq!(runs(&export(&beside.collect::<Vec<_>>()))[0], ATTRIBUTES);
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
    let text = export(&[&own[..], &[on_server]].concat());
    assert_eq!(runs(&text), ["shop_buy"]);
    assert_eq!(of_file(&text).calls_outside, 1);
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
        agent(1, 0, (0, 9)),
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
            named(first, 0, (0, end), "coder"),
            tool(first + 1, first, "a"),
        ]
    };
    let own = [of(1, 90), of(11, 30)].concat();
    let query = |at| span(20, 70, "SELECT", (at, at), json!({}));
    let found = |at| runs(&export(&[&own[..], &[query(at)]].concat()));
    assert_eq!(found(20), [LOST, LOST]);
    assert_eq!(found(50), [LOST, "a"]);
    assert_eq!(found(95), ["a", "a"]);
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
    assert_eq!(runs(&export(&cut)), [STOPPED]);
    // The same for the part of a conversation of OpenHands. Its first span marks a subagent.
    let part = |parent| {
        let fields = json!({"lmnr.span.input": "x"});
        let top = span(2, parent, "conversation.run", (0, 9), fields);
        runs(&export(&[top, tool(3, 2, "a")]))
    };
    assert_eq!(part(0), ["a"]);
    assert_eq!(part(1), [STOPPED]);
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
fn a_call_without_an_end_proves_only_when_it_began() {
    let open = |span| with(span, "endTimeUnixNano", "0");
    let buy = call(2, 1, (1, 3), "shop_buy", json!({}));
    let found = |spans: &[Value]| runs(&export(&[&[agent(1, 0, (0, 9))], spans].concat()));
    let served = on_server(5, 1, (2, 6), "buy");
    assert_eq!(found(&[buy.clone(), served.clone()]), ["shop_buy"]);
    // It can be over when something else begins, so that one can be a part of a lost call.
    assert_eq!(found(&[open(buy.clone()), served]), [OUTSIDE]);
    let client = json!({"mcp.method.name": "tools/call"});
    let client = with(span(5, 1, "tools/call buy", (5, 6), client), "kind", 3);
    assert_eq!(found(&[buy.clone(), client.clone()]), ["shop_buy buy"]);
    assert_eq!(found(&[open(buy), client]), [LOST]);
}

#[test]
fn each_call_stands_for_one_record_of_it() {
    let own = |id, times| call(id, 1, times, "shop_buy", json!({}));
    let served = |id, parent, times| on_server(id, parent, times, "buy");
    let apart = |id, times| in_trace(served(id, 0, times), id);
    let found = |spans: &[Value]| runs(&export(&[&[agent(1, 0, (0, 9))], spans].concat()));
    let two = [own(2, (1, 8)), own(3, (2, 5))];
    assert_eq!(
        found(&[&two[..], &[apart(12, (3, 7)), apart(13, (4, 4))]].concat()),
        ["shop_buy shop_buy"]
    );
    // The agent called the tool several times at once, and one of the calls was lost.
    assert_eq!(
        found(&[own(2, (1, 8)), apart(12, (3, 7)), apart(13, (4, 4))]),
        [OUTSIDE]
    );
    // The same if the records stand at different places, and one of them inside its call.
    assert_eq!(
        found(&[own(2, (1, 8)), served(12, 1, (3, 7)), apart(13, (4, 4))]),
        [OUTSIDE]
    );
    assert_eq!(
        found(&[own(2, (1, 8)), served(12, 2, (3, 7)), apart(13, (4, 4))]),
        [OUTSIDE]
    );
    // The call that is over first can only stand for what was recorded until then.
    let early = [
        own(2, (1, 8)),
        own(3, (1, 4)),
        apart(12, (2, 3)),
        apart(13, (6, 7)),
    ];
    assert_eq!(found(&early), ["shop_buy shop_buy"]);
    // What stands inside a call is known already, whoever recorded it.
    let through_client = [own(2, (1, 8)), served(13, 12, (3, 7)), apart(14, (4, 4))];
    let client_of = |parent| {
        let fields = json!({"mcp.method.name": "tools/call"});
        with(
            span(12, parent, "tools/call buy", (2, 7), fields),
            "kind",
            3,
        )
    };
    assert_eq!(
        found(&[&through_client[..], &[client_of(2)]].concat()),
        [OUTSIDE]
    );
    let pays = [own(2, (1, 8)), call(3, 2, (2, 7), "pay", json!({}))];
    let paid = on_server(12, 3, (3, 6), "pay");
    assert_eq!(
        found(&[&pays[..], &[paid, apart(13, (4, 4))]].concat()),
        ["shop_buy"]
    );
    // OpenHands has one name for all tools of MCP.
    let of_any = json!({"lmnr.span.type": "TOOL"});
    let of_any = span(2, 1, "MCPToolAction", (1, 8), of_any);
    assert_eq!(
        found(&[of_any.clone(), apart(12, (3, 7))]),
        ["MCPToolAction"]
    );
    assert_eq!(
        found(&[of_any, apart(12, (3, 7)), apart(13, (4, 4))]),
        [OUTSIDE]
    );
    // The names of the tools have to fit, and the longer name is the better one.
    let search = |id, times| call(id, 1, times, "shop_admin_buy", json!({}));
    let admin = in_trace(on_server(14, 0, (3, 3), "admin.buy"), 14);
    let both = [own(2, (1, 8)), search(3, (1, 5)), apart(12, (2, 2)), admin];
    assert_eq!(found(&both), ["shop_buy shop_admin_buy"]);
    // What the client recorded counts once as well, and a call that only it recorded was lost.
    let client = |id, times| {
        let fields = json!({"mcp.method.name": "tools/call"});
        with(span(id, 1, "tools/call buy", times, fields), "kind", 3)
    };
    let copies = [client(4, (1, 7)), client(5, (2, 4))];
    assert_eq!(found(&[&two[..], &copies].concat()), ["shop_buy shop_buy"]);
    assert_eq!(found(&[&two[..1], &copies].concat()), [LOST]);
    assert_eq!(found(&copies), ["buy buy"]);
    // The call of a subagent or of another conversation is no copy.
    let ask = call(20, 1, (1, 8), "ask", json!({}));
    let helper = [
        ask,
        agent(21, 20, (2, 7)),
        call(22, 21, (3, 6), "shop_buy", json!({})),
    ];
    assert_eq!(
        found(&[&helper[..], &[client(4, (3, 5))]].concat()),
        ["ask buy"]
    );
    let named = |spans: [Value; 2], name: &str| spans.map(|span| and(span, "session.id", name));
    let one = named([chat(30, 1), own(2, (1, 8))], "x");
    let other = named([chat(40, 1), client(4, (2, 4))], "y");
    let job = span(1, 0, "job", (0, 99), json!({}));
    assert_eq!(
        runs(&export(&[&[job][..], &one, &other].concat())),
        ["shop_buy", "buy"]
    );
}

#[test]
fn a_call_that_nobody_made_speaks_only_against_the_runs_of_its_trace() {
    let of = |trace| [agent(1, 0, (0, 9)), tool(2, 1, "a")].map(|span| in_trace(span, trace));
    let buy = on_server(5, 0, (4, 4), "buy");
    let found = |trace| {
        runs(&export(
            &[&of(1)[..], &of(2), &[in_trace(buy.clone(), trace)]].concat(),
        ))
    };
    assert_eq!(found(1), [OUTSIDE, "a"]);
    assert_eq!(found(2), ["a", OUTSIDE]);
    // In a trace of its own, it can be of each of them.
    assert_eq!(found(3), [OUTSIDE, OUTSIDE]);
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
    assert_eq!(found(&own((2, 5)), 3), ["shop_buy"]);
    // Somebody else can have asked for it before or after the run, or the clock is wrong.
    assert_eq!(found(&own((2, 5)), 50), [OUTSIDE]);
    assert_eq!(found(&own((2, 5))[..1], 50), [OUTSIDE]);
    // The same program has one clock.
    let served = in_trace(on_server(12, 0, (50, 50), "buy"), 2);
    let same = [&own((2, 5))[..], &[served]].concat();
    assert_eq!(runs(&export(&same)), ["shop_buy"]);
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
    let beside = [agent(3, 0, (3, 50)), tool(4, 3, "b")];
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
