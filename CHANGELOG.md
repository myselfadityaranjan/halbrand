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
- Settings in `study.toml` for the action vocabulary, the naming gate and the grouping of related tasks.
- Large audits are solved exactly as integer programs.
- The first [study on real traces](studies/swe_bench_harness/REPORT.md).
- One wheel per system for Python 3.11 and later, including Windows and Python 3.14.
- Type information for editors and type checkers.

### Changed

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
- Building from source needs Rust 1.85 or newer, because its dependencies do.

### Fixed

- Several problems that could make an audit recommendation, a rejection rate or a withdrawal wrong. [KNOWN_ISSUES.md](KNOWN_ISSUES.md#fixed-on-main) lists each of them.

## 0.1.0 (2026-12-29)

First public version. Do not rely on its audit recommendations: see [KNOWN_ISSUES.md](KNOWN_ISSUES.md).
