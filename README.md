# Halbrand

**Find out whether a comparison between AI agents is about the agents or about the harness they ran in.**

[![CI](https://github.com/myselfadityaranjan/halbrand/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/myselfadityaranjan/halbrand/actions/workflows/ci.yml)
[![Release v0.4.0](https://img.shields.io/badge/Release-v0.4.0-6366f1.svg)](https://github.com/myselfadityaranjan/halbrand/releases/tag/v0.4.0)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](https://github.com/myselfadityaranjan/halbrand/blob/main/LICENSE)
[![Python 3.11+](https://img.shields.io/badge/Python-3.11%2B-3776AB.svg)](https://github.com/myselfadityaranjan/halbrand/blob/main/pyproject.toml)
[![Rust 1.89+](https://img.shields.io/badge/Rust-1.89%2B-orange.svg)](https://github.com/myselfadityaranjan/halbrand/blob/main/Cargo.toml)

[Quickstart](#install-and-try-it) · [Capabilities](#capabilities) · [Supported Traces](#supported-traces) · [Python, Rust & Browser](#python-rust-and-browser) · [Empirical Results](#empirical-results-and-calibration) · [Documentation](https://myselfadityaranjan.github.io/halbrand/)

---

## Why Halbrand

A **harness** (such as OpenHands or mini-swe-agent) wraps an **agent** (typically a foundation model) with tools, prompts, and a runtime loop. When two agents behave differently on a benchmark, that difference often belongs to the harness rather than the model. Halbrand analyzes content-free behavioral traces—never raw code or prompt text—and returns a statistically calibrated **`YES`**, **`NO`**, or **`CAN'T TELL`**.

Example output from public SWE-bench Verified runs (500 tasks across `mini-swe-agent` and `OpenHands`):

<!-- not printed: the public traces are too large to run it here -->
```text
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents                Harness          Tasks          5 steps  10 steps  20 steps  40 steps
  gpt-5 vs qwen3-coder  mini, openhands    500  within      91%       96%       98%       99%
                                                across      40%       31%       49%       90%
  -> Compare them within one harness at a time, and say which.
```

At 10 steps, a classifier trained within one harness separates `gpt-5` and `qwen3-coder` **96%** of the time, but drops to **31%** (worse than a 50% coin flip) when evaluated on the other harness—exposing a severe harness shortcut.

---

## Capabilities

| Workflow | Question Answered | Interface | Guide |
| --- | --- | --- | --- |
| **Harness Check** | Could the harness explain behavioral or score differences between agents? | `halbrand check` | [Harness Confounding](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/harness-check.md) |
| **Version Diff** | Is a new agent version worse or behaviorally shifted? (CI exit codes + `--markdown`) | `halbrand diff` | [Version Regression](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/compare-versions.md) |
| **Open-Set Attribution** | Can an agent be named across harnesses while abstaining on outsiders? | `halbrand plan` / `audit` / `fit` / `test` + `halbrand[ml]` | [Agent Attribution](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/recognise.md) |
| **Human Continuity (Protocol B)** | Does a later session match one enrolled profile under device or speed shifts? | `halbrand continuity` (`--shift-normalize`, `--ratio-normalize`) | [Human Continuity](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/continuity.md) |

```mermaid
flowchart LR
    Traces["Agent Traces & OTLP Spans"] --> Replay["Two-Clock Replay & 11 Content-Free Views"]
    Replay --> Check["Harness Check & Version Diff"]
    Replay --> OpenSet["Exact Audit, Open-Set Gates & Non-Pickle ML Plug-ins"]
    Replay --> Continuity["Protocol B 1-to-1 Continuity"]
    Check --> Bundle["Signed .hb Study & JSON Reports"]
    OpenSet --> Bundle
    Continuity --> Bundle
```

**Built-in scientific guardrails:** zero-leakage grouped splits, exact pre-training feasibility audits, class-conditional Mahalanobis & split-conformal open-set gating, zero-pickle serialization (JSON + `.npz`), SHA-256 manifest verification, withdrawal lineage propagation, sealed-test opening counters, and bit-for-bit Rust / Python / WebAssembly parity across all 11 views.

---

## Install and try it

### 1. Install

- **Prebuilt Python wheel (recommended, zero runtime dependencies):** Download the wheel for Linux (`x86_64` / `aarch64`), macOS (`universal2`), or Windows (`amd64`) from [GitHub Releases (`v0.4.0`)](https://github.com/myselfadityaranjan/halbrand/releases/tag/v0.4.0) and run `pip install halbrand-0.4.0-*.whl`.
- **Optional Python ML plug-ins (`GradientBoostedPlugin`, `MlpPlugin`, `ContrastiveMetricPlugin`):** Install with `pip install ".[ml]"` (adds `numpy`, `scikit-learn`, `scipy` while keeping core `halbrand` zero-dependency).
- **Build from source** (requires [Rust](https://rustup.rs) 1.89+ and [Python](https://www.python.org/downloads/) 3.11+):

<!-- For the release, replace the block below by: pip install halbrand (or: cargo install halbrand) -->
<!-- not run: it needs the network -->
```sh
git clone https://github.com/myselfadityaranjan/halbrand.git
cd halbrand
python3 -m venv .venv && source .venv/bin/activate
pip install .
```

- **Rust CLI only (no Python required):** `cargo install --locked --path crates/halbrand`.

### 2. Run the interactive demo

These four commands run offline on built-in synthetic agents with known ground truth:

<!-- run -->
```sh
halbrand demo
halbrand demo --traces traces
halbrand check traces
halbrand diff traces traces --agents careful,quick
```

`demo` builds and checks `demo.hb`; `demo --traces` writes sample trace files; `check` diagnoses harness confounding; `diff` checks for version regressions. See [Get Started](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/start.md) for a line-by-line walkthrough.

---

## Supported traces

Organize trace files as `harness/agent/task.json` (or specify a custom `--layout`):

<!-- not printed: a picture of a folder -->
```text
my-traces/
  openhands/gpt-5/task-1.json
  openhands/qwen3-coder/task-1.json
  mini-swe-agent/gpt-5/task-1.json
  mini-swe-agent/qwen3-coder/task-1.json
```

Run `halbrand check my-traces`—it reads locally, writes nothing, and sends nothing over the network. Plan for at least 10 shared tasks across both harnesses (100+ to reliably detect confounding; 300+ to certify `NO`).

| Format | Support |
| --- | --- |
| **Coding agent logs** | Claude Code, Codex, Inspect, mini-swe-agent, OpenHands, SWE-agent |
| **Harbor jobs** | Native ATIF v1 directory import via `--layout harbor` |
| **OpenTelemetry** | OTLP JSON GenAI spans ([OpenTelemetry guide](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/opentelemetry.md)) |
| **Custom harnesses** | [Line-delimited JSON](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/import.md#a-format-you-can-write-yourself) + explicit `--tools` action mapping (`--list-tools`) |

---

## Python, Rust, and Browser

### Python

<!-- run -->
```python
import halbrand as hb

study = hb.Study.from_traces("traces", "from-python.hb")
print(hb.report_text("check", study.check()))
```

Train safe, non-pickle Python ML plug-ins (`halbrand[ml]`) under Halbrand's exact split isolation, SHA-256 checksums, and withdrawal lineage:

<!-- not run: requires optional halbrand[ml] extras -->
```python
from halbrand.plugins import ContrastiveMetricPlugin

plugin = ContrastiveMetricPlugin(name="contrastive", embed_dim=16)
study.train_plugin(
    plugin,
    views=["order_v1", "rhythm_v1", "trajectory_v1"],
    ood_method="class_mahalanobis",
)
report = study.evaluate_plugin("contrastive")
```

### Rust

<!-- run -->
```rust
use halbrand::{ImportOptions, Study};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (study, _) = Study::import("traces", "from-rust.hb", &ImportOptions::default())?;
    println!("{}", study.check()?);
    Ok(())
}
```

### Browser (WebAssembly)

`@halbrand/browser` records content-free browser interactions (`recordPage`, `sendBatches`) and runs the exact same Rust feature extractors in WebAssembly. See [Browser Recorder](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/browser.md), [Python API](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/python.md), and [Rust Crate](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/rust.md).

---

## Empirical results and calibration

### Real-data validation (`v0.4.0`)

| Study | Real Dataset | Key Result (`v0.4.0`) | Report |
| --- | --- | --- | --- |
| **Open-Set Agent Attribution** | SWE-bench Verified (432 tasks, 4 models, 2 harnesses, 6 pairs) | Broke `0/72` (`v0.3.0`) -> **4/72** pure Rust (`residual_logistic`), **6/18** frozen global plug-in, **12/18 (66.7%)** per-cell winners passing across **all 6/6 pairs** on a single sealed opening | [Report](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_hillclimb/REPORT.md) |
| **Human Continuity (Protocol B)** | CMU Keystroke Dynamics (51 subjects, 20,400 sessions, 17/17/17 split) | `--ratio-normalize` raised natural GAR **67.6% -> 85.3%** (4.4% FMR), held **85.3%** under 1.20x speed shift, and lifted +25 ms device shift **23.5% -> 73.5%** | [Report](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/biometric_continuity/REPORT.md) |
| **Real-LLM Trace Importer Audit** | HuggingFace `SWE-smith` (250 Claude 3.7 Sonnet runs + 100 unsupported) | **250/250 (100%)** tool-call runs parsed in 1.59s (6,308 actions, **0.02%** `other` share); **100/100** unsupported schemas refused cleanly | [Report](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/public_traces/REPORT.md) |
| **Harness Confounding Study** | SWE-bench Verified (3,456 public traces, 6 model pairs) | **6/6** pairs showed large harness confounding across `mini-swe-agent` and `OpenHands` | [Report](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/REPORT.md) |

See the [Empirical Studies Hub](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/studies.md) for all reproducible protocols and aggregate artifacts.

### Calibration and known limits

Halbrand is alpha software ([known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md)). These error rates are for version 0.4.0:

- **`check` false-positive rate:** On synthetic agents where the harness does not matter, we ran 80 to 200 studies of each kind and size. In the worst case, 7 of 200 said YES. (Exception: outcome-dependent failed runs can inflate score alarms—see [with failed runs](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/method-check.md#with-failed-runs).)
- **`check` statistical power:** With 100 tasks and a harness that does not matter, 4 of 5 studies ended that way (`CAN'T TELL`).
- **`diff` false-positive rate:** On synthetic no-change cohorts with named task groups, every design stayed well controlled. At most 3.1% of the studies of each kind said WORSE. On real agent runs with random task swaps, a coin decided which version was new. Then at most 3.2% said WORSE.
- **Task grouping is mandatory:** [Name related task groups](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/import.md#groups-of-related-tasks) (e.g., by repository). Without group names, 91 of 200 studies got a false YES from `check`, and 35% got a false WORSE from `diff`.
- **Remaining boundaries:** Open-set attribution on coding traces remains selective (20%–40% coverage at `<= 10%` error and `<= 10%` outsider naming), Protocol B requires `>= 72` disjoint subjects for tight `< 5%` FMR upper bounds, and several third-party formats (Claude Code, Copilot Chat) still await long real-model verification.

---

## Documentation and governance

| Resource | Link |
| --- | --- |
| **Documentation Site** | [myselfadityaranjan.github.io/halbrand](https://myselfadityaranjan.github.io/halbrand/) |
| **Runnable Examples** | [examples/](https://github.com/myselfadityaranjan/halbrand/tree/main/examples) |
| **Changelog & Known Issues** | [CHANGELOG.md](https://github.com/myselfadityaranjan/halbrand/blob/main/CHANGELOG.md) · [KNOWN_ISSUES.md](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md) |
| **Contributing & Releasing** | [CONTRIBUTING.md](https://github.com/myselfadityaranjan/halbrand/blob/main/CONTRIBUTING.md) · [Releasing Guide](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/releasing.md) |
| **Responsible Use & Security** | [Responsible Use](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/responsible-use.md) · [SECURITY.md](https://github.com/myselfadityaranjan/halbrand/blob/main/SECURITY.md) |
| **Citation & License** | [CITATION.cff](https://github.com/myselfadityaranjan/halbrand/blob/main/CITATION.cff) · [Apache License 2.0](https://github.com/myselfadityaranjan/halbrand/blob/main/LICENSE) |

Copyright 2026–2027 Aditya Ranjan. Licensed under the [Apache License 2.0](https://github.com/myselfadityaranjan/halbrand/blob/main/LICENSE).
