# Data Contract & Browser WebAssembly Host

## Inspectable `.hb` Bundle Format

Halbrand avoids opaque binary codecs in favor of a plain directory (`run-01.hb/`) built on JSON, TOML, and Apache Parquet:

```text
run-01.hb/
├── manifest.json           # Study/snapshot SHA-256 checksums, seed, extractor versions
├── study.toml              # Validated study.toml v1 specification
├── assignments.parquet     # One row per planned trial (preserves timeouts & failures)
├── observations.parquet    # Content-free behavioral events (occurred_ms, available_ms)
├── context.parquet         # Experimental factors (excluded from default behavioral views)
├── labels.parquet          # Protected verified labels (self_declared rejected by default)
├── splits.parquet          # Immutable lineage-disjoint partition roles
├── withdrawal_ledger.json  # Consent revocation DAG & retraining audit log
├── model/                  # Frozen estimators, preprocessors, and open-set gates
└── report/                 # plan.json, audit.json, fit.json, evaluation.json
```

## Example `study.toml` v1

```toml
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["agent-01", "agent-02", "agent-03"]
vary = ["runner", "task_family", "action_limit"]
group_by = ["application_family", "task_lineage"]
views = ["counts_v1", "counts_bit_v1", "path_v1", "order_v1"]
cutoffs_ms = [450, 800]
primary = "path_v1@800"
outside_candidate_test = true
seed = 111

[audit]
min_complete_blocks = 1
max_known_errors = 0
max_outside_names = 0
solver_width_cap = 16
```

## Browser Host (`@halbrand/browser`)

`crates/halbrand-wasm` compiles `halbrand-anor`, `halbrand-ithil`, and `halbrand-gil` directly to WebAssembly via `wasm-bindgen`. `@halbrand/browser` wraps these bindings in a TypeScript SDK alongside `BrowserSessionCollector`:

- Allowlists relative pointer deltas (`dx`, `dy`), scroll deltas, approved action tokens, and privacy boundaries.
- Never collects typed text, key codes, clipboard contents, form values, screenshots, or full URLs.
- Verified bit-for-bit against the Python/Rust PyO3 host on the `west_gate` fixture suite across `counts_v1`, `counts_bit_v1`, `order_v1`, and `timing_v1`.
