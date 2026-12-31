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
            let known = [STOPPED, LOST, SEVERAL, SUBAGENT, OUTSIDE];
            let known = known.iter().find(|known| problem.starts_with(**known));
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
        let named = |span| and(span, "session.id", "a");
        let of_other = and(tool(8, 0, "x"), "session.id", "b");
        let own = [of_crew.clone(), read.clone(), query(71, at)].map(named);
        assert_eq!(runs(&export(&own)), [LOST]);
        let other = and(query(71, at), "session.id", "b");
        let spans = [
            &own[..2],
            &[other, of_other, and(chat(9, 0), "session.id", "b")],
        ]
        .concat();
        assert_eq!(runs(&export(&spans)), ["shop_read", "x"]);
    }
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
    assert!(found(lost(1))[0].starts_with("one of its spans lost attributes"));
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
fn a_missing_span_is_no_call_of_a_run_only_if_a_call_explains_it() {
    let own = |times| {
        [
            agent(1, 0, (0, 9)),
            call(2, 1, times, "shop_buy", json!({})),
        ]
    };
    let found = |own: &[Value], others: &[Value]| {
        runs(&[written_by("agent", own), export(others)].join("\n"))
    };
    let query = |times| [span(12, 70, "SELECT", times, json!({}))];
    // Another program wrote what is below it, while the call went on.
    assert_eq!(found(&own((2, 5)), &query((3, 4))), ["shop_buy"]);
    // The clocks of two machines differ, so it can begin before the call.
    assert_eq!(found(&own((2, 5)), &query((1, 3))), ["shop_buy"]);
    assert_eq!(found(&own((2, 5)), &query((6, 7))), [LOST]);
    // A run goes on from its first moment to its last one.
    assert_eq!(found(&own((2, 5)), &query((0, 0))), [LOST]);
    assert_eq!(found(&own((2, 5)), &query((9, 10))), [LOST]);
    assert_eq!(found(&own((2, 5)), &query((10, 11))), ["shop_buy"]);
    // Nobody knows when this one began.
    let unknown = query((20, 21)).map(|span| with(span, "startTimeUnixNano", "0"));
    assert_eq!(found(&own((2, 5)), &unknown), [LOST]);
    // The list of the tools is no call, whenever the agent asks for it.
    let listed = json!({"mcp.method.name": "tools/list"});
    let listed = with(span(12, 70, "tools/list", (7, 8), listed), "kind", 2);
    assert_eq!(found(&own((2, 5)), &[listed]), ["shop_buy"]);
    // What a service of the model did can stand in a question, but no work of an agent can.
    let asked = [
        &own((2, 3))[..],
        &[span(
            5,
            1,
            "chat",
            (5, 8),
            json!({"gen_ai.operation.name": "chat"}),
        )],
    ];
    let asked = asked.concat();
    assert_eq!(found(&asked, &query((6, 7))), ["shop_buy"]);
    assert_eq!(
        found(&asked, &[call(12, 70, (6, 7), "shop_buy", json!({}))]),
        [LOST]
    );
    // A call of the same program that hangs below the missing span is one that the run lacks.
    let same = [&own((2, 5))[..], &[tool(3, 70, "read")]].concat();
    assert_eq!(found(&same, &[]), [LOST]);
}

#[test]
fn a_missing_span_is_looked_for_in_every_run_that_went_on() {
    let of = |first, times| {
        let top = named(first, 0, (0, 90), "coder");
        [top, call(first + 1, first, times, "shop_buy", json!({}))]
    };
    let own = [of(1, (10, 60)), of(11, (10, 30))].concat();
    let query = |id, parent, at| span(id, parent, "SELECT", (at, at), json!({}));
    let found = |others: &[Value]| runs(&[written_by("agent", &own), export(others)].join("\n"));
    let first = query(20, 70, 20);
    assert_eq!(found(slice::from_ref(&first)), ["shop_buy", "shop_buy"]);
    assert_eq!(found(&[first, query(21, 71, 50)]), ["shop_buy", LOST]);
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
fn an_agent_that_asks_a_model_itself_has_subagents() {
    let crew = [
        agent(1, 0, (0, 30)),
        named(2, 1, (1, 9), "one"),
        tool(3, 2, "a"),
        named(12, 1, (11, 19), "two"),
        tool(13, 12, "b"),
    ];
    assert_eq!(runs(&export(&crew)), ["a b"]);
    let asked = [&crew[..], &[chat(10, 1), tool(20, 1, "c")]].concat();
    assert_eq!(runs(&export(&asked)), ["c"]);
    assert_eq!(of_file(&export(&asked)).calls_of_subagents, 2);
    let idle = [&crew[..], &[chat(10, 1)]].concat();
    let refused = runs(&export(&idle));
    assert!(refused[0].contains("only 2 of subagents"), "{refused:?}");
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
}

#[test]
fn a_span_without_an_end_proves_only_when_it_began() {
    let open = |span| with(span, "endTimeUnixNano", "0");
    let buy = call(2, 1, (1, 3), "shop_buy", json!({}));
    let query = |times| from_outside(span(12, 70, "SELECT", times, json!({})));
    let found = |spans: &[Value]| runs(&export(&[&[agent(1, 0, (0, 9))], spans].concat()));
    assert_eq!(found(&[buy.clone(), query((2, 4))]), ["shop_buy"]);
    // It can be over when something else begins, so that one can be a part of a lost call.
    assert_eq!(found(&[open(buy.clone()), query((2, 4))]), [LOST]);
    let asked = [tool(2, 1, "a"), open(chat(3, 1)), query((5, 6))];
    assert_eq!(found(&asked), [LOST]);
    let begun = [tool(2, 1, "a"), open(query((1, 1))), tool(4, 1, "b")];
    assert_eq!(found(&begun), [LOST]);
    // The same for a call that a server recorded, and for one that a client did.
    let later = on_server(5, 1, (5, 6), "buy");
    assert_eq!(found(&[open(buy.clone()), later]), [OUTSIDE]);
    let client = json!({"mcp.method.name": "tools/call"});
    let client = with(span(5, 1, "tools/call buy", (5, 6), client), "kind", 3);
    assert_eq!(found(&[buy.clone(), client.clone()]), ["shop_buy buy"]);
    assert_eq!(found(&[open(buy), client]), [LOST]);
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
    assert_eq!(runs(&export(&lost)), [LOST]);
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
    for reason in [
        STOPPED,
        LOST,
        SEVERAL,
        SUBAGENT,
        "one of its spans lost attributes",
        "made calls and none is marked as an agent",
        "its spans name several conversations, but not all of them say which",
        "that can be one of its own",
        "two libraries recorded calls",
    ] {
        assert!(refusals.contains(reason), "{reason}");
    }
}
