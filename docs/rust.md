# Use Halbrand from Rust

The crate `halbrand` has a function for every command of the command line. Most return a report that you can print and serialize.

The examples read the made-up traces that `halbrand demo --traces traces` writes. For that, [install the command](start.md#1-install-halbrand) first. Put each one into a function that returns an error, such as `fn main() -> Result<(), Box<dyn std::error::Error>>`, and end it with `Ok(())`.

## Add the crate

The crate is not on crates.io. Take it from the repository:

<!-- not run: it downloads the repository -->
```toml
[dependencies]
halbrand = { git = "https://github.com/myselfadityaranjan/halbrand", default-features = false }
```

It needs Rust 1.89 or later. `default-features = false` leaves out the command line and its dependencies.

Run your program with `cargo run --release`. Without `--release`, a check takes many times longer.

Add this to the `Cargo.toml` of your program too:

<!-- not run: it only changes how a program is built -->
```toml
[profile.release]
overflow-checks = true
```

Then a number that gets too large for its type stops your program. Without it, a release build goes on with a wrong number. Halbrand has this setting for its own programs, but Cargo uses only the settings of the program that you build.

`cargo doc --package halbrand --open` shows the documentation of every type.

## Check a folder of traces

`check_traces` asks whether the harness could explain the differences between your agents. It writes nothing:

<!-- run -->
```rust
use halbrand::{check_traces, Answer, ImportOptions, Selection};

let agents = Selection {
    agents: vec!["twin-a".into(), "twin-b".into()],
    ..Selection::default()
};
let (check, _) = check_traces("traces", &ImportOptions::default(), &agents, &|_| ())?;

if check.found.answer() == Answer::Yes {
    println!("The harness matters.");
}
println!("{check}");
```

<!-- printed -->
```text
The harness matters.
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents            Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  twin-a vs twin-b  editor, terminal     60  within      87%       87%       87%       87%
                                             across      14%       15%       14%       14%
  -> Compare them within one harness at a time, and say which.
...
```

- `Selection` picks agents and harnesses. `Selection::default()` looks at all of them.
- The last argument is a function. The check calls it with the progress in percent.
- `println!` prints the text that the command line shows. For JSON, give the report to `halbrand::serde_json::to_string`. [Reports as JSON](reports.md) lists the fields.

[Is it the agent or the harness?](harness-check.md) explains the answers.

## Say how your traces are laid out

<!-- run -->
```rust
use halbrand::{ImportOptions, Study, ToolMap};

let options = ImportOptions {
    layout: "{harness}/{agent}/{task}.json".parse()?,
    tools: "[my-harness]\nopen_file = \"read\"".parse::<ToolMap>()?,
    cutoffs: vec![5, 10],
    ..ImportOptions::default()
};
let (study, import) = Study::import("traces", "rust.hb", &options)?;
println!("{} tasks", import.tasks);
for warning in &import.warnings {
    println!("Warning: {warning}");
}
```

<!-- printed -->
```text
60 tasks
Warning: The tools file has rules for my-harness, but no harness in these traces has such a name, so they were not used.
```

`Study::import` stores the traces as a study. The options mean the same as those of [`halbrand import`](commands.md#halbrand-import). `ToolMap::from_file` reads a [file with rules for tools](import.md#tools-that-halbrand-does-not-know).

## Compare two versions of an agent

`diff` asks whether the new version of an agent does worse than the old one. One folder can stand on both sides. Here `quick` plays the new version of `careful`:

<!-- run -->
```rust
use halbrand::{diff, DiffAnswer, DiffOptions};

let options = DiffOptions {
    agents: Some(["careful".into(), "quick".into()]),
    margin: 0.1,
    ..DiffOptions::default()
};
let report = diff("traces", "traces", &options, &|_| ())?;
let answer = match report.found.answer() {
    DiffAnswer::Worse => "do not merge",
    DiffAnswer::CannotTell => "run more tasks",
    DiffAnswer::NoWorse | DiffAnswer::Better => "go on",
};
println!("{answer}: {}", report.found.finding());
```

<!-- printed -->
```text
do not merge: The new version solves fewer tasks.
```

`margin` is the largest loss that you accept, as a share of the range of scores. `report.to_markdown()` makes a comment for a pull request. [Is the new version worse?](compare-versions.md) explains the answers.

## Every command

`Study::open` opens a study that is there. Most calls store their report in it. `plan`, `audit`, `fit` and `test` are for a study that trains a model to name agents. [Recognise an agent](recognise.md) explains them in this order.

<!-- run -->
```rust
use halbrand::{AuditOptions, EstimatorName, FitOptions, Study, TestOptions};

let study = Study::open("rust.hb");
study.plan()?;
let audit = study.audit(&AuditOptions {
    target: Some(20),
    ..AuditOptions::default()
})?;
let fit = study.fit(&FitOptions {
    estimator: EstimatorName::WhiteTree,
    challenger: None,
    ..FitOptions::default()
})?;
let test = study.test(&TestOptions::default())?;
println!("{}", test.selected_model);
```

<!-- printed -->
```text
white_tree
```

| In Rust | On the command line |
| --- | --- |
| `check_traces(traces, options, only, progress)` | `halbrand check TRACES` |
| `diff(old, new, options, progress)` | `halbrand diff` |
| `Study::import(traces, out, options)` | `halbrand import` |
| `Study::create(folder, study_toml, new)` | `halbrand new` |
| `study.check()` | `halbrand check` |
| `study.check_some(only, progress)` | `halbrand check --agents` |
| `study.plan()` | `halbrand plan` |
| `study.audit(options)` | `halbrand audit` |
| `study.fit(options)` | `halbrand fit` |
| `study.test(options)` | `halbrand test` |
| `study.report()` | `halbrand report` |
| `study.withdraw(record_id, reason)` | `halbrand withdraw` |
| `study.delete_withdrawn()` | `halbrand withdraw --delete` |
| `compare(a, b)` | `halbrand compare` |

`halbrand::demo` makes [studies to try](demos.md).

## Find the name of a type

What a function takes or returns is at the top of the crate, such as `halbrand::PlanReport`. What is inside it is in one of four modules:

| Module | Holds what is inside | Described in |
| --- | --- | --- |
| `halbrand::reports` | a report | [Reports as JSON](reports.md), with the same names |
| `halbrand::reports::diff` | the report of `diff` | [the part about `halbrand diff`](reports.md#halbrand-diff) |
| `halbrand::records` | a study, which `study.bundle()` reads and writes | [Files of a study](data-contract.md) |
| `halbrand::settings` | a `study.toml` or a `Layout` | [Settings of a study](settings.md) |
| `halbrand::errors` | a `halbrand::Error` | [When something goes wrong](#when-something-goes-wrong) |

This function takes one line of a check:

<!-- run -->
```rust
use halbrand::reports::HarnessComparison;

fn agents(line: &HarnessComparison) -> String {
    line.agents.join(" and ")
}

let check = halbrand::Study::open("rust.hb").check()?;
let lines: Vec<String> = check.found.comparisons.iter().map(agents).collect();
println!("{}", lines[0]);
```

<!-- printed -->
```text
careful and quick
```

You need no other crate for this. The crate `serde_json` is there as `halbrand::serde_json`, because some records hold a JSON value.

## Build a study from your own records

`Study::create` makes a study without runs from the text of a [`study.toml`](settings.md). This example takes the settings of another study. Then `study.bundle()` writes the tables, and `halbrand::records` has a type for the rows of each table:

<!-- run -->
```rust
use halbrand::records::{
    AssignmentRecord, ClockDomain, ContextRecord, LabelRecord, ObservationRecord, PlannedRole,
    TerminalStatus, Trust,
};
use halbrand::{NewStudy, Study};

let settings = std::fs::read_to_string("rust.hb/study.toml")?;
let study = Study::create("my-study.hb", &settings, NewStudy::default())?;
let bundle = study.bundle();

// The name of the run, its task, and whether a model may name its agent.
let run = "task-1/terminal/careful";
let done = AssignmentRecord::new(run, "task-1", PlannedRole::Known);
let too_slow = AssignmentRecord {
    terminal_status: TerminalStatus::TimedOut,
    ..AssignmentRecord::new("task-2/terminal/careful", "task-2", PlannedRole::Known)
};
bundle.write_assignments(&[done, too_slow])?;

let actions = (0..).zip(["read", "edit", "test"]);
let events = actions.map(|(place, action)| {
    // This study counts steps, so the number of the step stands for both times.
    let step = place as i64 + 1;
    ObservationRecord {
        clock_domain: ClockDomain::StepOrder,
        ..ObservationRecord::new(run, place, action, step, step)
    }
});
bundle.write_observations(&events.collect::<Vec<_>>())?;
bundle.write_context(&[ContextRecord::new(run, "task-1", "terminal")])?;
bundle.write_labels(&[LabelRecord::new(run, "careful")], Trust::default())?;
```

- `new` takes what every row must have. All other fields get the value in the column "If left out" of [Files of a study](data-contract.md#tables-and-columns). That page also explains each field, with a complete example in Python.
- To give another field a value, end the row with `..AssignmentRecord::new(...)` as above. Then your program still compiles if a later version adds a field.
- `new` expects times of your server, in milliseconds from the start of the run. For steps, set `clock_domain` to `ClockDomain::StepOrder`. A study refuses the wrong one.
- `Trust::default()` accepts only labels that a lab verified. For others, set `inferred` or `self_declared` to `true`.
- The field `factors` of a `ContextRecord` holds the version of the harness and fields of your own: `[("harness_version".to_string(), Some(Factor::Text("1.4".into())))].into()`.

## When something goes wrong

Every step of a `Study` and every function at the top of `halbrand` returns a `halbrand::Error` if something is wrong. Its message says what to do. Match on a variant if your program should react to one kind of error only. Some variants hold a more exact error from `halbrand::errors`, such as `Error::Import(ImportError::NoFolder { .. })`:

<!-- run -->
```rust
use halbrand::{Error, ImportOptions, Study, TestOptions};

let (study, _) = Study::import("traces", "new.hb", &ImportOptions::default())?;
match study.test(&TestOptions::default()) {
    Ok(test) => println!("{test}"),
    Err(Error::StepFirst { step, .. }) => println!("run {step} first"),
    Err(other) => return Err(other.into()),
}
```

<!-- printed -->
```text
run fit first
```

Some calls return such an exact error themselves. What you do with `study.bundle()` returns a `BundleError`. Making a `Layout` or a `ToolMap` returns an `ImportError` or a `ToolMapError`. The settings, the manifest and the list of what was withdrawn have functions that return an `AnorError`. The operator `?` turns each of these into a `halbrand::Error`. Only `halbrand::demo` has an error that is no part of it, `DemoError`.

## Stop a call

A call can take a while. Another thread can stop it:

<!-- run -->
```rust
use halbrand::{Error, Study};

let study = Study::open("rust.hb");
let stop = study.stop_signal();
std::thread::spawn(move || stop.stop()).join().unwrap();
assert!(matches!(study.check(), Err(Error::Stopped)));
```

A call that was stopped stores nothing. The signal also stops every later call of this `Study`, so open the study again to go on.

For `check_traces`, `diff` and `Study::import`, use the field `stop` of `ImportOptions`. It stops every call that gets these options, and every study that you imported with them. The other way round, `study.stop_signal()` stops only that one study. So you can use the same options for many studies.

If another program is changing the same study, a call waits until that is done. `Study::open("rust.hb").on_wait(|message| eprintln!("{message}"))` says so after a second.

## Compare runs that you read yourself

If your program has its runs in memory, it can compare two versions without traces or a study. This takes a second crate:

<!-- not run: it downloads the repository -->
```toml
[dependencies]
halbrand-check = { git = "https://github.com/myselfadityaranjan/halbrand" }
```

Its function `halbrand_check::diff::compare` does what `halbrand diff` does. It is not the `compare` in the table above, which sets two studies side by side.

<!-- not run: crates/halbrand-check/tests/diff.rs compares it with an example that it runs -->
```rust
use halbrand_check::diff::{compare, Report, Versions};
use halbrand_check::{CheckError, Effort, Run};

/// These runs are made up. Read your own here.
fn run(version: &str, task: usize) -> Run {
    let solved = match version {
        "prompt-v1" => !task.is_multiple_of(10),
        _ => !task.is_multiple_of(4),
    };
    let tests = match version {
        "prompt-v1" => 2 + task % 3,
        _ => task % 2,
    };
    Run {
        agent: version.into(),
        harness: "mini".into(),
        harness_version: Some("1.7.0".into()),
        task: format!("task-{task}"),
        // Give related tasks the same group. These are not related.
        group: format!("task-{task}"),
        score: Some(if solved { 1.0 } else { 0.0 }),
        cost_usd: Some(0.20 + 0.03 * tests as f64),
        actions: [("read", 6 + task % 5), ("edit", 3), ("test", tests)]
            .map(|(action, times)| (action.to_string(), times as u64))
            .into(),
        ..Run::default()
    }
}

pub fn report() -> Result<Report, CheckError> {
    let versions = Versions {
        old: (0..100).map(|task| run("prompt-v1", task)).collect(),
        new: (0..100).map(|task| run("prompt-v2", task)).collect(),
        ..Versions::default()
    };
    compare(versions, Effort::default())
}

pub fn main() -> Result<(), CheckError> {
    print!("{}", report()?);
    Ok(())
}
```

`cargo run --release -p halbrand-check --example two_versions` prints this:

<!-- not printed: crates/halbrand-check/tests/diff.rs compares it with the example -->
```text title="The report"
Is the new version (prompt-v2) worse than the old one (prompt-v1)?

WORSE. The new version solves fewer tasks.

  Per run    Old    New         Change (95% interval)
  Solved   90.0%  75.0%  -15.0 points (-25.7 to -5.1)
  Actions   14.0   11.5           -2.5 (-2.7 to -2.3)
  Cost     $0.29  $0.21     -$0.07 (-$0.08 to -$0.07)

- Solved only before (20): task-12, task-16, task-24, task-28, task-32 and 15 more
- Solved only now (5): task-10, task-30, task-50, task-70 and task-90

Does it act differently?

YES. How strongly is not known, because these runs have no features.

  Actions per run  Old  New  Change (95% interval)
  test             3.0  0.5    -2.5 (-2.7 to -2.3)

- Old: prompt-v1, 100 runs of 100 tasks. New: prompt-v2, 100 runs of 100 tasks. Harness: mini
  1.7.0.
- A run of the new version costs 26% less.
- If nothing changed, about 1 comparison in 40 still says WORSE, and about 1 in 40 says YES to
  the second question.
```

`report.answer()` gives the answer, without the `found` of the example above. `report.to_markdown()` gives the same report to paste into a pull request, and `serde_json::to_string(&report)` gives all numbers.

What a run can say about itself:

| Field | Meaning | If you leave it out |
| --- | --- | --- |
| `task` | Runs are only compared with runs of the same task | The comparison is refused |
| `group` | Related tasks have the same group. All of them together count once | The task is related to no other |
| `score` | How well the run did. More is better, and 1 and 0 stand for solved and not solved | It has no known result |
| `completed` | Whether the run ended normally | It did |
| `actions` | How often the run did each kind of action | It says nothing on how the agent acts |
| `cost_usd` | What the run cost | Its cost is not compared |
| `harness`, `harness_version` | Where it ran | The version is unknown, and the report says so |
| `features` | One vector for each entry of `Versions::measures`. `Trials::measure` makes both from recorded events | The report does not say how strongly the versions differ |

Input that makes no sense is an error, not a report: a run without a task, runs of several agents in one version, or a score, cost or count above 1e15. The error names the version, the task and the position of the run in its list.
