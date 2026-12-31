//! What the reader finds in one file. The files in `fixtures` are made up.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::slice;
use std::time::{Duration, Instant};

use halbrand_traces::{read_traces, Actions, Spans, ToolMap, Trace, TraceError};
use proptest::prelude::*;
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
fn codex_has_no_span_of_the_agent_and_no_arguments() {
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
    assert!(!spans.has_agent && !spans.lacks_spans);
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
    // One of them has no span of an agent, and one has a command that may have been cut.
    let without: Vec<bool> = traces.iter().map(|t| !spans_of(t).has_agent).collect();
    assert_eq!(without, [false, true, false, false, false, false]);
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
fn a_graph_and_a_crew_are_one_run_wherever_they_stand() {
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
        let traces = read(&format!("{text}\n{around_lost}")).unwrap();
        let runs = traces.iter().map(|trace| {
            let spans = spans_of(trace);
            assert_eq!(spans.calls_outside, 0);
            (steps_of(trace).join(", "), spans.calls_of_subagents)
        });
        let known = traces.iter().map(|trace| {
            let spans = spans_of(trace);
            (spans.has_agent, spans.lacks_spans)
        });
        (runs.collect::<Vec<_>>(), known.collect::<Vec<_>>())
    };
    let whole = |steps: &str, helped| (steps.to_owned(), helped);
    let (graphs, known) = found(fixture!("otel_langgraph.jsonl"));
    let steps = "1 shell read, 2 ask_helper other, 3 shell test";
    let cut = "1 shell read, 2 ask_helper other";
    let runs = [steps, steps, steps, cut].map(|steps| whole(steps, 2));
    assert_eq!(graphs, runs);
    let expected = [(true, false), (true, false), (true, true), (false, true)];
    assert_eq!(known, expected);
    let (crews, known) = found(fixture!("otel_crew.jsonl"));
    let steps = "1 shell read, 2 shell edit, 3 shell test";
    assert_eq!(crews, vec![whole(steps, 0); 4]);
    assert_eq!(known, expected);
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
fn a_call_that_two_libraries_saw_counts_once() {
    let mcp = |tool: &str| json!({"mcp.method.name": "tools/call", "gen_ai.tool.name": tool});
    let id = |id: &str| json!({"gen_ai.tool.call.id": id});
    let counted = |spans: &[Value]| {
        let text = export(&[&[agent(1, 0, (0, 9))], spans].concat());
        only(&text).actions.unwrap().tools.len()
    };
    let pair = |outer: (&str, Value), inner: (&str, Value)| {
        // Something else can stand between them.
        let between = span(3, 2, "POST", (1, 3), json!({}));
        let outer = call(2, 1, (1, 4), outer.0, outer.1);
        let inner = call(4, 3, (2, 3), inner.0, inner.1);
        counted(&[inner, between, outer])
    };
    assert_eq!(pair(("a", id("1")), ("b", id("1"))), 1);
    assert_eq!(pair(("a", id("1")), ("a", id("2"))), 2);
    assert_eq!(pair(("buy", json!({})), ("buy", mcp("buy"))), 1);
    for name in [
        "mcp__shop__buy",
        "mcp_shop_buy",
        "shop.buy",
        "shop-buy",
        "shop/buy",
    ] {
        assert_eq!(pair((name, json!({})), ("buy", mcp("buy"))), 1, "{name}");
    }
    for name in ["mcp__shop__rebuy", "web3buy", "run_code", "buy_shop", "uy"] {
        assert_eq!(pair((name, json!({})), ("buy", mcp("buy"))), 2, "{name}");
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
        assert_eq!(pair((name, json!({})), (tool, mcp(tool))), 1, "{tool}");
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
        assert_eq!(pair((name, json!({})), (tool, mcp(tool))), 2, "{tool}");
    }
    assert_eq!(pair(("buy", json!({})), ("buy", json!({}))), 2);
    // OpenLLMetry marks no call over MCP, but these spans have no operation.
    let traced = |outer: &str, more: Value| {
        let mut fields = json!({"traceloop.span.kind": "tool", "traceloop.entity.name": "buy"});
        let more = more.as_object().unwrap().clone();
        fields.as_object_mut().unwrap().extend(more);
        let inner = span(3, 2, "buy.tool", (2, 3), fields);
        counted(&[call(2, 1, (1, 4), outer, json!({})), inner])
    };
    assert_eq!(traced("buy", json!({})), 1);
    assert_eq!(traced("shop_buy", json!({})), 1);
    assert_eq!(traced("run_code", json!({})), 2);
    let named = json!({"gen_ai.operation.name": "execute_tool"});
    assert_eq!(traced("buy", named), 2);
    // Of CrewAI, the name of the span says enough.
    let inner = json!({"gen_ai.operation.name": "execute_tool", "gen_ai.tool.name": "buy now"});
    let inner = |name| span(3, 2, name, (2, 3), inner.clone());
    let outer = call(2, 1, (1, 4), "shop_buy_now", json!({}));
    assert_eq!(counted(&[outer.clone(), inner("execute mcp tool")]), 1);
    assert_eq!(counted(&[outer, inner("call tool")]), 2);
    // Each of these can hold the id.
    for name in [
        "gen_ai.tool.call.id",
        "gen_ai.tool.call_id",
        "tool_use_id",
        "call_id",
        "ai.toolCall.id",
        "tool.id",
    ] {
        assert_eq!(pair(("a", json!({name: "1"})), ("b", id("1"))), 1, "{name}");
    }
    // These say that there is no id.
    for none in ["unknown", "<not specified>", ""] {
        assert_eq!(pair(("a", id(none)), ("a", id(none))), 2, "{none}");
    }
    // Calls beside each other are two calls, whatever their ids are.
    let beside = [
        call(2, 1, (1, 2), "a", id("1")),
        call(3, 1, (3, 4), "a", id("1")),
    ];
    assert_eq!(counted(&beside), 2);
    // An agent that stands between them asked for the inner one itself.
    let helper = [
        call(2, 1, (1, 6), "a", id("1")),
        agent(3, 2, (2, 5)),
        call(4, 3, (3, 4), "a", id("1")),
    ];
    let trace = only(&export(&[&[agent(1, 0, (0, 9))], &helper[..]].concat()));
    assert_eq!(steps_of(&trace).len(), 1);
    assert_eq!(spans_of(&trace).calls_of_subagents, 1);
}

#[test]
fn a_call_that_another_library_wrote_once_more_counts_once() {
    let counted = |libraries: [&str; 2], tools: [&str; 2], ids: [&str; 2]| {
        let id = |id: &str| json!({"gen_ai.tool.call.id": id});
        let lines = [
            export(&[agent(1, 0, (0, 9)), span(3, 2, "run", (1, 3), json!({}))]),
            written_by(libraries[0], &[call(2, 1, (1, 4), tools[0], id(ids[0]))]),
            written_by(libraries[1], &[call(4, 3, (2, 3), tools[1], id(ids[1]))]),
        ];
        steps_of(&only(&lines.join("\n"))).len()
    };
    assert_eq!(counted(["x", "y"], ["a", "a"], ["", ""]), 1);
    assert_eq!(counted(["x", "y"], ["a", "a"], ["1", ""]), 1);
    assert_eq!(counted(["x", "y"], ["a", "a"], ["", "1"]), 1);
    // One tool can call another one, or the same one again.
    assert_eq!(counted(["x", "y"], ["a", "b"], ["", ""]), 2);
    assert_eq!(counted(["x", "y"], ["a", "a"], ["1", "2"]), 2);
    assert_eq!(counted(["x", "x"], ["a", "a"], ["", ""]), 2);
    // Nothing says that these are two libraries.
    assert_eq!(counted(["x", ""], ["a", "a"], ["", ""]), 2);
    assert_eq!(counted(["", "x"], ["a", "a"], ["", ""]), 2);
}

#[test]
fn a_trace_with_only_the_calls_that_a_server_of_mcp_saw_is_no_run() {
    let on_server = |trace: u64, kind: u64, method: &str| {
        let method = json!({"mcp.method.name": method});
        let call = call(9, 0, (trace, trace), "buy", method);
        in_trace(with(call, "kind", kind), trace)
    };
    let own = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 2), "shop_buy", json!({})),
    ];
    let of_server = [on_server(2, 2, "tools/call"), on_server(3, 2, "tools/call")];
    let trace = only(&export(&[&of_server[..], &own].concat()));
    assert_eq!(steps_of(&trace), ["1 shop_buy"]);
    assert_eq!(spans_of(&trace).calls_outside, 2);
    let problem = read(&export(&of_server)).unwrap_err();
    assert_eq!(problem, only_others(0, 2));
    // Beside an agent without a call of its own, they are no run either.
    let idle = in_trace(agent(1, 0, (0, 9)), 2);
    let trace = only(&export(&[idle.clone(), of_server[0].clone()]));
    assert_eq!(trace.actions, Err(only_others(0, 1)));
    // The same if the agent has another trace.
    let trace = only(&export(&[idle, of_server[1].clone()]));
    assert_eq!(trace.actions, Err(only_others(0, 1)));
    // The server can call other tools for this, and start an agent.
    let of_tool = [
        call(2, 9, (2, 3), "search", json!({})),
        agent(3, 9, (4, 8)),
        call(4, 3, (5, 6), "search", json!({})),
    ];
    let of_tool = of_tool.map(|span| in_trace(span, 2));
    let trace = only(&export(&[&of_server[..], &of_tool, &own].concat()));
    assert_eq!(steps_of(&trace), ["1 shop_buy"]);
    assert_eq!(spans_of(&trace).calls_outside, 4);
    // Below an agent, they are its calls, also if its own program did not record them.
    let linked = with(of_server[0].clone(), "parentSpanId", id(1));
    let trace = only(&export(&[in_trace(agent(1, 0, (0, 9)), 2), linked]));
    assert_eq!(steps_of(&trace), ["1 buy"]);
    // The same if the span around several agents was lost.
    let crew = [(11, 21), (12, 22)].map(|(helper, below)| {
        let of_server = with(of_server[0].clone(), "parentSpanId", id(helper));
        let of_server = with(of_server, "spanId", id(below));
        let name = format!("helper {helper}");
        [in_trace(named(helper, 1, (0, 9), &name), 2), of_server]
    });
    assert_eq!(steps_of(&only(&export(&crew.concat()))).len(), 2);
    // A client, or a server of something else, does the work of the agent.
    for other in [on_server(2, 3, "tools/call"), on_server(2, 2, "x")] {
        let mixed = in_trace(with(of_server[1].clone(), "spanId", id(8)), 2);
        let trace = only(&export(&[other, mixed]));
        assert_eq!(steps_of(&trace), ["1 buy", "2 buy"]);
        assert_eq!(spans_of(&trace).calls_outside, 0);
    }
}

#[test]
fn a_call_that_a_gateway_passed_on_is_no_run() {
    let mcp = |id, parent, kind: u64| {
        let method = json!({"mcp.method.name": "tools/call"});
        with(call(id, parent, (id, id), "buy", method), "kind", kind)
    };
    let request = |name: &str| with(span(1, 0, name, (0, 9), json!({})), "kind", 2);
    let own = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 2), "shop_buy", json!({})),
    ];
    let own = own.map(|span| in_trace(span, 2));
    let steps = |passed_on: &[Value]| {
        let traces = read(&export(&[passed_on, &own].concat())).unwrap();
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
    assert_eq!(steps(&program), (vec![run.clone(), own_steps()], 0));
    // So does one that has no span for its calls, if those of the server are linked to it.
    let program = [request("POST /chat"), question.clone(), mcp(2, 1, 2)];
    assert_eq!(steps(&program), (vec![run, own_steps()], 0));
    // A question inside a call is one of the tool.
    let inside = with(question, "parentSpanId", id(2));
    let tool = [request("POST /mcp"), mcp(2, 1, 2), inside];
    assert_eq!(steps(&tool), (vec![own_steps()], 1));
}

#[test]
fn a_question_that_a_gateway_passed_on_is_no_run() {
    let request = with(span(1, 0, "POST /v1", (0, 9), json!({})), "kind", 2);
    let step = |id, parent, operation: &str| {
        let fields = json!({"gen_ai.operation.name": operation});
        span(id, parent, "x", (1, 2), fields)
    };
    let own = [agent(1, 0, (0, 9)), call(2, 1, (1, 2), "a", json!({}))];
    let own = own.map(|span| in_trace(span, 2));
    // How many runs there are, and how many questions were left out.
    let count = |spans: &[Value]| {
        let traces = read(&export(&[spans, &own].concat())).unwrap();
        let skipped = traces.iter().map(|t| spans_of(t).skipped_questions);
        (traces.len(), skipped.collect::<Vec<_>>())
    };
    let question = [request.clone(), step(2, 1, "chat")];
    assert_eq!(count(&question), (1, vec![1]));
    let three = [3, 4, 5].map(|trace| question.clone().map(|span| in_trace(span, trace)));
    assert_eq!(count(&three.concat()), (1, vec![3]));
    // Alone in a file, it is no run either.
    let problem = read(&export(&question)).unwrap_err();
    assert!(matches!(problem, TraceError::NoToolSpans { .. }));
    // Two questions can be those of an agent, and other work can be the call of a tool.
    for more in ["chat", "use_tool", "invoke_agent"] {
        let spans = [&question[..], &[step(3, 1, more)]].concat();
        assert_eq!(count(&spans), (2, vec![0, 0]), "{more}");
    }
    let of_subagent = with(
        call(3, 1, (1, 2), "Read", json!({"agent_id": "a1"})),
        "name",
        "claude_code.tool",
    );
    let spans = [&question[..], &[of_subagent]].concat();
    assert_eq!(count(&spans), (2, vec![0, 0]));
    // A program that is no server asked for itself.
    let own_question = [span(1, 0, "x", (0, 9), json!({})), step(2, 1, "chat")];
    assert_eq!(count(&own_question), (2, vec![0, 0]));
}

#[test]
fn a_call_of_a_server_below_a_lost_span_counts_only_if_the_agent_recorded_none() {
    let of_server = |id, parent| {
        let method = json!({"mcp.method.name": "tools/call"});
        with(call(id, parent, (id, id), "buy", method), "kind", 2)
    };
    let own = |id| call(id, 1, (id, id), "shop_buy", json!({}));
    let found = |spans: &[Value]| {
        let trace = only(&export(spans));
        (steps_of(&trace).join(" "), spans_of(&trace).calls_outside)
    };
    let run = |steps: &str, outside| (steps.to_owned(), outside);
    // The span of the request between the two was left out of the file.
    let doubled = [own(2), of_server(3, 70), own(4), of_server(5, 71)];
    let top = [agent(1, 0, (0, 9))];
    let both = "1 shop_buy 2 shop_buy";
    assert_eq!(found(&[&top[..], &doubled].concat()), run(both, 2));
    // The same without the span of an agent, and with a tool that calls another one.
    let raw = [
        span(1, 0, "x", (0, 9), json!({})),
        span(6, 1, "x", (0, 1), json!({"gen_ai.operation.name": "chat"})),
        call(7, 3, (3, 3), "search", json!({})),
    ];
    assert_eq!(found(&[&raw[..], &doubled].concat()), run(both, 3));
    // Without a call of its own, the agent did not record any.
    let of_servers = [of_server(3, 70), of_server(5, 71)];
    assert_eq!(
        found(&[&top[..], &of_servers].concat()),
        run("1 buy 2 buy", 0)
    );
    // One right below the agent is its call.
    let linked = [own(2), of_server(3, 1)];
    assert_eq!(
        found(&[&top[..], &linked].concat()),
        run("1 shop_buy 2 buy", 0)
    );
    // The same if the span above the agent was lost.
    let below = [with(top[0].clone(), "parentSpanId", id(70))];
    assert_eq!(
        found(&[&below[..], &linked].concat()),
        run("1 shop_buy 2 buy", 0)
    );
    // Other calls below a lost span were made by the agent, also if it is a client of a server.
    let below_lost = |call: Value| with(call, "parentSpanId", id(70));
    let client = with(of_server(3, 70), "kind", 3);
    let not_over_mcp = with(below_lost(own(3)), "kind", 2);
    for (call, name) in [
        (below_lost(own(3)), "shop_buy"),
        (client, "buy"),
        (not_over_mcp, "shop_buy"),
    ] {
        let expected = run(&format!("1 shop_buy 2 {name}"), 0);
        assert_eq!(found(&[&top[..], &[own(2), call]].concat()), expected);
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
    let at = |id: u64, start: &str| {
        let span = call(id, 1, (1, 2), &format!("t{id}"), json!({}));
        with(span, "startTimeUnixNano", start)
    };
    let mut late = agent(1, 0, (0, 9));
    late["startTimeUnixNano"] = json!(1_798_624_800_000_000_000_u64);
    let text = [
        export(&[at(2, "1798624801000000003"), at(3, "1798624801000000001")]),
        export(&[
            at(4, "1798624801000000002"),
            at(5, "1798624801000000001"),
            late,
        ]),
    ];
    let trace = only(&text.join("\n"));
    assert_eq!(steps_of(&trace), ["1 t3", "2 t5", "3 t4", "4 t2"]);
    assert_eq!(spans_of(&trace).overlapping_calls, 4);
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
    // Handed over by the agent, or called as a tool.
    let below = [
        agent(1, 0, (0, 9)),
        tool(2, 1),
        named(3, 1, (0, 9), "helper"),
        tool(4, 3),
    ];
    assert_eq!(calls(&below), (1, 1));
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
            tool(6, 5),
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
    // One that stands below the agent of a runner, or below a tool that a runner called.
    let deeper = [
        operation(1, 0, "invoke_workflow"),
        agent(2, 1, (0, 9)),
        tool(3, 2),
        agent(4, 2, (0, 9)),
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
    // The same below a call whose agent has no span, or has lost it.
    let of_nobody = [tool(1, 0), agent(2, 1, (0, 9)), tool(3, 2), tool(4, 0)];
    assert_eq!(calls(&of_nobody), (2, 1));
    let deeper = [
        tool(1, 0),
        operation(2, 1, "invoke_workflow"),
        agent(3, 2, (0, 9)),
        tool(4, 3),
    ];
    assert_eq!(calls(&deeper), (1, 1));
    let below_lost = [tool(1, 0), agent(3, 2, (0, 9)), tool(4, 3)];
    assert_eq!(calls(&below_lost), (1, 1));
    // Beside an agent, such a call belongs to nobody, and what stands below it to no run.
    let beside = [&of_nobody[..], &[agent(5, 0, (0, 9)), tool(6, 5)]].concat();
    let trace = only(&export(&beside));
    assert_eq!(steps_of(&trace), ["1 read_file read"]);
    assert_eq!(spans_of(&trace).calls_outside, 2);
    assert_eq!(spans_of(&trace).calls_of_subagents, 1);
}

#[test]
fn a_call_in_which_a_model_chose_other_calls_starts_a_sub_agent() {
    let step = |id, parent, fields: Value| span(id, parent, "step", (0, 50), fields);
    let tool = |id, parent| call(id, parent, (id, id), &format!("t{id}"), json!({}));
    let found = |inside: &[Value]| {
        let top = [agent(1, 0, (0, 99)), tool(2, 1), tool(90, 1)];
        let trace = only(&export(&[&top, inside].concat()));
        (
            steps_of(&trace).join(" "),
            spans_of(&trace).calls_of_subagents,
        )
    };
    let own = |steps: &str, helped| (steps.to_owned(), helped);
    let nothing = json!({});
    for model in [
        json!({"gen_ai.operation.name": "chat"}),
        json!({"gen_ai.operation.name": "generate_content"}),
        json!({"gen_ai.operation.name": "text_completion"}),
        json!({"openinference.span.kind": "LLM"}),
    ] {
        // What the steps in between are called does not matter.
        let helper = [
            step(3, 2, nothing.clone()),
            step(4, 3, nothing.clone()),
            step(5, 4, model.clone()),
            step(6, 3, nothing.clone()),
            tool(7, 6),
            tool(8, 7),
            tool(9, 2),
        ];
        assert_eq!(found(&helper), own("1 t2 2 t90", 3), "{model}");
    }
    let model = |id, parent| step(id, parent, json!({"openinference.span.kind": "LLM"}));
    // Without a question to a model, one tool called another one.
    let tools = [step(3, 2, nothing.clone()), tool(4, 3)];
    assert_eq!(found(&tools), own("1 t2 2 t4 3 t90", 0));
    // The same if only the inner tool asks a model, or an agent that does its own work.
    assert_eq!(found(&[tool(4, 2), model(5, 4)]), own("1 t2 2 t4 3 t90", 0));
    let beside = [
        tool(4, 2),
        named(5, 2, (0, 9), "helper"),
        model(6, 5),
        tool(7, 5),
    ];
    assert_eq!(found(&beside), own("1 t2 2 t4 3 t90", 1));
    // A graph whose nodes are marked as agents works as one.
    let chain = |id, parent| step(id, parent, json!({"openinference.span.kind": "CHAIN"}));
    let graph = [
        chain(3, 2),
        named(4, 3, (0, 9), "node"),
        chain(5, 3),
        tool(6, 5),
    ];
    assert_eq!(found(&graph), own("1 t2 2 t90", 1));
    // A model can choose the tool that started it, so another library saw no call once more.
    let same = |more: Value| {
        let inner = call(4, 2, (4, 4), "t2", more);
        let helper = [model(3, 2), inner, tool(5, 2)];
        let own = export(&[agent(1, 0, (0, 99)), tool(2, 1)]);
        let trace = only(&[own, written_by("x", &helper)].join("\n"));
        assert_eq!(steps_of(&trace), ["1 t2"]);
        spans_of(&trace).calls_of_subagents
    };
    assert_eq!(same(json!({})), 2);
    assert_eq!(same(json!({"mcp.method.name": "tools/call"})), 2);
    // Nobody knows what chose a call below a lost span.
    let lost = only(&export(&[tool(1, 0), model(2, 1), tool(4, 3)]));
    assert_eq!(steps_of(&lost), ["1 t1", "2 t4"]);
    assert_eq!(spans_of(&lost).calls_of_subagents, 0);
}

#[test]
fn calls_that_ran_below_another_call_are_nested_also_across_a_lost_span() {
    let tool = |id, parent| call(id, parent, (id, id), &format!("t{id}"), json!({}));
    let step = |id, parent| span(id, parent, "step", (0, 50), json!({}));
    let nested = |spans: &[Value]| {
        let trace = only(&export(spans));
        let spans = spans_of(&trace);
        (spans.nested_calls, spans.calls)
    };
    let top = agent(1, 0, (0, 99));
    let below = [step(3, 2), tool(4, 3), tool(5, 3)];
    assert_eq!(nested(&[&[tool(2, 0)], &below[..]].concat()), (2, 3));
    assert_eq!(
        nested(&[&[top.clone(), tool(2, 1)], &below[..]].concat()),
        (2, 3)
    );
    // Without the step, they still stand below the first span of the trace.
    assert_eq!(nested(&[&[tool(2, 0)], &below[1..]].concat()), (2, 3));
    assert_eq!(
        nested(&[&[top.clone(), tool(2, 1)], &below[1..]].concat()),
        (0, 3)
    );
    assert_eq!(
        nested(&[&[step(1, 0), tool(2, 1)], &below[1..]].concat()),
        (0, 3)
    );
    // One that never ran is no step.
    let invalid = json!({"pydantic_ai.tool.failure_stage": "validation"});
    let invalid = [4, 5].map(|id| call(id, 2, (id, id), "a", invalid.clone()));
    let spans = [&[top, tool(2, 1)], &invalid[..]].concat();
    assert_eq!(nested(&spans), (0, 1));
    assert_eq!(spans_of(&only(&export(&spans))).calls_not_run, 2);
}

#[test]
fn every_program_marks_its_agents_in_its_own_way() {
    let operation = "gen_ai.operation.name";
    let kind = "openinference.span.kind";
    let of = "traceloop.span.kind";
    // The steps of the first run, if an agent called `a` and another one right inside it called `b`.
    let steps = |name: &str, fields: &Value| {
        let spans = [
            span(1, 0, name, (0, 9), fields.clone()),
            call(2, 1, (1, 2), "a", json!({})),
            named(3, 1, (3, 9), "helper"),
            call(4, 3, (4, 5), "b", json!({})),
        ];
        let trace = only(&export(&spans));
        assert!(spans_of(&trace).has_agent, "{name} {fields}");
        steps_of(&trace).join(" ")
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
        assert_eq!(steps(name, &fields), "1 a", "{name} {fields}");
    }
    // These only start agents, so all that these do is one run.
    for (name, fields) in [
        ("x", json!({operation: "invoke_workflow"})),
        ("invocation", json!({})),
        ("conversation", json!({})),
        ("x", json!({kind: "CHAIN"})),
        ("x", json!({of: "workflow"})),
    ] {
        assert_eq!(steps(name, &fields), "1 a 2 b", "{name} {fields}");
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
        tool(6, 5),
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
    // An agent that called a tool itself has subagents.
    let worked = [&crew[..], &[tool(7, 1)]].concat();
    assert_eq!(counted(&worked), (1, 2));
    let deeper = [&crew[..], &[tool(7, 2)]].concat();
    assert_eq!(counted(&deeper), (2, 1));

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
    let expected = format!("{start} 3 of subagents. These do not count");
    assert_eq!(problem.to_string(), expected);
    let server = call(9, 0, (1, 2), "a", json!({"mcp.method.name": "tools/call"}));
    let server = in_trace(with(server, "kind", 2), 3);
    let problem = read(&export(&[&of_helper[..], &[server]].concat())).unwrap_err();
    let expected = format!("{start} 3 of subagents and 1 outside of any agent. These do not count");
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
    // In another program, tools of these names start nothing, and the attribute can mean anything.
    let other = [
        agent(1, 0, (0, 9)),
        call(2, 1, (1, 4), "Task", json!({"agent_id": "a1"})),
        call(3, 2, (2, 3), "a", json!({})),
    ];
    assert_eq!(steps_of(&only(&export(&other))), ["1 Task", "2 a"]);
    // The spans above may never have been written.
    let lost = with(marked, "parentSpanId", "0000000000000009");
    assert_eq!(only(&export(&[lost])).actions, Err(only_others(1, 0)));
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
    // One without an agent and a call starts with its first span.
    let chat = json!({"gen_ai.operation.name": "chat"});
    let idle = [
        span(2, 1, "chat", (7, 8), chat),
        span(1, 0, "x", (3, 9), json!({})),
    ];
    let idle = idle.map(|span| in_trace(span, 3));
    let runs = [run(1, 5, 6, "second"), idle, run(2, 1, 20, "first")];
    let traces = read(&export(&runs.concat())).unwrap();
    assert_eq!(steps_of(&traces[0]), ["1 first"]);
    assert!(traces[1].actions.is_err());
    assert_eq!(steps_of(&traces[2]), ["1 second"]);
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
fn calls_beside_agents_without_a_call_make_the_whole_trace_one_run() {
    let tool = |id, parent| call(id, parent, (id, id), &format!("t{id}"), json!({}));
    let root = span(1, 0, "task", (0, 99), json!({}));
    let turn = |id, name| named(id, 1, (id, id + 1), name);
    let spans = [root, turn(2, "ask"), tool(4, 1), turn(5, "ask"), tool(7, 1)];
    let trace = only(&export(&spans));
    assert_eq!(steps_of(&trace), ["1 t4", "2 t7"]);
    let found = spans_of(&trace);
    assert_eq!((found.has_agent, found.calls_outside), (false, 0));
    assert_eq!(names(&trace), [("gen_ai.agent.name", "ask")]);
    // These agents still say how the run ended.
    let mut failed = spans.clone();
    let error = json!({"key": "error.type", "value": {"stringValue": "openai.RateLimitError"}});
    failed[3]["attributes"].as_array_mut().unwrap().push(error);
    let reason = Some("openai.RateLimitError".to_owned());
    assert_eq!(
        only(&export(&failed)).actions,
        Err(TraceError::CutShort { reason })
    );
    // As soon as one of them called a tool, nobody knows who called the others.
    let traces = read(&export(&[&spans[..], &[tool(3, 2)]].concat())).unwrap();
    assert_eq!(traces.len(), 2);
    assert_eq!(steps_of(&traces[0]), ["1 t3"]);
    assert_eq!(traces[1].actions, Err(only_others(0, 2)));
    // The first run counts them for the file, with those of all traces.
    let other = [&spans[..], &[tool(3, 2)]].concat().into_iter();
    let other = other.map(|span| in_trace(span, 2));
    let both: Vec<Value> = [&spans[..], &[tool(3, 2)]]
        .concat()
        .into_iter()
        .chain(other)
        .collect();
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
    // Inside an agent, it is a step of that one, and the agent in it is a helper.
    let inside = [
        agent(1, 0, (0, 50)),
        tool(9, 1, "d"),
        chain(2, 1),
        node(4, 2),
        tool(5, 4, "a"),
        tool(6, 2, "b"),
    ];
    assert_eq!(found(&inside), [run("1 b 2 d", 1)]);

    // Around calls alone, it can be any step.
    let calls = [tool(4, 2, "a"), tool(5, 3, "b")];
    let below = [
        span(1, 0, "GET", (0, 50), json!({})),
        chain(2, 1),
        chain(3, 1),
    ];
    let trace = only(&export(&[&below[..], &calls].concat()));
    assert_eq!(steps_of(&trace), ["1 a", "2 b"]);
    assert!(!spans_of(&trace).has_agent);
    let trace = only(&export(
        &[&[chain(1, 0), chain(2, 1), chain(3, 1)], &calls[..]].concat(),
    ));
    assert_eq!(steps_of(&trace), ["1 a", "2 b"]);
    assert!(spans_of(&trace).has_agent);
}

#[test]
fn a_trace_that_lacks_spans_is_incomplete() {
    let tool = |id, parent, name| call(id, parent, (id, id), name, json!({}));
    // The agent never ended, so its span 7 is missing, but one of its helpers did.
    let unfinished = [
        tool(2, 7, "a"),
        agent(3, 2, (3, 5)),
        tool(4, 3, "b"),
        tool(6, 5, "c"),
    ];
    let trace = only(&export(&unfinished));
    assert_eq!(steps_of(&trace), ["1 a", "2 c"]);
    let spans = spans_of(&trace);
    assert!(spans.lacks_spans && !spans.has_agent);
    assert_eq!(spans.calls_of_subagents, 1);
    // A step between the agent and its call is missing.
    let gap = [agent(1, 0, (0, 9)), tool(2, 1, "a"), tool(4, 3, "b")];
    let trace = only(&export(&gap));
    assert_eq!(steps_of(&trace), ["1 a", "2 b"]);
    assert!(spans_of(&trace).lacks_spans && spans_of(&trace).has_agent);
    // The program that started the agent is not in the file.
    let trace = only(&export(&[agent(1, 8, (0, 9)), tool(2, 1, "a")]));
    assert!(spans_of(&trace).lacks_spans && spans_of(&trace).has_agent);
    // Some programs write the parent of the first span as zeros.
    let first = with(agent(1, 0, (0, 9)), "parentSpanId", "0000000000000000");
    for first in [agent(1, 0, (0, 9)), first] {
        let complete = only(&export(&[first, tool(2, 1, "a")]));
        let spans = spans_of(&complete);
        assert!(!spans.lacks_spans && !spans.lacks_ends && !spans.lacks_attributes);
    }
    // Parents in a circle lead nowhere.
    let trace = only(&export(&[
        tool(2, 3, "a"),
        tool(3, 2, "b"),
        tool(4, 4, "c"),
    ]));
    assert_eq!(steps_of(&trace).len(), 3);
    assert!(spans_of(&trace).lacks_spans);
    let step = |id, parent| span(id, parent, "step", (0, 9), json!({}));
    let trace = only(&export(&[step(2, 3), step(3, 2), tool(4, 2, "a")]));
    assert_eq!(steps_of(&trace), ["1 a"]);
    assert!(spans_of(&trace).lacks_spans);
}

#[test]
fn a_lost_span_changes_only_what_stands_below_it() {
    let tool = |id, parent| call(id, parent, (id, id), &format!("t{id}"), json!({}));
    let root = || span(1, 0, "eval", (0, 99), json!({}));
    let helper = |id, parent| named(id, parent, (0, 99), "helper");
    // The steps of each run, and how many calls belong to subagents and to nobody.
    let found = |spans: &[Value]| {
        let traces = read(&export(spans)).unwrap();
        assert!(traces.iter().all(|trace| spans_of(trace).lacks_spans));
        let sum = |of: fn(&Spans) -> usize| traces.iter().map(|t| of(spans_of(t))).sum::<usize>();
        let sums = (sum(|s| s.calls_of_subagents), sum(|s| s.calls_outside));
        let runs = traces
            .iter()
            .map(|trace| (steps_of(trace), spans_of(trace).has_agent));
        let runs = runs.map(|(steps, has_agent)| (steps.join(" "), has_agent));
        (runs.collect::<Vec<_>>(), sums)
    };
    let run = |steps: &str| (steps.to_owned(), true);
    // A program that is not in the file started the agent. A lost call can only be its own.
    let one = [agent(2, 70, (0, 99)), tool(3, 2), tool(4, 2), tool(5, 71)];
    assert_eq!(found(&one), (vec![run("1 t3 2 t4 3 t5")], (0, 0)));
    let below_root = [
        &[root()],
        &[with(one[0].clone(), "parentSpanId", id(1))],
        &one[1..],
    ];
    assert_eq!(
        found(&below_root.concat()),
        (vec![run("1 t3 2 t4 3 t5")], (0, 0))
    );
    // With two agents, nobody knows whose it is.
    let two = [
        agent(2, 1, (0, 50)),
        tool(3, 2),
        helper(4, 1),
        tool(5, 4),
        tool(6, 71),
    ];
    let expected = (vec![run("1 t3"), run("1 t5")], (0, 1));
    assert_eq!(found(&[&two[..], &[root()]].concat()), expected);
    // What they had in common is lost, which was a crew or something like it.
    let of_crew = (vec![("1 t3 2 t5 3 t6".to_owned(), false)], (0, 0));
    assert_eq!(found(&two), of_crew);
    // Everything stands below the first span of a trace, so what is cut off from an agent there is
    // its own call or its helper.
    let cut = [
        agent(1, 0, (0, 99)),
        tool(2, 1),
        tool(3, 71),
        helper(4, 72),
        tool(5, 4),
    ];
    assert_eq!(found(&cut), (vec![run("1 t2 2 t3")], (1, 0)));
    // The agent itself is missing, and its helper is not.
    let helped = [
        tool(3, 71),
        helper(4, 3),
        tool(5, 4),
        helper(6, 5),
        tool(7, 6),
    ];
    let expected = (vec![("1 t3".to_owned(), false)], (2, 0));
    assert_eq!(found(&helped), expected);
    assert_eq!(found(&[&helped[..], &[root()]].concat()), expected);
    // A tool of Claude Code that starts a subagent is not lost, but something below it is.
    let claude = |id, parent, tool: &str| {
        let fields = json!({"tool_name": tool});
        span(id, parent, "claude_code.tool", (id, id), fields)
    };
    let started = [claude(1, 0, "Agent"), claude(2, 71, "Read")];
    let expected = (vec![("1 Agent other".to_owned(), false)], (1, 0));
    assert_eq!(found(&started), expected);
    // What an agent lost can be the call that started a helper.
    let lost_call = [agent(1, 0, (0, 99)), helper(4, 71), tool(5, 4), tool(6, 4)];
    let trace = only(&export(&lost_call));
    assert_eq!(trace.actions, Err(only_others(2, 0)));
    // A graph with a call of its own is a helper as well.
    let graph = span(
        3,
        71,
        "x",
        (0, 99),
        json!({"openinference.span.kind": "CHAIN"}),
    );
    let of_graph = [
        agent(1, 0, (0, 99)),
        tool(2, 1),
        graph,
        helper(4, 3),
        tool(5, 4),
        tool(6, 3),
    ];
    assert_eq!(found(&of_graph), (vec![run("1 t2")], (2, 0)));
    // The missing agent beside another one, which gets the call, and beside two of them.
    let beside = [&helped[..], &[agent(8, 73, (0, 50)), tool(9, 8)]].concat();
    assert_eq!(found(&beside), (vec![run("1 t3 2 t9")], (2, 0)));
    let three = [&beside[..], &[agent(10, 74, (51, 99)), tool(11, 10)]].concat();
    assert_eq!(found(&three), (vec![run("1 t9"), run("1 t11")], (2, 1)));
}

#[test]
fn agents_below_a_lost_span_are_one_run_unless_something_else_started_them() {
    let tool = |id, parent| call(id, parent, (id, id), &format!("t{id}"), json!({}));
    let steps = |spans: &[Value]| {
        let traces = read(&export(spans)).unwrap();
        let runs = traces.iter().map(|trace| steps_of(trace).join(" "));
        runs.collect::<Vec<_>>()
    };
    let one = ["1 t3 2 t5"];
    let two = ["1 t3", "1 t5"];
    // The conversation can stand in the span of the agent or in one below it.
    let chat = |parent, name: &str, conversation: &str| {
        let fields = json!({"gen_ai.operation.name": "chat", name: conversation});
        span(parent + 10, parent, "chat", (parent, parent), fields)
    };
    let of = |parent, name: &str, talks: &[Value]| {
        let of_first = [agent(2, parent, (0, 50)), tool(3, 2)];
        let of_second = [named(4, parent, (51, 99), name), tool(5, 4)];
        [&of_first, &of_second, talks].concat()
    };
    let below = |parent, talks: &[Value]| of(parent, "tester", talks);
    let id = "gen_ai.conversation.id";
    assert_eq!(steps(&below(71, &[])), one);
    assert_eq!(steps(&below(71, &[chat(2, id, "x")])), one);
    let same = [chat(2, id, "x"), chat(4, "session.id", "x")];
    assert_eq!(steps(&below(71, &same)), one);
    let different = [chat(2, id, "x"), chat(4, id, "y")];
    assert_eq!(steps(&below(71, &different)), two);
    // The same agent is more likely there once more than twice in a crew. In one conversation, it
    // goes on.
    let again = |talks: &[Value]| steps(&of(71, "coder", talks));
    assert_eq!(again(&[]), two);
    assert_eq!(again(&[chat(2, id, "x")]), two);
    assert_eq!(again(&same), one);
    assert_eq!(again(&different), two);
    // The same if what stands around them is there, or if the trace started somewhere else.
    let root = span(1, 0, "GET /", (0, 99), json!({}));
    assert_eq!(steps(&below(1, slice::from_ref(&root))), two);
    assert_eq!(steps(&below(71, &[root])), two);
    // The flags say nothing about the parent, that it is of the same program or of another one.
    for (flags, expected) in [(1, &one[..]), (0x101, &one), (0x301, &two)] {
        let spans = below(71, &[]).into_iter();
        let spans: Vec<Value> = spans.map(|span| with(span, "flags", flags)).collect();
        assert_eq!(steps(&spans), expected, "{flags}");
    }
    // An outage ends only the run that it was in.
    let fields = json!({"gen_ai.operation.name": "invoke_agent", id: "y",
        "error.type": "openai.RateLimitError"});
    let failed = [span(4, 71, "invoke_agent", (51, 99), fields), tool(5, 4)];
    let first = below(71, &[chat(2, id, "x")]);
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
        let traces = read(&export(&spans.concat())).unwrap();
        let runs = traces.iter().map(|trace| match &trace.actions {
            Ok(actions) => steps(actions).join(" "),
            Err(_) => "failed".to_owned(),
        });
        let outside = traces.iter().map(|t| spans_of(t).calls_outside);
        (runs.collect::<Vec<_>>(), outside.sum::<usize>())
    };
    let runs = |steps: &[&str]| (steps.iter().map(|&s| s.to_owned()).collect(), 0);
    let job = [span(1, 0, "nightly job", (0, 99), json!({}))];
    let marked = [chain(1, 0, (0, 99))];
    let (one, two) = (graph(10, "x"), graph(20, "y"));
    let apart = runs(&["1 t13", "1 t23"]);
    for around in [&job[..], &marked, &[]] {
        assert_eq!(found(&[around, &one, &two]), apart);
        assert_eq!(
            found(&[around, &one, &graph(20, "x")]),
            runs(&["1 t13 2 t23"])
        );
        // Two of the three belong together.
        let three = [around, &one, &two, &graph(30, "x")];
        assert_eq!(found(&three), runs(&["1 t13 2 t33", "1 t23"]));
        // The nodes of a graph can be marked as agents.
        let nodes = [(14, 10, "x"), (24, 20, "y")]
            .map(|(id, parent, name)| and(named(id, parent, (id, id), "node"), session, name));
        assert_eq!(found(&[around, &one, &two, &nodes]), apart);
        // A server does not know the conversation, and these calls are not linked to it.
        let of_server = call(
            40,
            1,
            (15, 15),
            "a",
            json!({"mcp.method.name": "tools/call"}),
        );
        let of_server = [with(of_server, "kind", 2)];
        assert_eq!(
            found(&[around, &one, &two, &of_server]),
            (apart.0.clone(), 1)
        );
    }
    // A graph that ended before its first node is there as well, beside one that has nodes.
    let node = [
        and(named(14, 10, (14, 15), "node"), session, "x"),
        and(tool(15, 14), session, "x"),
    ];
    assert_eq!(
        found(&[&job, &one, &node, &two[..3]]),
        runs(&["1 t13 2 t15", "failed"])
    );
    // The same if all it did was one question, and a server started both.
    let server = [with(job[0].clone(), "kind", 2)];
    assert_eq!(
        found(&[&server, &one, &two[2..3]]),
        runs(&["1 t13", "failed"])
    );
    let traces = read(&export(&[&job[..], &one, &two].concat())).unwrap();
    let conversations = traces.iter().map(|t| spans_of(t).conversation.as_deref());
    assert!(conversations.eq([Some("x"), Some("y")]));
    assert!(traces.iter().all(|trace| !spans_of(trace).has_agent));
    // What asks a model or calls a tool around them does its own work, and they are its helpers.
    let joined = runs(&["1 t13 2 t23"]);
    assert_eq!(found(&[&marked, &one, &two, &[model(2, 1)]]), joined);
    assert_eq!(
        found(&[&job, &one, &two, &[tool(2, 1)]]),
        runs(&["1 t2 2 t13 3 t23"])
    );
    // So is one that stands inside another conversation.
    let inside = two.clone().map(|span| match span["parentSpanId"] == id(1) {
        true => with(span, "parentSpanId", id(10)),
        false => span,
    });
    assert_eq!(found(&[&job, &one, &inside]), joined);
    // Two libraries can have two names for the same conversation.
    let renamed = two.clone().map(|mut span| {
        span["attributes"].as_array_mut().unwrap().pop();
        and(span, "gen_ai.conversation.id", "y")
    });
    assert_eq!(found(&[&job, &one, &renamed]), joined);
    // Agents inside a chain are one run, whatever they call their conversations.
    let agents = [(10, "x"), (20, "y")].map(|(id, name)| {
        let agent = and(agent(id, 1, (id, id + 9)), session, name);
        [agent, tool(id + 3, id)]
    });
    assert_eq!(found(&[&marked, &agents.concat()]), joined);
    assert_eq!(found(&[&job, &agents.concat()]), apart);
    // A session of Codex has one name in two attributes, and can start others below it.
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
    let helper = [turn(15, 10, "z"), tool(16, 15)];
    let helped = runs(&["1 t13 2 t16", "1 t23"]);
    assert_eq!(found(&[&job, &one, &two, &helper]), helped);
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
    let ends = |spans: &[Value]| {
        let trace = only(&export(spans));
        assert!(!trace.origin.says_end);
        trace.actions.is_ok()
    };
    let graph = |error: &str| [web.clone(), step(2, 1, (1, 20), error), tool(3, 2)];
    assert!(ends(&graph("")));
    assert!(ends(&graph("ValueError")));
    assert!(!ends(&graph(limit)));
    // Whatever stands around the graph was lost, or the graph itself was.
    assert!(!ends(&graph(limit)[1..]));
    let steps = |first: &str, last: &str| {
        [
            step(2, 70, (1, 4), first),
            tool(3, 2),
            step(5, 70, (5, 9), last),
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
    // An agent says itself how it ended, also if a span between it and the step was lost.
    let of_agent = [
        span(1, 0, "x", (0, 50), json!({})),
        agent(2, 1, (0, 50)),
        tool(3, 2),
        step(4, 70, (40, 50), limit),
    ];
    let trace = only(&export(&of_agent));
    assert!(trace.origin.says_end && trace.actions.is_ok());
    // One that has not ended leaves the run open.
    let open = with(step(2, 1, (1, 20), ""), "endTimeUnixNano", "0");
    let trace = only(&export(&[web.clone(), open, tool(3, 2)]));
    assert!(spans_of(&trace).lacks_ends);
}

#[test]
fn spans_without_an_end_or_with_lost_attributes_are_noticed() {
    let of = |agent: Value, tool: Value| {
        let trace = only(&export(&[agent, tool]));
        let spans = spans_of(&trace);
        (spans.lacks_ends, spans.lacks_attributes)
    };
    let (top, tool) = (agent(1, 0, (0, 9)), call(2, 1, (1, 2), "a", json!({})));
    assert_eq!(of(top.clone(), tool.clone()), (false, false));
    for none in [json!("0"), json!(0), json!(""), Value::Null] {
        let open = |span: &Value| with(span.clone(), "endTimeUnixNano", none.clone());
        assert_eq!(of(open(&top), tool.clone()), (true, false));
        assert_eq!(of(top.clone(), open(&tool)), (true, false));
    }
    let lost = |span: &Value| with(span.clone(), "droppedAttributesCount", 3);
    let as_text = with(top.clone(), "droppedAttributesCount", "3");
    assert_eq!(of(as_text, tool.clone()), (false, true));
    assert_eq!(of(lost(&top), tool.clone()), (false, true));
    assert_eq!(of(top.clone(), lost(&tool)), (false, true));
    for zero in [json!(0), json!("0")] {
        let none = |span: &Value| with(span.clone(), "droppedAttributesCount", zero.clone());
        assert_eq!(of(none(&top), none(&tool)), (false, false), "{zero}");
    }
    // Any other span can have been a call or an agent, but not one that is known to ask a model.
    let other = |fields: Value| {
        let other = span(3, 1, "execute_tool edit", (3, 4), fields);
        let trace = only(&export(&[top.clone(), tool.clone(), lost(&other)]));
        spans_of(&trace).lacks_attributes
    };
    assert!(other(json!({"x": "y"})));
    assert!(!other(json!({"gen_ai.operation.name": "chat"})));
    let agent = lost(&span(1, 0, "invoke_agent", (0, 9), json!({})));
    assert_eq!(of(agent, tool.clone()), (false, true));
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
    assert!(spans_of(&open).lacks_ends && !spans_of(&open).lacks_attributes);
    let lost = with_large("droppedAttributesCount");
    assert!(spans_of(&lost).lacks_attributes && !spans_of(&lost).lacks_ends);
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
    // Nothing says when an agent without an end stopped.
    let without_end = of(2, 1, "invoke_agent", (0, 1), "_OTHER");
    let without_end = with(without_end, "endTimeUnixNano", "0");
    let open = [
        of(1, 0, "invoke_workflow", (0, 9), ""),
        with(without_end, "droppedAttributesCount", 1),
        tool(3, 2, 1),
        agent(4, 1, (4, 8)),
    ];
    assert_eq!(ended(&open), Ok((1, false)));
    let trace = only(&export(&open));
    let spans = spans_of(&trace);
    assert!(spans.lacks_ends && spans.lacks_attributes);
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
    let problem = only(&export(&spans)).actions.unwrap_err().to_string();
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
fn a_trace_without_a_call_is_a_failed_run_if_an_agent_can_have_made_it() {
    let step = |id, parent, name: &str, fields: Value| span(id, parent, name, (1, 2), fields);
    let run = [
        step(1, 0, "x", json!({})),
        call(2, 1, (1, 2), "a", json!({})),
    ];
    let run = run.map(|span| in_trace(span, 2));
    // How many runs a file has that holds these spans beside that run, which stays readable.
    let count = |spans: &[Value]| {
        let traces = read(&export(&[&run, spans].concat())).unwrap();
        let (good, failed): (Vec<_>, Vec<_>) = traces.iter().partition(|t| t.actions.is_ok());
        assert_eq!(good.len(), 1);
        for trace in &failed {
            let problem = trace.actions.as_ref().unwrap_err();
            assert!(matches!(problem, TraceError::NoToolSpans { .. }));
        }
        traces.len()
    };
    let root = step(1, 0, "x", json!({}));
    for (name, fields) in [
        ("x", json!({"gen_ai.operation.name": "chat"})),
        ("x", json!({"openinference.span.kind": "LLM"})),
        ("x", json!({"gen_ai.operation.name": "llm_call"})),
        ("claude_code.llm_request", json!({})),
        ("session_task.turn", json!({})),
        // One of these can be the call of a tool.
        ("x", json!({"gen_ai.operation.name": "use_tool"})),
        ("x", json!({"gen_ai.operation.name": "use a tool"})),
    ] {
        let below = step(2, 1, name, fields.clone());
        assert_eq!(count(&[root.clone(), below.clone()]), 2, "{name} {fields}");
        // The span above may never have been written.
        assert_eq!(count(&[below]), 2, "{name} {fields}");
    }
    // So can agents be whose crew was lost, and they are one run.
    let crew = [agent(2, 9, (1, 2)), named(3, 9, (1, 2), "tester")];
    assert_eq!(count(&crew), 2);
    // These say nothing about an agent. A program that asks a model without a span around it would
    // not write one around the calls of its tools either.
    for fields in [
        json!({}),
        json!({"gen_ai.operation.name": "embeddings"}),
        json!({"gen_ai.operation.name": "chat"}),
    ] {
        let alone = step(1, 0, "POST", fields.clone());
        let below = step(2, 1, "POST", json!({}));
        assert_eq!(count(&[alone, below]), 1, "{fields}");
    }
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
    let conversations = (2..MANY).map(|id| {
        let is_first = id % 100 == 2;
        let call = call(
            id,
            if is_first { 1 } else { id - 1 },
            (id, id),
            "read_file",
            json!({}),
        );
        match is_first {
            true => and(call, "session.id", &id.to_string()),
            false => call,
        }
    });
    let conversations = Vec::from_iter(conversations.rev());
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
    for text in [
        one_by_one(below_long("x")),
        one_by_one(below_long("_")),
        same_library,
    ] {
        let start = Instant::now();
        assert_eq!(read(&text).unwrap().len(), 1);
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
        (below(1, "agent run"), 1),
        (below(1, "claude_code.tool"), 1),
        (below(2, "agent run"), 1),
        (below(2, "claude_code.tool"), 1),
    ] {
        let text = one_by_one(spans);
        let start = Instant::now();
        assert_eq!(read(&text).unwrap().len(), runs);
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
    assert_eq!(versions.len(), 15);
    for version in versions {
        assert!(docs.contains(&format!("\n| {version}")), "{version}");
    }
}

/// One span of a random trace: its parent, what it is, and when it began and ended.
#[derive(Debug, Clone, Copy)]
struct Step {
    parent: Option<usize>,
    kind: Kind,
    /// Whether it has the other name, if it is an agent.
    is_tester: bool,
    /// Which of two conversations it names.
    conversation: Option<bool>,
    is_lost: bool,
    start: u64,
    lasts: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Agent,
    Runner,
    /// Of OpenInference, which is a runner at the top of a trace or around agents.
    Chain,
    Call,
    Model,
    Other,
}

fn step(before: usize) -> impl Strategy<Value = Step> {
    let kinds = [
        (3, Kind::Agent),
        (1, Kind::Runner),
        (2, Kind::Chain),
        (5, Kind::Call),
        (1, Kind::Model),
        (1, Kind::Other),
    ];
    let kinds = kinds.map(|(weight, kind)| (weight, Just(kind)));
    let kind = prop::strategy::Union::new_weighted(kinds.to_vec());
    let parent = prop::option::weighted(0.8, any::<prop::sample::Index>());
    let conversation = prop::option::weighted(0.1, any::<bool>());
    let names = (any::<bool>(), conversation);
    let is_lost = prop::bool::weighted(0.15);
    (parent, kind, names, is_lost, 0..20_u64, 0..4_u64).prop_map(
        move |(parent, kind, (is_tester, conversation), is_lost, start, lasts)| Step {
            parent: parent.filter(|_| before > 0).map(|at| at.index(before)),
            kind,
            is_tester,
            conversation,
            is_lost,
            start,
            lasts,
        },
    )
}

/// The steps of a trace. In a sound one, the first step stands above all others, and none is lost.
/// In that of a job, all that stands right below the first step names a conversation.
fn steps_of_trace() -> impl Strategy<Value = Vec<Step>> {
    let all: Vec<_> = (0..14).map(step).collect();
    let is_sound = any::<bool>();
    let is_job = prop::bool::weighted(0.3);
    (all, 1..14_usize, is_sound, is_job).prop_map(|(mut steps, count, is_sound, is_job)| {
        steps.truncate(count);
        for (at, step) in steps.iter_mut().enumerate().filter(|_| is_job) {
            if at == 0 {
                step.conversation = None;
            } else if step.parent.is_none_or(|parent| parent == 0) {
                step.conversation = step.conversation.or(Some(step.is_tester));
            }
            let is_agent = matches!(step.kind, Kind::Agent | Kind::Runner);
            if is_agent && (at == 0 || step.conversation.is_some()) {
                step.kind = Kind::Chain;
            }
        }
        for (at, step) in steps.iter_mut().enumerate().filter(|_| is_sound) {
            step.is_lost = false;
            step.parent = step.parent.or((at > 0).then_some(0));
        }
        steps
    })
}

/// The calls of a run in order, how many its subagents made, how many ran at the same time as
/// another one or stand below one, and whether an agent stands around it.
type Found = (Vec<String>, usize, [usize; 2], bool);

/// A slow and simple way to say whose work each span of a trace is.
struct Reference {
    steps: Vec<Step>,
    /// The steps that are in the file, in its order.
    kept: Vec<usize>,
    /// Whether each conversation is a run.
    is_split: bool,
}

impl Reference {
    fn new(steps: Vec<Step>, kept: Vec<usize>) -> Self {
        let is_split = false;
        let mut reference = Self {
            steps,
            kept,
            is_split,
        };
        reference.is_split = reference.holds_conversations();
        reference
    }

    /// Whether all the work in the trace belongs to one of two conversations, and no agent around
    /// them.
    fn holds_conversations(&self) -> bool {
        let is_first = |at: &usize| self.starts_conversation(*at);
        let first: Vec<usize> = self.kept.iter().copied().filter(is_first).collect();
        let names: BTreeSet<_> = first.iter().map(|at| self.conversation(*at)).collect();
        let is_agent = |at: usize| self.is(at, Kind::Agent) || self.is(at, Kind::Runner);
        let does_work = |at: &&usize| {
            self.is(**at, Kind::Agent) || self.is(**at, Kind::Call) || self.asks(**at)
        };
        let mut work = self.kept.iter().filter(does_work);
        names.len() == 2
            && !first.iter().any(|at| is_agent(*at))
            && work.all(|at| self.conversation(*at).is_some())
    }

    /// Whether this span names a conversation, and none above it does.
    fn starts_conversation(&self, at: usize) -> bool {
        let names = |at: &usize| self.steps[*at].conversation.is_some();
        names(&at) && !self.way_to_root(at)[1..].iter().any(names)
    }

    /// The conversation that the topmost span above this one names.
    fn conversation(&self, at: usize) -> Option<bool> {
        let way = self.way_to_root(at);
        way.iter().rev().find_map(|at| self.steps[*at].conversation)
    }

    /// Whether a model was asked, by something that is there as well.
    fn asks(&self, at: usize) -> bool {
        self.is(at, Kind::Model) && self.steps[at].parent.is_some()
    }

    /// Whether this chain can be more than a step. The job around several runs is not.
    fn is_chain(&self, at: usize) -> bool {
        let is_job = self.is_split && self.conversation(at).is_none();
        self.is(at, Kind::Chain) && !is_job
    }

    fn is(&self, at: usize, kind: Kind) -> bool {
        self.steps[at].kind == kind
    }

    /// Whether the span itself says that it is an agent.
    fn is_marked(&self, at: usize) -> bool {
        let is_first = self.is_chain(at) && self.steps[at].parent.is_none();
        self.is(at, Kind::Agent) || self.is(at, Kind::Runner) || is_first
    }

    /// The same for a chain that stands around agents, but not inside one.
    fn is_agent(&self, at: usize) -> bool {
        let is_known = |at: &usize| self.is_agent(*at) || self.is(*at, Kind::Call);
        let is_inside = || {
            let (way, _) = self.way_up(at);
            let around = way[1..].iter().copied().find(is_known);
            around.is_some_and(|around| self.is_agent(around))
        };
        let holds_agents = || self.inside(at).iter().any(|at| self.is_marked(*at));
        self.is_marked(at) || (self.is_chain(at) && holds_agents() && !is_inside())
    }

    /// The spans below this one that no agent or call in between separates from it.
    fn inside(&self, outer: usize) -> Vec<usize> {
        let is_inside = |at: &usize| {
            let (way, _) = self.way_up(*at);
            let mut above = way[1..].iter().take_while(|at| **at != outer);
            let is_free = above.all(|at| !self.is_marked(*at) && !self.is(*at, Kind::Call));
            way[1..].contains(&outer) && is_free
        };
        self.kept.iter().copied().filter(is_inside).collect()
    }

    /// The spans from this one up, and whether the one above them is missing.
    fn way_up(&self, at: usize) -> (Vec<usize>, bool) {
        let up = std::iter::successors(Some(at), |at| self.steps[*at].parent);
        let way: Vec<usize> = up.take_while(|at| !self.steps[*at].is_lost).collect();
        let is_cut = self.steps[way[way.len() - 1]].parent.is_some();
        (way, is_cut)
    }

    /// The spans from this one up. Across one that is missing, the only first span comes next.
    fn way_to_root(&self, at: usize) -> Vec<usize> {
        let (mut way, is_cut) = self.way_up(at);
        let roots = self.roots();
        way.extend(roots.first().filter(|_| is_cut && roots.len() == 1));
        way
    }

    /// Whether what stands right inside an agent are other agents, but no calls.
    fn is_only_around(&self, agent: usize) -> bool {
        let inside = self.inside(agent);
        inside.iter().any(|at| self.is_marked(*at))
            && !inside.iter().any(|at| self.is(*at, Kind::Call))
    }

    /// Whether a model was asked inside this call, and another tool was called there.
    fn starts_agent(&self, call: usize) -> bool {
        let inside = self.inside(call);
        let holds = |kind| inside.iter().any(|at| self.is(*at, kind));
        self.is(call, Kind::Call) && holds(Kind::Call) && holds(Kind::Model)
    }

    /// Whether this span is a call, or an agent that did not only start others.
    fn works(&self, at: usize) -> bool {
        self.is(at, Kind::Call) || (self.is(at, Kind::Agent) && !self.is_only_around(at))
    }

    /// The topmost agent of a span, if no call stands above it, and whether a subagent did the
    /// work.
    fn owner(&self, at: usize) -> (Option<usize>, bool) {
        let way = self.way_to_root(at);
        let is_chosen = way[1..].iter().any(|at| self.starts_agent(*at));
        let Some(top) = way.iter().rposition(|at| self.is_agent(*at)) else {
            return (None, is_chosen);
        };
        if way[top + 1..].iter().any(|at| self.is(*at, Kind::Call)) {
            return (None, true);
        }
        let is_below_work = |at: usize| way[at + 1..=top].iter().any(|at| self.works(*at));
        let is_helped = (0..top).any(|at| self.is_agent(way[at]) && is_below_work(at));
        (Some(way[top]), is_helped || is_chosen)
    }

    /// Whether what stands around this span is another call, and no agent.
    fn is_nested(&self, at: usize) -> bool {
        let way = self.way_to_root(at);
        let is_around = |at: &&usize| self.is_agent(**at) || self.is(**at, Kind::Call);
        let around = way[1..].iter().find(is_around);
        around.is_some_and(|at| self.is(*at, Kind::Call))
    }

    /// The first span of the conversation of this one, if that is a run.
    fn session(&self, at: usize) -> Option<usize> {
        let conversation = self.conversation(at).filter(|_| self.is_split)?;
        let is_of_it = |at: &usize| self.conversation(*at) == Some(conversation);
        let mut kept = self.kept.iter().copied().filter(is_of_it);
        kept.find(|at| self.starts_conversation(*at))
    }

    /// The runs, and how many calls were made by nobody.
    fn runs(&self) -> (Vec<Found>, usize) {
        let has_agent = |session: &usize| {
            let mut spans = self.kept.iter();
            spans.any(|at| self.session(*at) == Some(*session) && self.owner(*at).0.is_some())
        };
        let (runs, outside) = self.runs_of(|at| {
            let session = || self.session(at).filter(|session| !has_agent(session));
            self.owner(at).0.or_else(session)
        });
        // If no agent called a tool, but somebody did, the trace is one run, or one for each
        // conversation.
        let is_beside = outside > 0 && runs.iter().all(|(own, ..)| own.is_empty());
        let is_crew = runs.iter().all(|(.., has_agent)| *has_agent) && self.are_of_lost();
        let whole = self.runs_of(|at| self.session(at));
        match (is_beside || is_crew) && !whole.0.is_empty() {
            true => whole,
            false => (runs, outside),
        }
    }

    /// Whether these are different agents or one conversation right below the same lost span, and
    /// nothing says that anything stood around it.
    fn are_of_lost(&self) -> bool {
        let is_top = |at: &usize| self.owner(*at).0 == Some(*at);
        let agents: Vec<usize> = self.kept.iter().copied().filter(is_top).collect();
        let parents: BTreeSet<_> = agents.iter().map(|at| self.steps[*at].parent).collect();
        let is_lost = |parent: &Option<usize>| parent.is_some_and(|at| self.steps[at].is_lost);
        let name = |at: &usize| {
            self.is(*at, Kind::Agent)
                .then_some(self.steps[*at].is_tester)
        };
        let names: BTreeSet<_> = agents.iter().map(name).collect();
        let talk = |agent: &usize| {
            let mut own = self
                .kept
                .iter()
                .filter(|at| self.owner(**at) == (Some(*agent), false));
            own.find_map(|at| self.steps[*at].conversation)
        };
        let talks: BTreeSet<_> = agents.iter().map(talk).collect();
        let known = talks.iter().flatten().count();
        agents.len() > 1
            && self.roots().len() != 1
            && parents.len() == 1
            && parents.iter().all(is_lost)
            && known < 2
            && (names.len() > 1 || !talks.contains(&None))
    }

    /// The spans in the file that have no parent.
    fn roots(&self) -> Vec<usize> {
        let is_root = |at: &usize| self.steps[*at].parent.is_none();
        self.kept.iter().copied().filter(is_root).collect()
    }

    /// The runs if each span belongs to that of the span that is given for it.
    fn runs_of(&self, first: impl Fn(usize) -> Option<usize>) -> (Vec<Found>, usize) {
        let of_runs = self
            .kept
            .iter()
            .copied()
            .filter(|at| first(*at) == Some(*at));
        let mut keys: Vec<Option<usize>> = of_runs.map(Some).collect();
        if keys.is_empty() {
            keys.push(None);
        }
        let mut runs = vec![(Vec::new(), 0); keys.len()];
        let mut outside = 0;
        for at in self
            .kept
            .iter()
            .copied()
            .filter(|at| self.is(*at, Kind::Call))
        {
            let is_helped = self.owner(at).1;
            let run = keys.iter().position(|key| *key == first(at));
            let is_lost = self.way_up(at).1;
            match run.or((is_lost && keys.len() == 1).then_some(0)) {
                _ if is_helped => runs[run.unwrap_or(0)].1 += 1,
                Some(run) => runs[run].0.push(at),
                None => outside += 1,
            }
        }
        let runs = runs.into_iter().zip(keys);
        let is_work = |at: usize| !self.owner(at).1 && (self.is_agent(at) || self.asks(at));
        let runs = runs.filter(|((own, helped), key)| {
            let mut spans = self.kept.iter().filter(|at| first(**at) == *key);
            spans.any(|at| is_work(*at)) || !own.is_empty() || *helped > 0
        });
        let runs = runs.map(|(run, key)| (run, key.filter(|at| self.is_agent(*at))));
        let runs = runs.map(|((mut own, helped), agent)| {
            own.sort_by_key(|at| self.steps[*at].start);
            let overlaps = own.iter().filter(|one| {
                own.iter().any(|other| {
                    let (a, b) = (self.steps[**one], self.steps[*other]);
                    let meet = a.start < b.start + b.lasts && b.start < a.start + a.lasts;
                    *one != other && (meet || a.start == b.start)
                })
            });
            let overlaps = overlaps.count();
            let nested = own.iter().filter(|at| self.is_nested(**at)).count();
            let own = own.iter().map(|at| format!("t{at}")).collect();
            (own, helped, [overlaps, nested], agent.is_some())
        });
        (runs.collect(), outside)
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    /// Compares the runs of a trace, from which spans can be missing, with a simple way to find
    /// them.
    #[test]
    fn runs_are_found_whatever_the_order_of_the_file(
        steps in steps_of_trace(),
        order in any::<prop::sample::Index>(),
        lines in 1..4_usize,
    ) {
        let mut kept: Vec<usize> = (0..steps.len()).filter(|at| !steps[*at].is_lost).collect();
        prop_assume!(!kept.is_empty());
        let shift = order.index(kept.len());
        kept.rotate_left(shift);
        let spans = kept.iter().map(|at| {
            let step = steps[*at];
            let id = *at as u64 + 1;
            let parent = step.parent.map_or(0, |parent| parent as u64 + 1);
            let times = (step.start, step.start + step.lasts);
            let span = match step.kind {
                Kind::Agent if step.is_tester => named(id, parent, times, "tester"),
                Kind::Agent => agent(id, parent, times),
                Kind::Runner => {
                    let fields = json!({"gen_ai.operation.name": "invoke_workflow"});
                    span(id, parent, "x", times, fields)
                }
                Kind::Chain => {
                    span(id, parent, "x", times, json!({"openinference.span.kind": "CHAIN"}))
                }
                Kind::Call => call(id, parent, times, &format!("t{at}"), json!({})),
                Kind::Model => span(id, parent, "x", times, json!({"gen_ai.operation.name": "chat"})),
                Kind::Other => span(id, parent, "x", times, json!({})),
            };
            match step.conversation {
                Some(name) => and(span, "session.id", &name.to_string()),
                None => span,
            }
        });
        let spans: Vec<Value> = spans.collect();
        let text: Vec<String> = spans.chunks(spans.len().div_ceil(lines)).map(export).collect();
        let reference = Reference::new(steps, kept);
        let (mut expected, outside) = reference.runs();
        expected.sort();

        let Ok(traces) = read(&text.join("\n")) else {
            prop_assert_eq!(expected, []);
            return Ok(());
        };
        let found = traces.iter().map(|trace| {
            let own = trace.actions.iter().flat_map(|actions| &actions.tools);
            let own: Vec<String> = own.map(|(_, tool)| tool.clone()).collect();
            let spans = spans_of(trace);
            let together = [spans.overlapping_calls, spans.nested_calls];
            (own, spans.calls_of_subagents, together, spans.has_agent)
        });
        let mut found: Vec<_> = found.collect();
        found.sort();
        prop_assert_eq!(found, expected);
        let of_nobody: Vec<usize> = traces.iter().map(|t| spans_of(t).calls_outside).collect();
        prop_assert_eq!(of_nobody[0], outside);
        prop_assert!(of_nobody[1..].iter().all(|calls| *calls == 0));
        let is_cut = reference.kept.iter().any(|at| reference.way_up(*at).1);
        prop_assert!(traces.iter().all(|trace| spans_of(trace).lacks_spans == is_cut));
    }
}
