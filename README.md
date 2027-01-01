# Halbrand

**Find out whether a comparison between AI agents is about the agents or about the harness they ran in.**

[![CI](https://github.com/myselfadityaranjan/halbrand/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/myselfadityaranjan/halbrand/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](https://github.com/myselfadityaranjan/halbrand/blob/main/LICENSE)
[![Python 3.11+](https://img.shields.io/badge/Python-3.11%2B-3776AB.svg)](https://github.com/myselfadityaranjan/halbrand/blob/main/pyproject.toml)
[![Rust 1.89+](https://img.shields.io/badge/Rust-1.89%2B-orange.svg)](https://github.com/myselfadityaranjan/halbrand/blob/main/Cargo.toml)

A harness is the program around a model. It gives the model its tools and runs what the model asks for. OpenHands and mini-swe-agent are two of them. An agent is what you compare. Most often this is the model, such as GPT-5, without its harness. If two agents behave differently, could the harness explain the difference? Halbrand reads the traces of their runs, which are the files that the harness wrote, and answers YES, NO or CAN'T TELL.

This is a part of its answer for two models that worked on the 500 tasks of SWE-bench Verified in both harnesses. The traces are public:

<!-- not printed: the public traces are too large to run it here -->
```text
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents                Harness          Tasks          5 steps  10 steps  20 steps  40 steps
  gpt-5 vs qwen3-coder  mini, openhands    500  within      91%       96%       98%       99%
                                                across      40%       31%       49%       90%
  -> Compare them within one harness at a time, and say which.
```

`mini` is mini-swe-agent, and a step is one action, such as reading a file. Read the column for 10 steps. A small program, called a classifier, saw the first 10 steps of two runs and had to say which model made which. If it had learned from other tasks in the same harness, it was right 96% of the time. If it had learned in the other harness, it was right 31% of the time, and a coin toss gives 50%. So what looks typical of GPT-5 in one harness looks typical of Qwen3-Coder in the other. A part of this could come from the version, because GPT-5 ran in mini-swe-agent 1.7.0 and Qwen3-Coder in 1.0.0.

## Install and try it

Download a prebuilt Python wheel from [GitHub Releases](https://github.com/myselfadityaranjan/halbrand/releases/tag/v0.3.0) (`pip install halbrand-0.3.0-*.whl`), or build from source with [Rust](https://rustup.rs) 1.89 or newer and Python 3.11 or newer. Run `python3 --version` first. If it says less than 3.11, as on many Macs, install [a newer Python](https://www.python.org/downloads/) and use its name in the third line, such as `python3.13`. The source build can take ten minutes.

<!-- For the release, replace the block below by: pip install halbrand (or: cargo install halbrand) -->
<!-- not run: it needs the network -->
```sh
git clone https://github.com/myselfadityaranjan/halbrand.git
cd halbrand
python3 -m venv .venv && source .venv/bin/activate
pip install .
```

In a new terminal, go to this folder and run `source .venv/bin/activate` again. If you want only the command and no Python, run `cargo install --locked --path crates/halbrand` instead of the last two lines.

These commands work at once, on made-up agents:

<!-- run -->
```sh
halbrand demo
halbrand demo --traces traces
halbrand check traces
halbrand diff traces traces --agents careful,quick
```

`demo` shows a finished answer and keeps its study in `demo.hb`. `demo --traces` writes a folder of traces. `check` asks whether the harness could explain the differences between the agents in that folder. `diff` asks whether `quick` is worse than `careful`, as if it were the new version. [Get started](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/start.md) explains every line on the screen.

## Your own traces

Put one file for each run into a folder, as `harness/agent/task.json`:

<!-- not printed: a picture of a folder -->
```text
my-traces/
  openhands/gpt-5/task-1.json
  openhands/qwen3-coder/task-1.json
  mini-swe-agent/gpt-5/task-1.json
  mini-swe-agent/qwen3-coder/task-1.json
```

Then run `halbrand check my-traces`. It writes nothing and sends nothing. You need at least 10 tasks that both agents ran in both harnesses. With 100, you will often find out that the harness matters. To find out that it does not matter, plan for 300 or more. With fewer tasks, the answer is often CAN'T TELL.

Halbrand reads the traces of:

- Claude Code, Codex, Inspect, mini-swe-agent, OpenHands and SWE-agent
- the jobs folder of [Harbor](https://github.com/harbor-framework/harbor), with `--layout harbor`
- many other programs, through [OpenTelemetry](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/opentelemetry.md) in OTLP JSON
- any other harness, if you write [one JSON object per line](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/import.md#a-format-you-can-write-yourself)

[Import your traces](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/import.md) covers other folders and formats.

## What it answers

- **Is my result about the agents or the harness?** `halbrand check` compares every pair of agents across harnesses. [Is it the agent or the harness?](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/harness-check.md)
- **Is the new version of my agent worse?** `halbrand diff` compares the results and the behaviour of two versions, and its exit code can stop a pipeline. [Is the new version worse?](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/compare-versions.md)
- **Can an agent be recognised by its behaviour?** `halbrand plan`, `audit`, `fit` and `test` lead from the plan to a test on tasks that were kept aside. [Recognise an agent](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/recognise.md)

## From Python and Rust

<!-- run -->
```python
import halbrand as hb

study = hb.Study.from_traces("traces", "from-python.hb")
print(hb.report_text("check", study.check()))
```

<!-- run -->
```rust
use halbrand::{ImportOptions, Study};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (study, _) = Study::import("traces", "from-rust.hb", &ImportOptions::default())?;
    println!("{}", study.check()?);
    Ok(())
}
```

More: [Python](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/python.md), [Rust](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/rust.md).

## How far you can trust it

Halbrand is alpha software ([known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md)). These error rates are for version 0.3.0:

- **`check` rarely says YES by mistake.** We made up agents for which the harness does not matter, and ran 80 to 200 studies of each kind and size. In the worst case, 7 of 200 said YES. This does not count studies in which runs fail because of their result. There, [a false YES about scores can be common](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/method-check.md#with-failed-runs).
- **`check` often says CAN'T TELL.** With 100 tasks and a harness that does not matter, 4 of 5 studies ended that way.
- **`diff` rarely says WORSE by mistake.** We made up versions that do not differ, and named the groups of related tasks. At most 3.1% of the studies of each kind said WORSE. We also took runs of real agents, and let a coin decide for each task which of two agents is the new version. Then at most 3.2% said WORSE.
- **Both need to know which tasks are related**, for example because they come from one repository. [Name their groups](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/import.md#groups-of-related-tasks). In the worst cases that we tried without names, 91 of 200 studies got a false YES from `check`, and 35% got a false WORSE from `diff`.
- **Nobody has recognised real agents reliably with it.** [Our study](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/swe_bench_harness) tried 72 cases. They differ in the agents, in what a classifier sees of a run, and in how much of the run it sees. In no case did a classifier meet the rules that we had fixed beforehand.
- **Much has never been tried.** Only published traces of mini-swe-agent and OpenHands were read. We wrote the import of the other formats from their source code and documentation, and never tried it on files from real runs. It may refuse your file or read it wrongly. `diff` has not been tried on two versions of one real agent.

## More

- [Documentation](https://myselfadityaranjan.github.io/halbrand/) and [examples](https://github.com/myselfadityaranjan/halbrand/tree/main/examples)
- [Contributing](https://github.com/myselfadityaranjan/halbrand/blob/main/CONTRIBUTING.md), [changes](https://github.com/myselfadityaranjan/halbrand/blob/main/CHANGELOG.md) and [security problems](https://github.com/myselfadityaranjan/halbrand/blob/main/SECURITY.md)
- [Responsible use](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/responsible-use.md): a name from Halbrand is not proof, and people should agree before their behaviour is recorded
- [How to cite Halbrand](https://github.com/myselfadityaranjan/halbrand/blob/main/CITATION.cff)

Copyright 2026 Aditya Ranjan. Licensed under the [Apache License 2.0](https://github.com/myselfadityaranjan/halbrand/blob/main/LICENSE).
