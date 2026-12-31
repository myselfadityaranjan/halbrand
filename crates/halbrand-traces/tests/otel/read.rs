//! What the reader finds in one file. The files in `fixtures` are made up.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::slice;
use std::time::{Duration, Instant};

use halbrand_traces::{read_traces, Actions, Spans, ToolMap, Trace, TraceError};
use serde_json::{json, Map, Value};

use crate::build::{
    agent, and, call, export, in_trace, named, of_instance, span, with, written_by,
};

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

/// The id of a span as text.
fn id(number: u64) -> String {
    format!("{number:016x}")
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
        written_by: BTreeSet::from(["demo.instrumentation".into()]),
        has_agent: true,
        calls: 5,
        calls_of_subagents: 1,
        ..Spans::default()
    };
    assert_eq!(spans_of(&trace), &expected);
}

#[test]
fn arguments_as_text_and_calls_that_never_ran() {
    let trace = only(fixture!("otel_pydantic_ai.jsonl"));
    assert_eq!(
        steps_of(&trace),
        ["1 run_command read", "2 run_command test"]
    );
    // One call never ran, and one hands in the result.
    assert_eq!(trace.actions.as_ref().unwrap().requests, 4);
    let spans = spans_of(&trace);
    assert_eq!((spans.calls, spans.calls_not_run), (3, 1));
    assert_eq!(spans.calls_without_arguments, 0);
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
fn codex_has_no_arguments() {
    let trace = only(fixture!("otel_codex.jsonl"));
    assert_eq!(
        steps_of(&trace),
        [
            "1 view_image read",
            "2 apply_patch edit",
            "3 web_search_call other"
        ]
    );
    let spans = spans_of(&trace);
    assert!(spans.has_agent && !spans.lacks_spans);
    assert_eq!((spans.calls, spans.calls_without_arguments), (3, 3));
    assert_eq!(names(&trace)[1], ("conversation.id", "thread-1"));
}

#[test]
fn gemini_cli() {
    let trace = only(fixture!("otel_gemini_cli.jsonl"));
    assert_eq!(
        steps_of(&trace),
        [
            "1 run_shell_command read",
            "2 glob search",
            "3 write_file edit"
        ]
    );
    let spans = spans_of(&trace);
    // The first two ran together. The arguments of the last one were cut.
    assert_eq!(spans.overlapping_calls, 2);
    assert_eq!(spans.calls_without_arguments, 1);
    assert_eq!(spans.unknown_operations, BTreeSet::new());
    // Only the convention says that an agent names the error that ended it.
    assert!(!trace.origin.says_end);
}

#[test]
fn openhands() {
    let text = fixture!("otel_openhands.jsonl");
    let mut traces = read_traces(text, &ToolMap::default(), Some("openhands")).unwrap();
    let trace = traces.remove(0);
    assert_eq!(
        steps_of(&trace),
        [
            "1 TerminalAction test",
            "2 FileEditorAction read",
            // Every tool of an MCP server has this name, so the import asks what it does.
            "3 MCPToolAction",
            "4 ThinkAction",
            "5 TaskAction"
        ]
    );
    let spans = spans_of(&trace);
    assert_eq!((spans.calls, spans.calls_without_arguments), (6, 0));
    // The task went to a subagent, which has a trace of its own.
    assert_eq!(spans.calls_of_subagents, 2);
    assert_eq!(traces, []);
}

#[test]
fn openinference() {
    let trace = only(fixture!("otel_openinference.json"));
    // The arguments of the second call are hidden, and `tool.parameters` is not about the call.
    assert_eq!(
        steps_of(&trace),
        ["1 shell search", "2 shell other", "3 shell run"]
    );
    let spans = spans_of(&trace);
    assert_eq!((spans.calls, spans.calls_without_arguments), (3, 1));
    assert_eq!(spans.calls_of_subagents, 0);
    let expected = [
        ("agent.name", "coder"),
        ("service.name", "demo-graph"),
        ("session.id", "session-3"),
    ];
    assert_eq!(names(&trace), expected);
    assert_eq!(trace.origin.model.as_deref(), Some("demo-model"));
}

#[test]
fn openinference_for_the_openai_agents_sdk() {
    let trace = only(fixture!("otel_openai_agents.json"));
    assert_eq!(
        steps_of(&trace),
        [
            "1 shell read",
            "2 handoff other",
            "3 shell edit",
            "4 review",
            "5 shell test"
        ]
    );
    let spans = spans_of(&trace);
    assert_eq!(spans.calls_of_subagents, 1);
    assert!(spans.has_agent && !spans.lacks_spans);
    assert_eq!(names(&trace)[0], ("agent.name", "Triage"));
    // Nothing in these spans names the error that ended the run.
    assert!(!trace.origin.says_end);
}

#[test]
fn openllmetry() {
    let trace = only(fixture!("otel_openllmetry.json"));
    assert_eq!(
        steps_of(&trace),
        ["1 shell read", "2 shell run", "3 shell test"]
    );
    assert_eq!(names(&trace)[0], ("traceloop.entity.name", "job"));
    assert_eq!(spans_of(&trace).calls_without_arguments, 0);
}

#[test]
fn several_runs_of_other_programs_in_one_file() {
    let traces = read(fixture!("otel_several.jsonl")).unwrap();
    let found: Vec<Vec<String>> = traces.iter().map(steps_of).collect();
    let expected: [&[&str]; 6] = [
        &["1 shell test"],
        &["1 shell read"],
        &["1 shell edit"],
        &["1 shell read", "2 shell read"],
        &["1 shell other"],
        &["1 run_in_terminal test", "2 run_in_terminal other"],
    ];
    assert_eq!(found, expected);
    let repeats = traces.iter().map(|trace| trace.origin.repeat.as_deref());
    let expected = [None, Some("2"), Some("3"), Some("4"), Some("5"), Some("6")];
    assert!(repeats.eq(expected));
    // One of them has a command that may have been cut.
    assert!(traces.iter().all(|trace| spans_of(trace).has_agent));
    assert_eq!(names(&traces[3])[0], ("gen_ai.agent.name", "coder"));
    let cut = traces.iter().map(|t| spans_of(t).calls_without_arguments);
    assert!(cut.eq([0, 0, 0, 0, 0, 1]));
    let mut unknown = traces.iter().flat_map(|t| &spans_of(t).unknown_operations);
    assert_eq!(unknown.next(), None);
}

/// Each file has several runs, and these are the steps of each of them.
fn assert_steps(text: &str, expected: &[&[&str]]) {
    let traces = read(text).unwrap();
    let found: Vec<Vec<String>> = traces.iter().map(steps_of).collect();
    assert_eq!(found, expected);
    for spans in traces.iter().map(spans_of) {
        assert_eq!(spans.unknown_operations, BTreeSet::new());
        assert_eq!((spans.calls_of_subagents, spans.calls_outside), (0, 0));
        assert_eq!(spans.calls_without_arguments, 0);
    }
}

#[test]
fn a_call_over_mcp_counts_once_with_and_without_the_span_of_the_server() {
    let crewai: &[&str] = &["1 tracker_create_issue", "2 shell test"];
    let langgraph: &[&str] = &["1 create_issue other", "2 shell test"];
    assert_steps(
        fixture!("otel_mcp.jsonl"),
        &[crewai, crewai, langgraph, langgraph],
    );
}

#[test]
fn a_crew_and_a_pipeline_are_one_run_with_all_their_agents() {
    let text = fixture!("otel_pipelines.jsonl");
    assert_steps(
        text,
        &[
            &["1 shell read", "2 shell test"],
            &["1 shell edit", "2 shell read"],
        ],
    );
    let traces = read(text).unwrap();
    assert_eq!(names(&traces[0])[0], ("gen_ai.agent.name", "Coder"));
    assert_eq!(names(&traces[1])[0], ("gen_ai.agent.name", "pipeline"));
    // The span around the pipeline does not follow the conventions, so an error may be missing.
    assert!(traces[0].origin.says_end);
    assert!(!traces[1].origin.says_end);
}

#[test]
fn a_graph_and_a_crew_are_one_run_if_their_own_span_is_there() {
    // The first trace starts with the graph or the crew, and the second with the span of another
    // program around it, which the third has lost. The last has lost the graph or the crew.
    let found = |text: &str| {
        let mut around_lost: Value = serde_json::from_str(text.lines().nth(1).unwrap()).unwrap();
        let spans = around_lost.pointer_mut("/resourceSpans/0/scopeSpans/0/spans");
        let spans = spans.and_then(Value::as_array_mut).unwrap();
        assert_eq!(spans.pop().unwrap()["spanId"], id(99));
        for span in spans {
            span["traceId"] = "f".repeat(32).into();
        }
        let mut traces = read(&format!("{text}\n{around_lost}")).unwrap();
        // It is not known what else the lost graph or crew did.
        let lost = traces.pop().unwrap();
        assert!(doubt(&lost).starts_with("its agent can be only a part of a graph"));
        let runs = traces.iter().map(|trace| {
            let spans = spans_of(trace);
            assert_eq!(spans.calls_outside, 0);
            assert!(spans.has_agent);
            (steps_of(trace).join(", "), spans.calls_of_subagents)
        });
        let lacks = traces.iter().map(|trace| spans_of(trace).lacks_spans);
        assert_eq!(lacks.collect::<Vec<_>>(), [false, false, true]);
        runs.collect::<Vec<_>>()
    };
    // The first run also counts the calls of the helper in the trace that lost its graph.
    let graph = [4, 2, 2].map(|helped| {
        let steps = "1 shell read, 2 ask_helper other, 3 shell test";
        (steps.to_owned(), helped)
    });
    assert_eq!(found(fixture!("otel_langgraph.jsonl")), graph);
    let steps = "1 shell read, 2 shell edit, 3 shell test";
    let crew = vec![(steps.to_owned(), 0); 3];
    assert_eq!(found(fixture!("otel_crew.jsonl")), crew);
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
        ("running tool", json!({"tool_name": "h"}), "h"),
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
    // A list inside of what packs them is as deep as it gets.
    known(json!({"lmnr.span.input": {"action": {"command": ["bash", "-lc", "pytest"]}}}));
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
        "tool_arguments",
        "ai.toolCall.args",
        "input.value",
        "traceloop.entity.input",
        "lmnr.span.input",
        "gen_ai.input.messages",
        "gen_ai.prompt",
    ] {
        known(json!({name: test.to_string()}));
    }
    // Some of them pack them into another object.
    for (name, packed) in [
        (key, json!({"input_str": "x", "inputs": test})),
        (key, json!({"input_str": test.to_string(), "inputs": null})),
        (
            "traceloop.entity.input",
            json!({"input_str": "x", "inputs": test}),
        ),
        (
            "traceloop.entity.input",
            json!({"args": [], "kwargs": test}),
        ),
        ("lmnr.span.input", json!({"action": test})),
        (
            "gen_ai.input.messages",
            json!({"callId": "1", "args": test}),
        ),
        ("gen_ai.prompt", json!({"input": test.to_string()})),
        ("gen_ai.prompt", json!({"input": "x", "command": "pytest"})),
    ] {
        known(json!({name: packed.to_string()}));
    }
    // Only the first one counts, even if it says nothing.
    known(json!({key: test, "input.value": "ls"}));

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
    // The object is there, but what it packs is not.
    unknown(json!({key: {"input_str": "{'command': 'pytest'}", "kwargs": test}}));
    unknown(json!({"traceloop.entity.input": {"args": ["pytest"], "kwargs": "x"}}));
    unknown(json!({"gen_ai.prompt": {"input": "{'command': 'pytest'}"}}));
    // This says that there are no arguments.
    assert_eq!(shell(json!({key: {}})), ("other".into(), true));
}

#[test]
fn what_happens_inside_a_call_is_no_step_of_the_agent() {
    // How many calls inside the only one of the agent are other ones, and not the same once more.
    let others = |spans: &[Value]| {
        let trace = only(&export(&[&[agent(1, 0, (0, 9))], spans].concat()));
        assert_eq!(steps_of(&trace).len(), 1);
        spans_of(&trace).calls_of_subagents
    };
    let mcp = |tool: &str| json!({"mcp.method.name": "tools/call", "gen_ai.tool.name": tool});
    let pair = |outer: &str, inner: &str| {
        // Something else can stand between them.
        let between = span(3, 2, "POST", (1, 3), json!({}));
        let outer = call(2, 1, (1, 4), outer, json!({}));
        others(&[call(4, 3, (2, 3), inner, mcp(inner)), between, outer])
    };
    for name in [
        "buy",
        "mcp__shop__buy",
        "mcp_shop_buy",
        "shop.buy",
        "shop-buy",
        "shop/buy",
        // Every tool of an MCP server has this name in OpenHands.
        "MCPToolAction",
    ] {
        assert_eq!(pair(name, "buy"), 0, "{name}");
    }
    for name in ["mcp__shop__rebuy", "web3buy", "run_code", "buy_shop", "uy"] {
        assert_eq!(pair(name, "buy"), 1, "{name}");
    }
    // Programs change names that a model does not accept, or that they write in another way.
    for (name, tool) in [
        ("mcp__shop__admin_tools_list", "admin.tools.list"),
        ("mcp__shop2__buy_now_", "buy now!"),
        ("get_user", "getUser"),
        ("shop_http_get", "HTTPGet"),
        ("mcp__shop__gr__e", "größe"),
        ("mcp__shop__größe", "Größe"),
        ("mcp__shop__ÜBERSICHT", "übersicht"),
        ("mcp__shop__検索", "検索"),
    ] {
        assert_eq!(pair(name, tool), 0, "{tool}");
    }
    for (name, tool) in [
        ("get_v1", "get.v2"),
        ("mcp__shop__tools_list", "admin.tools.list"),
        ("mcp__shop__budget_user", "getUser"),
        ("実行", "検索"),
        ("web検索", "検索"),
        // Nothing is left of the name of the tool that could be compared.
        ("run_code_", "検索"),
        ("run_code_", "?"),
    ] {
        assert_eq!(pair(name, tool), 1, "{tool}");
    }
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
fn calls_that_two_libraries_recorded_side_by_side_are_not_compared() {
    let read = |libraries: [&str; 2], tools: [&str; 2], start: u64| {
        let lines = [
            export(&[agent(1, 0, (0, 9))]),
            written_by(libraries[0], &[call(2, 1, (1, 4), tools[0], json!({}))]),
            written_by(
                libraries[1],
                &[call(4, 1, (start, start + 1), tools[1], json!({}))],
            ),
        ];
        only(&lines.join("\n"))
    };
    let doubled = read(["x", "y"], ["a", "a"], 2);
    assert!(doubt(&doubled).starts_with("two calls at the same time can be one"));
    // One agent can call a tool twice at the same time, or another one, or the same one later.
    for (libraries, tools, start) in [
        (["x", "x"], ["a", "a"], 2),
        (["x", "y"], ["a", "b"], 2),
        (["x", "y"], ["a", "a"], 4),
        // Nothing says that these are two libraries.
        (["x", ""], ["a", "a"], 2),
        (["", "x"], ["a", "a"], 2),
    ] {
        let steps = steps_of(&read(libraries, tools, start));
        assert_eq!(steps.len(), 2, "{libraries:?} {tools:?} {start}");
    }
    let of = |library, id, times| written_by(library, &[call(id, 1, times, "a", json!({}))]);
    for calls in [
        // A shorter call in between does not hide the one that went on for the longest time.
        vec![of("x", 2, (1, 8)), of("x", 3, (2, 3)), of("y", 4, (5, 6))],
        // These ended in the moment in which they began.
        vec![of("x", 2, (2, 2)), of("y", 4, (2, 2))],
    ] {
        let text = [export(&[agent(1, 0, (0, 9))]), calls.join("\n")].join("\n");
        assert!(doubt(&only(&text)).starts_with("two calls at the same time can be one"));
    }
}

#[test]
fn a_call_that_a_server_recorded_without_a_link_can_be_of_each_run() {
    let on_server = |id: u64, method: &str| {
        let method = json!({"mcp.method.name": method});
        let call = call(id, 0, (2, 2), "buy", method);
        in_trace(with(call, "kind", 2), 2)
    };
    let own = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 3), "shop_buy", json!({})),
    ];
    let served = on_server(9, "tools/call");
    let lacks = |spans: &[Value]| {
        let trace = only(&export(spans));
        let reason = "a call of 'buy' was recorded that can be one of its own";
        assert!(doubt(&trace).starts_with(reason));
    };
    lacks(&[&own[..], slice::from_ref(&served)].concat());
    // After the end of the run, somebody else can have asked for it.
    let mut later = served.clone();
    for (name, time) in [("startTimeUnixNano", 20), ("endTimeUnixNano", 21)] {
        later[name] = span(9, 0, "x", (time, time), json!({}))["startTimeUnixNano"].clone();
    }
    // The server can call other tools for this, and start an agent.
    let of_tool = [
        call(2, 9, (20, 21), "search", json!({})),
        agent(3, 9, (20, 21)),
        call(4, 3, (20, 21), "search", json!({})),
    ];
    let of_tool = of_tool.map(|span| in_trace(span, 2));
    let trace = only(&of_instance("x", &[&[later][..], &of_tool, &own].concat()));
    assert_eq!(steps_of(&trace), ["1 shop_buy"]);
    let spans = spans_of(&trace);
    assert_eq!((spans.calls_outside, spans.calls_of_subagents), (1, 2));
    // An agent without a call of its own did not record it, whatever its trace is.
    let idle = in_trace(agent(1, 0, (0, 9)), 2);
    lacks(&[idle.clone(), served.clone()]);
    lacks(&[idle.clone(), in_trace(served.clone(), 3)]);
    lacks(&[idle, with(served.clone(), "parentSpanId", id(1))]);
    // A client, or a server of something else, can be a gateway if nothing says that an agent
    // stands behind it.
    let of_client = with(on_server(8, "tools/call"), "kind", 3);
    for other in [of_client, on_server(8, "x")] {
        let problem = read(&export(&[other, served.clone()])).unwrap_err();
        assert_eq!(problem, only_others(0, 2));
    }
}

#[test]
fn a_call_that_a_gateway_passed_on_is_no_run() {
    let mcp = |id, parent, kind: u64| {
        let method = json!({"mcp.method.name": "tools/call"});
        with(call(id, parent, (id, id), "buy", method), "kind", kind)
    };
    let request = |name: &str| with(span(1, 0, name, (0, 9), json!({})), "kind", 2);
    // The run of an agent is over before.
    let own = [
        agent(1, 0, (0, 0)),
        call(2, 1, (0, 0), "shop_buy", json!({})),
    ];
    let own = own.map(|span| in_trace(span, 2));
    let steps = |passed_on: &[Value]| {
        let traces = read(&of_instance("x", &[passed_on, &own].concat())).unwrap();
        let outside = spans_of(&traces[0]).calls_outside;
        (traces.iter().map(steps_of).collect::<Vec<_>>(), outside)
    };
    let own_steps = || vec!["1 shop_buy".to_owned()];
    // The gateway is a client of the server, which can have written the call once more.
    let gateway = [request("POST /mcp"), mcp(2, 1, 3), mcp(3, 2, 2)];
    assert_eq!(steps(&gateway[..2]), (vec![own_steps()], 1));
    assert_eq!(steps(&gateway), (vec![own_steps()], 1));
    // A program that asks a model there does the work of an agent.
    let question = span(
        4,
        1,
        "chat",
        (1, 1),
        json!({"gen_ai.operation.name": "chat"}),
    );
    let program = [&gateway[..2], std::slice::from_ref(&question)].concat();
    let run = vec!["1 buy".to_owned()];
    assert_eq!(steps(&program), (vec![run, own_steps()], 0));
    // One that has no spans for its calls can have made more than those that the server recorded.
    let program = [request("POST /chat"), question.clone(), mcp(2, 1, 2)];
    assert_eq!(steps(&program), (vec![own_steps()], 1));
    // A question inside a call is one of the tool.
    let inside = with(question, "parentSpanId", id(2));
    let tool = [request("POST /mcp"), mcp(2, 1, 2), inside];
    assert_eq!(steps(&tool), (vec![own_steps()], 1));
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
        (2, 0)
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
fn a_call_of_a_server_below_a_lost_span_is_no_step() {
    let of_server = |id, parent, at| {
        let method = json!({"mcp.method.name": "tools/call"});
        let call = call(id, parent, (at, at), "buy", method);
        with(call, "kind", 2)
    };
    // Another program than that of the agent wrote these spans.
    let found = |own: &[Value], of_server: &[Value]| {
        let text = [written_by("agent", own), export(of_server)];
        only(&text.join("\n"))
    };
    let own = |id| call(id, 1, (id, id + 1), "shop_buy", json!({}));
    let top = agent(1, 0, (0, 9));
    // The span of the request between the two was left out of the file. Nothing says that it was
    // no other call.
    let trace = found(&[top.clone(), own(2)], &[of_server(13, 70, 2)]);
    assert!(doubt(&trace).starts_with("spans are missing"));
    // It says nothing new if it is linked to the call, also if the span above the agent was lost.
    let linked = [of_server(3, 2, 2)];
    let below = with(top.clone(), "parentSpanId", id(70));
    for top in [top.clone(), below] {
        let trace = found(&[top, own(2)], &linked);
        assert_eq!(steps_of(&trace), ["1 shop_buy"]);
        assert_eq!(spans_of(&trace).calls_outside, 0);
    }
    // The call of the agent itself can be what is lost.
    for lost in [&[top.clone()][..], &[top.clone(), own(2)]] {
        let trace = found(lost, &[of_server(3, 70, 6)]);
        assert!(doubt(&trace).starts_with("spans are missing"));
    }
    // So can what stood around a call that the program of the agent wrote, or around its helper.
    let below_lost = |span: Value| with(span, "parentSpanId", id(70));
    for lost in [below_lost(own(2)), below_lost(agent(2, 1, (2, 3)))] {
        let spans = [top.clone(), own(3), lost];
        let mut traces = read(&written_by("agent", &spans)).unwrap();
        assert!(doubt(&traces.remove(0)).starts_with("spans are missing"));
        assert!(traces.iter().all(|trace| trace.actions.is_err()));
    }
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
        let spans = spans_of(&trace);
        assert!(!spans.lacks_ends && spans.calls_without_arguments == 0);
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
    // If one of them was over at once, the other one can have come after it.
    let short = |tool| export(&[with(of(6, tool, same), "endTimeUnixNano", same)]);
    let trace = only(&[&*text[0], &short("t1"), &text[1]].join("\n"));
    let reason = "two calls began in the same moment and one ended in it";
    assert!(doubt(&trace).starts_with(reason));
    let trace = only(&[&*text[0], &short("t3"), &text[1]].join("\n"));
    assert_eq!(steps_of(&trace), ["1 t3", "2 t3", "3 t3", "4 t4", "5 t2"]);
}

#[test]
fn a_clock_that_counts_milliseconds_can_give_two_calls_the_same_start() {
    // What the SDK for JavaScript writes. The two calls stand in one answer of the model.
    let shell = |id, command: &str| {
        let arguments = json!({"command": command}).to_string();
        call(
            id,
            1,
            (1, 2),
            "shell",
            json!({"gen_ai.tool.call.arguments": arguments}),
        )
    };
    let (test, search) = (shell(2, "pytest"), shell(3, "grep -r x ."));
    let read_file = call(4, 1, (1, 3), "read_file", json!({}));
    let own = [test, read_file, search];
    let steps = ["1 read_file read", "2 shell search", "3 shell test"];
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let calls = order.map(|at| own[at].clone());
        let trace = only(&export(&[&[agent(1, 0, (0, 9))][..], &calls].concat()));
        assert_eq!(steps_of(&trace), steps);
        assert_eq!(spans_of(&trace).overlapping_calls, 3);
    }
    // If one was over at once, the other can have come after it. The same tool can do two things.
    let over = with(
        own[0].clone(),
        "endTimeUnixNano",
        own[0]["startTimeUnixNano"].clone(),
    );
    let calls = [agent(1, 0, (0, 9)), over, own[2].clone()];
    let refused = only(&export(&calls)).actions.unwrap_err();
    assert!(refused.to_string().contains("began in the same moment"));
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
    // Without a call that started it, the agent can have handed the work over.
    let below = [
        agent(1, 0, (0, 9)),
        tool(2, 1),
        named(3, 1, (0, 9), "helper"),
        tool(4, 3),
    ];
    assert_eq!(calls(&below), (0, 1));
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
    // The same below a call whose agent has no span, if something else shows that it was one.
    let of_nobody = [tool(1, 0), agent(2, 1, (0, 9)), tool(3, 2), tool(4, 0)];
    let question = operation(9, 0, "chat");
    assert_eq!(
        calls(&[&of_nobody[..], slice::from_ref(&question)].concat()),
        (2, 1)
    );
    let problem = read(&export(&of_nobody)).unwrap_err();
    assert_eq!(problem, only_others(1, 2));
    let deeper = [
        tool(1, 0),
        operation(2, 1, "invoke_workflow"),
        agent(3, 2, (0, 9)),
        tool(4, 3),
        question,
    ];
    assert_eq!(calls(&deeper), (1, 1));
    // Beside an agent, such a call belongs to nobody. The agent can have made it.
    let beside = |second| {
        let spans = [&of_nobody[..], &[agent(5, 0, (5, 9)), tool(second, 5)]].concat();
        only(&export(&spans))
    };
    let trace = beside(6);
    assert_eq!(steps_of(&trace), ["1 read_file read"]);
    let spans = spans_of(&trace);
    assert_eq!((spans.calls_outside, spans.calls_of_subagents), (2, 1));
    let late = [agent(5, 0, (0, 9)), tool(6, 5)];
    let trace = only(&export(&[&of_nobody[..], &late].concat()));
    assert!(doubt(&trace).starts_with("a call of 'read_file' was recorded"));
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
    // The span that another library wrote around it is the same call.
    let inside = call(4, 3, (3, 3), "a", invalid.clone());
    assert_eq!(found(&[top.clone(), valid(2), valid(3), inside]), (1, 1, 0));
    // Around the call of another tool, it is not.
    let inside = call(4, 3, (3, 3), "b", invalid);
    assert_eq!(found(&[top, valid(2), valid(3), inside]), (2, 0, 1));
}

#[test]
fn every_program_marks_its_agents_in_its_own_way() {
    let operation = "gen_ai.operation.name";
    let kind = "openinference.span.kind";
    let of = "traceloop.span.kind";
    // The run, if an agent called `a` and another one right inside it called `b`.
    let run = |name: &str, fields: &Value| {
        let spans = [
            span(1, 0, name, (0, 9), fields.clone()),
            call(2, 1, (1, 2), "a", json!({})),
            named(3, 1, (3, 9), "helper"),
            call(4, 3, (4, 5), "b", json!({})),
        ];
        let trace = only(&export(&spans));
        assert!(spans_of(&trace).has_agent, "{name} {fields}");
        trace
    };
    for (name, fields) in [
        ("x", json!({operation: "invoke_agent"})),
        ("x", json!({operation: "agent_call"})),
        ("x", json!({operation: "user_prompt"})),
        ("claude_code.interaction", json!({})),
        ("agent run", json!({})),
        ("conversation.run", json!({})),
        ("conversation.arun", json!({})),
        ("ai.generateText", json!({})),
        ("ai.streamText", json!({})),
        ("x", json!({kind: "AGENT"})),
        ("x", json!({of: "agent"})),
    ] {
        let trace = run(name, &fields);
        let is_refused = doubt(&trace).starts_with("an agent or a graph in another agent made");
        assert!(is_refused, "{name} {fields}");
    }
    // These only start agents, so all that these do is one run.
    for (name, fields) in [
        ("x", json!({operation: "invoke_workflow"})),
        ("invocation", json!({})),
        ("conversation", json!({})),
        ("x", json!({kind: "CHAIN"})),
        ("x", json!({of: "workflow"})),
    ] {
        let trace = run(name, &fields);
        assert_eq!(steps_of(&trace), ["1 a", "2 b"], "{name} {fields}");
    }
}

#[test]
fn an_agent_that_only_stands_around_others_makes_one_run_with_them() {
    let tool = |id, parent| call(id, parent, (id, id), "a", json!({}));
    let counted = |spans: &[Value]| {
        let trace = only(&export(spans));
        let calls = trace.actions.map_or(0, |actions| actions.tools.len());
        (calls, trace.origin.spans.unwrap().calls_of_subagents)
    };
    let step = |id, parent| span(id, parent, "step", (0, 9), json!({}));
    let top = agent(1, 0, (0, 9));
    // One program asked for the agent, and another one ran it. Other spans change nothing.
    let same = [
        top.clone(),
        step(2, 1),
        agent(3, 2, (0, 9)),
        step(4, 3),
        tool(5, 4),
        tool(6, 4),
    ];
    assert_eq!(counted(&same), (2, 0));
    // The names do not matter, nor how many agents there are and how deep they stand.
    let crew = [
        top.clone(),
        named(2, 1, (0, 4), "task"),
        named(3, 2, (0, 4), "writer"),
        tool(4, 3),
        named(5, 1, (5, 9), "reviewer"),
        tool(6, 5),
    ];
    assert_eq!(counted(&crew), (2, 0));
    // If one called a tool itself, nothing says what those inside it are.
    let worked = [&crew[..], &[tool(7, 1)]].concat();
    assert_eq!(counted(&worked), (0, 2));
    let deeper = [&crew[..], &[tool(7, 2)]].concat();
    assert_eq!(counted(&deeper), (0, 1));

    // OpenInference puts such a span around a whole trace, which it leaves without a name.
    let around = span(
        1,
        0,
        "x",
        (0, 9),
        json!({"openinference.span.kind": "AGENT"}),
    );
    assert_eq!(counted(&[&[around], &crew[1..]].concat()), (2, 0));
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
        for name in [
            "claude_code.tool.execution",
            "claude_code.tool.blocked_on_user",
            "schedule_tool_calls",
            "tool failure",
        ] {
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
        span(2, 1, "chat", (7, 8), chat),
        call(3, 1, (30, 30), "third", json!({})),
        span(1, 0, "x", (3, 40), json!({})),
    ];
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
    assert!(traces.iter().all(|trace| !spans_of(trace).lacks_spans));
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
fn a_chain_of_openinference_is_a_run_at_the_top_or_around_agents() {
    let chain = |id, parent| {
        let fields = json!({"openinference.span.kind": "CHAIN"});
        span(id, parent, "step", (id, 50), fields)
    };
    let tool = |id, parent, name| call(id, parent, (id, id), name, json!({}));
    let node = |id, parent| named(id, parent, (id, 50), "node");
    let found = |spans: &[Value]| {
        let traces = read(&export(spans)).unwrap();
        let runs = traces.iter().map(|trace| {
            assert!(spans_of(trace).has_agent);
            assert_eq!(spans_of(trace).calls_outside, 0);
            (
                steps_of(trace).join(" "),
                spans_of(trace).calls_of_subagents,
            )
        });
        runs.collect::<Vec<_>>()
    };
    let run = |steps: &str, helped| (steps.to_owned(), helped);
    // Its parent can be another program, which is there or not.
    let graph = [
        chain(2, 1),
        chain(3, 2),
        node(4, 3),
        tool(5, 3, "a"),
        tool(6, 2, "b"),
    ];
    let program = span(1, 0, "GET", (0, 50), json!({}));
    assert_eq!(found(&graph), [run("1 a 2 b", 0)]);
    assert_eq!(
        found(&[&graph[..], std::slice::from_ref(&program)].concat()),
        [run("1 a 2 b", 0)]
    );
    // Two of them are two runs.
    let second = [chain(12, 1), node(14, 12), tool(15, 14, "c")];
    assert_eq!(
        found(&[&graph[..], &second, &[program]].concat()),
        [run("1 a 2 b", 0), run("1 c", 0)]
    );
    // Inside an agent, it is a step of that one.
    let inside = [
        agent(1, 0, (0, 50)),
        tool(9, 1, "d"),
        chain(2, 1),
        node(4, 2),
        tool(6, 2, "b"),
    ];
    assert_eq!(found(&inside), [run("1 b 2 d", 0)]);

    // Around questions and calls alone, it can be any step.
    let question = span(6, 2, "x", (3, 3), json!({"gen_ai.operation.name": "chat"}));
    let calls = [tool(4, 2, "a"), tool(5, 3, "b"), question];
    let below = [
        span(1, 0, "GET", (0, 50), json!({})),
        chain(2, 1),
        chain(3, 1),
    ];
    let one = [&below[..2], &calls[..1], &calls[2..], &[tool(5, 2, "b")]].concat();
    let trace = only(&export(&one));
    assert_eq!(steps_of(&trace), ["1 a", "2 b"]);
    assert!(!spans_of(&trace).has_agent);
    // Two of them can be two runs.
    let trace = only(&export(&[&below[..], &calls].concat()));
    assert!(doubt(&trace).starts_with("several steps of its trace made calls"));
    let trace = only(&export(
        &[&[chain(1, 0), chain(2, 1), chain(3, 1)], &calls[..]].concat(),
    ));
    assert_eq!(steps_of(&trace), ["1 a", "2 b"]);
    assert!(spans_of(&trace).has_agent);
    // If nothing asked a model, a thread of an agent can have written it.
    let thread = [chain(3, 0), tool(4, 3, "b")].map(|span| in_trace(span, 2));
    let own = [agent(1, 0, (0, 50)), tool(2, 1, "a")];
    let trace = only(&export(&[own, thread].concat()));
    assert!(doubt(&trace).starts_with("a call of 'b' was recorded"));
}

#[test]
fn a_run_that_can_lack_a_call_is_refused() {
    let tool = |id, parent, name| call(id, parent, (id, id), name, json!({}));
    let question = |parent| {
        let fields = json!({"gen_ai.operation.name": "chat"});
        span(20, parent, "x", (1, 1), fields)
    };
    // The agent never ended, so its span 7 is missing, but one of its helpers did.
    let stopped = [
        question(7),
        tool(2, 7, "a"),
        agent(3, 2, (3, 5)),
        tool(4, 3, "b"),
        tool(6, 5, "c"),
    ];
    let trace = only(&export(&stopped));
    assert!(doubt(&trace).starts_with("the span of its agent is missing"));
    // Without a question, nothing says that it was an agent.
    let problem = read(&export(&stopped[1..])).unwrap_err();
    assert_eq!(problem, only_others(1, 2));
    // A step between the agent and its call is missing, and another call can have stood in it.
    let gap = [agent(1, 0, (0, 9)), tool(2, 1, "a"), tool(4, 3, "b")];
    let trace = only(&export(&gap));
    assert!(doubt(&trace).starts_with("spans are missing"));
    // The program that started the agent is not in the file.
    let trace = only(&export(&[agent(1, 8, (0, 9)), tool(2, 1, "a")]));
    assert_eq!(steps_of(&trace), ["1 a"]);
    assert!(spans_of(&trace).lacks_spans && spans_of(&trace).has_agent);
    // Some programs write the parent of the first span as zeros.
    let first = with(agent(1, 0, (0, 9)), "parentSpanId", "0000000000000000");
    for first in [agent(1, 0, (0, 9)), first] {
        let complete = only(&export(&[first, tool(2, 1, "a")]));
        let spans = spans_of(&complete);
        assert!(!spans.lacks_spans && !spans.lacks_ends);
    }
    // Parents in a circle lead nowhere.
    let circle = [tool(2, 3, "a"), tool(3, 2, "b"), tool(4, 4, "c")];
    let trace = only(&export(&[&circle[..], &[question(9)]].concat()));
    assert!(doubt(&trace).starts_with("the span of its agent is missing"));
    let step = |id, parent| span(id, parent, "step", (0, 9), json!({}));
    let circle = [step(2, 3), step(3, 2), tool(4, 2, "a"), question(2)];
    let trace = only(&export(&circle));
    assert!(doubt(&trace).starts_with("the span of its agent is missing"));
}

#[test]
fn nothing_is_carried_across_a_lost_span() {
    let tool = |id, parent| call(id, parent, (id, id), &format!("t{id}"), json!({}));
    let root = || span(1, 0, "eval", (0, 99), json!({}));
    let helper = |id, parent, times| named(id, parent, times, "helper");
    let lost = "spans are missing that can have stood in it";
    let subagent = "it began below a missing span while something else in its trace went on";
    let several = "the span above several of its agents is missing";
    let stopped = "the span of its agent is missing";
    let refused = |spans: &[Value], expected: &[&str]| {
        let traces = read(&export(spans)).unwrap();
        let doubts: Vec<&str> = traces.iter().map(doubt).collect();
        assert_eq!(doubts.len(), expected.len(), "{doubts:?}");
        for (doubt, expected) in doubts.iter().zip(expected) {
            assert!(doubt.starts_with(expected), "{doubts:?}");
        }
    };
    // A program that is not in the file started the agent. A lost call can only be its own, but
    // more can be lost.
    let one = [agent(2, 70, (0, 99)), tool(3, 2), tool(4, 2), tool(5, 71)];
    refused(&one, &[several]);
    let below_root = with(one[0].clone(), "parentSpanId", id(1));
    refused(&[&[root(), below_root], &one[1..]].concat(), &[lost]);
    // With two agents, nobody knows whose it is.
    let two = [
        agent(2, 1, (0, 50)),
        tool(3, 2),
        helper(4, 1, (0, 99)),
        tool(5, 4),
        tool(6, 71),
    ];
    refused(&[&two[..], &[root()]].concat(), &[lost, lost]);
    // What they had in common is lost, which was a crew or something like it.
    refused(&two, &[several]);
    // A lost span can be the call that started a helper.
    let cut = [
        agent(1, 0, (0, 99)),
        tool(2, 1),
        helper(4, 72, (3, 9)),
        tool(5, 4),
    ];
    refused(&cut, &[lost, subagent]);
    refused(&[&cut[..1], &cut[2..]].concat(), &[lost, subagent]);
    // A graph with a call of its own can be a helper as well.
    let chain = json!({"openinference.span.kind": "CHAIN"});
    let of_graph = [
        &cut[..2],
        &[span(4, 72, "x", (3, 9), chain)],
        &[helper(6, 4, (4, 9)), tool(7, 6), tool(8, 4)],
    ];
    refused(&of_graph.concat(), &[lost, subagent]);
    // The agent itself is missing, and its finished helpers are not.
    let question = span(3, 71, "x", (1, 1), json!({"gen_ai.operation.name": "chat"}));
    let killed = [
        question,
        tool(4, 71),
        helper(5, 72, (5, 9)),
        tool(6, 5),
        helper(10, 72, (10, 19)),
        tool(11, 10),
    ];
    refused(&killed, &[several]);
    refused(&killed[..2], &[stopped]);
    // Two agents one after the other can be two runs or one.
    let pair = [
        agent(2, 70, (0, 5)),
        helper(3, 70, (6, 9)),
        tool(4, 3),
        tool(5, 2),
    ];
    refused(&pair, &[several]);
    // One without a call, which can have looked for a title, changes nothing.
    let traces = read(&export(&pair[..3])).unwrap();
    assert!(matches!(
        traces[0].actions,
        Err(TraceError::NoToolSpans { .. })
    ));
    assert_eq!(steps_of(&traces[1]), ["1 t4"]);
    // Beside a call that nobody made, a finished agent is the run that it always was.
    let started = [agent(1, 0, (0, 9)), tool(2, 1), tool(20, 0)];
    let trace = only(&export(&started));
    assert_eq!(steps_of(&trace), ["1 t2"]);
    assert_eq!(spans_of(&trace).calls_outside, 1);
}

#[test]
fn several_agents_below_a_lost_span_can_be_one_run() {
    let tool = |id, parent| call(id, parent, (id, id), &format!("t{id}"), json!({}));
    // The steps of each run, or nothing if it is not known how many runs these are.
    let steps = |spans: &[Value]| {
        let mut traces = read(&export(spans)).unwrap();
        traces.retain(|trace| {
            let several = "the span above several of its agents is missing";
            trace.actions.is_ok() || !doubt(trace).starts_with(several)
        });
        let runs = traces.iter().map(|trace| steps_of(trace).join(" "));
        runs.collect::<Vec<_>>()
    };
    let unknown: [&str; 0] = [];
    let two = ["1 t3", "1 t5"];
    // The conversation can stand in the span of the agent or in one below it.
    let chat = |parent, name: &str, conversation: &str| {
        let fields = json!({"gen_ai.operation.name": "chat", name: conversation});
        span(parent + 10, parent, "chat", (parent, parent), fields)
    };
    let below = |parent, talks: &[Value]| {
        let of_first = [agent(2, parent, (0, 50)), tool(3, 2)];
        let of_second = [agent(4, parent, (51, 99)), tool(5, 4)];
        [&of_first, &of_second, talks].concat()
    };
    let id = "gen_ai.conversation.id";
    assert_eq!(steps(&below(71, &[])), unknown);
    assert_eq!(steps(&below(71, &[chat(2, id, "x")])), unknown);
    // The agents of one workflow can have conversations of their own.
    for (name, other) in [(id, "x"), (id, "y"), ("session.id", "x")] {
        let talks = [chat(2, id, "x"), chat(4, name, other)];
        assert_eq!(steps(&below(71, &talks)), unknown);
        let workflow = span(
            1,
            0,
            "x",
            (0, 99),
            json!({"gen_ai.operation.name": "invoke_workflow"}),
        );
        let whole = [&below(1, &talks)[..], &[workflow]].concat();
        assert_eq!(steps(&whole), ["1 t3 2 t5"]);
    }
    // If what stands around them is there, each of them is a run.
    let root = span(1, 0, "GET /", (0, 99), json!({}));
    assert_eq!(steps(&below(1, slice::from_ref(&root))), two);
    assert_eq!(steps(&below(71, &[root])), unknown);
    // Another program can have asked for the agents of one workflow, or for several runs.
    for flags in [1, 0x101, 0x301] {
        let asked = |span: Value| match span["parentSpanId"] == self::id(71) {
            true => with(span, "flags", flags),
            false => span,
        };
        let found = |talks: &[Value]| {
            let spans = below(71, talks).into_iter().map(asked);
            steps(&Vec::from_iter(spans))
        };
        assert_eq!(found(&[]), unknown, "{flags}");
        assert_eq!(found(&[chat(2, id, "x"), chat(4, id, "x")]), unknown);
        assert_eq!(found(&[chat(2, id, "x"), chat(4, id, "y")]), unknown);
    }
    // An outage ends only the run that it was in.
    let fields = json!({"gen_ai.operation.name": "invoke_agent", id: "y",
        "error.type": "openai.RateLimitError"});
    let failed = [span(4, 0, "invoke_agent", (51, 99), fields), tool(5, 4)];
    let first = below(0, &[chat(2, id, "x")]);
    let traces = read(&export(&[&first[..2], &first[4..], &failed].concat())).unwrap();
    assert_eq!(steps_of(&traces[0]), ["1 t3"]);
    assert!(matches!(
        traces[1].actions,
        Err(TraceError::CutShort { .. })
    ));
}

#[test]
fn a_trace_without_agents_is_one_run_for_each_conversation() {
    let session = "session.id";
    let chain = |id, parent, times| {
        let fields = json!({"openinference.span.kind": "CHAIN"});
        span(id, parent, "LangGraph", times, fields)
    };
    let tool = |id, parent| call(id, parent, (id, id), &format!("t{id}"), json!({}));
    let model = |id, parent| {
        let fields = json!({"openinference.span.kind": "LLM"});
        span(id, parent, "model", (id, id), fields)
    };
    // A graph that asks a model and calls a tool, in a conversation of this name.
    let graph = |id: u64, name: &str| {
        let spans = [
            chain(id, 1, (id, id + 9)),
            chain(id + 1, id, (id + 1, id + 2)),
            model(id + 2, id + 1),
            tool(id + 3, id),
        ];
        spans.map(|span| and(span, session, name))
    };
    let found = |spans: &[&[Value]]| {
        let traces = read(&of_instance("x", &spans.concat())).unwrap();
        let runs = traces.iter().map(|trace| match &trace.actions {
            Ok(actions) => steps(actions).join(" "),
            Err(_) => "failed".to_owned(),
        });
        let others = [
            spans_of(&traces[0]).calls_outside,
            spans_of(&traces[0]).traces_without_calls,
        ];
        (runs.collect::<Vec<_>>(), others)
    };
    let runs = |steps: &[&str]| (steps.iter().map(|&s| s.to_owned()).collect(), [0, 0]);
    let job = [span(1, 0, "nightly job", (0, 99), json!({}))];
    let marked = [chain(1, 0, (0, 99))];
    let (one, two) = (graph(10, "x"), graph(20, "y"));
    let apart = runs(&["1 t13", "1 t23"]);
    for around in [&job[..], &marked] {
        assert_eq!(found(&[around, &one, &two]), apart);
        // All that names the same conversation is one run.
        let three = [around, &one, &two, &graph(30, "x")];
        assert_eq!(found(&three), runs(&["1 t13 2 t33", "1 t23"]));
        // A server does not know the conversation, and this call is not linked to it.
        let of_server = json!({"mcp.method.name": "tools/call"});
        let of_server = [with(call(40, 1, (13, 13), "t13", of_server), "kind", 2)];
        assert_eq!(
            found(&[around, &one, &two, &of_server]),
            (vec!["failed".into(), "1 t23".into()], [1, 0])
        );
        // A graph that ended before its first call is counted, whatever it did until then.
        for spans in [&two[..1], &two[..2], &two[..3]] {
            assert_eq!(
                found(&[around, &one, spans]),
                (vec!["1 t13".into()], [0, 1])
            );
        }
    }
    let same = graph(20, "x");
    assert_eq!(found(&[&job, &one, &same]), runs(&["1 t13 2 t23"]));
    assert_eq!(found(&[&marked, &one, &same]), runs(&["1 t13 2 t23"]));
    // If the job is lost, nothing shows that the two graphs are complete.
    assert_eq!(found(&[&one, &two]), runs(&["failed", "failed"]));
    let traces = read(&export(&[&job[..], &one, &two].concat())).unwrap();
    let conversations = traces.iter().map(|t| spans_of(t).conversation.as_deref());
    assert!(conversations.eq([Some("x"), Some("y")]));
    assert!(traces.iter().all(|trace| !spans_of(trace).has_agent));
    // What asks a model or calls a tool around them names no conversation, so these can be one run.
    let refused = |spans: &[&[Value]]| {
        let trace = only(&export(&spans.concat()));
        assert!(doubt(&trace).starts_with("its spans name several conversations"));
    };
    refused(&[&marked, &one, &two, &[model(2, 1)]]);
    refused(&[&job, &one, &two, &[tool(2, 1)]]);
    // One can stand inside another.
    let inside = two.clone().map(|span| match span["parentSpanId"] == id(1) {
        true => with(span, "parentSpanId", id(10)),
        false => span,
    });
    refused(&[&job, &one, &inside]);
    // Two libraries can have two names for the same conversation.
    let renamed = two.clone().map(|mut span| {
        span["attributes"].as_array_mut().unwrap().pop();
        and(span, "gen_ai.conversation.id", "y")
    });
    assert_eq!(found(&[&job, &one, &renamed]), runs(&["failed"]));
    // Each topmost agent is a run. A chain that starts agents is one run with all of them, whatever
    // their conversations are.
    let agents = [(10, "x"), (20, "y")].map(|(id, name)| {
        let agent = and(agent(id, 1, (id, id + 9)), session, name);
        [agent, tool(id + 3, id)]
    });
    assert_eq!(found(&[&job, &agents.concat()]), apart);
    let whole = runs(&["1 t13 2 t23"]);
    assert_eq!(found(&[&marked, &agents.concat()]), whole);
    // The same for the steps of a graph, some of which are marked as agents.
    let nodes = [(14, 10, "x"), (24, 20, "y")].map(|(id, parent, name)| {
        let fields = json!({"openinference.span.kind": "AGENT", session: name});
        span(id, parent, "agent", (id, id), fields)
    });
    let (one, two) = (graph(10, "x"), graph(20, "y"));
    assert_eq!(found(&[&job, &one, &two, &nodes]), apart);
    assert_eq!(found(&[&marked, &one, &two, &nodes]), whole);
    // A session of Codex has one name in two attributes. Another one below it is a part of its run.
    let codex = |id, parent, name: &str, thread: &str| {
        let fields = json!({"thread.id": thread});
        span(id, parent, name, (id, 99), fields)
    };
    let turn = |id, parent, thread: &str| {
        and(
            codex(id, parent, "session_task.turn", thread),
            "conversation.id",
            thread,
        )
    };
    let exec = |id, thread: &str| {
        [
            codex(id, 1, "codex.exec", thread),
            turn(id + 1, id, thread),
            tool(id + 3, id + 1),
        ]
    };
    let (one, two) = (exec(10, "x"), exec(20, "y"));
    assert_eq!(found(&[&job, &one, &two]), apart);
    let started = [turn(15, 10, "z"), tool(16, 15)];
    let joined = runs(&["1 t13 2 t16", "1 t23"]);
    assert_eq!(found(&[&job, &one, &two, &started]), joined);
}

#[test]
fn the_topmost_steps_say_how_a_run_without_an_agent_ended() {
    let limit = "openai.RateLimitError";
    let step = |id, parent, times, error: &str| {
        let fields = json!({"openinference.span.kind": "CHAIN", "error.type": error});
        span(id, parent, "step", times, fields)
    };
    let tool = |id, parent| call(id, parent, (id, id), "a", json!({}));
    let web = span(1, 0, "POST /chat", (0, 99), json!({}));
    let question = span(9, 1, "x", (1, 1), json!({"gen_ai.operation.name": "chat"}));
    let ends = |spans: &[Value]| {
        let trace = only(&export(&[spans, slice::from_ref(&question)].concat()));
        assert!(!trace.origin.says_end);
        trace.actions.is_ok()
    };
    let graph = |error: &str| [web.clone(), step(2, 1, (1, 20), error), tool(3, 2)];
    assert!(ends(&graph("")));
    assert!(ends(&graph("ValueError")));
    assert!(!ends(&graph(limit)));
    let steps = |first: &str, last: &str| {
        [
            web.clone(),
            step(2, 1, (1, 4), first),
            tool(3, 2),
            step(5, 1, (5, 9), last),
        ]
    };
    assert!(!ends(&steps("", limit)));
    // The run went on after the first of them.
    assert!(ends(&steps(limit, "")));
    // What a tool did inside its call does not end the run.
    let of_tool = [web.clone(), tool(3, 1), step(4, 3, (3, 9), limit)];
    assert!(ends(&of_tool));
    // The graph has noticed what happened to one of its steps.
    let inner = [&graph("")[..], &[step(4, 2, (15, 20), limit)]].concat();
    assert!(ends(&inner));
    // An agent says itself how it ended.
    let of_agent = [
        span(1, 0, "x", (0, 50), json!({})),
        agent(2, 1, (0, 50)),
        tool(3, 2),
        step(4, 2, (40, 50), limit),
    ];
    let trace = only(&export(&of_agent));
    assert!(trace.origin.says_end && trace.actions.is_ok());
    // One that has not ended leaves the run open.
    let open = with(step(2, 1, (1, 20), ""), "endTimeUnixNano", "0");
    let trace = only(&export(&[web.clone(), open, tool(3, 2), question.clone()]));
    assert!(doubt(&trace).contains("or has no end"));
}

#[test]
fn a_run_without_the_end_of_its_agent_or_with_lost_attributes_is_refused() {
    let (top, tool) = (agent(1, 0, (0, 9)), call(2, 1, (1, 2), "a", json!({})));
    let of = |agent: Value, tool: Value| only(&export(&[agent, tool]));
    assert!(!spans_of(&of(top.clone(), tool.clone())).lacks_ends);
    for none in [json!("0"), json!(0), json!(""), Value::Null] {
        let open = |span: &Value| with(span.clone(), "endTimeUnixNano", none.clone());
        assert!(doubt(&of(open(&top), tool.clone())).contains("or has no end"));
        // The call of the tool is there, so none is missing.
        let trace = of(top.clone(), open(&tool));
        assert_eq!(steps_of(&trace), ["1 a"]);
        assert!(spans_of(&trace).lacks_ends);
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
    assert!(spans(json!(5)).iter().all(|trace| trace.actions.is_ok()));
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
    let open = with_large("endTimeUnixNano");
    assert_eq!(steps_of(&open), ["1 shell test"]);
    assert!(spans_of(&open).lacks_ends);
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
    for end in [3, 4] {
        // The run went on after what happened to the first one.
        assert_eq!(two(end, limit, ""), Ok((2, true)));
        assert_eq!(two(end, "_OTHER", ""), Ok((2, true)));
        assert_eq!(two(end, "", limit), refused(limit));
        assert_eq!(two(end, "", "_OTHER"), Ok((2, false)));
    }
    assert_eq!(two(5, limit, ""), refused(limit));
    assert_eq!(two(5, "_OTHER", ""), Ok((2, false)));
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
    let of = |library: &str, id| written_by(library, &[call(id, 1, (id, id), "a", json!({}))]);
    let lines = [
        export(&[agent(1, 0, (0, 9))]),
        of("some.library", 2),
        of(&format!("@some/{}", "x".repeat(1000)), 3),
        // This is no name.
        of(&"x".repeat(2000), 4),
    ];
    let trace = only(&lines.join("\n"));
    assert_eq!(steps_of(&trace).len(), 3);
    let shortened = format!("@some/{}...", "x".repeat(54));
    let expected = BTreeSet::from([shortened, "some.library".to_owned()]);
    assert_eq!(spans_of(&trace).written_by, expected);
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
        "agent_name",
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
    let gemini = json!({"_spanContext": {"traceId": "5b8e"}, "startTime": [1, 0]});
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
        (circle.collect(), 0),
        (chains, 1),
        (conversations, MANY as usize / 100),
        (below(1, "agent run"), 1),
        (below(1, "claude_code.tool"), 0),
        (below(2, "agent run"), 1),
        (below(2, "claude_code.tool"), 0),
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
    let docs = include_str!("../../../../docs/opentelemetry.md");
    let mut versions = Vec::new();
    for line in names.lines().filter(|line| line.starts_with("const ")) {
        if let Some((_, text)) = line.split_once(": &str = \"") {
            versions.push(text.trim_end_matches("\";"));
        }
    }
    assert_eq!(versions.len(), 15);
    for version in versions {
        assert!(docs.contains(&format!("\n| {version}")), "{version}");
    }
}
