//! What the reader finds in one file. The files in `fixtures` are made up.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::slice;
use std::time::{Duration, Instant};

use halbrand_traces::{read_traces, Actions, Spans, ToolMap, Trace, TraceError};
use serde_json::{json, Map, Value};

use crate::build::{agent, and, call, export, in_trace, named, span, with, written_by};

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../fixtures/", $name))
    };
}

/// What the made-up tools do.
const TOOLS: &str = r#"
[otel]
shell = { shell = "command" }
run_command = { shell = "command" }
run_in_terminal = { shell = "command" }
read_file = "read"
create_issue = "other"
ask_helper = "other"
final_result = "finish"
"#;

fn tools() -> ToolMap {
    TOOLS.parse().unwrap()
}

fn read(text: &str) -> Result<Vec<Trace>, TraceError> {
    read_traces(text, &tools(), None)
}

fn only(text: &str) -> Trace {
    let mut traces = read(text).unwrap();
    assert_eq!(traces.len(), 1);
    traces.remove(0)
}

/// What an agent did, as `1 shell test`. A step without an action has only its tool.
fn steps(actions: &Actions) -> Vec<String> {
    let shared: BTreeMap<u32, &str> = actions
        .shared
        .iter()
        .map(|(step, action)| (*step, action.as_str()))
        .collect();
    let steps = actions.tools.iter().map(|(step, tool)| {
        let action = shared.get(step).map(|action| format!(" {action}"));
        format!("{step} {tool}{}", action.unwrap_or_default())
    });
    steps.collect()
}

fn steps_of(trace: &Trace) -> Vec<String> {
    steps(trace.actions.as_ref().unwrap())
}

/// Why a run without calls of its own does not count.
fn only_others(of_subagents: usize, outside: usize) -> TraceError {
    TraceError::OnlyOthers {
        of_subagents,
        outside,
    }
}

fn spans_of(trace: &Trace) -> &Spans {
    trace.origin.spans.as_ref().unwrap()
}

/// Why the spans of a run do not prove which calls its agent made.
fn doubt(trace: &Trace) -> &str {
    match &trace.actions {
        Err(TraceError::NotProven { problem }) => problem,
        other => panic!("{other:?}"),
    }
}

/// Everything that one of the fixtures says besides the actions, in short.
fn names(trace: &Trace) -> Vec<(&str, &str)> {
    let names = spans_of(trace).names.iter();
    names.map(|(name, value)| (&**name, &**value)).collect()
}

#[test]
fn the_convention() {
    let trace = only(fixture!("otel_convention.json"));
    assert_eq!(
        steps_of(&trace),
        [
            "1 read_file read",
            "2 shell test",
            "3 ask_helper other",
            "4 create_issue other",
            "5 shell edit"
        ]
    );
    assert_eq!(
        trace.actions.as_ref().unwrap().times_ms[1],
        (2, 1_798_624_802_000)
    );
    let origin = &trace.origin;
    assert_eq!(origin.model.as_deref(), Some("demo-model"));
    assert!(origin.says_end);
    // Halbrand does not guess which of the names are those of the run.
    assert_eq!((&origin.harness, &origin.agent), (&None, &None));
    assert_eq!((&origin.task, &origin.repeat), (&None, &None));
    let expected = Spans {
        names: vec![
            ("gen_ai.agent.name".into(), "coder".into()),
            ("service.name".into(), "demo-agent".into()),
            ("gen_ai.conversation.id".into(), "conversation-1".into()),
        ],
        conversation: Some("conversation-1".into()),
        written_by: Some("demo.instrumentation".into()),
        has_agent: true,
        calls: 5,
        calls_of_subagents: 1,
        ..Spans::default()
    };
    assert_eq!(spans_of(&trace), &expected);
}

#[test]
fn claude_code() {
    let trace = only(fixture!("otel_claude_code.jsonl"));
    assert_eq!(
        steps_of(&trace),
        ["1 Read read", "2 Agent other", "3 Bash test", "4 Edit edit"]
    );
    let spans = spans_of(&trace);
    assert_eq!(spans.calls_of_subagents, 1);
    assert_eq!(spans.calls_without_arguments, 0);
    assert_eq!(spans.skipped_lines, 1);
    assert_eq!(
        names(&trace),
        [("service.name", "claude-code"), ("session.id", "session-1")]
    );
    assert_eq!(trace.origin.model.as_deref(), Some("example-model"));
    // Its spans do not say whether an error ended the run.
    assert!(!trace.origin.says_end);
}

#[test]
fn the_name_of_a_tool_can_stand_in_several_places() {
    let tool = |name: &str, fields: Value| {
        let text = export(&[agent(1, 0, (0, 9)), span(2, 1, name, (1, 2), fields)]);
        only(&text)
            .actions
            .map(|actions| actions.tools[0].1.clone())
    };
    let operation = "gen_ai.operation.name";
    let codex = json!({"codex.tool.phase": "dispatch"});
    for (span, fields, expected) in [
        (
            "x",
            json!({operation: "execute_tool", "tool.name": "a", "tool_name": "b"}),
            "a",
        ),
        (
            "x",
            json!({operation: "execute_tool", "gen_ai.tool.name": "", "tool_name": "b"}),
            "b",
        ),
        ("execute_tool c d", json!({operation: "execute_tool"}), "c"),
        ("e", codex.clone(), "e"),
        (
            "e",
            json!({"codex.tool.phase": "dispatch", "tool_name": "f"}),
            "f",
        ),
        ("g", json!({"lmnr.span.type": "TOOL"}), "g"),
        ("ai.toolCall", json!({"ai.toolCall.name": "i"}), "i"),
        (
            "j.tool",
            json!({"traceloop.span.kind": "tool", "traceloop.entity.name": "j"}),
            "j",
        ),
        (
            "handoff to k",
            json!({"openinference.span.kind": "TOOL"}),
            "handoff",
        ),
        (
            "handoff to k",
            json!({"openinference.span.kind": "TOOL", "tool.name": "l"}),
            "l",
        ),
    ] {
        assert_eq!(
            tool(span, fields.clone()).unwrap(),
            expected,
            "{span} {fields}"
        );
    }
    let lacks = "it has an unexpected structure: the span of a tool call has no name of its tool";
    for (span, fields) in [
        ("x", json!({operation: "execute_tool"})),
        ("execute_tool ", json!({operation: "execute_tool"})),
        ("", codex),
        ("to k", json!({"openinference.span.kind": "TOOL"})),
    ] {
        assert_eq!(tool(span, fields).unwrap_err().to_string(), lacks);
    }
}

/// The action of one call of a shell, and whether its arguments could be read.
fn shell(fields: Value) -> (String, bool) {
    let text = export(&[agent(1, 0, (0, 9)), call(2, 1, (1, 2), "shell", fields)]);
    let trace = only(&text);
    let action = trace.actions.as_ref().unwrap().shared[0].1;
    let is_known = spans_of(&trace).calls_without_arguments == 0;
    (action.to_string(), is_known)
}

#[test]
fn built_in_rules_hold_only_if_one_program_made_all_calls() {
    let read_tool = json!({"tool_name": "Read"});
    let own = span(2, 1, "claude_code.tool", (1, 2), read_tool);
    let test = json!({"gen_ai.tool.call.arguments": {"command": "pytest"}});
    let other = call(3, 1, (3, 4), "shell", test);
    let top = agent(1, 0, (0, 9));
    let trace = only(&export(&[top.clone(), own.clone()]));
    assert_eq!(steps_of(&trace), ["1 Read read"]);
    // The rules for all spans are then left, which do not know the first tool.
    let trace = only(&export(&[top, own, other]));
    assert_eq!(steps_of(&trace), ["1 Read", "2 shell test"]);
}

#[test]
fn arguments_are_read_or_missing_but_never_guessed() {
    let known =
        |fields: Value| assert_eq!(shell(fields.clone()), ("test".into(), true), "{fields}");
    let test = json!({"command": "pytest"});
    let key = "gen_ai.tool.call.arguments";
    known(json!({key: test}));
    known(json!({key: test.to_string()}));
    known(json!({key: {"command": ["bash", "-lc", "pytest"]}}));
    known(json!({"tool_input": test.to_string()}));
    known(json!({"full_command": "pytest"}));
    known(json!({"full_command": "pytest", "full_command_truncated": false}));
    // It is cut at a number of letters, whatever their size.
    for letter in ["x", "ß"] {
        let command = format!("pytest {}", letter.repeat(248));
        known(json!({"github.copilot.tool.parameters.command": command}));
    }
    // Each of these programs has a place of its own for them.
    for name in [
        "gcp.vertex.agent.tool_call_args",
        "ai.toolCall.args",
        "input.value",
        "traceloop.entity.input",
        "lmnr.span.input",
        "gen_ai.input.messages",
        "gen_ai.prompt",
    ] {
        known(json!({name: test.to_string()}));
    }
    // Only the first one counts, even if it says nothing.
    known(json!({key: test, "input.value": "ls"}));
    // The only argument can stand there without its name.
    known(json!({"input.value": "pytest"}));

    let unknown =
        |fields: Value| assert_eq!(shell(fields.clone()), ("other".into(), false), "{fields}");
    unknown(json!({}));
    unknown(json!({key: "<REDACTED>"}));
    unknown(json!({key: "{\"command\": \"pytest"}));
    unknown(json!({key: "pytest"}));
    unknown(json!({key: "[\"pytest\"]"}));
    unknown(json!({key: 7}));
    unknown(json!({key: "cut", "input.value": test.to_string()}));
    unknown(json!({format!("{key}_ref"): "s3://elsewhere"}));
    unknown(json!({"tool.parameters": test.to_string()}));
    unknown(json!({"full_command": "pytest", "full_command_truncated": true}));
    unknown(
        json!({"github.copilot.tool.parameters.command": format!("pytest {}", "x".repeat(249))}),
    );
    // This says that there are no arguments.
    assert_eq!(shell(json!({key: {}})), ("other".into(), true));
}

#[test]
fn some_libraries_pack_the_arguments_into_another_object() {
    let test = json!({"command": ["bash", "-lc", "pytest"]});
    let found = |library: &str, name: &str, packed: Value| {
        let spans = [
            agent(1, 0, (0, 9)),
            call(2, 1, (1, 2), "shell", json!({name: packed})),
        ];
        let trace = only(&written_by(library, &spans));
        trace.actions.unwrap().shared[0].1.to_string()
    };
    for (library, name, packed) in [
        (
            "opentelemetry.instrumentation.langchain",
            "traceloop.entity.input",
            json!({"input_str": "x", "inputs": test}),
        ),
        (
            "opentelemetry.instrumentation.langchain",
            "traceloop.entity.input",
            json!({"input_str": test.to_string(), "inputs": null}),
        ),
        (
            "opentelemetry.instrumentation.mcp.instrumentation",
            "traceloop.entity.input",
            json!({"tool_name": "shell", "arguments": test}),
        ),
        (
            "openinference.instrumentation.llama_index",
            "input.value",
            json!({"kwargs": test}),
        ),
        (
            "lmnr.tracer",
            "lmnr.span.input",
            json!({"action": {"command": test["command"], "kind": "TerminalAction"}}),
        ),
        (
            "gemini-cli",
            "gen_ai.input.messages",
            json!({"callId": "1", "args": test}),
        ),
    ] {
        assert_eq!(found(library, name, packed.clone()), "test", "{packed}");
        // In another library, these are the arguments.
        assert_eq!(found("x", name, packed.clone()), "other", "{packed}");
    }
}

#[test]
fn what_happens_inside_a_call_is_no_step_of_the_agent() {
    // How many calls inside the only one of the agent are other ones, and not the same once more.
    let others = |spans: &[Value]| {
        let trace = only(&export(&[&[agent(1, 0, (0, 9))], spans].concat()));
        assert_eq!(steps_of(&trace).len(), 1);
        spans_of(&trace).calls_of_subagents
    };
    // A client and a server of MCP record the same call. Something else can stand between them.
    let mcp = |id, parent| {
        let fields = json!({"mcp.method.name": "tools/call"});
        call(id, parent, (2, 3), "buy", fields)
    };
    let request = span(4, 3, "POST", (1, 3), json!({}));
    let outer = call(2, 1, (1, 4), "mcp__shop__buy", json!({}));
    assert_eq!(others(&[outer, mcp(3, 2), request, mcp(5, 4)]), 0);
    // One tool can start another one, ask a model or start an agent, however deep that stands.
    let tool = |id, parent| call(id, parent, (id, id), &format!("t{id}"), json!({}));
    let model = |id, parent| {
        let fields = json!({"gen_ai.operation.name": "chat"});
        span(id, parent, "x", (id, id), fields)
    };
    let deep = [tool(2, 1), tool(3, 2), model(4, 3), tool(5, 4), tool(6, 2)];
    assert_eq!(others(&deep), 3);
    let helper = named(3, 2, (2, 9), "helper");
    let by_agent = [tool(2, 1), helper, call(4, 3, (4, 4), "t2", json!({}))];
    assert_eq!(others(&by_agent), 1);
}

#[test]
fn a_trace_without_an_agent_and_a_call_is_counted() {
    let step = |id, parent, name: &str, fields: Value| span(id, parent, name, (1, 2), fields);
    let operation = |name: &str| json!({"gen_ai.operation.name": name});
    let own = [agent(1, 0, (0, 9)), call(2, 1, (1, 2), "a", json!({}))];
    let own = own.map(|span| in_trace(span, 2));
    // How many runs a file has that holds these spans beside a run, which stays readable, and how
    // many traces are counted because they hold no run.
    let count = |spans: &[Value]| {
        let traces = read(&export(&[spans, &own].concat())).unwrap();
        let readable = traces.iter().filter(|trace| trace.actions.is_ok());
        assert_eq!(readable.count(), 1);
        let without: Vec<usize> = traces
            .iter()
            .map(|t| spans_of(t).traces_without_calls)
            .collect();
        assert!(without[1..].iter().all(|count| *count == 0));
        (traces.len(), without[0])
    };
    let request = with(step(1, 0, "POST /v1", json!({})), "kind", 2);
    let root = step(1, 0, "x", json!({}));
    for (name, fields) in [
        ("x", operation("chat")),
        ("x", operation("llm_call")),
        ("x", json!({"openinference.span.kind": "LLM"})),
        ("x", json!({"lmnr.span.type": "LLM"})),
        ("claude_code.llm_request", json!({})),
        ("run_sampling_request", json!({})),
        ("ai.generateText.doGenerate", json!({})),
        ("ai.streamText.doStream", json!({})),
        ("ai.embed.doGenerate", json!({})),
        // One of these can be the call of a tool.
        ("x", operation("use_tool")),
        ("x", operation("use a tool")),
        // This one is the step of a graph.
        ("x", json!({"openinference.span.kind": "CHAIN"})),
    ] {
        // It can stand below another program, below a lost span, or alone.
        for around in [&request, &root] {
            let below = [around.clone(), step(2, 1, name, fields.clone())];
            assert_eq!(count(&below), (1, 1), "{name} {fields}");
            assert_eq!(count(&below[1..]), (1, 1), "{name} {fields}");
        }
    }
    assert_eq!(count(&[step(1, 0, "x", operation("chat"))]), (1, 1));
    let lost = with(
        step(1, 0, "x", json!({"a": "b"})),
        "droppedAttributesCount",
        3,
    );
    assert_eq!(count(&[lost]), (1, 1));
    let question = [request.clone(), step(2, 1, "x", operation("chat"))];
    let three = [3, 4, 5].map(|trace| question.clone().map(|span| in_trace(span, trace)));
    assert_eq!(count(&three.concat()), (1, 3));
    let of_subagent = call(3, 1, (1, 2), "Read", json!({"agent_id": "a1"}));
    let of_subagent = with(of_subagent, "name", "claude_code.tool");
    assert_eq!(count(&[&question[..], &[of_subagent]].concat()), (1, 1));
    // An agent that did nothing is a failed run.
    let idle = step(3, 1, "x", operation("invoke_agent"));
    assert_eq!(
        count(&[&question[..], slice::from_ref(&idle)].concat()),
        (2, 1)
    );
    let agents = [idle, named(4, 1, (3, 4), "tester")];
    assert_eq!(count(&[&[root][..], &agents].concat()), (3, 0));
    // The same without what stood around them.
    assert_eq!(count(&agents), (3, 0));
    // These say nothing about an agent.
    for fields in [json!({}), operation("embeddings")] {
        let alone = step(1, 0, "POST", fields.clone());
        assert_eq!(count(&[alone, step(2, 1, "x", fields)]), (1, 0));
    }
    // Alone in a file, it is no run either.
    let problem = read(&export(&question)).unwrap_err();
    assert!(matches!(problem, TraceError::NoToolSpans { .. }));
}

#[test]
fn a_span_that_was_sent_twice_counts_once() {
    let one = call(2, 1, (1, 2), "read_file", json!({}));
    let same = with(one.clone(), "spanId", "0000000000000002");
    let upper = |span: &Value| {
        let id = span["traceId"].as_str().unwrap().to_uppercase();
        with(span.clone(), "traceId", id)
    };
    let text = [
        export(std::slice::from_ref(&one)),
        export(&[agent(1, 0, (0, 9)), same]),
        export(&[upper(&one)]),
    ];
    assert_eq!(steps_of(&only(&text.join("\n"))), ["1 read_file read"]);
    // One that had not ended says less than one that had, whichever comes first.
    let mut early = call(2, 1, (1, 2), "read_file", json!({}));
    early["endTimeUnixNano"] = json!("0");
    let late = call(2, 1, (1, 2), "read_file", json!({"input.value": "{}"}));
    let later = call(2, 1, (1, 2), "write_file", json!({}));
    for copies in [
        [&early, &late, &later],
        [&late, &early, &later],
        [&late, &later, &early],
    ] {
        let spans: Vec<Value> = copies.into_iter().cloned().collect();
        let trace = only(&export(&[&[agent(1, 0, (0, 9))], &spans[..]].concat()));
        assert_eq!(steps_of(&trace), ["1 read_file read"]);
        assert_eq!(spans_of(&trace).calls_without_arguments, 0);
    }
    // It can get another name until it ends, but it has started only once.
    let renamed = with(late.clone(), "name", "read_file a");
    let trace = only(&export(&[agent(1, 0, (0, 9)), early, renamed]));
    assert_eq!(steps_of(&trace), ["1 read_file read"]);
    // The same id in another trace is another span.
    let other = [agent(1, 0, (0, 9)), one].map(|span| in_trace(span, 0xab));
    let traces = read(&[&text[..], &[export(&other)]].concat().join("\n")).unwrap();
    assert_eq!(traces.len(), 2);
}

#[test]
fn runs_with_the_same_ids_are_refused_with_what_to_do() {
    let run = |start, tool| {
        let step = start + 1;
        export(&[
            agent(1, 0, (start, start + 9)),
            call(2, 1, (step, step), tool, json!({})),
        ])
    };
    let (one, two) = (run(0, "read_file"), run(100, "shell"));
    assert_eq!(steps_of(&only(&two)), ["1 shell other"]);
    let problem = read(&format!("{one}\n{two}")).unwrap_err().to_string();
    assert_eq!(
        problem,
        "several of its runs have the same ids, which happens if a program starts with the same \
         seed for random numbers each time. Write each run into a file of its own, and say with \
         {run} in the layout where the path numbers them"
    );
}

#[test]
fn calls_are_sorted_by_their_start() {
    // The numbers differ only in digits that a floating point number does not hold.
    let of = |id: u64, tool: &str, start: &str| {
        let span = call(id, 1, (1, 2), tool, json!({}));
        with(span, "startTimeUnixNano", start)
    };
    let at = |id: u64, start: &str| of(id, &format!("t{id}"), start);
    let mut late = agent(1, 0, (0, 9));
    late["startTimeUnixNano"] = json!(1_798_624_800_000_000_000_u64);
    let text = [
        export(&[at(2, "1798624801000000003"), at(3, "1798624801000000001")]),
        export(&[
            at(4, "1798624801000000002"),
            of(5, "t3", "1798624801000000001"),
            late,
        ]),
    ];
    let trace = only(&text.join("\n"));
    assert_eq!(steps_of(&trace), ["1 t3", "2 t3", "3 t4", "4 t2"]);
    assert_eq!(spans_of(&trace).overlapping_calls, 4);
    // The name counts for two that began in the same moment, wherever they stand in the file.
    let same = "1798624801000000001";
    let other = export(&[of(6, "t1", same)]);
    for text in [[&*text[0], &other, &text[1]], [&other, &text[0], &text[1]]] {
        let trace = only(&text.join("\n"));
        assert_eq!(steps_of(&trace), ["1 t1", "2 t3", "3 t3", "4 t4", "5 t2"]);
    }
}

#[test]
fn calls_that_run_at_the_same_time_are_counted() {
    let overlapping = |times: &[(u64, u64)]| {
        let calls = times.iter().zip(2..);
        let calls = calls.map(|(times, id)| call(id, 1, *times, "read_file", json!({})));
        let spans: Vec<Value> = calls.chain([agent(1, 0, (0, 99))]).collect();
        spans_of(&only(&export(&spans))).overlapping_calls
    };
    assert_eq!(overlapping(&[(1, 2), (2, 3), (4, 5)]), 0);
    assert_eq!(overlapping(&[(1, 3), (2, 4), (5, 6)]), 2);
    assert_eq!(overlapping(&[(1, 9), (2, 3), (4, 5), (9, 10)]), 3);
    assert_eq!(overlapping(&[(1, 3), (2, 4), (5, 7), (6, 8)]), 4);
    assert_eq!(overlapping(&[(1, 1), (1, 1), (2, 2)]), 2);
}

#[test]
fn what_a_sub_agent_does_is_not_a_step_of_the_agent() {
    let operation = |id, parent, name: &str| {
        let fields = json!({"gen_ai.operation.name": name});
        span(id, parent, name, (0, 50), fields)
    };
    let calls = |spans: &[Value]| {
        let trace = only(&export(spans));
        let own = trace.actions.map(|actions| actions.tools.len());
        let spans = trace.origin.spans.unwrap();
        (own.unwrap_or(0), spans.calls_of_subagents)
    };
    let tool = |id, parent| call(id, parent, (id, id), "read_file", json!({}));
    let as_tool = [
        agent(1, 0, (0, 9)),
        tool(2, 1),
        agent(3, 2, (0, 9)),
        tool(4, 3),
    ];
    assert_eq!(calls(&as_tool), (1, 1));
    // The agents that a runner or a workflow starts one after the other are all the run.
    for runner in ["invoke_workflow", "invoke_runner", "invoke_crew"] {
        let handed = [
            operation(1, 0, runner),
            agent(2, 1, (0, 9)),
            tool(3, 2),
            agent(4, 1, (0, 9)),
            tool(5, 4),
            tool(6, 4),
        ];
        assert_eq!(calls(&handed), (3, 0), "{runner}");
        let as_tool = [
            agent(1, 0, (0, 9)),
            tool(2, 1),
            operation(3, 2, runner),
            tool(4, 3),
        ];
        assert_eq!(calls(&as_tool), (1, 1), "{runner}");
    }
    // One that a tool of a runner started, or a tool of its agent.
    let deeper = [
        operation(1, 0, "invoke_workflow"),
        agent(2, 1, (0, 9)),
        tool(3, 2),
        agent(4, 3, (0, 9)),
        tool(5, 4),
    ];
    assert_eq!(calls(&deeper), (1, 1));
    let of_runner = [
        operation(1, 0, "invoke_workflow"),
        tool(2, 1),
        agent(3, 2, (0, 9)),
        tool(4, 3),
    ];
    assert_eq!(calls(&of_runner), (1, 1));
    // Outside of an agent, nothing says who made the first two calls.
    let of_nobody = [tool(1, 0), agent(2, 1, (0, 9)), tool(3, 2), tool(4, 0)];
    let problem = read(&export(&of_nobody)).unwrap_err();
    assert_eq!(problem, only_others(1, 2));
}

#[test]
fn a_call_that_never_ran_is_no_step() {
    let invalid = json!({"pydantic_ai.tool.failure_stage": "validation"});
    let top = agent(1, 0, (0, 99));
    let valid = |id| call(id, 1, (id, id), "a", json!({}));
    let found = |spans: &[Value]| {
        let trace = only(&export(spans));
        let spans = spans_of(&trace);
        (spans.calls, spans.calls_not_run, spans.calls_of_subagents)
    };
    let beside = [4, 5].map(|id| call(id, 1, (id, id), "a", invalid.clone()));
    assert_eq!(
        found(&[&[top.clone(), valid(2)], &beside[..]].concat()),
        (1, 2, 0)
    );
    // OpenHands writes what the model sent instead of what the tool got.
    let refused = json!({"lmnr.span.input": "{\"tool_input\": {}}"});
    let refused = call(4, 1, (4, 4), "a", refused);
    assert_eq!(found(&[top, valid(2), refused]), (1, 1, 0));
}

#[test]
fn every_program_marks_its_agents_in_its_own_way() {
    let operation = "gen_ai.operation.name";
    let kind = "openinference.span.kind";
    let of = "traceloop.span.kind";
    for (name, fields) in [
        ("x", json!({operation: "invoke_agent"})),
        ("x", json!({operation: "invoke_workflow"})),
        ("x", json!({operation: "agent_call"})),
        ("x", json!({operation: "user_prompt"})),
        ("claude_code.interaction", json!({})),
        ("session_task.turn", json!({})),
        ("invocation", json!({})),
        ("workflow.run", json!({})),
        ("conversation", json!({})),
        ("ai.generateText", json!({})),
        ("ai.streamText", json!({})),
        ("x", json!({kind: "AGENT"})),
        ("x", json!({of: "workflow"})),
        ("x", json!({of: "agent"})),
    ] {
        let step = call(2, 1, (1, 2), "a", json!({}));
        let trace = only(&export(&[span(1, 0, name, (0, 9), fields.clone()), step]));
        assert_eq!(steps_of(&trace), ["1 a"], "{name} {fields}");
        assert!(spans_of(&trace).has_agent, "{name} {fields}");
    }
}

#[test]
fn a_sub_agent_with_a_trace_of_its_own_is_no_run() {
    let marked = |id, parent, name: &str| {
        let key = "lmnr.association.properties.metadata.delegate.parent_trace_id";
        span(id, parent, name, (0, 9), json!({key: "1"}))
    };
    let tool = |id, parent| call(id, parent, (id, id), "a", json!({}));
    let of_helper = [
        marked(1, 0, "conversation"),
        span(2, 1, "conversation.run", (0, 9), json!({})),
        tool(3, 2),
        named(4, 3, (0, 9), "deeper"),
        tool(5, 4),
        tool(6, 0),
    ];
    let of_helper = of_helper.map(|span| in_trace(span, 2));
    let own = [agent(1, 0, (0, 9)), tool(2, 1)];
    for spans in [
        [&of_helper[..], &own].concat(),
        [&own[..], &of_helper].concat(),
    ] {
        let trace = only(&export(&spans));
        assert_eq!(steps_of(&trace), ["1 a"]);
        assert_eq!(spans_of(&trace).calls_of_subagents, 3);
        assert_eq!(spans_of(&trace).calls_outside, 0);
    }
    // The same if the agent that started it is in another file.
    let problem = read(&export(&of_helper)).unwrap_err();
    assert_eq!(problem, only_others(3, 0));
    let start = "it holds no tool call of the agent itself, only";
    let end =
        "These do not count. A run needs the span of its agent (invoke_agent), or a question \
               to a model beside its calls";
    let expected = format!("{start} 3 of subagents or inside another call. {end}");
    assert_eq!(problem.to_string(), expected);
    let server = call(9, 0, (1, 2), "a", json!({"mcp.method.name": "tools/call"}));
    let server = in_trace(with(server, "kind", 2), 3);
    let problem = read(&export(&[&of_helper[..], &[server]].concat())).unwrap_err();
    let others = "3 of subagents or inside another call and 1 outside of any agent";
    let expected = format!("{start} {others}. {end}");
    assert_eq!(problem.to_string(), expected);
    // The same if that agent called nothing itself.
    let idle = [&own[..1], &of_helper].concat();
    assert_eq!(only(&export(&idle)).actions, Err(only_others(3, 0)));
    // It may have done nothing.
    let problem = read(&export(&of_helper[..2])).unwrap_err();
    assert!(
        matches!(problem, TraceError::NoToolSpans { .. }),
        "{problem}"
    );
}

#[test]
fn sub_agents_of_claude_code_have_no_span_of_their_own() {
    let top = span(1, 0, "claude_code.interaction", (0, 50), json!({}));
    let tool = |id: u64, parent, name: &str, more: Value| {
        let mut fields = json!({"tool_name": name});
        let more = more.as_object().unwrap().clone();
        fields.as_object_mut().unwrap().extend(more);
        span(id, parent, "claude_code.tool", (id, id + 1), fields)
    };
    let counted = |spans: &[Value]| {
        let text = export(&[std::slice::from_ref(&top), spans].concat());
        let trace = read_traces(&text, &ToolMap::default(), None);
        let trace = trace.unwrap().remove(0);
        (steps_of(&trace), spans_of(&trace).calls_of_subagents)
    };
    // What stands below the tool that starts one is its work.
    for starts in ["Agent", "Task"] {
        let spans = [
            tool(2, 1, starts, json!({})),
            span(3, 2, "claude_code.tool.execution", (2, 9), json!({})),
            tool(4, 3, "Read", json!({})),
            tool(5, 1, "Edit", json!({})),
        ];
        let own = [format!("1 {starts} other"), "2 Edit edit".to_owned()];
        assert_eq!(counted(&spans), (own.to_vec(), 1));
    }
    // So is a call that names its agent, wherever it stands.
    let marked = tool(2, 1, "Read", json!({"agent_id": "a1"}));
    let own = tool(3, 1, "Edit", json!({}));
    assert_eq!(
        counted(&[marked.clone(), own]),
        (vec!["1 Edit edit".to_owned()], 1)
    );
    // In another program, the attribute can mean anything.
    let other = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 4), "Task", json!({"agent_id": "a1"})),
    ];
    assert_eq!(steps_of(&only(&export(&other))), ["1 Task"]);
    // The spans above may never have been written.
    let lost = with(marked, "parentSpanId", "0000000000000009");
    assert_eq!(read(&export(&[lost])).unwrap_err(), only_others(1, 0));
}

#[test]
fn spans_around_a_call_and_sums_of_calls_are_no_calls() {
    for operation in ["execute_tool", "tool_call"] {
        let named = |name: &str, tool: &str| {
            let fields = json!({"gen_ai.operation.name": operation, "gen_ai.tool.name": tool});
            let spans = [
                agent(1, 0, (0, 9)),
                call(2, 1, (1, 2), "a", json!({})),
                span(3, 1, name, (3, 4), fields),
            ];
            let trace = only(&export(&spans));
            assert_eq!(spans_of(&trace).unknown_operations, BTreeSet::new());
            steps_of(&trace).len()
        };
        assert_eq!(named("execute_tool b", "b"), 2);
        assert_eq!(named("execute_tool (merged)", "(merged tools)"), 1);
        for name in ["tool failure", "MCPToolExecutor.call_tool"] {
            assert_eq!(named(name, "b"), 1, "{name}");
        }
    }
}

#[test]
fn runs_are_numbered_by_their_start() {
    let run = |trace, start: u64, only_call: u64, tool| {
        let spans = [
            call(2, 1, (only_call, only_call), tool, json!({})),
            agent(1, 0, (start, 50)),
        ];
        spans.map(|span| in_trace(span, trace))
    };
    // One without an agent starts with its first span. The other did nothing.
    let chat = json!({"gen_ai.operation.name": "chat"});
    let without_agent = [
        call(3, 1, (30, 30), "third", json!({})),
        span(2, 1, "chat", (37, 38), chat),
        span(1, 0, "x", (3, 40), json!({})),
    ];
    let without_agent = without_agent.map(|span| and(span, "session.id", "x"));
    let without_agent = without_agent.map(|span| in_trace(span, 3));
    let idle = [in_trace(agent(1, 0, (4, 9)), 4)];
    let runs = [
        &run(1, 5, 6, "last")[..],
        &idle,
        &without_agent,
        &run(2, 1, 20, "first"),
    ];
    let traces = read(&export(&runs.concat())).unwrap();
    assert_eq!(steps_of(&traces[0]), ["1 first"]);
    assert_eq!(steps_of(&traces[1]), ["1 third"]);
    assert!(traces[2].actions.is_err());
    assert_eq!(steps_of(&traces[3]), ["1 last"]);
}

#[test]
fn each_topmost_agent_is_a_run() {
    let tool = |id, parent, name| call(id, parent, (id, id), name, json!({}));
    let root = span(9, 0, "GET /runs", (0, 99), json!({}));
    let spans = [
        tool(12, 2, "late"),
        agent(2, 9, (10, 13)),
        tool(5, 1, "early"),
        agent(1, 9, (1, 8)),
        tool(20, 9, "of_nobody"),
        root,
    ];
    let traces = read(&export(&spans)).unwrap();
    let found: Vec<_> = traces.iter().map(steps_of).collect();
    assert_eq!(found, [["1 early"], ["1 late"]]);
    let outside: usize = traces.iter().map(|t| spans_of(t).calls_outside).sum();
    assert_eq!(outside, 1);
}

#[test]
fn calls_beside_agents_belong_to_nobody() {
    let tool = |id, parent| call(id, parent, (id, id), &format!("t{id}"), json!({}));
    let root = span(1, 0, "task", (0, 99), json!({}));
    let turn = |id| named(id, 1, (id, id + 1), "ask");
    // The agents are failed runs, because nothing says who made these calls.
    let spans = [root, turn(2), tool(4, 1), turn(5), tool(7, 1)];
    let traces = read(&export(&spans)).unwrap();
    assert_eq!(traces.len(), 2);
    for trace in &traces {
        assert_eq!(trace.actions, Err(only_others(0, 2)));
        assert_eq!(names(trace), [("gen_ai.agent.name", "ask")]);
    }
    let problem = traces[0].actions.as_ref().unwrap_err().to_string();
    assert!(problem.contains("A run needs the span of its agent"));
    // The same if one of them called a tool.
    let more = [&spans[..], &[tool(3, 2)]].concat();
    let traces = read(&export(&more)).unwrap();
    assert_eq!(steps_of(&traces[0]), ["1 t3"]);
    assert_eq!(traces[1].actions, Err(only_others(0, 2)));
    // The first run counts them for the file, with those of all traces.
    let other = more.clone().into_iter().map(|span| in_trace(span, 2));
    let both: Vec<Value> = more.into_iter().chain(other).collect();
    let outside = read(&export(&both)).unwrap();
    let outside: Vec<usize> = outside.iter().map(|t| spans_of(t).calls_outside).collect();
    assert_eq!(outside, [4, 0, 0, 0]);
}

#[test]
fn a_run_without_the_end_of_its_agent_or_with_lost_attributes_is_refused() {
    let (top, tool) = (agent(1, 0, (0, 9)), call(2, 1, (1, 2), "a", json!({})));
    let of = |agent: Value, tool: Value| only(&export(&[agent, tool]));
    for none in [json!("0"), json!(0), json!(""), Value::Null] {
        let open = |span: &Value| with(span.clone(), "endTimeUnixNano", none.clone());
        assert!(doubt(&of(open(&top), tool.clone())).contains("or has no end"));
        assert!(doubt(&of(top.clone(), open(&tool))).contains("or has no end"));
    }
    // What is known of an agent or a call is enough, whatever else it lost.
    let lost = |span: &Value, count: Value| with(span.clone(), "droppedAttributesCount", count);
    assert!(of(lost(&top, json!(3)), lost(&tool, json!("3")))
        .actions
        .is_ok());
    // Any other span can have been a call or an agent, but not one that is known to ask a model.
    let other = |fields: Value, count: Value| {
        let other = lost(&span(3, 1, "execute_tool edit", (3, 4), fields), count);
        only(&export(&[top.clone(), tool.clone(), other]))
    };
    for count in [json!(3), json!("3")] {
        let trace = other(json!({"x": "y"}), count);
        assert!(doubt(&trace).contains("OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT"));
    }
    for count in [json!(0), json!("0")] {
        assert!(other(json!({"x": "y"}), count).actions.is_ok());
    }
    let question = json!({"gen_ai.operation.name": "chat"});
    assert!(other(question, json!(3)).actions.is_ok());
}

#[test]
fn a_call_without_a_start_spoils_only_its_own_run() {
    let spans = |start: Value| {
        let tool = with(
            call(2, 1, (1, 2), "a", json!({})),
            "startTimeUnixNano",
            start,
        );
        let other = [agent(1, 0, (0, 9)), call(2, 1, (1, 2), "a", json!({}))];
        let other = other.map(|span| in_trace(span, 2));
        read(&export(
            &[&[agent(1, 0, (0, 9)), tool], &other[..]].concat(),
        ))
        .unwrap()
    };
    for start in [
        json!("0"),
        json!(1.5e18),
        json!("soon"),
        json!("-1"),
        Value::Null,
    ] {
        let mut traces = spans(start.clone());
        traces.sort_by_key(|trace| trace.actions.is_err());
        assert_eq!(steps_of(&traces[0]), ["1 a"], "{start}");
        let problem = traces[1].actions.as_ref().unwrap_err().to_string();
        assert!(
            problem.ends_with("the span of a tool call has no usable start time"),
            "{problem}"
        );
    }
}

#[test]
fn a_number_that_is_too_large_is_neither_a_time_nor_zero() {
    let with_large = |name: &str| {
        let arguments =
            json!({"gen_ai.tool.call.arguments": {"command": "pytest", "limit": "BIG"}});
        let tool = with(call(2, 1, (1, 2), "shell", arguments), name, "BIG");
        only(&export(&[agent(1, 0, (0, 9)), tool]).replace("\"BIG\"", "1e999"))
    };
    let problem = with_large("startTimeUnixNano").actions.unwrap_err();
    assert!(problem.to_string().ends_with("no usable start time"));
    assert!(doubt(&with_large("endTimeUnixNano")).contains("or has no end"));
    let lost = with(
        span(3, 1, "x", (3, 4), json!({"x": "y"})),
        "droppedAttributesCount",
        "BIG",
    );
    let lost = export(&[agent(1, 0, (0, 9)), lost]).replace("\"BIG\"", "1e999");
    assert!(doubt(&only(&lost)).contains("lost attributes"));
}

/// What a run says whose agent ended with this error, status and names of exceptions: why it does
/// not count, or whether it would say so.
fn ended(error: Option<&str>, status: Value, exceptions: &[&str]) -> Result<bool, String> {
    let mut fields = json!({"gen_ai.operation.name": "invoke_agent"});
    if let Some(error) = error {
        fields["error.type"] = error.into();
    }
    let top = with(span(1, 0, "invoke_agent", (0, 9), fields), "status", status);
    let event = |name: &str, error: &str| {
        let error = json!({"key": "exception.type", "value": {"stringValue": error}});
        json!({"name": name, "attributes": [error]})
    };
    let exceptions = exceptions.iter().map(|name| event("exception", name));
    // What the program tried again did not end the run.
    let events: Vec<Value> = exceptions.chain([event("retry", "TimeoutError")]).collect();
    let trace = only(&export(&[
        with(top, "events", events),
        call(2, 1, (1, 2), "a", json!({})),
    ]));
    let says_end = trace.origin.says_end;
    trace
        .actions
        .map(|_| says_end)
        .map_err(|problem| problem.to_string())
}

#[test]
fn an_error_of_the_model_service_means_that_the_run_did_not_end_by_itself() {
    let refused = |reason: &str| Err(format!("the run did not end by itself: {reason}"));
    let failed = || json!({"code": 2, "message": "status_code: 429"});
    let limit = "openai.RateLimitError";
    assert_eq!(ended(None, json!({}), &[]), Ok(true));
    assert_eq!(ended(None, json!({"code": 1}), &[]), Ok(true));
    assert_eq!(ended(Some(limit), json!({}), &[]), refused(limit));
    assert_eq!(ended(None, failed(), &[limit]), refused(limit));
    // The last exception ended it. Without an error, the agent went on after all of them.
    assert_eq!(
        ended(None, failed(), &["ValueError", limit]),
        refused(limit)
    );
    assert_eq!(ended(None, failed(), &[limit, "ValueError"]), Ok(false));
    assert_eq!(ended(None, json!({}), &[limit]), Ok(true));
    // The span itself counts before its events.
    assert_eq!(ended(Some("ValueError"), failed(), &[limit]), Ok(false));
    // Nobody knows whose doing these errors were.
    assert_eq!(ended(None, failed(), &[]), Ok(false));
    for unknown in [
        "MaxTurnsExceeded",
        "timeout",
        "rate_limit_exceeded",
        "400",
        "404",
        "429x",
    ] {
        assert_eq!(ended(Some(unknown), json!({}), &[]), Ok(false), "{unknown}");
    }
    for code in [
        "401", "402", "403", "408", "429", "500", "503", "529", "599",
    ] {
        let reason = format!("HTTP {code}");
        assert_eq!(ended(Some(code), json!({}), &[]), refused(&reason));
    }
    assert_eq!(ended(Some("499"), json!({}), &[]), Ok(false));
    assert_eq!(ended(Some("600"), json!({}), &[]), Ok(false));
}

#[test]
fn the_last_agents_of_a_run_say_how_it_ended() {
    let of = |id, parent, operation: &str, times, error: &str| {
        let fields = json!({"gen_ai.operation.name": operation, "error.type": error});
        span(id, parent, operation, times, fields)
    };
    let tool = |id, parent, second| call(id, parent, (second, second), "a", json!({}));
    let ended = |spans: &[Value]| {
        let trace = only(&export(spans));
        let says_end = trace.origin.says_end;
        let actions = trace.actions.map_err(|problem| problem.to_string());
        actions.map(|actions| (actions.tools.len(), says_end))
    };
    let refused = |reason: &str| Err(format!("the run did not end by itself: {reason}"));
    let limit = "openai.RateLimitError";
    // A workflow, or the agent once more, around the agent that met the error.
    for runner in ["invoke_workflow", "invoke_agent"] {
        let around = |of_runner: &str, error: &str| {
            ended(&[
                of(1, 0, runner, (0, 9), of_runner),
                of(2, 1, "invoke_agent", (1, 8), error),
                tool(3, 2, 2),
            ])
        };
        assert_eq!(around("", ""), Ok((1, true)));
        assert_eq!(around("", limit), refused(limit));
        assert_eq!(around("", "429"), refused("HTTP 429"));
        assert_eq!(around("", "_OTHER"), Ok((1, false)));
        assert_eq!(around("_OTHER", limit), refused(limit));
        assert_eq!(around("_OTHER", ""), Ok((1, false)));
        assert_eq!(around(limit, ""), refused(limit));
    }
    // The first of these agents ends when the second one starts, or some time later.
    let two = |first_end, first: &str, second: &str| {
        ended(&[
            of(1, 0, "invoke_workflow", (0, 9), ""),
            of(2, 1, "invoke_workflow", (0, first_end), ""),
            of(3, 2, "invoke_agent", (0, first_end), first),
            tool(4, 3, 1),
            of(5, 1, "invoke_agent", (4, 8), second),
            tool(6, 5, 5),
        ])
    };
    for end in [3, 4, 5] {
        // The run went on after what happened to the first one.
        assert_eq!(two(end, limit, ""), Ok((2, true)));
        assert_eq!(two(end, "_OTHER", ""), Ok((2, true)));
        assert_eq!(two(end, "", limit), refused(limit));
        assert_eq!(two(end, "", "_OTHER"), Ok((2, false)));
    }
    // A subagent does not end the run.
    let helped = [
        agent(1, 0, (0, 9)),
        tool(2, 1, 1),
        of(3, 2, "invoke_agent", (1, 9), limit),
        tool(4, 3, 2),
    ];
    assert_eq!(ended(&helped), Ok((1, true)));
    // Nothing says what else an agent without an end did.
    let without_end = of(2, 1, "invoke_agent", (0, 1), "_OTHER");
    let open = [
        of(1, 0, "invoke_workflow", (0, 9), ""),
        with(without_end, "endTimeUnixNano", "0"),
        tool(3, 2, 1),
        agent(4, 1, (4, 8)),
    ];
    assert!(doubt(&only(&export(&open))).contains("or has no end"));
}

#[test]
fn spans_without_a_known_call_are_described() {
    let step = |id, name: &str, fields: Value| span(id, 0, name, (1, 2), fields);
    let spans = [
        step(1, "chat model-a", json!({"gen_ai.operation.name": "chat"})),
        step(2, "GET", json!({"openinference.span.kind": "LLM"})),
        step(3, "GET", json!({"gen_ai.operation.name": "use_tool"})),
        step(
            4,
            "asked for: my secret!",
            json!({"gen_ai.operation.name": "my secret!"}),
        ),
        step(5, "x", json!({"gen_ai.operation.name": "use_tool"})),
        step(
            6,
            "Fix the login bug of Ada Lovelace",
            json!({"traceloop.span.kind": "Ada Love"}),
        ),
    ];
    let problem = read(&export(&spans)).unwrap_err().to_string();
    let seen = "It has the operations use_tool, chat and the kinds LLM and the names GET, Fix, \
                asked, chat, x. The calls of these programs are known: AI SDK 7.1.23, Claude Code \
                2.1.349, Codex 0.180.0, ";
    assert!(problem.contains(seen), "{problem}");
    assert!(
        !problem.contains("secret") && !problem.contains("Ada"),
        "{problem}"
    );
    for kind in [
        "openinference.span.kind",
        "traceloop.span.kind",
        "lmnr.span.type",
        "langsmith.span.kind",
    ] {
        let of_kind = step(1, "x", json!({kind: "some_kind"}));
        let problem = read(&export(&[of_kind])).unwrap_err().to_string();
        let seen = "It has the kinds some_kind and the names x. ";
        assert!(problem.contains(seen), "{kind}: {problem}");
    }
    // One run of a file can be such a run, too.
    let mixed = [agent(1, 0, (0, 9)), call(2, 1, (1, 2), "a", json!({}))].map(|s| in_trace(s, 2));
    let idle = [agent(1, 0, (0, 1)), span(2, 1, "chat", (0, 1), json!({}))];
    let traces = read(&export(&[&idle[..], &mixed[..]].concat())).unwrap();
    let problem = traces[0].actions.as_ref().unwrap_err().to_string();
    assert!(
        problem.contains("the names chat, invoke_agent."),
        "{problem}"
    );
    assert_eq!(steps_of(&traces[1]), ["1 a"]);
}

#[test]
fn unknown_operations_are_named_wherever_they_stand_in_a_file() {
    let odd = |id, parent, name: &str| {
        let fields = json!({"gen_ai.operation.name": name});
        span(id, parent, "x", (1, 2), fields)
    };
    let two_agents = [
        agent(1, 0, (0, 1)),
        agent(2, 0, (2, 9)),
        call(3, 2, (3, 4), "a", json!({})),
        odd(4, 0, "beside"),
        call(5, 2, (5, 9), "b", json!({})),
        agent(6, 5, (6, 9)),
        odd(7, 6, "in_helper"),
    ];
    let another = [in_trace(odd(1, 0, "alone"), 2)];
    let traces = read(&export(&[&two_agents[..], &another].concat())).unwrap();
    let mut unknown = traces.iter().map(|t| &spans_of(t).unknown_operations);
    let expected = ["alone", "beside", "in_helper"].map(str::to_owned);
    assert_eq!(unknown.next(), Some(&BTreeSet::from(expected)));
    assert!(unknown.all(BTreeSet::is_empty));
}

#[test]
fn operations_that_nobody_knows_are_named_once() {
    let of = |id, name: &str| span(id, 1, "x", (3, 4), json!({"gen_ai.operation.name": name}));
    let mut spans = vec![agent(1, 0, (0, 9)), call(2, 1, (1, 2), "a", json!({}))];
    let names = [
        "use_tool",
        "use_tool",
        "a secret text",
        // All of these are known.
        "search_memory",
        "chat",
        "generate_content",
        "text_completion",
        "create_agent",
        "plan",
        "embeddings",
        "retrieval",
        "fetch_response",
        "realtime_inference",
        "user_speech",
        "llm_call",
        "system_prompt",
        "schedule_tool_calls",
        "agent_step",
        "rerank",
        "decide",
        "extract",
        "execute_event_loop_cycle",
        "execute_task",
        "execute_method",
        "execute_hook",
        "chain",
        "parser",
        "compact_events",
    ];
    spans.extend(names.iter().zip(3..).map(|(name, id)| of(id, name)));
    let trace = only(&export(&spans));
    // What a program wrote as a whole text is not shown.
    let expected = ["one that is no plain name", "use_tool"].map(str::to_owned);
    assert_eq!(
        spans_of(&trace).unknown_operations,
        BTreeSet::from(expected)
    );
}

#[test]
fn names_of_libraries_are_kept_in_short() {
    let of = |library: &str| {
        let own = [agent(1, 0, (0, 9)), call(2, 1, (1, 2), "a", json!({}))];
        let trace = only(&written_by(library, &own));
        spans_of(&trace).written_by.clone()
    };
    let shortened = format!("@some/{}...", "x".repeat(54));
    let long = format!("@some/{}", "x".repeat(1000));
    assert_eq!(of(&long), Some(shortened));
    assert_eq!(of("a.library").as_deref(), Some("a.library"));
    assert_eq!(of(""), None);
}

#[test]
fn every_program_has_its_own_names_for_what_can_name_a_run() {
    let of_agent = |fields: &Value| {
        let mut top = json!({"gen_ai.operation.name": "invoke_agent"});
        let fields = fields.as_object().unwrap().clone();
        top.as_object_mut().unwrap().extend(fields);
        let top = span(1, 0, "x", (0, 9), top);
        only(&export(&[top, call(2, 1, (1, 2), "a", json!({}))]))
    };
    for name in [
        "gen_ai.agent.name",
        "gen_ai.workflow.name",
        "agent.name",
        "graph.node.id",
        "traceloop.entity.name",
        "gen_ai.conversation.id",
        "session.id",
        "conversation.id",
        "gcp.vertex.agent.session_id",
    ] {
        let trace = of_agent(&json!({name: "n"}));
        assert_eq!(names(&trace), [(name, "n")]);
        let conversation = spans_of(&trace).conversation.as_deref();
        let is_conversation = name.contains("conversation") || name.contains("session");
        assert_eq!(conversation, is_conversation.then_some("n"));
    }
    // What a call says about itself is no name of an agent.
    let fields = json!({"gen_ai.operation.name": "invoke_agent"});
    let of_call = json!({"traceloop.entity.name": "n", "graph.node.id": "n"});
    let spans = [
        span(1, 0, "x", (0, 9), fields),
        call(2, 1, (1, 2), "a", of_call),
    ];
    assert_eq!(names(&only(&export(&spans))), []);
    for name in [
        "gen_ai.response.model",
        "gen_ai.request.model",
        "model",
        "llm.model_name",
        "ai.response.model",
        "ai.model.id",
    ] {
        let trace = of_agent(&json!({name: "m"}));
        assert_eq!(trace.origin.model.as_deref(), Some("m"), "{name}");
    }
}

#[test]
fn other_forms_of_spans_are_refused_with_what_to_do() {
    let python = json!({
        "name": "execute_tool shell",
        "context": {"trace_id": "0x5b8e", "span_id": "0xaa", "trace_state": "[]"},
        "start_time": "2026-12-30T10:00:02.000000Z",
        "attributes": {},
    });
    let pretty = serde_json::to_string_pretty(&python).unwrap();
    let copilot = json!({"traceId": "5b8e", "spanId": "aa", "startTime": [1, 0], "attributes": {}});
    let gemini = json!({"instrumentationScope": {"name": "gemini-cli"}, "_hrTime": [1, 0]});
    let gemini = serde_json::to_string_pretty(&gemini).unwrap();
    let javascript = "{\n  resource: { attributes: {} },\n  traceId: '5b8e',\n  id: 'aa'\n}\n";
    let what_to_do = "cannot be read. Export the spans of OpenTelemetry as OTLP JSON, for example \
                      with the file exporter of the collector";
    for text in [
        &pretty,
        &format!("{pretty}\n{pretty}\n"),
        &format!("{python}\n{python}\n"),
        &format!("[{python}]"),
        &format!("{{\"log\": 1}}\n{copilot}\n"),
        &format!("{gemini}\n{gemini}"),
        javascript,
    ] {
        let problem = read(text).unwrap_err().to_string();
        assert!(problem.ends_with(what_to_do), "{text}\n{problem}");
    }
    for text in [
        "{\"resourceLogs\": []}\n{\"resourceMetrics\": []}",
        "{\"resourceMetrics\": [{\"resource\": {}}]}",
        "{\"resourceSpans\": []}",
        "{\"resourceSpans\": [{\"scopeSpans\": [{}]}]}",
    ] {
        let problem = read(text).unwrap_err().to_string();
        assert!(
            problem.contains("without spans cannot be read. Export"),
            "{problem}"
        );
    }
}

#[test]
fn damaged_exports_are_refused_with_what_is_wrong() {
    let good = call(2, 1, (1, 2), "a", json!({}));
    for (text, expected) in [
        (
            "{\"resourceSpans\": 5}".to_owned(),
            "'resourceSpans' is not a list",
        ),
        (export(&[json!(5)]), "'traceId' is missing"),
        (
            export(&[with(good.clone(), "spanId", "zz")]),
            "a 'spanId' does not have 16 hex",
        ),
        (
            export(&[with(good.clone(), "spanId", "+000000000000002")]),
            "a 'spanId' does not",
        ),
        (
            export(&[with(good.clone(), "spanId", "0".repeat(16))]),
            "a 'spanId' does not",
        ),
        // These are the same bytes in base64, as some programs write them.
        (
            export(&[with(good.clone(), "traceId", "W47/95gDgQPSabYzgT/GDA==")]),
            "a 'traceId' does",
        ),
        (
            export(&[with(good.clone(), "parentSpanId", 1)]),
            "'parentSpanId' is not text",
        ),
        (
            export(&[with(good.clone(), "attributes", 5)]),
            "'attributes' is not a list",
        ),
    ] {
        let problem = read(&text).unwrap_err().to_string();
        assert!(problem.contains(expected), "{problem}");
    }
    let cut = format!("{}\n{}", export(&[good]), "{\"resourceSpans\": [{\"scope");
    assert_eq!(read(&cut).unwrap_err(), TraceError::LineNotJson { line: 2 });
}

#[test]
fn large_exports_are_read_quickly() {
    const MANY: u64 = 20_000;
    let one_by_one = |spans: Vec<Value>| {
        let mut text = String::new();
        for span in spans {
            writeln!(text, "{}", export(&[span])).unwrap();
        }
        text
    };
    // Each call stands below the one before it, and the last one comes first.
    let deep = (2..MANY).rev();
    let deep = deep.map(|id| call(id, id - 1, (id, id), "read_file", json!({})));
    let wide = (2..MANY).map(|id| call(id, 1, (id, MANY), "read_file", json!({})));
    let agents = (2..MANY).map(|id| agent(id, 0, (id, id)));
    let circle = (0..MANY).map(|id| {
        let parent = (id + 1) % MANY;
        call(id + 1, parent + 1, (id, id), "read_file", json!({}))
    });
    // Each chain stands below the one before it, and around an agent and a question to a model.
    let chains = (1..MANY).step_by(3).flat_map(|id| {
        let of_kind = |id, parent, kind| {
            let fields = json!({"openinference.span.kind": kind});
            span(id, parent, "x", (id, MANY), fields)
        };
        let top = of_kind(id, id.saturating_sub(3), "CHAIN");
        [
            top,
            of_kind(id + 1, id, "AGENT"),
            of_kind(id + 2, id, "LLM"),
        ]
    });
    let last = call(MANY + 9, 1, (1, 2), "read_file", json!({}));
    let chains: Vec<Value> = chains.chain([last]).collect();
    // Each of these calls stands in a conversation of its own, far below the span that names it.
    let conversations = (2..MANY).map(|id| match id % 100 {
        2 => {
            let fields = json!({"openinference.span.kind": "CHAIN"});
            let step = span(id, 1, "x", (id, id + 99), fields);
            and(step, "session.id", &id.to_string())
        }
        3 => {
            let fields = json!({"openinference.span.kind": "LLM"});
            span(id, id - 1, "x", (id, id), fields)
        }
        _ => call(id, id - 1, (id, id), "read_file", json!({})),
    });
    let job = span(1, 0, "job", (0, MANY), json!({}));
    let conversations = Vec::from_iter(conversations.rev().chain([job]));
    // Each of these stands below a span with even more attributes, or below one that was lost.
    let many = (0..5 * MANY).map(|at| (format!("a{at}"), json!(1)));
    let many: Map<String, Value> = many.chain([("tool_name".into(), json!("Agent"))]).collect();
    let below = |parent, top: &str| {
        let calls = (3..MANY).map(move |id| call(id, parent, (id, id), "read_file", json!({})));
        let top = span(1, 0, top, (0, 1), Value::Object(many.clone()));
        calls.chain([top]).collect()
    };
    // Names that all of these are compared with. No program has such names.
    let long = 20_000_000;
    let over_mcp = json!({"mcp.method.name": "tools/call"});
    let over_mcp = (3..MANY).map(|id| call(id, 2, (id, id), "read_file", over_mcp.clone()));
    let below_long = |letter: &str| {
        let outer = call(2, 1, (1, 2), &letter.repeat(long), json!({}));
        Vec::from_iter(over_mcp.clone().chain([agent(1, 0, (0, 1)), outer]))
    };
    let same_library = (1..MANY).map(|id| call(id, id - 1, (id, id), "read_file", json!({})));
    let same_library = written_by(&"x".repeat(long), &Vec::from_iter(same_library));
    let count = |text: &str| read(text).map_or(0, |traces| traces.len());
    for (text, runs) in [
        (one_by_one(below_long("x")), 1),
        (one_by_one(below_long("_")), 1),
        (same_library, 0),
    ] {
        let start = Instant::now();
        assert_eq!(count(&text), runs);
        let took = start.elapsed();
        assert!(took < Duration::from_secs(20), "{took:?}");
    }
    for (spans, runs) in [
        (deep.chain([agent(1, 0, (0, 1))]).collect(), 1),
        (wide.chain([agent(1, 0, (0, 1))]).collect(), 1),
        (agents.collect::<Vec<_>>(), MANY as usize - 2),
        (circle.collect(), 1),
        (chains, 1),
        (conversations, MANY as usize / 100),
        (below(1, "claude_code.interaction"), 1),
        (below(1, "claude_code.tool"), 0),
        (below(2, "claude_code.interaction"), 2),
        (below(2, "claude_code.tool"), 1),
    ] {
        let text = one_by_one(spans);
        let start = Instant::now();
        assert_eq!(count(&text), runs);
        let took = start.elapsed();
        assert!(took < Duration::from_secs(20), "{took:?}");
    }
}

#[test]
fn the_docs_name_every_program_with_the_version_that_was_read() {
    let names = include_str!("../../src/formats/otel/names.rs");
    let docs = include_str!("../../../../docs/data-contract.md");
    let mut versions = Vec::new();
    for line in names.lines().filter(|line| line.starts_with("const ")) {
        if let Some((_, text)) = line.split_once(": &str = \"") {
            versions.push(text.trim_end_matches("\";"));
        }
    }
    assert_eq!(versions.len(), 16);
    for version in versions {
        assert!(docs.contains(&format!("\n| {version}")), "{version}");
    }
}
