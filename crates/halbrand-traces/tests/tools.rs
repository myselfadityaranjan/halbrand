//! What tools count as, and what happens with tools that nobody knows.

use halbrand_anor::is_invisible;
use halbrand_traces::{read_traces, Action, Actions, Known, ToolMap, UnknownTools};
use proptest::prelude::*;
use serde_json::{json, Value};

fn map(text: &str) -> ToolMap {
    text.parse().unwrap()
}

/// A Harbor log of some calls.
fn log(harness: &str, calls: &[(&str, Value)]) -> String {
    let calls: Vec<Value> = calls
        .iter()
        .map(|(name, arguments)| json!({"function_name": name, "arguments": arguments}))
        .collect();
    let step = json!({"source": "agent", "tool_calls": calls});
    json!({"schema_version": "ATIF-v1.7", "agent": {"name": harness}, "steps": [step]}).to_string()
}

fn read_as(text: &str, tools: &ToolMap, harness: Option<&str>) -> Actions {
    let mut traces = read_traces(text, tools, harness).unwrap();
    traces.remove(0).actions.unwrap()
}

fn read(text: &str, tools: &ToolMap) -> Actions {
    read_as(text, tools, None)
}

fn shared(actions: &Actions) -> Vec<&str> {
    actions.shared.iter().map(|(_, a)| a.as_str()).collect()
}

/// The action of one call.
fn action(harness: &str, tool: &str, arguments: &Value, tools: &ToolMap) -> Option<Action> {
    let actions = read(&log(harness, &[(tool, arguments.clone())]), tools);
    actions.shared.first().map(|(_, action)| *action)
}

#[test]
fn the_tools_of_each_known_harness() {
    let nothing = json!({});
    let tests = json!({"command": "pytest", "cmd": "pytest", "keystrokes": "pytest\n"});
    for (harness, tool, arguments, expected) in [
        ("claude-code", "Bash", &tests, Some(Action::Test)),
        ("claude-code", "Read", &nothing, Some(Action::Read)),
        ("claude-code", "Grep", &nothing, Some(Action::Search)),
        ("claude-code", "MultiEdit", &nothing, Some(Action::Edit)),
        ("claude-code", "WebFetch", &nothing, Some(Action::Other)),
        ("claude-code", "CronList", &nothing, Some(Action::Other)),
        ("claude-code", "TodoWrite", &nothing, None),
        ("codex", "exec_command", &tests, Some(Action::Test)),
        ("codex", "apply_patch", &nothing, Some(Action::Edit)),
        ("codex", "update_plan", &nothing, None),
        (
            "gemini-cli",
            "run_shell_command",
            &tests,
            Some(Action::Test),
        ),
        ("gemini-cli", "replace", &nothing, Some(Action::Edit)),
        ("gemini-cli", "tracker_get_task", &nothing, None),
        ("terminus-2", "bash_command", &tests, Some(Action::Test)),
        ("opencode-v2", "shell", &tests, Some(Action::Test)),
        (
            "openhands-sdk",
            "browser_click",
            &nothing,
            Some(Action::Other),
        ),
        ("openhands-sdk", "grep", &nothing, Some(Action::Search)),
        ("mini-swe-agent", "bash", &tests, Some(Action::Test)),
    ] {
        let found = action(harness, tool, arguments, &ToolMap::default());
        assert_eq!(found, expected, "{harness} {tool}");
    }
}

#[test]
fn an_unknown_tool_is_never_counted_as_other() {
    let text = log(
        "claude-code",
        &[
            ("Read", json!({"file_path": "/secret"})),
            ("mcp__shop__buy", json!({"what": "secret", "a b": 1})),
            ("mcp__shop__buy", json!({"what": "secret", "much": 2})),
        ],
    );
    let actions = read(&text, &ToolMap::default());
    assert_eq!(shared(&actions), ["read"]);
    let traces = read_traces(&text, &ToolMap::default(), None).unwrap();
    let asked = UnknownTools::in_trace(&traces[0].origin, &actions)
        .unwrap()
        .to_string();
    let lines = "[claude-code]\nmcp__shop__buy = \"?\"  # 2 calls in 1 run, with much, what\n";
    assert!(asked.contains(lines), "{asked}");
    assert!(asked.contains("--tools tools.toml"), "{asked}");
    assert!(!asked.contains("secret"), "{asked}");
    // Many harnesses write such lists, so the rule is for all of them.
    let call = json!({"function": {"name": "poke", "arguments": "{}"}});
    let list = json!([{"role": "assistant", "tool_calls": [call]}]).to_string();
    let traces = read_traces(&list, &ToolMap::default(), None).unwrap();
    let actions = traces[0].actions.as_ref().unwrap();
    let asked = UnknownTools::in_trace(&traces[0].origin, actions).unwrap();
    let lines = "\n[\"*\"]\npoke = \"?\"  # 1 call in 1 run\n";
    assert!(asked.to_string().contains(lines), "{asked}");
}

#[test]
fn the_users_file_says_what_a_tool_does() {
    let tools = map(r#"
        [mine]
        look = "read"
        plan = "ignore"
        done = "finish"
        do = { shell = "what" }
        code = { python = "text" }
        ask = { by = "kind", values = { find = "search", run = { shell = "what" } } }
        "ask:web" = "other"
        "#);
    let calls = [
        ("look", json!({})),
        ("plan", json!({})),
        ("do", json!({"what": "sed -i s/a/b/ f"})),
        ("code", json!({"text": "import pytest; pytest.main()"})),
        ("ask", json!({"kind": "find"})),
        ("ask", json!({"kind": "run", "what": "pytest"})),
        ("ask", json!({"kind": "web"})),
        ("done", json!({})),
    ];
    let actions = read(&log("mine", &calls), &tools);
    let expected = ["read", "edit", "test", "search", "test", "other"];
    assert_eq!(shared(&actions), expected);
    assert_eq!(actions.tools.len(), 7);
    let unknown = read(&log("mine", &[("ask", json!({"kind": "new"}))]), &tools);
    assert_eq!(unknown.calls["ask:new"].known, Known::Nowhere);
    // An agent can write anything, and what it wrote is not a name.
    let broken = read(&log("mine", &[("ask", json!({"kind": "rm /x y"}))]), &tools);
    assert_eq!(shared(&broken), ["other"]);
    let long = |length| {
        let kind = "x".repeat(length);
        read(&log("mine", &[("ask", json!({"kind": kind}))]), &tools)
    };
    assert_eq!(shared(&long(64)), [""; 0]);
    assert_eq!(shared(&long(65)), ["other"]);
}

#[test]
fn the_more_exact_rule_counts() {
    let none = json!({});
    let does = |harness, tool, tools: &str| action(harness, tool, &none, &map(tools));
    // The user's file comes before what Halbrand knows.
    let own = "[claude-code]\nWebFetch = 'read'";
    assert_eq!(does("claude-code", "WebFetch", own), Some(Action::Read));
    // A full name comes before a pattern, even if the pattern is the user's.
    let own = "[claude-code]\n'*' = 'search'";
    assert_eq!(does("claude-code", "Edit", own), Some(Action::Edit));
    assert_eq!(does("claude-code", "mcp__x", own), Some(Action::Search));
    // A section for the harness comes before the one for all of them.
    let own = "['*']\npoke = 'search'\n[x]\npoke = 'read'";
    assert_eq!(does("x", "poke", own), Some(Action::Read));
    assert_eq!(does("y", "poke", own), Some(Action::Search));
    // A longer pattern comes before a shorter one.
    let own = "['*']\n'mcp__*' = 'other'\n'mcp__fs__read*' = 'read'\n'*__find' = 'search'";
    assert_eq!(does("x", "mcp__fs__read_file", own), Some(Action::Read));
    assert_eq!(does("x", "mcp__web", own), Some(Action::Other));
    assert_eq!(does("x", "a__find", own), Some(Action::Search));
    assert_eq!(does("x", "a__find_it", own), None);
    // A harness can have the tools of another one.
    let own = "mine = 'claude-code'";
    assert_eq!(does("mine", "Edit", own), Some(Action::Edit));
    let own = "mine = 'yours'\nyours = 'theirs'\ntheirs = 'claude-code'";
    assert_eq!(does("mine", "Edit", own), Some(Action::Edit));
    assert_eq!(does("mine", "Edit", "mine = 'yours'\nyours = 'mine'"), None);
}

#[test]
fn a_harness_has_its_own_section_even_if_it_writes_the_format_of_another() {
    let call = json!({"function": {"name": "cat", "arguments": "{}"}});
    let text = json!([{"role": "assistant", "tool_calls": [call]}]).to_string();
    let tools = map("[openhands]\ncat = 'other'\n[mine]\ncat = 'read'");
    assert_eq!(shared(&read(&text, &tools)), ["other"]);
    assert_eq!(shared(&read_as(&text, &tools, Some("mine"))), ["read"]);
}

#[test]
fn mistakes_in_the_users_file_are_named() {
    for (text, expected) in [
        (
            "[a]\nb = 'reed'",
            "[a] b = \"reed\", which is not an action",
        ),
        ("[a]\nb = 3", "[a] b = 3, which is not an action"),
        ("[a]\nb = '?'", "Replace the question mark"),
        (
            "[a]\nb = { shel = 'x' }",
            "it needs one of shell, python and by",
        ),
        (
            "[a]\nb = { shell = 3 }",
            "shell must be the name of an argument",
        ),
        (
            "[a]\nb = { shell = 'x', by = 'y' }",
            "by does not belong there, only shell and typed",
        ),
        ("[a]\nb = { by = 'y' }", "by needs values"),
        (
            "[a]\nb = { by = 'y', values = { c = 'reed' } }",
            "[a] b:c = \"reed\"",
        ),
        (
            "[a]\nb = { by = 'y', values = { c = { by = 'z', values = {} } } }",
            "cannot use by again",
        ),
        ("a = 3", "a = 3. Write a section [a]"),
        ("[a", "it is not valid TOML"),
        (
            "a = 'claude-cod'",
            "a has the tools of claude-cod, but it has no section [claude-cod], and Halbrand \
             knows only the tools of claude-code, codex, ",
        ),
    ] {
        let problem = text.parse::<ToolMap>().unwrap_err().to_string();
        assert!(problem.contains(expected), "{text}: {problem}");
    }
}

#[test]
fn the_users_file_can_have_the_encodings_of_a_trace() {
    let folder = tempfile::TempDir::new().unwrap();
    let path = folder.path().join("tools.toml");
    let read = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        ToolMap::from_file(&path)
    };
    let text = "[\"caf\u{e9}\"]\r\npoke = \"read\"\r\n";
    let utf_16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    for bytes in [
        text.as_bytes().to_vec(),
        ["\u{feff}", text].concat().into_bytes(),
        // What `>` writes in older versions of PowerShell.
        [&[0xFF, 0xFE], &utf_16[..]].concat(),
    ] {
        assert_eq!(read(&bytes), Ok(map(text)));
    }
    // Every mistake names the file.
    let start = format!("the tools file {} cannot be used: ", path.display());
    for (bytes, expected) in [
        (&b"\x80"[..], "it is not text in UTF-8 or UTF-16"),
        (b"[a", "it is not valid TOML: "),
        (
            b"[a]\nb = '?'",
            "it says [a] b = \"?\". Replace the question mark",
        ),
    ] {
        let problem = read(bytes).unwrap_err().to_string();
        assert!(
            problem.starts_with(&(start.clone() + expected)),
            "{problem}"
        );
    }
    std::fs::remove_file(&path).unwrap();
    let problem = ToolMap::from_file(&path).unwrap_err().to_string();
    let expected = start + "the file could not be opened (";
    assert!(problem.starts_with(&expected), "{problem}");
}

#[test]
fn a_rule_that_fits_no_call_is_a_mistake() {
    let calls = [
        ("exec_command", json!({"command": "ls"})),
        ("exec_command", json!({"command": "pytest"})),
    ];
    let text = log("codex", &calls);
    let traces = read_traces(&text, &ToolMap::default(), None).unwrap();
    let actions = traces[0].actions.as_ref().unwrap();
    let asked = UnknownTools::in_trace(&traces[0].origin, actions).unwrap();
    let line = "exec_command = \"?\"  # 2 calls in 1 run; no call has what the rule { shell = \
                \"cmd\" } asks for, with command";
    assert!(asked.to_string().contains(line), "{asked}");
    // Up to half of the calls can be slips of the agent.
    let right = ("exec_command", json!({"cmd": "ls"}));
    let text = log("codex", &[&calls[..], &[right.clone(), right]].concat());
    let traces = read_traces(&text, &ToolMap::default(), None).unwrap();
    let actions = traces[0].actions.as_ref().unwrap();
    assert_eq!(UnknownTools::in_trace(&traces[0].origin, actions), None);
    assert_eq!(shared(actions), ["other", "other", "read", "read"]);
    // If it is the only call, nothing says that the rule is right.
    let text = log("codex", &calls[..1]);
    let trace = read_traces(&text, &ToolMap::default(), None)
        .unwrap()
        .remove(0);
    assert!(UnknownTools::in_trace(&trace.origin, &trace.actions.unwrap()).is_some());
}

#[test]
fn a_rule_that_looks_at_a_missing_argument_is_a_mistake_too() {
    let asked = |calls: &[Value]| {
        let calls: Vec<_> = calls
            .iter()
            .map(|arguments| ("file_editor", arguments.clone()))
            .collect();
        let text = log("openhands", &calls);
        let trace = read_traces(&text, &ToolMap::default(), None)
            .unwrap()
            .remove(0);
        UnknownTools::in_trace(&trace.origin, &trace.actions.unwrap()).map(|a| a.to_string())
    };
    let (renamed, broken) = (json!({"cmd": "view"}), json!({"command": "rm /x y"}));
    let text = asked(&[renamed.clone(), broken.clone()]).unwrap();
    assert!(text.contains("file_editor = \"?\"  # 2 calls in 1 run; no call has what the rule { "));
    assert!(text.contains(" asks for, with cmd, command\n"), "{text}");
    assert!(!text.contains("rm /x"), "{text}");
    let known = json!({"command": "view"});
    assert_eq!(asked(&[renamed, broken, known.clone(), known]), None);
}

/// Whether a trace of `OpenHands` with calls of its shell is asked about, and what the text says.
fn asked_about_shell(calls: &[(usize, Value)], tools: &str) -> Option<String> {
    let calls = calls.iter().flat_map(|(count, arguments)| {
        std::iter::repeat_n(("execute_bash", arguments.clone()), *count)
    });
    let text = log("openhands", &Vec::from_iter(calls));
    let traces = read_traces(&text, &tools.parse().unwrap(), None).unwrap();
    let actions = traces[0].actions.as_ref().unwrap();
    UnknownTools::in_trace(&traces[0].origin, actions).map(|asked| asked.to_string())
}

#[test]
fn a_rule_that_most_calls_do_not_fit_is_asked_about() {
    let (right, renamed) = (json!({"command": "ls"}), json!({"cmd": "ls"}));
    let typed = json!({"command": "y", "is_input": "true"});
    let asked = asked_about_shell(&[(4, right.clone()), (5, renamed.clone())], "").unwrap();
    let line = "execute_bash = \"?\"  # 9 calls in 1 run; 5 of them lack what the rule ";
    assert!(asked.contains(line), "{asked}");
    assert!(asked.contains(" asks for, with cmd\n"), "{asked}");
    let even = [(5, right.clone()), (5, renamed.clone())];
    assert_eq!(asked_about_shell(&even, ""), None);

    // Text for a program that already runs says nothing about the rule.
    let hidden = [(5, renamed.clone()), (90, typed.clone())];
    let asked = asked_about_shell(&hidden, "").unwrap();
    let line = "execute_bash = \"?\"  # 95 calls in 1 run; 5 of them lack what the rule ";
    assert!(asked.contains(line), "{asked}");
    assert_eq!(asked_about_shell(&[(3, typed)], ""), None);

    // The user can say that the rule is right, unless not one call fits it.
    let own = "[openhands]\nexecute_bash = { shell = \"command\" }";
    assert_eq!(
        asked_about_shell(&[(1, right), (9, renamed.clone())], own),
        None
    );
    assert!(asked_about_shell(&[(9, renamed)], own).is_some());
}

#[test]
fn shell_commands_can_be_lists_of_words() {
    let does = |command: Value| {
        let arguments = json!({"command": command});
        action("codex", "shell", &arguments, &ToolMap::default())
    };
    assert_eq!(
        does(json!(["bash", "-lc", "cd x && pytest"])),
        Some(Action::Test)
    );
    assert_eq!(does(json!(["rg", "a; rm b"])), Some(Action::Search));
    assert_eq!(does(json!([])), Some(Action::Other));
}

#[test]
fn commands_with_unknown_programs_are_counted() {
    let command = |text: &str| ("bash", json!({"command": text}));
    // The last one is text that a broken command left behind, so its name is not kept.
    let calls = [
        "ls",
        "frob a && frob b",
        "frob && ls /secret && grob",
        "'my secret' x",
    ]
    .map(command);
    let shell = read(&log("mini-swe-agent", &calls), &ToolMap::default()).shell;
    assert_eq!((shell.commands, shell.unclear), (4, 3));
    let programs = [("frob".to_owned(), 2), ("grob".to_owned(), 1)];
    assert_eq!(shell.programs, programs.into());
}

proptest! {
    /// What the import prints for unknown tools is a valid file, whatever the tools are called.
    #[test]
    fn the_list_of_tools_can_be_pasted(
        harness in "[a-z]{1,8}|[ -~é\0-\u{9f}\u{202e}\u{e0041}\"'\\\\]{1,12}",
        names in prop::collection::btree_set("[a-zA-Z_]{1,10}|[ -~é\0-\u{9f}\u{202e}\u{e0041}\"'\\\\]{1,12}", 1..6),
    ) {
        let calls: Vec<_> = names.iter().map(|name| (name.as_str(), json!({"x": 1}))).collect();
        let text = log(&harness, &calls);
        let traces = read_traces(&text, &ToolMap::default(), None).unwrap();
        let actions = traces[0].actions.as_ref().unwrap();
        let Some(unknown) = UnknownTools::in_trace(&traces[0].origin, actions) else {
            return Ok(());
        };
        let asked = unknown.to_string();
        let start = asked.find("\n\n").unwrap();
        let end = asked.rfind("\n\n").unwrap();
        let filled = asked[start..end].replace("= \"?\"", "= \"search\"");
        let tools = filled.parse::<ToolMap>();
        prop_assert!(tools.is_ok(), "{filled}\n{tools:?}");
        // No name can change what a terminal shows.
        prop_assert!(!asked.replace('\n', "").contains(is_invisible));
        let actions = read(&text, &tools.unwrap());
        prop_assert_eq!(actions.shared.len(), names.len());
    }
}
