# Halbrand

**Find out whether your agent comparison is about the agents or about the harness they ran in.**

[![License: Apache-2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](https://github.com/myselfadityaranjan/halbrand/blob/main/LICENSE)
[![Rust Core](https://img.shields.io/badge/Core-Rust_PyO3_%2B_WASM-orange.svg)](#architecture)
[![Python 3.11+](https://img.shields.io/badge/Python-3.11%2B-3776AB.svg)](https://github.com/myselfadityaranjan/halbrand/blob/main/pyproject.toml)

Halbrand reads the traces of AI agents and checks what they can and cannot show. On public traces, the first 10 steps of GPT-5 and Qwen3-Coder tell them apart 96% of the time in one harness. In another harness, the same signs point to the wrong model two times out of three. [See the case](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/harness-check.md).

It is also a research framework for recognising agents by their behaviour. Before you train a model, it finds missing comparisons, evidence that arrived too late, related tasks on both sides of a split, and unknown agents that any model would have to misname.

---

> [!WARNING]
> **Halbrand is alpha software.** In its [first study on real traces](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/REPORT.md), it found a large harness shortcut in all six pairs of coding models, but no setup could name models reliably, and the exact audit did not prove better than simpler checks. v0.1.0 has known bugs that can make an audit recommendation wrong. Read [KNOWN_ISSUES.md](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md) before relying on any result.

## Quickstart

Halbrand is not on PyPI yet. Install it from source with Python 3.11+ and a [Rust toolchain](https://rustup.rs):

```sh
git clone https://github.com/myselfadityaranjan/halbrand.git
cd halbrand
python3 --version   # must be 3.11 or newer
python3 -m venv .venv && source .venv/bin/activate
pip install .
```

The `python3` that comes with macOS is 3.9, which is too old. If you see that version, install a newer Python and use its command instead, such as `python3.13`.

You only want the command, without Python? `cargo install --path crates/halbrand` installs it as one program.

See an answer first, on made-up agents. `twin-a` and `twin-b` have the same habits, and only the harness makes them act differently:

<!-- run -->
```sh
halbrand demo --out demo.hb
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

Then put the traces of your own agents in a folder as `harness/model/task.json`, and ask the same about them. Nothing is written:

<!-- run -->
```sh
halbrand check traces/
```

This is a part of the answer for five coding models on SWE-bench Verified:

<!-- not printed: the public traces are too large to run it here -->
```text
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents                Harness          Tasks          5 steps  10 steps  20 steps  40 steps
  gpt-5 vs qwen3-coder  mini, openhands    500  within      91%       96%       98%       99%
                                                across      40%       31%       49%       90%
  gpt-5 vs qwen3-coder: lost at 5, 10 and 20 steps; not settled at 40 steps.
  The number of actions alone shows this for gpt-5 vs qwen3-coder. A step limit in one harness
  can do that, or several actions in one step.
  -> Compare them within one harness at a time, and say which.
```

`check` reads the traces of OpenHands, mini-swe-agent, SWE-agent, Claude Code, Codex and Inspect, [traces of OpenTelemetry](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/data-contract.md#traces-of-opentelemetry) in OTLP JSON, and the jobs folder of [Harbor](https://github.com/harbor-framework/harbor) with `--layout harbor`. For any other harness, write [one JSON object per line](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/data-contract.md#a-format-you-can-write-yourself).

[Is it the agent or the harness?](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/harness-check.md) explains every answer, how it is measured and how often it is wrong.

### Is the new version worse?

You changed the prompt or the model of an agent, and ran both versions on the same tasks:

<!-- run -->
```sh
halbrand diff traces-old/ traces-new/
```

The answer is WORSE, BETTER, NO WORSE or CAN'T TELL, with a 95% interval, and the exit code can stop a pipeline. [Is the new version worse?](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/compare-versions.md) explains it.

### Train a model to name agents

Nine made-up agents show a whole recognition study, up to the test on tasks that no model has seen:

<!-- run -->
```sh
halbrand demo --preset nine-agents --out nine.hb
halbrand report nine.hb
```

To run the steps one by one on a study of your own:

<!-- run -->
```sh
halbrand import traces/ --out study.hb
halbrand plan study.hb
halbrand audit study.hb
halbrand fit study.hb
halbrand test study.hb
```

The same in Python:

```python
import halbrand as hb

study = hb.Study.synthetic("agents.hb", preset="nine_agents")
study.audit()
study.train()
study.evaluate()
print(study.report(as_markdown=True))
```

For recordings that are not traces of actions, such as browser events, `halbrand new study.toml --out run-01.hb` creates an empty study that you fill through `halbrand.RunBundle`. `halbrand --help` lists every command and exit code.

Underneath those commands, a compiled Rust core (`PyO3` + `Rayon`) executes deterministic two-clock replay, content-free feature extraction, lineage-aware experimental design checks, and exact Minimum *p*-Union feasibility optimization. You never need to write Rust.

---

## What Halbrand Checks Before Training

1. **Crossed Experimental Coverage (`westfold`)**: Detects confounded factor designs (e.g., Agent A observed only on Runner X and Agent B only on Runner Y), refuses unqualified attribution training, and ranks single-run and two-run repair bundles by newly completed contrasts per unit cost.
2. **Exact Minimum *p*-Union Feasibility (`estel`)**: Given a fixed observation view and service-availability cutoff, computes the exact minimum number of outsider trials forced to receive a known name to complete at least `k` matched task blocks across runners with no more wrong known names than you allow (zero by default). Anything not proved within the work limit is reported as `unresolved`, with the range that was proved. If the names of the agents can be shuffled and still pass, the audit says that a pass means nothing.
3. **Two-Clock Deterministic Replay (`ithil`)**: Separates `occurred_ms` from `available_ms` so late-arriving observations never leak backward into offline training, quarantines conflicting duplicates, segments streams across collection/privacy gaps, and surfaces bounded-queue overload as an explicit `degraded` state.
4. **Content-Free Behavioral Views (`gil`)**: Extracts `counts_v1`, `counts_bit_v1`, `order_v1`/`path_v1`, `timing_v1`, `pointer_v1`, `scroll_v1`, and `typing_v1` with explicit physical units, validity masks, and `summary_only` chronology guards. [What each view measures](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/features.md) explains every number.
5. **Two Isolated Research Recipes (`hollin`)**:
   - **Protocol A (Open-Set Agent Attribution)**: Five models, from a simple baseline to logistic regression and a decision tree. A model stays silent until calibration shows that its names can be trusted, and it is tested once on sealed trials.
   - **Protocol B (1-to-1 Enrolled Continuity, experimental)**: Library functions only, not available from `hb.Study` or the CLI. Disjoint-person development scale floors, temporal enrollment templates, robust scaled Manhattan distance, lookup-vs.-monotone-threshold gap diagnostics, and device-shift evaluation.
6. **Browser-to-Server Parity (`halbrand-wasm` + `@halbrand/browser`, experimental and unpublished)**: Compiles the identical Rust `anor` + `ithil` + `gil` crates to WebAssembly, and gives the same features as Python, checked on 3,000 random recordings.

---

## Architecture

```mermaid
flowchart TD
    subgraph browserHost ["Browser Host (TypeScript + WebAssembly)"]
        tsSdk["@halbrand/browser TS SDK"]
        wasmBind["halbrand-wasm (wasm-bindgen)"]
        tsSdk --> wasmBind
    end

    subgraph pythonSurface ["Public Python SDK & CLI"]
        pyApi["hb.Study / halbrand CLI"]
        continuity["Protocol B (experimental)"]
        niniel["niniel: Synthetic Cohorts (seed=111)"]
        pyApi --> continuity
        niniel --> pyApi
    end

    subgraph rustWorkspace ["Rust Computational Core (PyO3 + Rayon)"]
        pyo3Bridge["halbrand-py (_core ABI)"]
        anor["anor: Schemas, Manifests & Withdrawal DAG"]
        ithil["ithil: Two-Clock Deterministic Replay"]
        gil["gil: Content-Free Feature Extractors"]
        bundle["bundle: Reads and Writes .hb Studies"]
        traces["traces: Reads the Traces of Each Harness"]
        check["check: Compares Agents across Harnesses"]
        westfold["westfold: Lineage Splits & Coverage Planner"]
        estel["estel: Exact Audit & Uncertainty"]
        hollin["hollin: Models, Naming Gate & Sealed Test"]
        silvertine["silvertine: Criterion Benchmarks"]
    end

    wasmBind --> ithil
    wasmBind --> gil
    wasmBind --> anor
    pyApi --> pyo3Bridge
    pyo3Bridge --> anor
    pyo3Bridge --> ithil
    pyo3Bridge --> gil
    pyo3Bridge --> bundle
    pyo3Bridge --> traces
    pyo3Bridge --> check
    pyo3Bridge --> westfold
    pyo3Bridge --> estel
    pyo3Bridge --> hollin
    silvertine --> ithil
    silvertine --> gil
    silvertine --> estel
```

### Repository Layout

| Path | Role |
| --- | --- |
| `crates/halbrand-anor` | `study.toml` v1 parser, typed schemas, `.hb` manifests, positional compatibility guards, withdrawal lineage DAG |
| `crates/halbrand-ithil` | Two-clock replay engine, revision isolation, duplicate quarantine, gap segmentation, bounded ingestion queue |
| `crates/halbrand-gil` | Content-free behavioral feature extractors (`counts_v1`, `counts_bit_v1`, `order_v1`, `timing_v1`, `pointer_v1`, `scroll_v1`, `typing_v1`) |
| `crates/halbrand-traces` | Reads the traces of each harness and sorts what the agent did into shared actions |
| `crates/halbrand-check` | Compares agents across harnesses, and says how sure the answer is |
| `crates/halbrand-bundle` | The only code that writes and reads `.hb` studies. Checks every record, and never leaves a study half written |
| `crates/halbrand-westfold` | [Plans a study](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/plan.md): which trials belong together, which part each gets, and which runs are missing |
| `crates/halbrand-estel` | Exact solver for the audit, the audit itself, grouped confidence intervals, CORELS ceiling, 1-to-1 threshold gap & Brier calibration |
| `crates/halbrand-math` | Logistic regression, random numbers and averages that several steps share |
| `crates/halbrand-hollin` | Trains models that name agents, decides when they may give a name, tests them on sealed trials and compares runs |
| `crates/halbrand-py` | PyO3 native extension (`halbrand._core`) with GIL-free Rayon batch execution |
| `crates/halbrand-wasm` | `wasm-bindgen` WebAssembly target compiling `anor`, `ithil`, and `gil` |
| `crates/halbrand-silvertine` | Criterion performance benchmark suite |
| `crates/halbrand` | Every step of a study as one Rust library, and the program `halbrand` |
| `python/halbrand` | Public `hb.Study` API, the `halbrand` command of the package, which runs the same Rust code, and the experimental Protocol B |
| `packages/halbrand-browser` | `@halbrand/browser` TypeScript SDK and allowlist-only browser collector (experimental) |
| `tests/` | Companion-lab parity tests, 12 fault-injection tests ([what each one exercises](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/conformance.md)), `west_gate` cross-host parity, and E2E CLI/SDK tests |
| `docs/` | MkDocs Material specification guides and annotated 36-source `PRIOR_ART.md` |

---

## Performance (`silvertine`)

Measured via `cargo bench -p halbrand-silvertine --bench silvertine_bench` on Apple Silicon (`aarch64-apple-darwin`, single-threaded Rust release profile):

| Benchmark | Workload | Median Latency | Throughput |
| --- | --- | ---: | ---: |
| `ithil_replay_10k_events` | Two-clock filter, dedup, gap split (10,000 events) | 3.04 ms | 3.29 Melem/s |
| `gil_extract_order_v1_10k_events` | Segment-bounded transition extraction (10,000 events) | 378.8 µs | 26.40 Melem/s |
| `whole_curve_12_groups` | Fewest outsiders for every target, 12 overlapping blocks | 1.8 ms | |
| `whole_curve_50_groups` | The same for 50 blocks | 1.4 ms | |
| `whole_curve_175_groups` | The same for 175 blocks | 16 ms | |
| `whole_curve_500_groups` | The same for 500 blocks | 150 ms | |

The solver figures published with v0.1.0 (4.75 µs and 7.52 µs) were wrong, because every block in their input was impossible.

---

## Building from Source

```sh
git clone https://github.com/myselfadityaranjan/halbrand.git
cd halbrand

# 1. Build & test the Rust core workspace
cargo test --workspace --exclude halbrand-py --locked

# 2. Build the native Python extension and run the Python tests (needs step 3 for WASM parity)
python3 -m venv .venv && source .venv/bin/activate
pip install -e ".[dev,docs]"
maturin develop
pytest -v

# 3. Build WebAssembly + TypeScript browser SDK and run west_gate parity tests
(cd packages/halbrand-browser && npm ci && npm run build && npm test)
```

---

## Documentation & Prior Art

  - [`examples/is_it_the_harness.py`](https://github.com/myselfadityaranjan/halbrand/blob/main/examples/is_it_the_harness.py)
- Full documentation source lives in [`docs/`](https://github.com/myselfadityaranjan/halbrand/tree/main/docs/) (`mkdocs serve` to preview locally).
- Research positioning and all 36 annotated public references are documented in [`docs/PRIOR_ART.md`](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/PRIOR_ART.md).
- Runnable examples are available in [`examples/`](https://github.com/myselfadityaranjan/halbrand/tree/main/examples/):
  - [`examples/quickstart_nine_agents.py`](https://github.com/myselfadityaranjan/halbrand/blob/main/examples/quickstart_nine_agents.py)
  - [`examples/east_west_feasibility.py`](https://github.com/myselfadityaranjan/halbrand/blob/main/examples/east_west_feasibility.py)
  - [`examples/continuity_device_shift.py`](https://github.com/myselfadityaranjan/halbrand/blob/main/examples/continuity_device_shift.py)

## Using It Responsibly

A name from Halbrand is not proof, and people should agree before their behaviour is recorded. Please read [Responsible use](https://github.com/myselfadityaranjan/halbrand/blob/main/docs/responsible-use.md). To report a security problem, see [SECURITY.md](https://github.com/myselfadityaranjan/halbrand/blob/main/SECURITY.md). [CHANGELOG.md](https://github.com/myselfadityaranjan/halbrand/blob/main/CHANGELOG.md) lists what changed, and [CITATION.cff](https://github.com/myselfadityaranjan/halbrand/blob/main/CITATION.cff) says how to cite Halbrand.

## License

Copyright 2026 Aditya Ranjan. Licensed under the [Apache License, Version 2.0](https://github.com/myselfadityaranjan/halbrand/blob/main/LICENSE).
