//! What each trace format says the agent did.

use halbrand_traces::{harbor, mini_swe_agent, openhands, read_trace, Actions, TraceError};
use proptest::prelude::*;
use serde_json::{json, Value};

fn steps(actions: &Actions) -> Vec<(u32, &str)> {
    let shared = actions.shared.iter();
    shared
        .map(|(step, action)| (*step, action.as_str()))
        .collect()
}

fn tools(actions: &Actions) -> Vec<&str> {
    actions
        .tools
        .iter()
        .map(|(_, name)| name.as_str())
        .collect()
}

fn openhands_call(name: &str, arguments: &Value) -> Value {
    json!({"id": name, "function": {"name": name, "arguments": arguments.to_string()}})
}

fn openhands_message(name: &str, arguments: &Value) -> Value {
    json!({
        "role": "assistant",
        "content": [{"type": "text", "text": "private reasoning"}],
        "tool_calls": [openhands_call(name, arguments)],
    })
}

fn bash(command: &str) -> Value {
    json!({"role": "assistant", "content": format!("THOUGHT: private\n\n```bash\n{command}\n```")})
}

fn harbor_log(harness: &str, calls: &[(&str, Value)]) -> Value {
    let calls = calls.iter().map(|(name, arguments)| {
        let call = json!({"function_name": name, "arguments": arguments});
        json!({"source": "agent", "message": "private", "tool_calls": [call]})
    });
    let mut steps = vec![json!({"source": "user", "message": "private task"})];
    steps.extend(calls);
    json!({"schema_version": "ATIF-v1.7", "agent": {"name": harness}, "steps": steps})
}

#[test]
fn openhands_messages() {
    let trace = json!([
        {"role": "system", "content": "s"},
        openhands_message("think", &json!({"thought": "private"})),
        openhands_message("str_replace_editor", &json!({"command": "view", "path": "/secret"})),
        {"role": "tool", "content": "private output"},
        openhands_message("execute_bash", &json!({"command": "grep secret -r ."})),
        openhands_message("str_replace_editor", &json!({"command": "str_replace"})),
        openhands_message("execute_bash", &json!({"command": "pytest", "is_input": "true"})),
        openhands_message("execute_ipython_cell", &json!({"code": "1"})),
        openhands_message("finish", &json!({"message": "done"})),
    ]);
    let actions = openhands(&trace).unwrap();
    assert_eq!(
        steps(&actions),
        [
            (2, "read"),
            (3, "search"),
            (4, "edit"),
            (5, "other"),
            (6, "run")
        ]
    );
    assert_eq!(tools(&actions)[..2], ["think", "str_replace_editor"]);
    assert_eq!(actions.requests, 7);
    let stored = serde_json::to_string(&actions).unwrap();
    assert!(!stored.contains("secret") && !stored.contains("private"));
}

#[test]
fn openhands_event_logs_match_message_lists() {
    // One reply made two calls here. Each has an action event, then its result.
    let calls = json!([
        openhands_call("str_replace_editor", &json!({"command": "view"})),
        openhands_call(
            "execute_bash",
            &json!({"command": "pytest", "is_input": "false"})
        ),
    ]);
    let reply = json!({"choices": [{"message": {"tool_calls": calls}}]});
    let mut log = vec![json!({"source": "user", "action": "message"})];
    for name in ["str_replace_editor", "execute_bash"] {
        let made = json!({"tool_call_id": name, "model_response": reply});
        log.push(json!({"action": "x", "tool_call_metadata": made}));
        log.push(json!({"observation": "x", "tool_call_metadata": made}));
    }
    let actions = openhands(&Value::Array(log)).unwrap();
    assert_eq!(steps(&actions), [(1, "read"), (2, "test")]);
    let messages = json!([{"role": "assistant", "tool_calls": calls}]);
    assert_eq!(actions, openhands(&messages).unwrap());
}

#[test]
fn openhands_arguments_that_cannot_be_read_count_as_none() {
    let call = json!({"function": {"name": "execute_bash", "arguments": "{\"command\": \"pyt"}});
    let trace = json!([{"role": "assistant", "tool_calls": [call]}]);
    assert_eq!(steps(&openhands(&trace).unwrap()), [(1, "other")]);
}

#[test]
fn openhands_traces_without_commands_are_refused() {
    // Some published runs replaced every action with this placeholder.
    let trace = json!([
        {"role": "assistant", "content": "Action: unknown"},
        {"role": "assistant", "content": "[terminal] [{'text': 'output'}]"},
    ]);
    assert_eq!(read_trace(&trace), Err(TraceError::ActionsNotRecorded));
}

#[test]
fn mini_swe_agent_messages() {
    let two = ["ls", "cat a"].map(|c| bash(c)["content"].as_str().unwrap().to_owned());
    let trace = json!({
        "info": {"exit_status": "Submitted"},
        "messages": [
            {"role": "system", "content": "s"},
            bash("ls"),
            {"role": "assistant", "content": "no command at all"},
            {"role": "assistant", "content": two.concat()},
            {"role": "assistant", "content": [{"type": "text", "text": bash("pytest")["content"]}]},
            bash("echo COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT && git add -A"),
        ],
    });
    let actions = mini_swe_agent(&trace).unwrap();
    assert_eq!(steps(&actions), [(1, "read"), (2, "test")]);
    assert_eq!(tools(&actions), ["bash", "bash"]);
    assert_eq!(actions.requests, 5);
}

#[test]
fn harbor_logs_of_each_harness() {
    let submit = "echo COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT && git diff";
    let mini = ["grep -r x .", "sed -i s/a/b/ f", submit].map(|c| ("bash", json!({"command": c})));
    let actions = harbor(&harbor_log("mini-swe-agent", &mini)).unwrap();
    assert_eq!(steps(&actions), [(1, "search"), (2, "edit")]);
    assert_eq!(actions.requests, 3);

    let sdk = [
        (
            "terminal",
            json!({"command": "pytest -q", "is_input": false}),
        ),
        ("terminal", json!({"command": "y", "is_input": true})),
        ("file_editor", json!({"command": "view"})),
        ("file_editor", json!({"command": "str_replace"})),
        ("task_tracker", json!({"command": "plan"})),
        ("invoke_skill", json!({"name": "x"})),
        ("finish", json!({"message": "private"})),
    ];
    let actions = harbor(&harbor_log("openhands-sdk", &sdk)).unwrap();
    assert_eq!(
        steps(&actions),
        [
            (1, "test"),
            (2, "other"),
            (3, "read"),
            (4, "edit"),
            (6, "other")
        ]
    );

    let used = [
        "read",
        "list",
        "grep",
        "glob",
        "edit",
        "write",
        "patch",
        "todowrite",
        "webfetch",
    ];
    let mut calls: Vec<_> = used.map(|name| (name, json!({}))).into();
    calls.push(("shell", json!({"command": "python x.py"})));
    for harness in ["opencode", "opencode-v2"] {
        let actions = harbor(&harbor_log(harness, &calls)).unwrap();
        let kinds: Vec<_> = steps(&actions).into_iter().map(|(_, kind)| kind).collect();
        assert_eq!(
            kinds,
            ["read", "read", "search", "search", "edit", "edit", "edit", "other", "run"]
        );
    }
}

#[test]
fn harbor_steps_repeated_from_an_earlier_log_are_not_counted_twice() {
    let mut log = harbor_log(
        "mini-swe-agent",
        &["ls", "ls"].map(|c| ("bash", json!({"command": c}))),
    );
    log["steps"][1]["is_copied_context"] = json!(true);
    log["steps"][2]["is_copied_context"] = json!(false);
    assert_eq!(harbor(&log).unwrap().tools.len(), 1);
}

#[test]
fn an_agent_that_only_talked_was_idle_but_one_that_never_replied_is_not_a_run() {
    let mut log = harbor_log("opencode", &[]);
    assert_eq!(read_trace(&log), Err(TraceError::NoActions));
    let talked = json!({"source": "agent", "message": "I cannot do this."});
    log["steps"].as_array_mut().unwrap().push(talked);
    let idle = read_trace(&log).unwrap().unwrap();
    assert!(idle.tools.is_empty());
}

#[test]
fn other_harnesses_are_refused_by_name() {
    let refused = read_trace(&harbor_log("goose", &[]))
        .unwrap_err()
        .to_string();
    assert!(
        refused.starts_with("goose is not supported yet"),
        "{refused}"
    );
    assert!(refused.contains("opencode-v2, openhands-sdk"), "{refused}");
}

#[test]
fn other_files_are_not_mistaken_for_traces() {
    for other in [
        json!({"astropy__astropy-1": {"model_patch": "x"}}),
        json!({"messages": {"a": 1}}),
        json!([{"x": 1}]),
        json!([{"role": "user"}, 3]),
        json!([]),
        json!("text"),
        json!(null),
    ] {
        assert_eq!(read_trace(&other), Ok(None), "{other}");
    }
}

#[test]
fn traces_with_damaged_parts_are_refused() {
    let mut log = harbor_log("opencode", &[("read", json!({}))]);
    log["steps"][1]["tool_calls"][0]["arguments"] = json!("x");
    for damaged in [
        log,
        json!({"messages": ["x"]}),
        json!({"messages": [{"role": "assistant", "content": 3}]}),
        json!([{"role": "assistant", "tool_calls": [{"function": {}}]}]),
        json!([{"action": "x", "tool_call_metadata": {"tool_call_id": "1"}}]),
    ] {
        assert_eq!(
            read_trace(&damaged),
            Err(TraceError::Structure),
            "{damaged}"
        );
    }
}

/// JSON made of the names that traces use, with anything as their values.
fn trace_like() -> impl Strategy<Value = Value> {
    let words = [
        "assistant",
        "agent",
        "ATIF-v1.7",
        "opencode",
        "bash",
        "execute_bash",
        "finish",
        "1",
        "{\"command\": \"ls\"}",
        "```bash\nls\n```",
        "Action: unknown",
    ];
    let names = [
        "role",
        "content",
        "text",
        "messages",
        "tool_calls",
        "function",
        "name",
        "arguments",
        "id",
        "command",
        "action",
        "tool_call_metadata",
        "tool_call_id",
        "model_response",
        "choices",
        "message",
        "schema_version",
        "agent",
        "steps",
        "source",
        "function_name",
        "is_copied_context",
        "is_input",
    ];
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i32>().prop_map(Value::from),
        prop::sample::select(words.to_vec()).prop_map(Value::from),
    ];
    leaf.prop_recursive(6, 64, 6, move |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
            prop::collection::btree_map(prop::sample::select(names.to_vec()), inner, 0..6)
                .prop_map(|m| m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()),
        ]
    })
}

proptest! {
    #[test]
    fn no_input_breaks_the_readers(trace in trace_like()) {
        if let Ok(Some(actions)) = read_trace(&trace) {
            prop_assert!(actions.shared.len() <= actions.tools.len());
            prop_assert!(actions.tools.len() <= actions.requests);
            prop_assert!(actions.tools.iter().enumerate().all(|(i, (step, _))| *step as usize == i + 1));
        }
    }
}
