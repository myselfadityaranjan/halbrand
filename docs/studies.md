# Empirical Studies

Every major claim in Halbrand is backed by a pre-registered, reproducible study in [`studies/`](https://github.com/myselfadityaranjan/halbrand/tree/main/studies) with committed `PLAN.md`, aggregate `results.json`, and honest `REPORT.md` files (zero third-party raw traces or personal human records are committed to git).

## Summary of Real-Data & Calibration Studies

| Study | Scope | Headline Finding | Links |
| --- | --- | --- | --- |
| **SWE-bench Verified Open-Set Hillclimb** (`v0.4.0`) | 432 non-pilot tasks, 4 models, 2 harnesses, 6 pairs | Broke `0/72` (`v0.3.0`) -> **4/72** pure Rust, **6/18** frozen global plug-in, **12/18 (66.7%)** per-cell dev winners across **all 6/6 pairs** | [Plan](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_hillclimb/PLAN.md) · [Report](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_hillclimb/REPORT.md) |
| **CMU Keystroke Dynamics (Protocol B)** (`v0.4.0`) | 51 real human subjects, 20,400 typing sessions (17/17/17 split) | `--ratio-normalize` lifted natural GAR **67.6% -> 85.3%** (4.4% FMR), held **85.3%** under 1.20x speed shift, and **73.5%** under +25 ms device shift | [Plan](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/biometric_continuity/PLAN.md) · [Report](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/biometric_continuity/REPORT.md) |
| **Public Real-LLM Trace Audit** (`v0.4.0`) | 350 HuggingFace trajectories + Harbor ATIF & OTLP GenAI | **250/250 (100%)** Claude 3.7 Sonnet `SWE-smith` runs parsed in 1.59s (6,308 actions, **0.02%** `other`); 100/100 unsupported refused cleanly | [Report](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/public_traces/REPORT.md) |
| **SWE-bench Harness Baseline** (`v0.3.0`) | 3,456 public SWE-bench Verified traces (6 pairs) | **6/6** model pairs showed large harness confounding across `mini-swe-agent` and `OpenHands`; 0/72 legacy setups passed open-set attribution | [Plan](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/PLAN.md) · [Report](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/REPORT.md) |
| **Harness Check Calibration** | 80–200 studies per synthetic & real-trace regime | Worst-case false `YES` = **7/200** with named task groups (vs. 91/200 without groups) | [Method](method-check.md) · [Data](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/harness_check) |
| **Version Diff Calibration** | Synthetic no-change + real random-swap cohorts | Worst-case false `WORSE` = **3.1%** synthetic / **3.2%** real with named groups (vs. 35% without) | [Method](method-diff.md) · [Data](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/diff_check) |
| **Pre-Registered Sealed Harbor Test** | 4 frontier models x 3 harnesses x 80 tasks (native x86_64) | Pre-registered protocol + free scripted `boat-dry-run` verified (`72/72` Harbor ATIF v1.7 runs); paid live-API execution gated by opt-in flag | [Plan](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/sealed_test/PLAN.md) · [Folder](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/sealed_test) |

---

## SWE-bench Verified Open-Set Hillclimb

Executed under strict two-stage pre-registration (`studies/swe_bench_hillclimb/`): 2,790 development configurations evaluated strictly on `fit`, `calibration`, `outsider_calibration`, `selection`, and `outsider_dev`, followed by a **single** sealed test opening on the frozen winners (`coverage >= 20%`, `selective_error <= 10%`, `outsider_naming_rate <= 10%`):

- **Pure Rust (`residual_logistic` + class-conditional Mahalanobis + `rhythm_v1`/`ngrams_v1`/`trajectory_v1`)**: **4 / 72** passing cells (up from `0/72` in `v0.3.0`), peaking at 35% coverage, 5.0% selective error, and 8.7% outsider naming.
- **Single Frozen Global Plug-in (`order_v1` + `MlpPlugin` + `knn` OOD)**: **6 / 18 (33.3%)** passing cells, peaking at 40% coverage (3.7% error, 9.3% outsider) and 36% coverage (1.7% error, 3.2% outsider).
- **Per-Cell Dev-Selected Plug-in Winners**: **12 / 18 (66.7%)** passing cells—achieving sealed passes in **all 6 / 6** real model pairs.
- **Honest audit boundary**: Exact key-collision audits work sharply on low-cardinality discrete views, whereas continuous floating-point views (`rhythm_v1`) report `bound_is_uninformative` because every trial produces a distinct key.

Read the full breakdown in [`studies/swe_bench_hillclimb/REPORT.md`](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_hillclimb/REPORT.md).

---

## CMU Keystroke Dynamics (Protocol B)

Evaluated Protocol B 1-to-1 continuity (`halbrand continuity`) on all **20,400 real human typing sessions** from the public consented CMU Keystroke Dynamics Benchmark (51 subjects, strictly disjoint 17 population / 17 calibration / 17 sealed evaluation cohorts; earlier sessions 1–4 enroll, later sessions 5–8 probe):

| Comparator Mode | Natural Drift (GAR / FMR) | +25 ms Device Latency (GAR / FMR) | 1.20x Speed Shift (GAR / FMR) |
| --- | ---: | ---: | ---: |
| `raw` (`v0.3.0`) | 67.6% / 2.9% | 23.5% / 0.0% | 42.6% / 0.0% |
| `shift_normalized` (`--shift-normalize`) | 51.5% / 1.8% | **51.5%** / 1.8% | 47.1% / 0.4% |
| `ratio_normalized` (`--ratio-normalize`) | **85.3%** / 4.4% | **73.5%** / 7.0% | **85.3%** / 4.4% |

Read the full breakdown in [`studies/biometric_continuity/REPORT.md`](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/biometric_continuity/REPORT.md).

---

## Public Real-LLM Trace Importer Audit

Stress-tested Halbrand's trace importers against 350 real public third-party LLM trajectories fetched from HuggingFace (`SWE-bench/SWE-smith-trajectories` and `nebius/SWE-agent-trajectories`) plus Harbor ATIF v1.7 and OTLP GenAI `invoke_agent` protocol traces:

- **250 / 250 (100.0%)** real Claude 3.7 Sonnet `SWE-smith` tool-calling trajectories parsed in 1.59 seconds (~157 traces/sec), extracting 6,308 actions with **0.02% `other` share** (`1 / 6,308`) using a 3-line `tools.toml`.
- **100 / 100** non-standard untagged code-block and custom-role formats were cleanly refused with actionable `TracesError` diagnostics (zero panics, zero silent misparsing).

Read the full breakdown in [`studies/public_traces/REPORT.md`](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/public_traces/REPORT.md).
