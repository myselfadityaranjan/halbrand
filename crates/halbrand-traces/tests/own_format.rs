//! The trace format of Halbrand itself.

use halbrand_traces::{
    read_traces, Actions, Origin, Outcome, ToolMap, Trace, TraceError, UnknownTools,
};
use proptest::prelude::*;
use serde_json::{json, Value};

fn read(lines: &[Value]) -> Result<Vec<Trace>, TraceError> {
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    read_traces(&text, &ToolMap::default(), None)
}

/// A line about one run, with more fields.
fn line(more: Value) -> Value {
    let mut line = json!({"harness": "h", "agent": "a", "task": "t"});
    let (Value::Object(fields), Value::Object(more)) = (&mut line, more) else {
        panic!("not an object")
    };
    fields.extend(more);
    line
}

fn steps(actions: &Actions) -> Vec<&str> {
    actions.shared.iter().map(|(_, a)| a.as_str()).collect()
}

fn problem(lines: &[Value]) -> String {
    read(lines).unwrap_err().to_string()
}

#[test]
fn steps_name_an_action_or_a_tool() {
    let traces = read(&[
        line(json!({"action": "read", "group": "shop"})),
        line(json!({
            "action": "run", "tool": "deploy", "time": "2026-01-01T00:00:01Z", "group": "shop",
        })),
        json!({
            "harness": "claude-code", "agent": "a", "task": "t",
            "tool": "Bash", "arguments": {"command": "pytest"},
        }),
        line(json!({"action": "test", "harness_version": "1.2", "group": "shop"})),
    ])
    .unwrap();
    let [first, second] = &traces[..] else {
        panic!("two runs")
    };
    let actions = first.actions.as_ref().unwrap();
    assert_eq!(steps(actions), ["read", "run", "test"]);
    assert_eq!(actions.tools[1].1, "deploy");
    assert_eq!(actions.times_ms, [(2, 1_767_225_601_000)]);
    let named = |name: &str| Some(name.to_owned());
    assert_eq!(
        first.origin,
        Origin {
            harness: named("h"),
            harness_version: named("1.2"),
            agent: named("a"),
            task: named("t"),
            group: named("shop"),
            repeat: None,
            // The agent is what the file calls it, so there is nothing to compare.
            model: None,
            complete: true,
            says_end: false,
            spans: None,
        }
    );
    assert_eq!(steps(second.actions.as_ref().unwrap()), ["test"]);
}

#[test]
fn the_end_of_a_run_has_a_score_and_a_cost() {
    let end = json!({"status": "completed", "score": 0.5, "solved": false, "cost_usd": 2});
    let trace = read(&[line(json!({"action": "read"})), line(end)])
        .unwrap()
        .remove(0);
    let expected = Outcome {
        score: Some(0.5),
        solved: Some(false),
        cost_usd: Some(2.0),
    };
    assert_eq!(trace.outcome, expected);
    let idle = read(&[line(json!({"status": "completed"}))])
        .unwrap()
        .remove(0);
    let idle = idle.actions.unwrap();
    assert!(idle.tools.is_empty() && idle.requests == 1);
    let failed = json!({"status": "failed", "reason": "the machine stopped"});
    let failed = read(&[line(json!({"action": "read"})), line(failed)])
        .unwrap()
        .remove(0);
    assert_eq!(
        failed.actions.unwrap_err().to_string(),
        "the run did not end by itself: the machine stopped"
    );
}

#[test]
fn runs_are_told_apart_by_their_names_and_can_be_mixed() {
    let traces = read(&[
        line(json!({"action": "read", "run": 1})),
        line(json!({"action": "edit", "run": "2"})),
        line(json!({"action": "test", "run": 1})),
        line(json!({"status": "completed", "run": 1})),
    ])
    .unwrap();
    let found = traces.iter().map(|trace| {
        let steps = steps(trace.actions.as_ref().unwrap());
        (trace.origin.repeat.as_deref().unwrap(), steps.join(" "))
    });
    let expected = [("1", "read test".to_owned()), ("2", "edit".to_owned())];
    assert!(found.eq(expected));
}

#[test]
fn every_mistake_names_its_line_and_its_field() {
    let good = line(json!({"action": "read"}));
    let numbered = |step: Value| line(json!({"action": "read", "step": step}));
    for (bad, expected) in [
        (json!([]), "line 2: this is not an object"),
        (
            line(json!({"acton": "read"})),
            "line 2: there is no field 'acton'. The fields are harness, agent, task, group, \
             run, harness_version, action, tool, arguments, step, time, status, reason, score, solved, \
             cost_usd",
        ),
        (
            json!({"harness": "h", "task": "t", "action": "read"}),
            "line 2: 'agent' is missing",
        ),
        (
            json!({"harness": "h", "agent": 5, "task": "t", "action": "read"}),
            "line 2: 'agent' must be a text that is not empty",
        ),
        (
            line(json!({})),
            "line 2: a step needs 'action' or 'tool', and the end of a run needs 'status'",
        ),
        (
            line(json!({"action": "reed"})),
            "line 2: 'action' must be one of read, search, edit, run, test, other",
        ),
        (
            line(json!({"action": "read", "status": "completed"})),
            "line 2: a line is either a step or the end of the run, so it cannot have 'status' and \
             an action",
        ),
        (
            line(json!({"action": "read", "score": 1})),
            "line 2: 'score' belongs to the end of a run",
        ),
        (
            line(json!({"status": "completed", "step": 1})),
            "line 2: 'step' belongs to a step",
        ),
        (
            line(json!({"status": "done"})),
            "line 2: 'status' must be completed or failed",
        ),
        (
            line(json!({"status": "completed", "score": "1"})),
            "line 2: 'score' must be a number without quotes, up to 1.7e308",
        ),
        (
            line(json!({"status": "completed", "solved": 1})),
            "line 2: 'solved' must be true or false",
        ),
        (
            line(json!({"status": "completed", "cost_usd": -1})),
            "line 2: 'cost_usd' must be zero or more",
        ),
        (
            line(json!({"tool": "x", "arguments": "ls"})),
            "line 2: 'arguments' must be an object",
        ),
        (
            line(json!({"action": "read", "run": 1.5})),
            "line 2: 'run' must be a whole number or a name",
        ),
        (
            numbered(json!(0)),
            "line 2: 'step' must be a whole number above zero",
        ),
        (
            numbered(json!(1)),
            "line 1: this step has no 'step', but others of the same run do. Number all of them or \
             none",
        ),
        (
            line(json!({"action": "read", "time": "noon"})),
            "line 2: 'time' must be a time such as 2026-01-31T12:00:00Z, or a number of seconds \
             since 1970",
        ),
    ] {
        assert_eq!(problem(&[good.clone(), bad]), expected);
    }
    // The first line can be the wrong one too.
    let nameless = json!({"harness": "h", "task": "t", "action": "read"});
    assert_eq!(problem(&[nameless]), "line 1: 'agent' is missing");
    let nameless = json!({"task": "t", "action": "read"});
    assert_eq!(problem(&[nameless]), "line 1: 'harness' is missing");
    let empty = problem(&[line(json!({}))]);
    assert!(empty.starts_with("line 1: a step needs"), "{empty}");
}

#[test]
fn two_runs_under_one_name_are_noticed() {
    let step = line(json!({"action": "read"}));
    let end = line(json!({"status": "completed"}));
    assert_eq!(
        problem(&[step.clone(), end, step]),
        "line 3: line 2 already ended this run. If this is another run of the same task, tell them \
         apart with 'run'"
    );
    let numbered = line(json!({"action": "read", "step": 1}));
    assert_eq!(
        problem(&[numbered.clone(), numbered]),
        "line 2: the run has a second step 1. If this is another run of the same task, tell them \
         apart with 'run'"
    );
    let of = |version: &str| line(json!({"action": "read", "harness_version": version}));
    assert_eq!(
        problem(&[of("1"), of("1"), of("2")]),
        "line 3: 'harness_version' must be the same in the whole run, which started on line 1"
    );
}

#[test]
fn tasks_of_two_groups_can_have_the_same_name() {
    let of = |group: Value, action| line(json!({"action": action, "group": group}));
    let (shop, blog) = (
        |action| of("shop".into(), action),
        |action| of("blog".into(), action),
    );
    let traces = read(&[shop("read"), blog("test"), shop("edit")]).unwrap();
    let found = traces.iter().map(|trace| {
        let group = trace.origin.group.as_deref().unwrap();
        (group, steps(trace.actions.as_ref().unwrap()))
    });
    assert_eq!(
        Vec::from_iter(found),
        [("shop", vec!["read", "edit"]), ("blog", vec!["test"])]
    );

    let none = || of(Value::Null, "read");
    let mut other = line(json!({"action": "read"}));
    other["agent"] = "another".into();
    assert_eq!(
        problem(&[shop("read"), other, blog("read"), none(), none()]),
        "line 4: this line has no 'group', but line 3 of the same run does. Name it on every line \
         of the run"
    );
}

#[test]
fn a_number_that_is_too_large_is_a_mistake_where_it_counts() {
    let step = line(json!({"action": "read"}));
    let read = |more: &str| {
        let start = r#"{"harness": "h", "agent": "a", "task": "t", "#;
        read_traces(
            &format!("{step}\n{start}{more}}}"),
            &ToolMap::default(),
            None,
        )
    };
    for number in ["1e999", "-1e999", "Infinity", "-Infinity"] {
        for name in ["score", "cost_usd"] {
            let more = format!(r#""status": "completed", "solved": true, "{name}": {number}"#);
            let expected =
                format!("line 2: '{name}' must be a number without quotes, up to 1.7e308");
            assert_eq!(read(&more).unwrap_err().to_string(), expected, "{number}");
        }
        for name in [
            "group",
            "run",
            "harness_version",
            "tool",
            "arguments",
            "step",
            "time",
        ] {
            let more = format!(r#""action": "read", "{name}": {number}"#);
            let problem = read(&more).unwrap_err().to_string();
            assert!(
                problem.starts_with(&format!("line 2: '{name}' must be ")),
                "{problem}"
            );
        }
        // Nothing here looks at such an argument.
        let more = format!(r#""action": "run", "arguments": {{"wait": {number}}}"#);
        assert!(read(&more).unwrap()[0].actions.is_ok(), "{number}");
    }
    // Python writes this if there is no value.
    let none = read(r#""status": "completed", "score": NaN"#).unwrap();
    assert_eq!(none[0].outcome, Outcome::default());
    let large = read(r#""status": "completed", "score": 1.7e308"#).unwrap();
    assert_eq!(large[0].outcome.score, Some(1.7e308));
}

#[test]
fn a_call_without_an_action_does_not_hide_behind_one_that_has_it() {
    let told = line(json!({"tool": "poke", "action": "edit"}));
    let untold = line(json!({"tool": "poke", "arguments": {"what": "x"}}));
    for lines in [[&told, &untold], [&untold, &told]] {
        let trace = read(&lines.map(Clone::clone)).unwrap().remove(0);
        let unknown = UnknownTools::in_trace(&trace.origin, &trace.actions.unwrap()).unwrap();
        let asked = unknown.to_string();
        assert!(
            asked.contains("poke = \"?\"  # 2 calls in 1 run, with what"),
            "{asked}"
        );
    }
}

proptest! {
    /// The numbers of the steps say their order, whatever the order of the lines is.
    #[test]
    fn numbered_steps_can_come_in_any_order(
        numbers in prop::collection::btree_set(1u32..1000, 1..20),
        seed in any::<prop::sample::Index>(),
    ) {
        let names = ["read", "search", "edit", "run", "test", "other"];
        let numbers: Vec<u32> = numbers.into_iter().collect();
        let name = |number: &u32| names[*number as usize % names.len()];
        let mut lines: Vec<Value> = numbers
            .iter()
            .map(|n| line(json!({"action": name(n), "step": n})))
            .collect();
        let first = seed.index(lines.len());
        lines.rotate_left(first);
        let trace = read(&lines).unwrap().remove(0);
        let expected: Vec<&str> = numbers.iter().map(name).collect();
        let actions = trace.actions.unwrap();
        prop_assert_eq!(steps(&actions), expected);
    }
}
