# Changelog

## 0.3.0 (not released yet)

There was no version 0.2.

### New

**Is it the agent or the harness?**

- `halbrand check` reads a folder of traces and says whether the harness could explain the differences between your agents. The answer is YES, NO or CAN'T TELL. [How it works and how often it is wrong](docs/method-check.md).
- `halbrand diff` compares the runs of an old and a new version of an agent. It says whether the new one is worse, and whether it acts differently. With `--markdown`, you can post the answer on a pull request. [How it works and how often it is wrong](docs/method-diff.md).
- Both count [related tasks](docs/import.md#groups-of-related-tasks), such as those of one repository, only once if you name their groups.
- `check` says what it did not see. It counts failed and missing runs by agent and harness, and says up to which step it looked. A NO must also hold for the length of the whole runs. A NO about scores must hold whether the runs without a score were good or bad, including failed runs that were tried again. If the scores do not seem to have the same unit, there is no NO.
- `--cutoffs` sets how much of each run `check`, `diff` and `import` look at.
- If a harness was updated during a study, `check` shows [each version](docs/harness-check.md#versions-of-a-harness) in a row of its own.
- Both have exit codes for [checks in CI](docs/pipelines.md). In a terminal, they show how far they are if they take longer than a second.

**Your own traces**

- `halbrand import` makes a study from a folder of traces. It reads OpenHands, mini-swe-agent, SWE-agent, Claude Code, Codex, Inspect, and the jobs of Harbor. It also reads [traces of OpenTelemetry](docs/opentelemetry.md) in OTLP JSON, which many other programs can write. It uses a run of these only if the spans show which calls the agent made, and says why it refuses the others. For any other harness, there is [a small format that you can write yourself](docs/import.md#a-format-you-can-write-yourself).
- The readers were tried with files of 20 real programs running against a scripted model, so that the calls of each run are known. [The scripts](tests/real-traces/README.md) are in the repository.
- An import keeps the type and order of the actions, and the score and cost of each run. It keeps no messages, no code and no arguments of commands.
- An import warns about what could mislead you, such as traces that do not say how their run ended, copies of a trace, or files that do not fit the layout.
- If a trace uses a tool that Halbrand does not know, the import stops and asks what the tool does. `--list-tools` and `--tools` let you answer in a file.

**Studies**

- `halbrand` is now also a program that needs no Python. The Python package has the same commands and needs no other package.
- `halbrand plan` says which runs are missing. It also warns if something in the recording setup, such as the platform, gives the agent away.
- `halbrand audit` also tries itself on shuffled names. If those pass too, it says that a pass means nothing.
- `halbrand report` shows what is known about a study so far. `halbrand new` starts an empty study, and `halbrand withdraw` takes a run or a person out of one.
- Every command prints one readable screen. `--json` prints [the full report](docs/reports.md).
- `halbrand demo` shows a YES and a NO on made-up agents. `halbrand demo --traces` writes made-up traces to try the commands on.
- Cutoffs can be counted in steps, for traces without times.
- `@halbrand/browser` records a whole page with `recordPage()`, and sends the events with `sendBatches()` until your server has them. Input with a pen has a mode of its own. [Record in the browser](docs/browser.md).
- Python has a type for every report, and exact errors such as `NotReadyError`. [Using Halbrand from Python](docs/python.md).
- [The Rust library `halbrand`](docs/rust.md) has every command.
- There is a first [study on real traces](studies/swe_bench_harness/REPORT.md).

### Breaking changes

| What changed | What to do |
| --- | --- |
| Studies made with 0.1.0 cannot be opened, because models were stored in a way that could run code. | Make the study again from your recordings. |
| Some features were corrected. | Train your models again. |
| `plan`, `audit`, `fit`, `test`, `compare` and `demo` print text instead of JSON. | Add `--json`. The fields have changed too: see [Reports as JSON](docs/reports.md). |
| `halbrand demo` shows the harness check. | For the old demo, use `--preset companion`. |
| Unknown settings in `study.toml`, and settings that cannot work, are errors. | Correct the setting that the error names. [All settings](docs/settings.md). |
| `claim = "operator_mode"` is refused, because no command could answer it. | Use `model_family` or `model_release` if the study compares agents. |
| `Study.audit`, `train` and `evaluate` have no `extract_options`. | Write these options under `[extract]` in `study.toml`. |
| `compute_frontier` has no `bnb_width_limit` and `bnb_node_budget`. | Use `work_limit` and `time_limit_s`. |
| `RunBundle.write_model` needs `sources`. | Give the ids of the runs that the model was made from. |
| The Python module `halbrand.hollin` is now `halbrand.models` and `halbrand.continuity`. | Import `compute_agent_scorecard` from `halbrand.models`, and everything about the continuity of a user from `halbrand.continuity`. |
| The Python module `halbrand.niniel` is now `halbrand.demo`. | Change the import. The functions have the same names. |
| The classes for models, the naming gate and preprocessing are gone. | Use `Study.train`, and `score_model` from `halbrand.models`. |
| The function `paired_factor_switches` is gone. | Use `compute_agent_scorecard` from `halbrand.models`. Its report has the same counts under `paired_sensitivity`. |
| `core_version`, `sha256_hex`, `apply_withdrawal`, `ensure_record_permitted`, `verify_bundle_compatibility` and `replay_bounded_queue` are no longer in `halbrand`. | Use `halbrand.__version__`, `hashlib.sha256` and `Study.withdraw`. Halbrand makes the other checks itself. |
| The functions for the continuity of a user need the names and units of the features, and the person of each sample. | See [Is it still the same person?](docs/continuity.md) |
| `write_labels` refuses labels of the kind `self_declared`. | If you trust the names in your traces, pass `allow_self_declared=True`. |
| numpy, pyarrow, scipy and scikit-learn are no longer installed with Halbrand. | Install them yourself if your own code needs them. |
| The same `seed` gives other random numbers. | Expect small differences in intervals and made-up studies. |
| Building from source needs Rust 1.89. | Update Rust. |
| `@halbrand/browser` loads its own WebAssembly and marks times as those of the device. | See [Record in the browser](docs/browser.md). |

### Fixed

Each of these could make a result of 0.1.0 wrong.

**Audit**

- A task with a missing or failed run was left out. It now stays in the total.
- The audit did not look at the same features as the models.
- A search that was not finished was reported as "no view passes". It is now `unresolved`.
- A high `solver_width_cap` gave wrong answers, and `max_known_errors` had no effect.
- A study without outsiders could pass.

**Models and the test**

- The naming gate opened without enough evidence. It now stays shut and says why.
- The limit for naming outsiders was tested on agents that the model had already seen.
- The runs that chose the model also set its gate.
- Failed runs were used for training.
- Agents that share no harness could count as comparable.
- Confidence intervals were too narrow if there were few groups of related tasks.
- Related tasks could end up in both training and test.
- Nothing said how often the test set was opened. Every opening is now recorded.
- If a run of a task failed, the whole block counted as failed in the test, even if a repeat of the same run got its right name.

**Studies**

- A withdrawal did not reach every model and report. It now does, and `--delete` also removes the records.
- A changed or damaged file was not noticed. Every file but `manifest.json` is now compared with its checksum when it is read.
- A command that was stopped could leave a broken study. A command now stores everything or nothing.
- Free text, impossible times and labels that contradict each other were stored. They are now refused.
- `vary`, `group_by`, `claim` and `retention_days` had no effect.

**Recording and replay**

- The result depended on the order in which events were written down.
- An event that arrived after the cutoff could change the result before it.
- Lost events were not counted for each run. A run that lost events is now marked and never gets a name.
- Times of a device could be used as if they were times of the server.
- Python and the browser could differ in the last digit.

## 0.1.0 (2026-12-29)

First public version. Do not rely on its audit, and do not open studies from other people with it: see [Known issues](KNOWN_ISSUES.md#if-you-use-version-010).
