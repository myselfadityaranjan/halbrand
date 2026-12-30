# Changelog

## 0.3.0 (not released yet)

There was no 0.2 release. Its changes are included here.

**Bundles from 0.1.0 cannot be opened.** Create them again from your recordings.

### Added

- `halbrand check` tells whether the harness could explain the differences between agents, on one screen or as JSON. It runs in Rust, in the new crate `halbrand-check`, and [its error rates are measured](docs/harness-check.md#how-often-it-is-wrong).
- `halbrand import` turns a folder of traces into a study. It reads OpenHands, mini-swe-agent, SWE-agent, Claude Code, Codex, JSON logs of Inspect, and the runs of a [Harbor](https://github.com/harbor-framework/harbor) job with `--layout harbor`.
- A [trace format of our own](docs/data-contract.md#a-format-you-can-write-yourself), with one JSON object per line, for harnesses that Halbrand does not know.
- `halbrand import` stops if it meets a tool that it does not know. `--list-tools` prints the tools in a folder as a file, and `--tools FILE` reads the file that says what they do.
- The report of an import says how many shell commands could not be told, and warns if too much of what an agent did is unclear.
- `halbrand.extract_features` extracts many views and cutoffs in one call. A check of 5,000 real traces moves 62 MB instead of 740 MB.
- `halbrand.to_server_clock` converts the times of a device, and a batch can safely be sent twice, even if the offset was estimated anew.
- [What each view measures](docs/features.md) explains every number and setting.
- Cutoffs can be counted in steps, for recordings without times.
- `halbrand withdraw` removes a trial or participant, and blocks every model and report that used it.
- `halbrand plan`, `audit`, `fit`, `test` and `compare` print one readable screen. `--json` gives the full report.
- `halbrand plan` says which runs are missing and [how many tasks each part has](docs/plan.md). It expects every listed agent to run every task in each harness and condition that any trial used, and its exit code covers all four parts. Trials that you add later join the study when `plan` runs again, until the test set was opened.
- A warning when the recording setup alone gives an agent away, when a part has no usable run of an agent, and when an outsider agent is named more often than the limit allows.
- The audit shuffles the names of the agents. If shuffled names pass too, it says `bound_is_uninformative`.
- `halbrand compare` shows wrong names, silence, outsiders and changed settings. It says whether both models learned from the same data and whether the difference could be chance.
- An optional table `outcomes` for the score, success and cost of each trial.
- [Every table and column](docs/data-contract.md) is documented, with a complete example that builds a study from your own records.
- `halbrand.grouped_interval`, a confidence interval that holds with few groups of related trials, if the groups have similar sizes.
- Settings in `study.toml` for the action vocabulary, the naming gate and the grouping of related tasks.
- The first [study on real traces](studies/swe_bench_harness/REPORT.md).
- One wheel per system for Python 3.11 and later, including Windows and Python 3.14.
- Type information for editors and type checkers.

### Changed

- Studies are planned, stored, audited, trained and tested in Rust, in the crates `halbrand-westfold`, `halbrand-bundle`, `halbrand-estel` and `halbrand-hollin`. pyarrow is no longer needed. A study of 5,000 trials needs about half the memory.
- Every record is checked when it is written. Errors name the trial and the field, and never repeat the value.
- A write that fails or is stopped leaves the study as it was, and programs that write at the same time wait for each other.
- Audits of any size are solved exactly, with the same answer on every machine. `solver_work_limit` replaces the time limit in most cases, `solver_width_cap` can be at most 20, and `compute_frontier` replaces `solve_frontier`.
- Studies with 3 to 5 groups of related tasks always get a fit, a calibration and a test part. Existing splits stay as they are.
- If several limits of the naming gate are equally good in calibration, the strictest are used. The outsider limit also applies to `cell_purity`.
- Logistic regression is solved to the optimum, so a newly trained model can differ slightly from one trained before.
- Scorecards use the new interval, as `uncertainty.accuracy`.
- `halbrand.hollin` no longer exports the classes for estimators, the gate and preprocessing. Use `Study.train` and `score_model`.
- Traces are read by Rust, in the new crate `halbrand-traces`. `halbrand.adapters.read_trace` takes the text of a trace and detects its format.
- `halbrand import` keeps repeated runs of a task, stores the version of the harness for each run, follows links, and names the files it could not read. It reads the folder in Rust and uses all processor cores.
- Shell commands are read as a shell reads them. Python code in a command that writes files is an `edit`, code that starts tests is a `test`, and test runners of other languages are known. About 2% of the commands in the public SWE-bench traces count as something else than before, so import older studies again.
- Repeats of a task form blocks of their own, so agents can have different numbers of repeats.
- Two different runs never share an id. Only names that would look the same when joined get a new one, such as the second run of `t` and the first run of `t/2`.
- The naming gate stays closed unless calibration data supports opening it.
- Outsiders are split by agent, so test outsiders were never seen earlier.
- Models are stored as JSON instead of pickle.
- Settings that are unknown or cannot work are errors.
- The browser package loads its own WebAssembly and marks recorded times as device time. It sends events in batches, limits its memory, counts lost events, and has types for settings and results.
- Python and the browser package give the same features to the last digit.
- Some features are corrected, so the extractor revision is `gil-1.2.0` and models must be trained again.
- Settings under which a trial without events would count as evidence are errors, and so is a pointer movement above 2^53 - 1.
- scikit-learn 1.6 is the oldest supported version.
- Building from source needs Rust 1.89 or newer.

### Fixed

- Several problems that could make an audit recommendation, a rejection rate or a withdrawal wrong. [KNOWN_ISSUES.md](KNOWN_ISSUES.md#fixed-on-main) lists each of them.

## 0.1.0 (2026-12-29)

First public version. Do not rely on its audit recommendations: see [KNOWN_ISSUES.md](KNOWN_ISSUES.md).
