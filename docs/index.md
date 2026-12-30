# Halbrand

**Halbrand** reads the traces of AI agents and checks what they can and cannot show. Start with the question it answers best: [is it the agent or the harness?](harness-check.md)

It is also a research framework for recognising agents by their behaviour, which tests whether a claim is achievable on your recorded evidence *before* you fit a model.

!!! warning "Alpha software"
    Halbrand has been tried in only [one study on real traces](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/REPORT.md), and v0.1.0 has [known bugs](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md) that can make an audit recommendation wrong.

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

study = hb.Study.synthetic("agents.hb", preset="nine_agents")
study.audit()
study.train()
study.evaluate()
print(study.report(as_markdown=True))
```

[Using Halbrand from Python](python.md) lists all steps, their results and their errors.

The agents in this study are made up. [There are others to try](demos.md), such as coding agents in two harnesses, and you need no traces of your own for them.

Underneath Python, a compiled Rust core (`PyO3` + `Rayon`) handles schema validation, two-clock deterministic replay, content-free feature extraction, crossed-factor planning, and exact Minimum *p*-Union feasibility optimization. The same Rust replay and extraction crates compile to WebAssembly for `@halbrand/browser`.

## System Architecture

| Layer | Implementation | Responsibility |
| --- | --- | --- |
| Core Engine | Rust (`anor`, `bundle`, `traces`, `ithil`, `gil`, `westfold`, `estel`, `check`, `hollin`, and `halbrand`, which joins them) | Data contracts, `.hb` bundles, trace imports, two-clock replay, feature extraction, plans and splits, the harness check, exact feasibility, uncertainty bounds, models and their sealed test, Protocol B continuity, demo studies, and every step of a study |
| Python Host | Python + PyO3 (`halbrand._core`, `storage`) | The typed `Study` API and the CLI |
| Browser Host | TypeScript + WebAssembly (`halbrand-wasm`, `@halbrand/browser`) | Content-free browser event collection and feature extraction from the same Rust code (experimental) |
| Benchmarks | Rust Criterion (`silvertine`) | Replay, extraction, and Minimum *p*-Union throughput profiling |
