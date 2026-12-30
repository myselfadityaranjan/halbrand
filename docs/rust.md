# Use Halbrand from Rust

The crate `halbrand` has every step of the command line as a function. Each one returns a report that you can print, serialize or look into.

The examples read the made-up traces that `halbrand demo --traces traces` writes.

## Add the crate

The crate is not on crates.io. Take it from the repository:

<!-- not run: it downloads the repository -->
```toml
[dependencies]
halbrand = { git = "https://github.com/myselfadityaranjan/halbrand", default-features = false }
```

It needs Rust 1.89 or later. `default-features = false` leaves out the command line and its dependencies.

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
- The last argument is a function that hears how much is done, in percent.
- `println!` prints the text that the command line shows. For JSON, give the report to `serde_json::to_string`. [Reports as JSON](reports.md) lists the fields.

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
let (study, import) = Study::import("traces", "study.hb", &options)?;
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

`diff` asks whether the new version of an agent does worse than the old one:

<!-- run -->
```rust
use halbrand::{diff, DiffAnswer, DiffOptions};

let options = DiffOptions {
    agents: Some(["careful".into(), "quick".into()]),
    margin: 0.1,
    ..DiffOptions::default()
};
let report = diff("traces-old", "traces-new", &options, &|_| ())?;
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

## Every step of a study

`Study::open` opens a study that is there. Each step stores its report in the study:

<!-- run -->
```rust
use halbrand::{AuditOptions, EstimatorName, FitOptions, Study, TestOptions};

let study = Study::open("study.hb");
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

`study.bundle()` reads and writes the tables of a study, and `halbrand::records` has the types of their rows. [Files of a study](data-contract.md) describes them. `halbrand::demo` makes [studies to try](demos.md).

## When something goes wrong

Every function returns a `halbrand::Error`. Its message says what is wrong and what to do. Match on a variant if your program should react to one kind of error only:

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

## Stop a step

A step can take a while. Another thread can stop it:

<!-- run -->
```rust
use halbrand::{Error, Study};

let study = Study::open("study.hb");
let stop = study.stop_signal();
std::thread::spawn(move || stop.stop()).join().unwrap();
assert!(matches!(study.check(), Err(Error::Stopped)));
```

A step that was stopped stores nothing. The signal also stops every later step of this `Study`, so open the study again to go on. `ImportOptions` has a field `stop` for `check_traces`, `diff` and `Study::import`.

If another program is changing the same study, a step waits until that is done. `Study::open("study.hb").on_wait(|message| eprintln!("{message}"))` says so after a second.
