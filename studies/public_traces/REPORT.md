# Report: Public Real-LLM Trace Importer Stress Audit & Native x86_64 `boat.dev` Runner

## 1. Native x86_64 `boat.dev` Sealed Runner Dry-Run (`studies/sealed_test/run.py`)

Added `--backend boat` to `studies/sealed_test/run.py` (backed by `scripts/boat_pool.py`),
eliminating the 33× Apple Silicon QEMU emulation penalty for Harbor Docker images while keeping
all paid API calls strictly gated behind `--go`.

Verified live with `python studies/sealed_test/run.py boat-dry-run` on an ephemeral `boat.dev`
Linux sandbox:

- **Architecture verified**: native `x86_64` (zero ARM emulation).
- **Scripted fake model server**: 72 HTTP round-trips (`0` paid API calls) emitting Harbor-layout
  `result.json` + ATIF v1.7 `trajectory.json` across all 3 harnesses (`mini-swe-agent`,
  `openhands-sdk`, `opencode-v2`) × 2 models × 12 tasks.
- **`halbrand check --layout harbor --json`**: **72 / 72 (100.0%)** traces imported and checked
  cleanly; `0` leaked sandboxes after exit.

## 2. Public Real-LLM Trace Importer Stress Audit (`studies/public_traces/run.py`)

Fetched **350 real third-party public LLM agent trajectories** from HuggingFace's public
`datasets-server` directly inside an ephemeral `boat.dev` Linux sandbox (zero third-party raw
traces committed to git) plus Harbor ATIF v1.7 and OTLP GenAI `invoke_agent` protocol checks:

| Archive / Protocol | Source | Fetched | Parsed | Parse Rate | Total Actions | `other` Share | Parse Time |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **`SWE-smith` Tool Calls (Claude 3.7 Sonnet)** | `SWE-bench/SWE-smith-trajectories` (`tool`, with `tools.toml`) | 250 | **250** | **100.0%** | **6,308** | **0.02%** *(1 / 6,308)* | 1.59 s |
| **Harbor ATIF v1.7 + OTLP GenAI** | Protocol stress corpus (`opencode-v2` + `invoke_agent`) | 2 | **2** | **100.0%** | 6 | **0.0%** | <0.01 s |
| **`SWE-smith` Untagged Fenced Blocks** | `SWE-bench/SWE-smith-trajectories` (`ticks`) | 50 | 0 | 0.0% *(clean `TracesError`)* | 0 | — | 0.16 s |
| **`Nebius` Custom `role=ai` Transcripts** | `nebius/SWE-agent-trajectories` (`train`) | 50 | 0 | 0.0% *(clean `TracesError`)* | 0 | — | 0.06 s |

### Action Distribution on 250 Real Claude 3.7 Sonnet Trajectories (`SWE-smith` `tool` split)

With a 3-line `tools.toml` (`["*"]`, `bash = { shell = "command" }`, `submit = "finish"` — the
exact file Halbrand's `UnknownToolsError` prompts the user to create):

- `edit`: **2,067** (32.8%)
- `run`: **1,702** (27.0%)
- `read`: **1,519** (24.1%)
- `search`: **886** (14.0%)
- `test`: **133** (2.1%)
- `other`: **1** (**0.02%**)

### Honest Importer Boundaries Observed

- **Refuse-don't-guess works as designed**: When encountering custom untagged fenced code blocks
  (`SWE-smith/ticks`) or non-OpenAI `role: "ai"` schemas (`nebius`), the importer rejects 100/100
  runs cleanly with an actionable `TracesError` rather than silently producing corrupt zero-action
  or misclassified records.
- **Zero panics, ~157 real traces/second throughput** in debug-build Rust on a single x86_64 VM.
