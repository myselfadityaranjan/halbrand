# Conformance Matrix & `silvertine` Benchmarks

## 12-Fault Conformance Suite (`tests/test_conformance_12.py`)

Every Halbrand release verifies all 12 fault-injection requirements alongside positive controls:

| # | Injected Fault | Required Observable Behavior | Status |
| --- | --- | --- | --- |
| 01 | Runner shortcut | Refuse unqualified fit on diagonal `A/X, B/Y`; list missing slots; permit explicit `negative_control` | Verified |
| 02 | Related splits | Reject clone/retry crossing partitions and name the shared `group_id` | Verified |
| 03 | Future evidence | Exclude events with `occurred_ms <= cutoff < available_ms` | Verified |
| 04 | False chronology | Reject `order_v1` on `summary_only` telemetry while permitting `counts_v1` | Verified |
| 05 | Colliding inputs | Reject disjoint runner passes at zero budget; deduplicate shared outsider exposures | Verified |
| 06 | Absent candidate | Count every outsider false name; mark conflicts `impossible`; cap search as `unresolved` | Verified |
| 07 | No names issued | Report `coverage = 0`, `selective_error = None`, fail coverage gate | Verified |
| 08 | Changed device | Keep threshold frozen and report familiar vs. shifted FNMR and sparsity separately | Verified |
| 09 | Dropped attempts | Preserve timed-out zero-event planned trials in assignment register and denominators | Verified |
| 10 | Model mismatch | Fail compatibility check before inference on shape-preserving column swaps | Verified |
| 11 | Runtime overload | Saturate bounded queue; preserve `dropped_count` and explicit `degraded` state | Verified |
| 12 | Withdrawal | Revoke record in `grey_havens`; taint derived artifacts; block evaluation & log retraining action | Verified |

## Performance Baseline (`crates/halbrand-silvertine`)

Measured on Apple Silicon (`aarch64-apple-darwin`, Rust 1.101 release profile, single-threaded Criterion harness prior to Rayon multi-core batching):

| Benchmark | Workload | Median Latency | Throughput |
| --- | --- | ---: | ---: |
| `ithil_replay_10k_events` | Two-clock filter, dedup, gap segmentation on 10,000 events | 3.04 ms | 3.29 Melem/s |
| `gil_extract_order_v1_10k_events` | Segment-bounded transition matrix & key extraction on 10,000 events | 378.8 µs | 26.40 Melem/s |
| `estel::exact_enumeration_width_12` | Exact Minimum *p*-Union curve over 12 viable blocks | 4.75 µs | — |
| `estel::exact_branch_and_bound_width_18` | Exact Branch-and-Bound Minimum *p*-Union curve over 18 viable blocks | 7.52 µs | — |
