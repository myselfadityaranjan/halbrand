# Changelog

## 0.3.0 (not released yet)

There was no 0.2 release. Its changes are included here.

**Bundles from 0.1.0 cannot be opened.** Create them again from your recordings.

### Added

- `halbrand check` tells whether the harness could explain the differences between agents, on one screen or as JSON. It runs in Rust, in the new crate `halbrand-check`, and [its error rates are measured](docs/harness-check.md#how-often-it-is-wrong).
- `halbrand import` turns a folder of OpenHands or mini-swe-agent traces into a study, or the runs of a [Harbor](https://github.com/harbor-framework/harbor) job with `--layout harbor`.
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
- The naming gate stays closed unless calibration data supports opening it.
- Outsiders are split by agent, so test outsiders were never seen earlier.
- Models are stored as JSON instead of pickle.
- Settings that are unknown or cannot work are errors.
- The browser package loads its own WebAssembly and marks recorded times as device time.
- scikit-learn 1.6 is the oldest supported version.
- Building from source needs Rust 1.85 or newer, because its dependencies do.

### Fixed

- Several problems that could make an audit recommendation, a rejection rate or a withdrawal wrong. [KNOWN_ISSUES.md](KNOWN_ISSUES.md#fixed-on-main) lists each of them.

## 0.1.0 (2026-12-29)

First public version. Do not rely on its audit recommendations: see [KNOWN_ISSUES.md](KNOWN_ISSUES.md).
