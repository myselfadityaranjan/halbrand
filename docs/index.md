---
hide:
  - navigation
---

<div class="hb-hero" markdown>

<span class="hb-pill">Halbrand v0.4.0 · Rust + Python + WebAssembly</span>

# Halbrand

Find out whether a comparison between AI agents is about the agents or about the harness they ran in.

Halbrand analyzes **content-free behavioral traces**—never raw code or prompts—to detect harness confounding, gate agent version regressions in CI, run sealed open-set attribution studies, and verify Protocol B human continuity.

<div class="hb-hero-actions" markdown>
[Get Started](start.md){ .md-button .md-button--primary }
[Empirical Studies](studies.md){ .md-button }
[v0.4.0 Release](https://github.com/myselfadityaranjan/halbrand/releases/tag/v0.4.0){ .md-button }
</div>

</div>

## Four Core Workflows

<div class="grid cards" markdown>

-   :material-scale-balance:{ .lg .middle } **Harness Confounding (`check`)**

    ---

    Tests whether apparent differences between agents carry over across harnesses (`YES`, `NO`, or `CAN'T TELL`) with calibrated false-alarm control.

    [:octicons-arrow-right-24: Harness check guide](harness-check.md)

-   :material-source-branch-check:{ .lg .middle } **Version Regression (`diff`)**

    ---

    Compares an old and new agent version on shared task groups, emitting CI exit codes and pull-request Markdown reports (`--markdown`).

    [:octicons-arrow-right-24: Version diff guide](compare-versions.md)

-   :material-shield-search:{ .lg .middle } **Open-Set Attribution & ML Plug-ins**

    ---

    Full study pipeline (`plan`, `audit`, `fit`, `test`) with 11 content-free views, class-conditional/conformal OOD gates, and safe zero-pickle `halbrand[ml]` plug-ins.

    [:octicons-arrow-right-24: Agent attribution guide](recognise.md)

-   :material-account-check-outline:{ .lg .middle } **Human Continuity (`continuity`)**

    ---

    Protocol B 1-to-1 session verification with `--shift-normalize` and `--ratio-normalize`, validated on 20,400 real human keystroke sessions.

    [:octicons-arrow-right-24: Human continuity guide](continuity.md)

</div>

## Try It in 10 Seconds

A **harness** (such as OpenHands or mini-swe-agent) wraps an **agent** with tools and writes a **trace** for each run. Run `halbrand demo` offline on built-in synthetic agents with known ground truth:

<!-- run -->
```sh
halbrand demo
```

<!-- printed -->
```text
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents            Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  twin-a vs twin-b  editor, terminal     40  within      88%       89%       89%       90%
                                             across      15%       16%       13%       14%
  -> Compare them within one harness at a time, and say which.
...
```

[Get Started](start.md) walks through installation, reading this screen, and running `halbrand check` on your own traces.

## Real-World `v0.4.0` Benchmarks

| Study | Real Dataset | Result (`v0.4.0`) | Details |
| --- | --- | --- | --- |
| **Open-Set Attribution** | SWE-bench Verified (432 tasks, 6 model pairs) | Broke `0/72` (`v0.3.0`) -> **4/72** Rust, **6/18** frozen global plug-in, **12/18 (66.7%)** per-cell winners across all **6/6 pairs** | [Studies Hub](studies.md#swe-bench-verified-open-set-hillclimb) |
| **Human Continuity** | CMU Keystroke Dynamics (51 subjects, 20,400 sessions) | `--ratio-normalize` raised natural GAR **67.6% -> 85.3%** (4.4% FMR), held **85.3%** under 1.20x speed shift | [Studies Hub](studies.md#cmu-keystroke-dynamics-protocol-b) |
| **Real-LLM Trace Audit** | HuggingFace `SWE-smith` (250 Claude 3.7 Sonnet runs) | **250/250 (100%)** parsed in 1.59s (6,308 actions, **0.02%** `other` share); 100/100 unsupported refused | [Studies Hub](studies.md#public-real-llm-trace-importer-audit) |

## Quick Navigation by Role

<div class="grid cards" markdown>

-   :material-console:{ .lg .middle } **CLI & CI Engineers**

    ---

    [CLI Commands](commands.md) · [Importing Traces](import.md) · [OpenTelemetry](opentelemetry.md) · [CI Pipelines](pipelines.md)

-   :material-code-braces:{ .lg .middle } **Python, Rust & Web Developers**

    ---

    [Python API & ML Plug-ins](python.md) · [Rust Crate](rust.md) · [Browser WASM Recorder](browser.md) · [JSON Reports](reports.md)

-   :material-flask-outline:{ .lg .middle } **Researchers & Methodologists**

    ---

    [Empirical Studies](studies.md) · [Behavioral Views](features.md) · [Feasibility Audit](feasibility.md) · [Models & Sealed Tests](protocols.md)

-   :material-shield-lock-outline:{ .lg .middle } **Governance & Maintainers**

    ---

    [Responsible Use](responsible-use.md) · [Data Contract](data-contract.md) · [Releasing](releasing.md) · [Known Issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md)

</div>

!!! note "Alpha Software & Calibrated Uncertainty"
    Halbrand is alpha software with measured false-alarm rates for [the harness check](method-check.md) and [the version comparison](method-diff.md). Review [Known Issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md) and [Responsible Use](responsible-use.md) before relying on results in production.
