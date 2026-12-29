# Halbrand

**Halbrand** is an open-source framework for behavioral agent fingerprinting and biometric continuity research. Its primary responsibility is to test whether an attribution or verification claim is mathematically achievable on your recorded evidence *before* fitting a model.

## Why Halbrand Exists

Behavioral attribution studies frequently fail for structural reasons that headline accuracy conceals:

- **Runner shortcuts**: A classifier trained on Agent A using Runner X and Agent B using Runner Y learns to recognize the browser or harness software rather than the underlying model.
- **Two-clock leakage**: Offline recordings include events that occurred before a decision deadline but did not reach the scoring service until afterward.
- **Unavoidable outsider collisions**: Requiring matched tasks to succeed jointly across runners can mathematically force false names on unfamiliar actors under a fixed feature view.
- **Denominator omission**: Dropping timed-out, interrupted, or sparse attempts hides coverage loss and distorts error rates.
- **Threshold vs. representation confusion**: In 1-to-1 continuity, a shifted device can spike false nonmatches either because the threshold is miscalibrated or because the underlying distance representation cannot separate mates from nonmates.

## Five-Line Researcher Workflow

```python
import halbrand as hb

study = hb.Study("agents.hb")
study.audit()
study.train()
study.evaluate()
study.report()
```

Underneath Python, a compiled Rust core (`PyO3` + `Rayon`) handles schema validation, two-clock deterministic replay, content-free feature extraction, crossed-factor planning, and exact Minimum *p*-Union feasibility optimization. The same Rust replay and extraction crates compile to WebAssembly for `@halbrand/browser`.

## System Architecture

| Layer | Implementation | Responsibility |
| --- | --- | --- |
| Core Engine | Rust (`anor`, `ithil`, `gil`, `westfold`, `estel`) | Data contracts, two-clock replay, feature extraction, lineage splits, exact feasibility optimization, uncertainty bounds |
| Python Host | Python + PyO3 (`halbrand._core`, `hollin`, `niniel`, `storage`) | `.hb` Parquet bundles, isolated model training, open-set calibration, Protocol B continuity, CLI |
| Browser Host | TypeScript + WebAssembly (`halbrand-wasm`, `@halbrand/browser`) | Content-free browser event collection and bit-identical feature extraction |
| Benchmarks | Rust Criterion (`silvertine`) | Replay, extraction, and Minimum *p*-Union throughput profiling |
