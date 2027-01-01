//! What each trace format says the agent did. The files in `fixtures` are made up.

use halbrand_math::assert_no_square;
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
    let format = "mini-swe-agent-1";
    json!({"trajectory_format": format, "info": {"exit_status": status}, "messages": messages})
}

/// A trace of version 1 that does not say how the run ended.
fn unfinished(messages: &[Value], pattern: &str) -> Value {
    let config = json!({"agent": {"action_regex": pattern}});
    json!({"info": {"exit_status": null, "config": config}, "messages": messages})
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
            says_end: true,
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

    // The commands it lists are enough to know it.
    let mut unnamed: Value = serde_json::from_str(fixture!("mini_swe_agent_v2.json")).unwrap();
    unnamed["trajectory_format"] = Value::Null;
    assert_eq!(actions_in(&unnamed).unwrap(), actions);
}

#[test]
fn mini_swe_agent_counts_each_request_once_and_every_listed_command() {
    let message = |role: &str, commands: &[&str]| {
        let actions = commands.iter().map(|command| json!({"command": command}));
        json!({"role": role, "extra": {"actions": actions.collect::<Vec<_>>()}})
    };
    let submit = "echo COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT";
    let read = |messages: &[Value]| {
        // Such messages show the format by themselves.
        let trace = json!({"info": {"exit_status": "Submitted"}, "messages": messages});
        let actions = actions_in(&trace).unwrap();
        (actions.tools.len(), actions.requests)
    };
    let normal = [
        message("assistant", &["ls"]),
        message("assistant", &[submit]),
    ];
    assert_eq!(read(&normal), (1, 2));
    // The harness runs the commands of any message that lists some.
    let mixed = [
        message("system", &[]),
        message("other", &["ls", "pytest"]),
        message("assistant", &[]),
        message("assistant", &[submit]),
    ];
    assert_eq!(read(&mixed), (2, 4));
}

/// What a run of mini-swe-agent 2 or 3 is read as if nothing but the messages of the model is left.
fn stripped(messages: &[Value]) -> Result<(Vec<String>, usize), String> {
    let trace = json!({
        "trajectory_format": "mini-swe-agent-1.1",
        "info": {"exit_status": "Submitted"},
        "messages": messages,
    });
    let actions = actions_in(&trace).map_err(|problem| problem.to_string())?;
    let steps = steps(&actions).into_iter().map(|(_, name)| name.to_owned());
    Ok((steps.collect(), actions.requests))
}

#[test]
fn mini_swe_agent_is_read_without_the_notes_of_the_harness() {
    let submit = "echo COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT";
    let run = |command: &str| openhands_message("bash", &json!({"command": command}));
    // The harness refuses all calls of a reply if one of them is wrong.
    let refused = json!({"role": "assistant", "tool_calls": [
        openhands_call("bash", &json!({"command": "ls"})),
        openhands_call("python", &json!({"command": "ls"})),
    ]});
    let nameless = openhands_message("bash", &json!({"cmd": "ls"}));
    let messages = [run("cat a"), refused, nameless, run("pytest"), run(submit)];
    let expected = (vec!["read".to_owned(), "test".to_owned()], 5);
    assert_eq!(stripped(&messages), Ok(expected));

    let response = |command: &str| {
        let arguments = json!({"command": command}).to_string();
        json!({"object": "response", "output": [
            {"type": "message", "content": [{"text": "private"}]},
            {"type": "function_call", "name": "bash", "arguments": arguments},
        ]})
    };
    let expected = (vec!["search".to_owned()], 2);
    assert_eq!(
        stripped(&[response("rg x"), response(submit)]),
        Ok(expected)
    );

    // Some notes can be left, but not which commands ran.
    let task = json!({"role": "user", "content": "private", "extra": {"timestamp": 1.0}});
    let expected = Ok((vec!["read".to_owned(), "test".to_owned()], 3));
    for extra in [
        json!(null),
        json!({}),
        json!({"cost": 0.1}),
        json!({"actions": null}),
    ] {
        let mut messages = [task.clone(), run("cat a"), run("pytest"), run(submit)];
        assert_eq!(stripped(&messages), expected);
        for message in &mut messages[1..] {
            message["extra"] = extra.clone();
        }
        assert_eq!(stripped(&messages), expected, "{extra}");
        messages[1]["extra"] = json!({"actions": [{"command": "cat a"}]});
        assert_eq!(stripped(&messages), expected, "{extra}");
    }
    // What the harness noted counts more than what the model asked for.
    let mut noted = run("ls");
    noted["extra"] = json!({"actions": []});
    let expected = (vec!["test".to_owned()], 3);
    assert_eq!(stripped(&[noted, run("pytest"), run(submit)]), Ok(expected));

    let silent = json!({"role": "assistant", "content": "```mswea_bash_command\nls\n```"});
    let problem = "it has an unexpected structure: none of its messages says which commands ran";
    assert_eq!(stripped(&[silent]), Err(problem.to_owned()));
}

/// Someone can take the commands out of a trace before it is published.
#[test]
fn a_trace_of_mini_swe_agent_with_calls_but_no_commands_is_not_an_idle_agent() {
    let problem = "it has an unexpected structure: none of its messages says which commands ran";
    let call = |arguments: Value| openhands_message("bash", &arguments);
    let noted = |mut message: Value, actions: Value| {
        message["extra"] = json!({"actions": actions});
        message
    };
    let refused = [
        call(json!({"command": null})),
        call(json!({"command": {"redacted": true}})),
        call(json!({})),
        call(json!("[redacted]")),
        noted(call(json!({"command": "ls"})), json!([])),
        // This is not a call that anyone could read, but it is one.
        noted(json!({"role": "assistant", "tool_calls": [{}]}), json!([])),
    ];
    for message in refused {
        let messages = [message.clone(), message.clone()];
        assert_eq!(stripped(&messages), Err(problem.to_owned()), "{message}");
        // One command shows that the others were refused by the harness.
        let run = noted(
            call(json!({"command": "pytest"})),
            json!([{"command": "pytest"}]),
        );
        let tools = stripped(&[message, run.clone(), run]).unwrap().0;
        assert_eq!(tools, ["test"]);
    }
    let idle = noted(
        json!({"role": "assistant", "content": "private"}),
        json!([]),
    );
    assert_eq!(stripped(&[idle.clone(), idle]), Ok((vec![], 2)));
}

#[test]
fn mini_swe_agent_hands_in_its_result_with_the_last_command() {
    let marker = "echo MICRO_SWE_AGENT_FINAL_OUTPUT && git diff";
    let count = |trace: Value| actions_in(&trace).unwrap().tools.len();
    let replies = [bash("ls"), bash(marker)];
    assert_eq!(count(mini("Submitted", &replies)), 1);
    assert_eq!(count(mini("LimitsExceeded", &replies)), 2);
    assert_eq!(count(unfinished(&replies, "")), 1);
    let went_on = [bash(marker), bash("ls")];
    assert_eq!(count(unfinished(&went_on, "")), 2);
    // The harness changed its marker twice.
    for marker in [
        "COMPLETE_TASK_AND_SUBMIT",
        "MICRO_SWE_AGENT",
        "MINI_SWE_AGENT",
    ] {
        let replies = [bash("ls"), bash(&format!("echo {marker}_FINAL_OUTPUT"))];
        assert_eq!(count(unfinished(&replies, "")), 1, "{marker}");
    }
    // A reply with two commands was refused, so nothing in it ran.
    let two = json!({"role": "assistant", "content":
        format!("```bash\nls\n```\n```bash\n{marker}\n```")});
    for status in ["Submitted", "LimitsExceeded"] {
        let actions = actions_in(&mini(status, &[bash("ls"), two.clone()])).unwrap();
        assert_eq!((actions.tools.len(), actions.requests), (1, 3), "{status}");
    }
    // The configuration can name another marker.
    assert_eq!(count(mini("Submitted", &[bash("ls"), bash("echo END")])), 1);
}

#[test]
fn mini_swe_agent_finds_commands_with_the_recorded_pattern() {
    let with_pattern = |pattern: &str| {
        let reply = "<bash_code>cat a\nb</bash_code> and ```bash\nls\n```";
        unfinished(&[json!({"role": "assistant", "content": reply})], pattern)
    };
    for pattern in [
        "<bash_code>(.*?)</bash_code>",
        r"<(?:\w+)>(.*?)</(?:\w+)>",
        r"```(?:bash|sh)\s*\n(.*?)\n```",
    ] {
        let found = actions_in(&with_pattern(pattern)).unwrap();
        assert_eq!(steps(&found), [(1, "read")], "{pattern}");
    }
    for (pattern, problem) in [
        ("(?<=x)y", "it is not valid, or it looks ahead"),
        ("(", "it is not valid"),
        ("(a{1000}){1000}", "it is too large"),
        ("a{40000}", "it is too large"),
        // This one would need a minute for a reply of 40 kB.
        ("([ab]*a[ab]{3000}Z|a)", "it is too large"),
    ] {
        let refused = actions_in(&with_pattern(pattern)).unwrap_err().to_string();
        assert!(refused.contains("(action_regex)"), "{refused}");
        assert!(refused.contains(problem), "{refused}");
    }
}

#[test]
fn a_reply_that_quotes_many_commands_is_read_quickly() {
    let reply = |content: String| json!({"role": "assistant", "content": content});
    let [few, many] = [12_500, 200_000].map(|n| {
        let long = "```bash ".repeat(n) + "\n```";
        mini("Submitted", &[reply(long)])
    });
    assert_no_square("looking for commands", &few, &many, |trace| {
        assert_eq!(actions_in(trace), Err(TraceError::NoActions));
    });
    // With some patterns, each search goes through all that is left.
    let [few, many] = [25_000, 400_000].map(|n| {
        let replies = ["A".repeat(n), "ls ".into()].map(reply);
        unfinished(&replies, ".*[^A-Z]|[A-Z]")
    });
    assert_no_square("looking with a slow pattern", &few, &many, |trace| {
        let actions = actions_in(trace).unwrap();
        assert_eq!(steps(&actions), [(1, "read")]);
        // Only so many commands are looked for as show that the harness refused the reply.
        assert_eq!(actions.requests, 3);
    });
    // With the usual pattern, all of them are counted.
    let [few, many] = [1_250, 20_000].map(|n| {
        let replies = ["```bash\nls\n```\n".repeat(n), "```bash\nls\n```".into()].map(reply);
        (n, mini("LimitsExceeded", &replies))
    });
    assert_no_square("counting the commands", &few, &many, |(n, trace)| {
        assert_eq!(actions_in(trace).unwrap().requests, n + 1);
    });
}

#[test]
fn long_logs_are_read_quickly() {
    let log = |lines: Vec<Value>| lines.iter().map(|line| format!("{line}\n")).collect();
    let trajectory = json!({"agent": {"name": "claude-code"}});
    let step = json!({"source": "agent", "actions": [{"name": "Read"}]});
    let [few, many]: [(usize, String); 2] = [1_000, 16_000].map(|n| {
        let mut rows = vec![json!({"type": "meta", "meta": {"schema_version": "ATIF-v2.0"}})];
        for id in (0..n).map(|i| i.to_string()) {
            rows.push(json!({"type": "trajectory", "trajectory_id": id, "trajectory": trajectory}));
            rows.push(json!({"type": "step", "trajectory_id": id, "step": step}));
        }
        (n, log(rows))
    });
    assert_no_square("finding the steps of each run", &few, &many, |(n, text)| {
        let runs = read(text).unwrap();
        let calls = runs
            .iter()
            .map(|run| run.actions.as_ref().unwrap().tools.len());
        assert_eq!((runs.len(), calls.sum()), (*n, *n));
    });

    let reply = |i: usize| {
        let message = json!({"id": i.to_string(), "content": "private"});
        json!({"type": "assistant", "sessionId": "1", "message": message})
    };
    let [few, many]: [(usize, String); 2] =
        [4_000, 64_000].map(|n| (n, log((0..n).map(reply).collect())));
    assert_no_square("counting the replies", &few, &many, |(n, text)| {
        assert_eq!(only(text).actions.unwrap().requests, *n);
    });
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

/// Such a file was once read for the commands that its text quotes.
#[test]
fn messages_with_recorded_calls_are_not_searched_for_quoted_commands() {
    let quoted = "I would run\n```bash\nls\n```";
    let pytest = json!({"name": "Bash", "arguments": "{\"command\": \"pytest\"}"});
    let edit = json!({"name": "poke", "arguments": "{}"});
    let listed = [
        json!({"role": "assistant", "content": quoted, "tool_calls": [{"function": pytest}]}),
        json!({"role": "assistant", "content": null, "tool_calls": [{"function": edit}]}),
    ];
    let single = [
        json!({"role": "assistant", "content": quoted, "function_call": pytest}),
        json!({"role": "assistant", "content": null, "function_call": edit}),
    ];
    let part = |name: &str, input: Value| json!({"type": "tool_use", "name": name, "input": input});
    let parts = [
        json!({"role": "assistant", "content": [
            {"type": "text", "text": quoted}, part("Bash", json!({"command": "pytest"})),
        ]}),
        json!({"role": "assistant", "content": [part("poke", json!({}))]}),
    ];
    for messages in [listed, single, parts] {
        // Many harnesses write such lists, so the file does not say which one it was.
        let trace = only(&early(&messages).to_string());
        assert_eq!(trace.origin, Origin::default());
        let actions = trace.actions.unwrap();
        assert_eq!(tools(&actions), ["Bash", "poke"]);
        assert_eq!(steps(&actions), []);
        assert_eq!(actions_in(&json!(messages)).unwrap(), actions);
    }
    // These calls lack what every form has.
    let broken = json!({"messages": [bash("ls"), {"role": "assistant", "tool_calls": [{}]}]});
    assert!(matches!(
        actions_in(&broken),
        Err(TraceError::Structure { .. })
    ));
}

/// The text of such a file may quote commands, which nobody ran.
#[test]
fn messages_that_record_calls_in_an_unknown_form_are_refused() {
    let quoted = "I would run\n```bash\nls\n```";
    let user = json!({"role": "user", "content": "fix it"});
    let call = json!({"name": "bash", "arguments": "{\"command\": \"pytest\"}"});
    let langchain = json!([
        {"type": "human", "content": "fix it"},
        {"type": "ai", "content": quoted, "additional_kwargs": {"tool_calls": [{"function": call}]}},
    ]);
    let gemini = json!([user, {"role": "model", "parts": [
        {"text": quoted}, {"functionCall": {"name": "bash", "args": {"command": "pytest"}}},
    ]}]);
    let chat = json!([user, {"role": "assistant", "content": quoted}]);
    for messages in [langchain, gemini, chat, json!([]), json!(["x"])] {
        let read = actions_in(&json!({"model": "m", "messages": messages}));
        assert_eq!(read, Err(TraceError::NoActions), "{messages}");
    }
}

/// A trace of an early version, which does not name its format.
fn early(messages: &[Value]) -> Value {
    let stats = json!({"instance_cost": 0.5, "api_calls": 2});
    let info = json!({"exit_status": "Submitted", "submission": "", "model_stats": stats});
    json!({"info": info, "messages": messages})
}

#[test]
fn an_early_trace_of_mini_swe_agent_is_known_by_what_only_this_harness_writes() {
    // A weak model often replies without a command, or writes calls that the harness ignores.
    let plain = json!({"role": "assistant", "content": "<tool_call>{}</tool_call>"});
    let messages = [bash("cat a"), plain.clone(), plain, bash("pytest")];
    let trace = only(&early(&messages).to_string());
    assert_eq!(trace.origin.harness, text("mini-swe-agent"));
    assert_eq!(trace.outcome.cost_usd, Some(0.5));
    let actions = trace.actions.unwrap();
    // The last command handed in the result.
    assert_eq!((steps(&actions), actions.requests), (vec![(1, "read")], 2));

    let recorded = unfinished(&messages, "```bash\\s*\\n(.*?)\\n```");
    assert_eq!(actions_in(&recorded).unwrap().requests, 2);

    for (place, name) in [
        ("/info", "exit_status"),
        ("/info", "submission"),
        ("/info", "model_stats"),
        ("/info/model_stats", "instance_cost"),
        ("/info/model_stats", "api_calls"),
    ] {
        let mut other = early(&messages);
        let fields = other.pointer_mut(place).and_then(Value::as_object_mut);
        assert!(fields.unwrap().remove(name).is_some());
        assert_eq!(actions_in(&other), Err(TraceError::NoActions), "{name}");
    }
    // SWE-agent has these numbers too, and more.
    let mut other = early(&messages);
    other["info"]["model_stats"]["tokens_sent"] = json!(7);
    assert_eq!(actions_in(&other), Err(TraceError::NoActions));
}

/// Other harnesses say how a run ended too. The commands in their replies may never have run.
#[test]
fn quotes_in_the_log_of_another_harness_are_not_read_as_mini_swe_agent() {
    let quote = "I will look. To test later, run:\n```bash\npytest -q\n```\n";
    let reply = |after: &str| json!({"role": "assistant", "content": format!("{quote}{after}")});
    let with = |name: &str, calls: Value| {
        let mut reply = reply("");
        reply[name] = calls;
        reply
    };
    let call = json!({"name": "bash", "input": "ls"});
    let replies = [
        reply(""),
        reply("<read_file>\n<path>a.py</path>\n</read_file>"),
        reply("<bash>ls</bash>"),
        reply("<|channel|>commentary to=functions.bash <|message|>{\"cmd\":\"ls\"}<|call|>"),
        reply("```json\n{\"name\": \"bash\", \"arguments\": {\"command\": \"ls\"}}\n```"),
        reply("Action: bash[ls]"),
        reply("<tool_call>{\"name\": \"bash\"}</tool_call>"),
        reply("a.py\n<<<<<<< SEARCH\nx\n=======\ny\n>>>>>>> REPLACE"),
        with("actions", json!([call])),
        with("commands", json!(["ls"])),
        with("tools", json!([call])),
        with("invocations", json!([call])),
        with("tool_requests", json!([call])),
        with("action", call),
        json!({"role": "assistant", "content": [
            {"type": "text", "text": quote}, {"type": "action", "name": "bash"},
        ]}),
    ];
    for reply in replies {
        let info = json!({"exit_status": "Submitted", "submission": "x"});
        let messages = vec![reply; 5];
        let log = json!({"info": info, "messages": messages});
        assert_eq!(actions_in(&log), Err(TraceError::NoActions), "{log}");
    }
    let problem = TraceError::NoActions.to_string();
    assert!(
        problem.ends_with("Write such runs in the format of Halbrand, which is in docs/import.md")
    );
}

/// The names of the tools in a message list, or the kind of call that it was refused for.
fn called(messages: &Value) -> Result<Vec<String>, String> {
    match actions_in(messages) {
        Ok(actions) => Ok(tools(&actions).into_iter().map(str::to_owned).collect()),
        Err(TraceError::UnknownCall { name }) => Err(name),
        Err(other) => panic!("{other} in {messages}"),
    }
}

#[test]
fn calls_that_the_service_of_the_model_ran_count_too() {
    let part = |kind: &str, id: &str, name: &str| json!({"type": kind, "id": id, "name": name, "input": {"command": "pytest"}});
    let listed = |id: &str, name: &str| json!({"id": id, "function": {"name": name, "arguments": "{\"command\": \"ls\"}"}});
    let mixed = json!([
        {"role": "assistant", "content": [
            {"type": "thinking", "thinking": "private"},
            part("server_tool_use", "s1", "web_search"),
            {"type": "web_search_tool_result", "tool_use_id": "s1", "content": []},
            part("mcp_tool_use", "m1", "buy"),
            {"type": "mcp_tool_result", "tool_use_id": "m1", "content": []},
            part("tool_use", "t1", "Bash"),
        ]},
        // The list repeats one of the parts, and not the one that the service ran.
        {"role": "assistant", "total_calls": 2, "tool_calls": [listed("t2", "Edit")], "content": [
            part("server_tool_use", "s2", "web_fetch"),
            part("tool_use", "t2", "Edit"),
        ]},
        // Without an id, only the name can tell.
        {"role": "assistant", "tool_calls": [{"function": {"name": "Read"}}], "content": [
            part("tool_use", "t3", "Read"),
        ]},
    ]);
    let expected = ["web_search", "buy", "Bash", "web_fetch", "Edit", "Read"];
    assert_eq!(called(&mixed), Ok(expected.map(str::to_owned).to_vec()));
}

#[test]
fn a_trace_with_calls_in_an_unknown_form_is_refused_even_if_it_has_others() {
    let known = openhands_message("execute_bash", &json!({"command": "ls"}));
    let part = |part: Value| json!({"role": "assistant", "content": [part]});
    let arguments = json!({"command": "pytest"});
    for (name, unknown) in [
        (
            "function_call",
            json!({"type": "function_call", "name": "bash", "arguments": arguments}),
        ),
        (
            "tool-call",
            part(json!({"type": "tool-call", "toolName": "bash", "args": arguments})),
        ),
        (
            "computer_call",
            part(json!({"type": "computer_call", "action": {"type": "click"}})),
        ),
        (
            "toolUse",
            part(json!({"toolUse": {"name": "bash", "input": arguments}})),
        ),
        (
            "functionCall",
            part(json!({"functionCall": {"name": "bash", "args": arguments}})),
        ),
        (
            "toolCalls",
            json!({"role": "assistant", "toolCalls": [{"name": "bash"}]}),
        ),
        (
            "tool-invocation",
            part(json!({"type": "tool-invocation", "toolInvocation": {"toolName": "bash"}})),
        ),
    ] {
        let messages = json!([known, unknown]);
        assert_eq!(called(&messages), Err(name.to_owned()));
        assert_eq!(called(&json!([known])).map(|tools| tools.len()), Ok(1));
        let said = actions_in(&messages).unwrap_err().to_string();
        assert!(said.contains(&format!("calls as '{name}'")), "{said}");
        assert!(said.contains("docs/import.md"), "{said}");
    }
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

/// A line of such a log can hold the names that each line of our own format has.
#[test]
fn a_newer_harbor_log_is_known_by_its_first_line() {
    let log = fixture!("atif_v2.atif.jsonl");
    let (first, rest) = log.split_once('\n').unwrap();
    let names = json!({"type": "note", "harness": "h", "agent": "a", "task": "t"});
    assert_eq!(read(&format!("{first}\n{names}\n{rest}")), read(log));
}

/// Python writes such values without a complaint.
#[test]
fn huge_numbers_and_deep_values_do_not_hide_what_the_agent_did() {
    let digits = "7".repeat(400);
    let deep = "[".repeat(5000) + &"]".repeat(5000);
    for value in ["1e999", "-1e999", "NaN", &digits, &deep] {
        let arguments = format!(r#"{{"timeout": {value}, "command": "pytest"}}"#);
        let call = json!({"function": {"name": "execute_bash", "arguments": arguments}});
        let messages = json!([{"role": "assistant", "note": "VALUE", "tool_calls": [call]}]);
        let actions = only(&messages.to_string().replace("\"VALUE\"", value)).actions;
        assert_eq!(steps(&actions.unwrap()), [(1, "test")], "{value:.9}");
    }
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
fn a_harbor_log_that_goes_on_elsewhere_is_refused() {
    let mut log = harbor_log(
        "terminus-2",
        &[("bash_command", json!({"keystrokes": "ls"}))],
    );
    log["continued_trajectory_ref"] = json!("trajectory.cont-1.json");
    let refused = actions_in(&log).unwrap_err().to_string();
    assert!(refused.contains("the layout 'harbor'"), "{refused}");
    log["continued_trajectory_ref"] = json!(null);
    assert_eq!(steps(&actions_in(&log).unwrap()), [(1, "read")]);
}

/// Only mini-swe-agent hands in its result with a command.
#[test]
fn a_command_that_names_the_marker_is_a_step_in_other_harnesses() {
    let calls = [(
        "terminal",
        json!({"command": "grep COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT a"}),
    )];
    let actions = actions_in(&harbor_log("openhands-sdk", &calls)).unwrap();
    assert_eq!(steps(&actions), [(1, "search")]);
}

#[test]
fn a_command_that_names_the_marker_is_a_step_before_the_end() {
    let command = |text: &str| ("bash", json!({"command": text}));
    let marked = "grep COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT a";
    let calls = [command(marked), command("ls"), command(marked)];
    let actions = actions_in(&harbor_log("mini-swe-agent", &calls)).unwrap();
    assert_eq!(steps(&actions), [(1, "search"), (2, "read")]);
    assert_eq!(actions.requests, 3);
}

#[test]
fn harbor_does_not_know_every_model_and_version() {
    let mut log = harbor_log("opencode", &[("read", json!({}))]);
    log["agent"]["model_name"] = json!("unknown");
    log["agent"]["version"] = json!("unknown");
    let trace = only(&log.to_string());
    assert_eq!(
        trace.origin,
        Origin {
            harness: text("opencode"),
            ..Origin::default()
        }
    );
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
fn a_newer_harbor_log_can_go_on_in_another_trajectory() {
    let trajectory = |id: &str, parent: &str, reason: &str| {
        let more = json!({
            "agent": {"name": "claude-code"}, "final_metrics": {"total_cost_usd": 1.0},
            "parent_trajectory_id": parent, "parent_reason": reason,
        });
        json!({"type": "trajectory", "trajectory_id": id, "trajectory": more})
    };
    let step = |id: &str, tool: &str| {
        let step = json!({"source": "agent", "actions": [{"name": tool, "arguments": {}}]});
        json!({"type": "step", "trajectory_id": id, "step": step})
    };
    let read = |rows: &[Value]| {
        let meta = json!({"type": "meta", "meta": {"schema_version": "ATIF-v2.0"}});
        let rows = std::iter::once(&meta).chain(rows).map(Value::to_string);
        only(&rows.collect::<Vec<_>>().join("\n"))
    };
    let mut first = trajectory("a", "", "");
    first["trajectory"]["parent_trajectory_id"] = json!(null);
    let whole = [
        first,
        step("a", "Read"),
        trajectory("b", "a", "continuation"),
        step("b", "Edit"),
        trajectory("s", "b", "subagent"),
        step("s", "Write"),
        trajectory("c", "b", "continuation"),
        step("c", "Grep"),
        trajectory("x", "c", "rewind"),
        step("x", "Write"),
    ];
    let trace = read(&whole);
    assert_eq!(tools(&trace.actions.unwrap()), ["Read", "Edit", "Grep"]);
    // The cost of a part may hold those of the parts before it, or not.
    assert_eq!(trace.outcome.cost_usd, None);
    assert_eq!(read(&whole[..2]).outcome.cost_usd, Some(1.0));
    let refused = read(&whole[2..]).actions.unwrap_err().to_string();
    assert!(refused.contains("from another file"), "{refused}");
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
fn some_formats_do_not_say_how_a_run_ended() {
    let says_end = |text: &str| {
        let traces = read(text).unwrap();
        let ends: Vec<_> = traces.iter().map(|trace| trace.origin.says_end).collect();
        ends
    };
    for text in [
        fixture!("mini_swe_agent_v1.json"),
        fixture!("mini_swe_agent_v2.json"),
        fixture!("swe_agent.traj"),
        fixture!("claude_code.jsonl"),
        fixture!("codex.jsonl"),
        fixture!("inspect.json"),
        fixture!("openhands_rows.jsonl"),
    ] {
        assert!(says_end(text).iter().all(|says| *says), "{text}");
    }
    let tool = |name: &str| json!({"kind": "ActionEvent", "tool_name": name, "action": {}});
    let limit = json!({"kind": "ConversationErrorEvent", "code": "MaxIterationsReached"});
    let events = |more: Value| json!([tool("terminal"), more, {"kind": "PauseEvent"}]).to_string();
    assert_eq!(says_end(&events(tool("finish"))), [true]);
    assert_eq!(says_end(&events(limit)), [true]);
    assert_eq!(says_end(&events(tool("grep"))), [false]);
    let call = json!({"function": {"name": "execute_bash", "arguments": {"command": "ls"}}});
    let messages = json!([{"role": "assistant", "tool_calls": [call]}]);
    let early = json!([{"source": "agent", "action": "run", "args": {"command": "ls"}}]);
    for text in [
        &*messages.to_string(),
        &early.to_string(),
        fixture!("atif_v1.json"),
        fixture!("atif_v2.atif.jsonl"),
        &mini("", &[bash("ls")]).to_string(),
        &json!({"trajectory": [{"action": "ls", "response": "x"}], "info": {}}).to_string(),
    ] {
        assert_eq!(says_end(text), [false], "{text}");
    }
}

#[test]
fn an_outage_cuts_an_openhands_run_short() {
    let history =
        json!([{"kind": "ActionEvent", "tool_name": "terminal", "action": {"kind": "x"}}]);
    let row = |error: &str| {
        actions_in(&json!({"instance_id": "t", "history": history, "error": error}))
            .map(|actions| actions.tools.len())
            .map_err(|problem| problem.to_string())
    };
    for error in [
        "AgentRuntimeDisconnectedError: gone",
        "litellm.AuthenticationError: x",
        "RuntimeError: litellm.APIConnectionError",
        "litellm.InternalServerError: x",
        "LLMTimeoutError: x",
        "litellm.RateLimitError: x",
        "LLMServiceUnavailableError: x",
        "litellm.Timeout: x",
        "STATUS$ERROR_LLM_AUTHENTICATION",
        "STATUS$ERROR_LLM_INTERNAL_SERVER_ERROR",
        "STATUS$ERROR_LLM_OUT_OF_CREDITS",
        "STATUS$ERROR_LLM_SERVICE_UNAVAILABLE",
    ] {
        let name = error.trim_start_matches("RuntimeError: ");
        let name = name.trim_end_matches(": x").trim_end_matches(": gone");
        let expected = format!("the run did not end by itself: {name}");
        assert_eq!(row(error), Err(expected), "{error}");
    }
    // The agent used up its steps, or repeated itself.
    for error in [
        "",
        "RuntimeError: Agent reached maximum iteration in headless mode.",
        "AgentStuckInLoopError: Agent got stuck in a loop",
    ] {
        assert_eq!(row(error), Ok(1), "{error}");
    }
    let failed = |code: &str| json!({"kind": "ConversationErrorEvent", "code": code});
    let events = |last: &[Value]| {
        let events = [history.as_array().unwrap(), last].concat();
        actions_in(&json!(events)).is_ok()
    };
    assert!(!events(&[failed("LLMServiceUnavailableError")]));
    assert!(events(&[failed("MaxIterationsReached")]));
    // The conversation went on after this one.
    assert!(events(&[
        failed("LLMServiceUnavailableError"),
        history[0].clone()
    ]));
}

/// What a run that ended in this way is refused for, or `None` if it counts.
fn refused(trace: &str) -> Option<String> {
    let problem = only(trace).actions.err()?.to_string();
    let reason = problem.strip_prefix("the run did not end by itself: ");
    Some(reason.unwrap_or(&problem).to_owned())
}

#[test]
fn an_outage_cuts_a_run_of_mini_swe_agent_or_swe_agent_short() {
    let step = json!({"action": "ls", "response": "x"});
    let status_of_both = |status: &str| {
        let mini = refused(&mini(status, &[bash("ls")]).to_string());
        let info = json!({"exit_status": status});
        let swe = json!({"trajectory": [step], "info": info}).to_string();
        assert_eq!(refused(&swe), mini, "{status}");
        mini
    };
    for outage in [
        "APIConnectionError",
        "APIError",
        "APITimeoutError",
        "AuthenticationError",
        "BadGatewayError",
        "BudgetExceededError",
        "InternalServerError",
        "KeyboardInterrupt",
        "PermissionDeniedError",
        "RateLimitError",
        "RetryError",
        "ServiceUnavailableError",
        "Timeout",
        "exit_api",
        "exit_environment_error",
        "exit_error",
    ] {
        assert_eq!(status_of_both(outage), text(outage));
        // SWE-agent hands in what is there after most errors.
        if outage != "Timeout" {
            let handed_in = format!("submitted ({outage})");
            assert_eq!(status_of_both(&handed_in), text(outage));
        }
    }
    for own_doing in [
        "Submitted",
        "submitted",
        "LimitsExceeded",
        "RepeatedFormatError",
        "ContextWindowExceededError",
        "exit_context",
        "exit_cost",
        "exit_command_timeout",
        "exit_format",
        "submitted (exit_total_execution_time)",
    ] {
        assert_eq!(status_of_both(own_doing), None, "{own_doing}");
    }
}

/// A line of a session of Claude Code.
fn said(message: &Value, more: &Value) -> String {
    let mut line = json!({"type": "assistant", "sessionId": "s", "message": message});
    let more = more.as_object().unwrap().clone();
    line.as_object_mut().unwrap().extend(more);
    line.to_string()
}

#[test]
fn an_outage_cuts_a_session_of_claude_code_short() {
    let id = std::cell::Cell::new(0);
    let call = || {
        id.set(id.get() + 1);
        let part =
            json!({"type": "tool_use", "id": id.get().to_string(), "name": "LS", "input": {}});
        said(&json!({"model": "m", "content": [part]}), &json!({}))
    };
    let error = |name: Value, text: &str| {
        let content = json!([{"type": "text", "text": text}]);
        let message = json!({"model": "<synthetic>", "content": content});
        said(&message, &json!({"isApiErrorMessage": true, "error": name}))
    };
    let session = |lines: &[String]| refused(&lines.join("\n"));

    let limit = error(json!("rate_limit"), "You've hit your session limit");
    assert_eq!(session(&[call(), limit.clone()]), text("rate_limit"));
    assert_eq!(session(std::slice::from_ref(&limit)), text("rate_limit"));
    // Older versions do not name the error, and what they say can hold anything.
    let unnamed = error(json!(null), "API Error: private");
    let plain = "an error of the model's service";
    assert_eq!(session(&[call(), unnamed]), text(plain));
    let odd = error(json!("private text"), "API Error");
    assert_eq!(session(&[call(), odd]), text(plain));
    // The agent went on.
    assert_eq!(session(&[call(), limit.clone(), call()]), None);
    // The error was one of a subagent.
    let of_subagent = limit.replace("\"error\"", "\"isSidechain\": true, \"error\"");
    assert_eq!(session(&[call(), of_subagent]), None);
    for own_doing in [
        error(json!("invalid_request"), "API Error: 400"),
        error(json!("max_output_tokens"), "API Error"),
        error(json!(null), "Prompt is too long"),
        // The harness writes other messages too, such as that no answer was asked for.
        said(
            &json!({"model": "<synthetic>", "content": "No response requested."}),
            &json!({}),
        ),
    ] {
        assert_eq!(session(&[call(), own_doing.clone()]), None, "{own_doing}");
    }
}

#[test]
fn an_outage_cuts_a_session_of_codex_short() {
    let line = |kind: &str, payload: Value| json!({"type": kind, "payload": payload}).to_string();
    let event = |payload: Value| line("event_msg", payload);
    let error = |info: Value| {
        event(json!({"type": "error", "message": "private", "codex_error_info": info}))
    };
    let call = || {
        let call = json!({"type": "web_search_call", "status": "completed"});
        line("response_item", call)
    };
    let session = |lines: &[String]| {
        let start = line("session_meta", json!({}));
        refused(&[&[start], lines].concat().join("\n"))
    };

    let limit = || error(json!("usage_limit_exceeded"));
    assert_eq!(session(&[call(), limit()]), text("usage_limit_exceeded"));
    let done = || event(json!({"type": "task_complete", "last_agent_message": null}));
    assert_eq!(
        session(&[call(), limit(), done()]),
        text("usage_limit_exceeded")
    );
    let lost = json!({"response_stream_disconnected": {"http_status_code": null}});
    let name = text("response_stream_disconnected");
    assert_eq!(session(&[call(), error(lost.clone())]), name);
    // Newer versions keep the error only with the end of the turn.
    for kind in ["task_complete", "turn_complete", "turn_aborted"] {
        let error = json!({"message": "private", "codex_error_info": lost});
        let end = event(json!({"type": kind, "error": error}));
        assert_eq!(session(&[call(), end]), name, "{kind}");
    }
    let unnamed = event(json!({"type": "error", "message": "private"}));
    let plain = "an error of the model's service";
    assert_eq!(session(&[call(), unnamed]), text(plain));
    let aborted = |reason: &str| event(json!({"type": "turn_aborted", "reason": reason}));
    assert_eq!(
        session(&[call(), aborted("interrupted")]),
        text("interrupted")
    );
    let nothing = "the run ended with usage_limit_exceeded before the agent did anything";
    assert_eq!(session(&[limit()]), text(nothing));

    // The agent went on, or the user took the turn back.
    assert_eq!(session(&[call(), limit(), call()]), None);
    let taken_back = event(json!({"type": "thread_rolled_back", "num_turns": 1}));
    let user = event(json!({"type": "user_message"}));
    assert_eq!(session(&[call(), user, call(), limit(), taken_back]), None);
    for own_doing in [
        error(json!("context_window_exceeded")),
        error(json!("session_budget_exceeded")),
        error(json!("thread_rollback_failed")),
        error(json!({"active_turn_not_steerable": {"turn_kind": "review"}})),
        aborted("budget_limited"),
        done(),
    ] {
        assert_eq!(session(&[call(), own_doing.clone()]), None, "{own_doing}");
    }
}

#[test]
fn a_row_of_an_openhands_benchmark_can_lack_its_history() {
    let row = |history: Value, error: &str| {
        let row = json!({"instance_id": "t", "history": history, "error": error});
        actions_in(&row).unwrap_err().to_string()
    };
    let plain = "the run ended before the agent did anything";
    assert_eq!(row(json!(null), "Timeout after 300 seconds"), plain);
    assert_eq!(row(json!([]), "Instance failed after 3 retries."), plain);
    // Its other fields still show what a damaged one is.
    let damaged = |more: Value| {
        let mut row = json!({"instance_id": "t", "history": "cut"});
        row.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        read(&row.to_string()).unwrap()
    };
    let [trace] = &damaged(json!({"metadata": {"llm": {"model": "m"}}}))[..] else {
        panic!("one run")
    };
    assert_eq!(
        (&trace.origin.task, &trace.origin.agent),
        (&text("t"), &text("m"))
    );
    assert_eq!(
        trace.actions.as_ref().unwrap_err().to_string(),
        "it has an unexpected structure: 'history' is not a list"
    );
    assert_eq!(damaged(json!({})), []);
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

/// Harbor gives every step of SWE-agent the same tool, with what the agent typed.
#[test]
fn swe_agent_in_harbor() {
    let harbor = only(fixture!("swe_agent_harbor.json"));
    let typed = only(fixture!("swe_agent_typed.traj"));
    assert_eq!(harbor.actions, typed.actions);
    assert_eq!(harbor.outcome, typed.outcome);
}

#[test]
fn a_typed_command_is_read_as_the_rule_of_its_tool_says() {
    let tools: ToolMap = "[swe-agent]\nmysh = { shell = 'command' }\nmypy = { python = 'code' }\n\
                          ask = { by = 'kind', values = { web = 'other', code = 'search' } }"
        .parse()
        .unwrap();
    for (typed, action) in [
        ("mysh pytest -q", "test"),
        ("mysh  'cd a && grep x b'", "search"),
        ("mysh ls | tee log", "edit"),
        ("mysh", "other"),
        ("mypy open('a', 'w')", "edit"),
        ("ask code where", "search"),
    ] {
        let mut data: Value = serde_json::from_str(fixture!("swe_agent_typed.traj")).unwrap();
        data["trajectory"][0]["action"] = json!(typed);
        let traces = read_traces(&data.to_string(), &tools, None).unwrap();
        let actions = traces[0].actions.as_ref().unwrap();
        assert_eq!(steps(actions)[0], (1, action), "{typed}");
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
fn a_session_of_claude_code_can_hold_calls_that_the_service_ran() {
    let part = |kind: &str| json!({"type": kind, "id": kind, "name": kind, "input": {}});
    let kinds = ["server_tool_use", "mcp_tool_use", "tool_use"];
    let session = said(
        &json!({"model": "m", "content": kinds.map(part)}),
        &json!({}),
    );
    assert_eq!(tools(&only(&session).actions.unwrap()), kinds);
    let odd = said(
        &json!({"content": [part("tool_use"), part("computer_call")]}),
        &json!({}),
    );
    let name = "computer_call".to_owned();
    assert_eq!(only(&odd).actions, Err(TraceError::UnknownCall { name }));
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
fn a_user_of_codex_can_take_back_several_turns() {
    let event = |payload: Value| json!({"type": "event_msg", "payload": payload});
    let call = |id: usize| {
        let call = json!({
            "type": "function_call", "name": "shell", "call_id": id.to_string(),
            "arguments": "{\"command\": [\"ls\"]}",
        });
        json!({"type": "response_item", "payload": call})
    };
    let calls_after = |message: &Value, back: Value| {
        let mut lines = vec![json!({"type": "session_meta", "payload": {}})];
        lines.extend((0..4).flat_map(|id| [event(message.clone()), call(id)]));
        lines.push(event(
            json!({"type": "thread_rolled_back", "num_turns": back}),
        ));
        // The agent goes on without a new message.
        lines.push(call(4));
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        only(&lines.join("\n")).actions.unwrap().tools.len()
    };
    // Newer versions write each message as an item only.
    let item = json!({"type": "item_completed", "item": {"type": "UserMessage"}});
    for message in [json!({"type": "user_message"}), item] {
        let calls = |back: Value| calls_after(&message, back);
        assert_eq!(calls(json!(2)), 3);
        assert_eq!(calls(json!(null)), 4);
        assert_eq!(calls(json!(9)), 1);
    }
}

#[test]
fn a_session_of_codex_with_an_open_turn_was_stopped() {
    let event = |kind: &str| json!({"type": "event_msg", "payload": {"type": kind}});
    let call = json!({"type": "response_item", "payload": {"type": "web_search_call"}});
    let session = |more: &[Value]| {
        let start = json!({"type": "session_meta", "payload": {}});
        let lines = [&[start, event("task_started"), call.clone()], more].concat();
        refused(&Vec::from_iter(lines.iter().map(Value::to_string)).join("\n"))
    };
    let done = event("task_complete");
    assert_eq!(session(&[]), text("the run did not end by itself"));
    assert_eq!(session(std::slice::from_ref(&done)), None);
    // Somebody went on with it.
    let more = [event("task_started"), call.clone(), done];
    assert_eq!(session(&more), None);
    assert!(session(&more[..2]).is_some());
}

/// A new kind of call has to be asked about, like a new tool.
#[test]
fn each_kind_of_call_in_a_session_of_codex_counts() {
    let kinds = ["tool_search_call", "image_generation_call", "computer_call"];
    let mut lines = vec![json!({"type": "session_meta", "payload": {}}).to_string()];
    lines.extend(
        kinds.map(|kind| json!({"type": "response_item", "payload": {"type": kind}}).to_string()),
    );
    let actions = only(&lines.join("\n")).actions.unwrap();
    assert_eq!(
        tools(&actions),
        ["tool_search", "image_generation_call", "computer_call"]
    );
    assert_eq!(steps(&actions), [(1, "other"), (2, "other")]);
}

#[test]
fn the_built_in_shell_of_codex_is_a_shell() {
    let call = json!({
        "type": "local_shell_call", "call_id": "1",
        "action": {"type": "exec", "command": ["bash", "-lc", "cd a && pytest"]},
    });
    let lines = [
        json!({"type": "session_meta", "payload": {}}),
        json!({"type": "response_item", "payload": call}),
    ];
    let trace = only(&lines.map(|line| line.to_string()).join("\n"));
    assert_eq!(steps(&trace.actions.unwrap()), [(1, "test")]);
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
fn a_log_of_inspect_can_hold_calls_that_the_service_ran() {
    let ran = |name: &str, kind: &str| {
        json!({"type": "tool_use", "tool_type": kind, "id": name, "name": name,
               "arguments": "{\"query\": \"private\"}", "result": "private"})
    };
    let typed = json!({"id": "1", "function": "bash", "arguments": {"cmd": "pytest"}});
    let messages = json!([
        {"role": "assistant", "content": [
            ran("web_search", "web_search"), ran("buy", "mcp_call"), {"type": "text", "text": "x"},
        ]},
        {"role": "assistant", "content": [ran("web_search", "web_search")], "tool_calls": [typed]},
        {"role": "assistant", "content": "Done."},
    ]);
    let log = |messages: &Value| {
        let sample = json!({"id": 1, "messages": messages});
        actions_in(&json!({"eval": {"task": "t", "model": "m"}, "samples": [sample]}))
    };
    let actions = log(&messages).unwrap();
    assert_eq!(tools(&actions), ["web_search", "buy", "web_search", "bash"]);
    assert_eq!(steps(&actions), [(1, "other"), (3, "other"), (4, "test")]);
    assert_eq!(actions.requests, 5);
    let odd = json!([{"role": "assistant", "content": [{"type": "function_call"}]}]);
    let name = "function_call".to_owned();
    assert_eq!(log(&odd), Err(TraceError::UnknownCall { name }));
}

#[test]
fn scores_that_disagree_are_not_chosen_from() {
    let mut log: Value = serde_json::from_str(fixture!("inspect.json")).unwrap();
    log["samples"][0]["scores"]["another"] = json!({"value": "I"});
    let traces = read(&log.to_string()).unwrap();
    assert_eq!(traces[0].outcome, Outcome::default());
}

#[test]
fn the_grades_of_inspect() {
    let mut log: Value = serde_json::from_str(fixture!("inspect.json")).unwrap();
    for (grade, score, solved) in [
        ("C", 1.0, true),
        ("P", 0.5, false),
        ("I", 0.0, false),
        ("N", 0.0, false),
    ] {
        log["samples"][0]["scores"] = json!({"match": {"value": grade}});
        let outcome = read(&log.to_string()).unwrap()[0].outcome;
        let found = (outcome.score, outcome.solved);
        assert_eq!(found, (Some(score), Some(solved)), "{grade}");
    }
}

#[test]
fn a_broken_line_is_named() {
    let broken = format!("{}\n{{\"type\": ", fixture!("claude_code.jsonl").trim());
    let lines = broken.lines().count();
    assert_eq!(read(&broken), Err(TraceError::LineNotJson { line: lines }));
    assert_eq!(read("{\"messages\": ["), Err(TraceError::NotJson));
    assert_eq!(
        read("{\n \"messages\": [\n 1,\n 2"),
        Err(TraceError::NotJson)
    );
    let broken = format!("\n{{\"type\": \n{}", fixture!("claude_code.jsonl"));
    assert_eq!(read(&broken), Err(TraceError::LineNotJson { line: 2 }));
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
        fixture!("swe_agent_harbor.json"),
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
        mini("Submitted", &[json!("x")]),
        mini("Submitted", &[json!({"role": "assistant", "content": 3})]),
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
        "function_call",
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
        mini("Submitted", &[bash("ls")]),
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
