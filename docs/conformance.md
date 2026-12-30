# Conformance Matrix & `silvertine` Benchmarks

## 12-Fault Conformance Suite

Blueprint p. 40 lists 12 faults that a release must catch. `tests/test_conformance_study.py` injects each one into a complete study, through `hb.Study` or the command line, next to a positive control that must pass. `tests/test_conformance_12.py` also checks the functions underneath.

| # | Injected fault | What the study must do |
| --- | --- | --- |
| 01 | Runner shortcut | Refuse to train when agents share no runner, and list the missing slots. A forced run is labelled a negative control. |
| 02 | Related splits | Refuse a split that puts copies of one task on both sides, even under different names, and name two of the runs |
| 03 | Future evidence | Ignore an event that happened before the cutoff but arrived after it |
| 04 | False chronology | Refuse order-based views for `summary_only` sources, and still allow counts |
| 05 | Colliding inputs | Reject runners that each pass on different tasks, and count a shared outsider once |
| 06 | Absent candidate | Count every outsider named, call conflicting agents `impossible`, and report an unfinished search as `unresolved` |
| 07 | No names issued | Report zero coverage and an undefined error rate, and fail the coverage check |
| 08 | Changed device | Keep the model and gate frozen, and report the unfamiliar condition separately |
| 09 | Dropped attempts | Keep planned trials that left no evidence in every total, with the reason |
| 10 | Model mismatch | Refuse a model whose columns are in another order, even if the shape matches |
| 11 | Runtime overload | Mark a trial that lost events as `degraded`, with the number lost |
| 12 | Withdrawal | Block everything made from the withdrawn records, delete them on request, and allow a clean retrain |

Fault 08 is tested as a changed platform for agent studies. The enrolled-person version is tested on functions only, because Protocol B does not run through `Study` yet.

## Performance Baseline (`crates/halbrand-silvertine`)

Measured on Apple Silicon (`aarch64-apple-darwin`, Rust 1.101 release profile, single-threaded Criterion harness prior to Rayon multi-core batching):

| Benchmark | Workload | Median Latency | Throughput |
| --- | --- | ---: | ---: |
| `ithil_replay_10k_events` | Two-clock filter, dedup, gap segmentation on 10,000 events | 3.04 ms | 3.29 Melem/s |
| `gil_extract_order_v1_10k_events` | Segment-bounded transition matrix & key extraction on 10,000 events | 378.8 µs | 26.40 Melem/s |
| `whole_curve_12_groups` | Fewest outsiders for every target, 12 overlapping blocks, 4,096 subsets | 1.8 ms | |
| `whole_curve_50_groups` | The same for 50 blocks, by branch and bound | 1.4 ms | |
| `whole_curve_175_groups` | The same for 175 blocks | 16 ms | |
| `whole_curve_500_groups` | The same for 500 blocks | 150 ms | |

The solver figures published with v0.1.0 (4.75 µs and 7.52 µs) were wrong: every block in their input was impossible, so the solver had nothing to do. A test now checks the size of the benchmark problems.
