//! What each trace format says the agent did. The files in `fixtures` are made up.

use halbrand_traces::{read_traces, Actions, Origin, Outcome, ToolMap, Trace, TraceError};
use proptest::prelude::*;
use serde_json::{json, Value};

/// A made-up trace.
macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("fixtures/", $name))
    };
}

fn read(text: &str) -> Result<Vec<Trace>, TraceError> {
    read_traces(text, &ToolMap::default(), None)
}

fn only(text: &str) -> Trace {
    let mut traces = read(text).unwrap();
    assert_eq!(traces.len(), 1);
    traces.remove(0)
}

fn actions_in(data: &Value) -> Result<Actions, TraceError> {
    only(&data.to_string()).actions
}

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

fn text(value: &str) -> Option<String> {
    Some(value.to_owned())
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

fn mini(status: &str, messages: &[Value]) -> Value {
    json!({"info": {"exit_status": status}, "messages": messages})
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
fn mini_swe_agent_1() {
    let trace = only(fixture!("mini_swe_agent_v1.json"));
    let actions = trace.actions.unwrap();
    // A reply with two commands is refused, and a marker counts only at the end.
    assert_eq!(
        steps(&actions),
        [(1, "read"), (2, "read"), (3, "edit"), (4, "test")]
    );
    assert_eq!(actions.requests, 7);
    assert_eq!(
        trace.origin,
        Origin {
            harness: text("mini-swe-agent"),
            harness_version: text("1.17.0"),
            agent: text("example/model-a"),
            model: text("example/model-a"),
            task: text("shop-7"),
            ..Origin::default()
        }
    );
    assert_eq!(trace.outcome.cost_usd, Some(0.25));
}

#[test]
fn mini_swe_agent_2_and_3() {
    let trace = only(fixture!("mini_swe_agent_v2.json"));
    let actions = trace.actions.unwrap();
    assert_eq!(
        steps(&actions),
        [
            (1, "read"),
            (2, "search"),
            (3, "edit"),
            (4, "test"),
            (5, "edit")
        ]
    );
    // One reply had no command, and of the last three only the first one ran.
    assert_eq!(actions.requests, 8);
    assert_eq!(actions.times_ms[0], (1, 1_767_225_600_000));
    assert_eq!(actions.times_ms[2], (3, 1_767_225_602_000));
    assert_eq!(trace.origin.harness_version, text("3.1.0"));
    assert_eq!(trace.outcome.cost_usd, Some(0.2));
}

#[test]
fn mini_swe_agent_hands_in_its_result_with_the_last_command() {
    let marker = "echo MICRO_SWE_AGENT_FINAL_OUTPUT && git diff";
    let count = |trace: Value| actions_in(&trace).unwrap().tools.len();
    let replies = [bash("ls"), bash(marker)];
    assert_eq!(count(mini("Submitted", &replies)), 1);
    assert_eq!(count(mini("LimitsExceeded", &replies)), 2);
    assert_eq!(count(json!({"messages": replies})), 1);
    let went_on = [bash(marker), bash("ls")];
    assert_eq!(count(json!({"messages": went_on})), 2);
    // The configuration can name another marker.
    assert_eq!(count(mini("Submitted", &[bash("ls"), bash("echo END")])), 1);
}

#[test]
fn mini_swe_agent_finds_commands_with_the_recorded_pattern() {
    let with_pattern = |pattern: &str| {
        let reply = "<bash_code>cat a\nb</bash_code> and ```bash\nls\n```";
        json!({
            "info": {"config": {"agent": {"action_regex": pattern}}},
            "messages": [{"role": "assistant", "content": reply}],
        })
    };
    let found = actions_in(&with_pattern("<bash_code>(.*?)</bash_code>")).unwrap();
    assert_eq!(steps(&found), [(1, "read")]);
    for (pattern, problem) in [
        ("(?<=x)y", "it is not valid, or it looks ahead"),
        ("(", "it is not valid"),
        ("(a{1000}){1000}", "it is too large"),
    ] {
        let refused = actions_in(&with_pattern(pattern)).unwrap_err().to_string();
        assert!(refused.contains("(action_regex)"), "{refused}");
        assert!(refused.contains(problem), "{refused}");
    }
}

#[test]
fn a_reply_that_quotes_many_commands_is_read_quickly() {
    let started = std::time::Instant::now();
    let long = "```bash ".repeat(200_000) + "\n```";
    let trace = mini(
        "Submitted",
        &[json!({"role": "assistant", "content": long})],
    );
    assert_eq!(actions_in(&trace), Err(TraceError::NoActions));
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn a_run_that_ended_before_it_began_says_so() {
    let mini = actions_in(&mini(
        "RetryError",
        &[json!({"role": "user", "content": "x"})],
    ));
    assert_eq!(
        mini.unwrap_err().to_string(),
        "the run ended with RetryError before the agent did anything"
    );
    let log = harbor_log("opencode", &[]);
    assert_eq!(
        actions_in(&log).unwrap_err().to_string(),
        "the run ended before the agent did anything"
    );
}

#[test]
fn versions_that_nobody_checked_are_refused_by_name() {
    let newer = json!({"trajectory_format": "mini-swe-agent-9", "messages": []});
    assert_eq!(
        actions_in(&newer).unwrap_err().to_string(),
        "Halbrand does not know the version mini-swe-agent-9 of the mini-swe-agent format"
    );
    let newer = json!({"type": "meta", "meta": {"schema_version": "ATIF-v3.0"}});
    assert_eq!(
        read(&newer.to_string()).unwrap_err().to_string(),
        "Halbrand does not know the version ATIF-v3.0 of the ATIF format"
    );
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
    let actions = actions_in(&trace).unwrap();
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
    let from_log = actions_in(&Value::Array(log)).unwrap();
    assert_eq!(steps(&from_log), [(1, "read"), (2, "test")]);
    let messages = json!([{"role": "assistant", "tool_calls": calls}]);
    assert_eq!(from_log, actions_in(&messages).unwrap());
}

#[test]
fn openhands_arguments_that_cannot_be_read_count_as_none() {
    let call = json!({"function": {"name": "execute_bash", "arguments": "{\"command\": \"pyt"}});
    let trace = json!([{"role": "assistant", "tool_calls": [call]}]);
    assert_eq!(steps(&actions_in(&trace).unwrap()), [(1, "other")]);
}

#[test]
fn openhands_traces_without_commands_are_refused() {
    // Some published runs replaced every action with this placeholder.
    let trace = json!([
        {"role": "assistant", "content": "Action: unknown"},
        {"role": "assistant", "content": "[terminal] [{'text': 'output'}]"},
    ]);
    assert_eq!(actions_in(&trace), Err(TraceError::ActionsNotRecorded));
}

#[test]
fn harbor_logs_of_each_harness() {
    let submit = "echo COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT && git diff";
    let mini = ["grep -r x .", "sed -i s/a/b/ f", submit].map(|c| ("bash", json!({"command": c})));
    let actions = actions_in(&harbor_log("mini-swe-agent", &mini)).unwrap();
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
    let actions = actions_in(&harbor_log("openhands-sdk", &sdk)).unwrap();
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
        let actions = actions_in(&harbor_log(harness, &calls)).unwrap();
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
    assert_eq!(actions_in(&log).unwrap().tools.len(), 1);
}

#[test]
fn an_agent_that_only_talked_was_idle() {
    let mut log = harbor_log("opencode", &[]);
    let talked = json!({"source": "agent", "message": "I cannot do this."});
    log["steps"].as_array_mut().unwrap().push(talked);
    let idle = actions_in(&log).unwrap();
    assert!(idle.tools.is_empty());
    assert_eq!(idle.requests, 1);
}

#[test]
fn harbor_with_terminus_2() {
    let actions = only(fixture!("terminus_2.json")).actions.unwrap();
    // Keys such as C-c are not programs.
    assert_eq!(steps(&actions), [(1, "read"), (2, "other"), (3, "test")]);
    assert_eq!(actions.requests, 5);
    assert_eq!((actions.shell.commands, actions.shell.unclear), (3, 0));
}

#[test]
fn both_versions_of_a_harbor_log_say_the_same() {
    let old = only(fixture!("atif_v1.json"));
    let new = only(fixture!("atif_v2.atif.jsonl"));
    let actions = old.actions.clone().unwrap();
    // What the subagent did is left out, and so is what the user took back.
    assert_eq!(
        steps(&actions),
        [
            (1, "search"),
            (2, "read"),
            (4, "other"),
            (5, "edit"),
            (6, "test")
        ]
    );
    assert_eq!(tools(&actions)[2], "TodoWrite");
    assert_eq!(actions.requests, 7);
    assert_eq!(old.outcome.cost_usd, Some(0.6));
    assert_eq!(old, new);
}

fn atif_v2(harness: &str, step: &Value) -> String {
    let agent = json!({"name": harness});
    let rows = [
        json!({"type": "meta", "meta": {"schema_version": "ATIF-v2.1"}}),
        json!({"type": "trajectory", "trajectory_id": "m", "trajectory": {"agent": agent}}),
        json!({"type": "from the future"}),
        json!({"type": "step", "trajectory_id": "m", "step": step}),
    ];
    rows.map(|row| row.to_string()).join("\n")
}

#[test]
fn the_newer_harbor_log_explains_tools_that_nobody_knows() {
    let action = |id: &str, name: &str, canonical: Value| json!({"action_id": id, "name": name, "arguments": {}, "canonical": canonical});
    let mut inner = action("3", "inner", json!({"file_read": {"path": "a"}}));
    inner["parent_action_id"] = json!("2");
    let actions = [
        action(
            "1",
            "sh",
            json!({"shell_command": {"command": "pytest && frob"}}),
        ),
        action("2", "many", json!({"multi": {"actions": []}})),
        inner,
        action("4", "mcp__x", json!({"mcp": {"server_name": "x"}})),
    ];
    let step = json!({"source": "agent", "actions": actions});
    let actions = only(&atif_v2("new-harness", &step)).actions.unwrap();
    assert_eq!(steps(&actions), [(1, "test"), (2, "read")]);
    assert_eq!(tools(&actions), ["sh", "inner", "mcp__x"]);
    assert_eq!(actions.shell.programs, [("frob".to_owned(), 1)].into());
    // The rules of a known harness come first, so that both versions of a log agree.
    let step = json!({"source": "agent", "actions": [
        action("1", "TodoWrite", json!({"file_write": {"path": "a"}})),
    ]});
    let actions = only(&atif_v2("claude-code", &step)).actions.unwrap();
    assert_eq!(steps(&actions), []);
}

#[test]
fn copied_steps_of_a_newer_harbor_log_count_only_if_they_were_not_done_elsewhere() {
    let steps_with = |reason: &str| {
        let action = json!({"name": "Read", "arguments": {}});
        let step = json!({
            "source": "agent", "actions": [action],
            "original_trajectory_id": "x", "original_trajectory_reason": reason,
        });
        only(&atif_v2("claude-code", &step)).actions
    };
    assert_eq!(steps_with("candidate").unwrap().tools.len(), 1);
    assert_eq!(
        steps_with("fork"),
        Err(TraceError::NoReplies { status: None })
    );
}

#[test]
fn a_stream_of_harbor_events_is_refused() {
    let meta = json!({"schema_version": "ATIF-v2.0", "document_type": "events"});
    let refused = read(&json!({"type": "meta", "meta": meta}).to_string()).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "a stream of ATIF events cannot be read. Turn it into a document of the type \
         'trajectories' first"
    );
}

#[test]
fn rows_of_an_openhands_benchmark() {
    let traces = read(fixture!("openhands_rows.jsonl")).unwrap();
    let origins: Vec<_> = traces
        .iter()
        .map(|t| (t.origin.task.as_deref(), t.origin.repeat.as_deref()))
        .collect();
    assert_eq!(
        origins,
        [
            (Some("shop-7"), None),
            (Some("shop-7"), Some("2")),
            (Some("shop-8"), None),
            (Some("shop-9"), None)
        ]
    );
    let first = traces[0].actions.as_ref().unwrap();
    assert_eq!(steps(first), [(1, "read"), (3, "edit"), (4, "test")]);
    assert_eq!(
        tools(first),
        ["terminal", "think", "file_editor", "terminal"]
    );
    // One call was refused, and the last one ended the run.
    assert_eq!(first.requests, 6);
    assert_eq!(first.harness_version, text("1.9.0"));
    assert_eq!(traces[0].origin.agent, text("example/model-a"));
    assert_eq!(traces[0].outcome.cost_usd, Some(0.5));
    // The first engine writes other events into the same rows.
    let older = traces[2].actions.as_ref().unwrap();
    assert_eq!(steps(older), [(1, "read"), (2, "edit")]);
    assert_eq!(traces[2].origin.agent, text("example/model-a"));
    assert_eq!(traces[2].outcome.solved, Some(true));
    assert_eq!(
        traces[3].actions.as_ref().unwrap_err().to_string(),
        "the run ended with RemoteRuntimeError before the agent did anything"
    );
    let one_row = fixture!("openhands_rows.jsonl").lines().next().unwrap();
    assert_eq!(only(one_row), traces[0]);
}

#[test]
fn openhands_steps_of_another_agent_are_refused() {
    let events = json!([{"kind": "ACPToolCallEvent", "title": "x"}]);
    let refused = actions_in(&events).unwrap_err().to_string();
    assert!(
        refused.contains("Import the logs of that agent"),
        "{refused}"
    );
}

#[test]
fn swe_agent_with_function_calls() {
    let trace = only(fixture!("swe_agent.traj"));
    let actions = trace.actions.unwrap();
    assert_eq!(
        steps(&actions),
        [(1, "search"), (2, "read"), (3, "edit"), (4, "test")]
    );
    assert_eq!(actions.requests, 5);
    assert_eq!(actions.harness_version, text("1.1.0"));
    // The recorded model is wrong in some public runs, so it does not name the agent.
    assert_eq!(trace.origin.agent, None);
    assert_eq!(trace.origin.task, None);
    assert_eq!(trace.origin.model, text("example/model-a"));
    assert_eq!(trace.outcome.cost_usd, Some(0.4));
}

#[test]
fn swe_agent_with_typed_commands() {
    let mut data: Value = serde_json::from_str(fixture!("swe_agent_typed.traj")).unwrap();
    let typed = actions_in(&data).unwrap();
    assert_eq!(
        steps(&typed),
        [
            (1, "read"),
            (2, "read"),
            (3, "search"),
            (4, "edit"),
            (5, "test")
        ]
    );
    assert_eq!(typed.requests, 7);
    // A word that is neither a tool nor a program may be a tool that somebody added.
    data["trajectory"][0]["action"] = json!("view_source basket.py");
    let typed = actions_in(&data).unwrap();
    assert_eq!(steps(&typed)[0], (2, "read"));
    assert_eq!(tools(&typed)[0], "view_source");
    for (shell, action) in [("bash check.sh", "run"), ("bash -c 'grep x a'", "search")] {
        data["trajectory"][0]["action"] = json!(shell);
        assert_eq!(steps(&actions_in(&data).unwrap())[0], (1, action));
    }
}

#[test]
fn a_session_of_claude_code() {
    let trace = only(fixture!("claude_code.jsonl"));
    let actions = trace.actions.unwrap();
    // One line is there twice, and one belongs to a subagent.
    assert_eq!(steps(&actions), [(1, "read"), (3, "edit"), (4, "test")]);
    assert_eq!(tools(&actions)[1], "TodoWrite");
    assert_eq!(actions.requests, 5);
    assert_eq!(actions.times_ms[0], (1, 1_767_225_601_000));
    assert_eq!(trace.origin.harness_version, text("2.1.0"));
    assert_eq!(trace.origin.agent, text("model-a"));
    assert_eq!(trace.origin.task, None);
    // The lines of one reply can come in any order.
    let mut lines: Vec<&str> = fixture!("claude_code.jsonl").lines().collect();
    lines.swap(2, 3);
    let swapped = only(&lines.join("\n")).actions.unwrap();
    assert_eq!(swapped.requests, 5);
}

#[test]
fn a_session_of_codex() {
    let trace = only(fixture!("codex.jsonl"));
    let actions = trace.actions.unwrap();
    // The user took one turn back.
    assert_eq!(steps(&actions), [(1, "search"), (3, "edit"), (4, "test")]);
    assert_eq!(actions.requests, 5);
    assert_eq!(trace.origin.harness_version, text("0.98.0"));
    assert_eq!(trace.origin.agent, text("model-a"));
    // A session that was taken up again can repeat its lines.
    let is_call = |line: &&str| line.contains("\"t4\"");
    let call = fixture!("codex.jsonl").lines().find(is_call).unwrap();
    let twice = fixture!("codex.jsonl").replace(call, &format!("{call}\n{call}"));
    assert_eq!(only(&twice).actions.unwrap(), actions);
}

#[test]
fn a_log_of_inspect_holds_one_run_for_each_sample_and_epoch() {
    let traces = read(fixture!("inspect.json")).unwrap();
    let origins: Vec<_> = traces
        .iter()
        .map(|t| {
            (
                t.origin.task.as_deref().unwrap(),
                t.origin.repeat.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        origins,
        [
            ("shop/shop-7", None),
            ("shop/shop-7", Some("2")),
            ("shop/8", None),
            ("shop/9", None)
        ]
    );
    let first = traces[0].actions.as_ref().unwrap();
    assert_eq!(steps(first), [(1, "read"), (2, "edit"), (3, "test")]);
    assert_eq!(first.requests, 6);
    assert_eq!(traces[0].origin.harness, text("react"));
    assert_eq!(traces[0].origin.harness_version, text("0.3.160"));
    assert_eq!(traces[0].origin.agent, text("example/model-a"));
    let ended = |score, solved| Outcome {
        score,
        solved,
        cost_usd: None,
    };
    let outcomes: Vec<Outcome> = traces.iter().map(|t| t.outcome).collect();
    assert_eq!(
        outcomes,
        [
            ended(Some(1.0), Some(true)),
            ended(Some(0.0), Some(false)),
            ended(Some(0.25), None),
            ended(None, None)
        ]
    );
    assert_eq!(steps(traces[2].actions.as_ref().unwrap()), [(1, "read")]);
    assert_eq!(
        traces[3].actions.as_ref().unwrap_err().to_string(),
        "the run did not end by itself: RuntimeError"
    );
}

#[test]
fn scores_that_disagree_are_not_chosen_from() {
    let mut log: Value = serde_json::from_str(fixture!("inspect.json")).unwrap();
    log["samples"][0]["scores"]["another"] = json!({"value": "I"});
    let traces = read(&log.to_string()).unwrap();
    assert_eq!(traces[0].outcome, Outcome::default());
}

#[test]
fn a_broken_line_is_named() {
    let broken = format!("{}\n{{\"type\": ", fixture!("claude_code.jsonl").trim());
    let lines = broken.lines().count();
    assert_eq!(read(&broken), Err(TraceError::LineNotJson { line: lines }));
    assert_eq!(read("{\"messages\": ["), Err(TraceError::NotJson));
    assert_eq!(read(""), Err(TraceError::NotJson));
}

#[test]
fn nothing_that_was_said_or_done_is_kept() {
    for file in [
        fixture!("mini_swe_agent_v1.json"),
        fixture!("mini_swe_agent_v2.json"),
        fixture!("openhands_rows.jsonl"),
        fixture!("swe_agent.traj"),
        fixture!("swe_agent_typed.traj"),
        fixture!("atif_v1.json"),
        fixture!("atif_v2.atif.jsonl"),
        fixture!("terminus_2.json"),
        fixture!("claude_code.jsonl"),
        fixture!("codex.jsonl"),
        fixture!("inspect.json"),
    ] {
        for trace in read(file).unwrap() {
            let kept = serde_json::to_string(&trace.actions.ok()).unwrap();
            for word in ["basket", "/shop", "I look", "total"] {
                assert!(!kept.contains(word), "{word} in {kept}");
            }
        }
    }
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
        assert_eq!(read(&other.to_string()), Ok(Vec::new()), "{other}");
    }
}

#[test]
fn traces_with_damaged_parts_are_refused() {
    let mut log = harbor_log("opencode", &[("read", json!({}))]);
    log["steps"][1]["tool_calls"][0]["arguments"] = json!("x");
    for damaged in [
        log,
        json!({"messages": "x", "trajectory_format": "mini-swe-agent-1"}),
        json!({"messages": ["x"]}),
        json!({"messages": [{"role": "assistant", "content": 3}]}),
        json!([{"role": "assistant", "tool_calls": [{"function": {}}]}]),
        json!([{"action": "x", "tool_call_metadata": {"tool_call_id": "1"}}]),
    ] {
        let problem = actions_in(&damaged).unwrap_err();
        assert!(
            matches!(problem, TraceError::Structure { .. }),
            "{problem} in {damaged}"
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
        "ATIF-v2.0",
        "ActionEvent",
        "event_msg",
        "function_call",
        "response_item",
        "session_meta",
        "shell_command",
        "step",
        "submit",
        "thread_rolled_back",
        "tool_use",
        "trajectory",
        "user_message",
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
        "actions",
        "call_id",
        "canonical",
        "cost_usd",
        "eval",
        "extra",
        "history",
        "info",
        "input",
        "instance_id",
        "kind",
        "meta",
        "model",
        "num_turns",
        "payload",
        "response",
        "run",
        "samples",
        "sessionId",
        "shell_command",
        "status",
        "step",
        "task",
        "harness",
        "tool",
        "tool_call",
        "tool_name",
        "trajectory",
        "trajectory_id",
        "type",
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

/// The parts that tell the formats apart, so that random values reach every reader.
fn starts() -> Vec<Value> {
    vec![
        json!({"schema_version": "ATIF-v1.7", "agent": {"name": "opencode"}}),
        json!({"type": "meta", "meta": {"schema_version": "ATIF-v2.0"}}),
        json!({"type": "session_meta", "payload": {}}),
        json!({"type": "assistant", "sessionId": "1", "message": {}}),
        json!({"harness": "opencode", "agent": "a", "task": "t"}),
        json!({"kind": "MessageEvent"}),
        json!({"role": "assistant"}),
        json!({"history": [], "instance_id": "1"}),
        json!({"trajectory": [], "info": {}}),
        json!({"eval": {"task": "t", "model": "m"}, "samples": []}),
        json!({"trajectory_format": "mini-swe-agent-1.1", "messages": []}),
    ]
}

fn check(text: &str) -> Result<(), TestCaseError> {
    let traces = read(text).unwrap_or_default().into_iter();
    for actions in traces.filter_map(|trace| trace.actions.ok()) {
        prop_assert!(actions.shared.len() <= actions.tools.len());
        prop_assert!(actions.tools.len() <= actions.requests);
        prop_assert!(actions.requests > 0);
        let numbers = actions.tools.iter().map(|(step, _)| *step);
        prop_assert!(numbers.eq(1..=u32::try_from(actions.tools.len()).unwrap()));
        let calls: usize = actions.calls.values().map(|calls| calls.count).sum();
        prop_assert!(actions.tools.len() <= calls && calls <= actions.requests);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn no_input_breaks_the_readers(
        mut start in prop::sample::select(starts()),
        added in prop::collection::vec(("[a-z_]{4,9}", trace_like()), 0..2),
        field in prop::sample::select(vec![
            "agent", "steps", "payload", "message", "messages", "history", "trajectory", "samples",
            "tool_calls", "action", "tool", "meta", "status",
        ]),
        value in trace_like(),
        rest in prop::collection::vec(trace_like(), 0..6),
    ) {
        let fields = start.as_object_mut().unwrap();
        fields.extend(added);
        fields.insert(field.to_owned(), value.clone());
        check(&start.to_string())?;
        check(&value.to_string())?;
        let all: Vec<Value> = std::iter::once(start).chain(rest).collect();
        check(&Value::from(all.clone()).to_string())?;
        let lines: Vec<String> = all.iter().map(Value::to_string).collect();
        check(&lines.join("\n"))?;
    }
}
