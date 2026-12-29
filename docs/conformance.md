# Conformance Matrix & `silvertine` Benchmarks

## 12-Fault Conformance Suite (`tests/test_conformance_12.py`)

The suite covers 12 faults, each with a positive control. Most tests call one function directly, so a pass does not mean the full `Study` pipeline handles that fault. The last column shows what each test exercises, and [known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md) lists the gaps.

| # | Injected Fault | Required Observable Behavior | Tested Through |
| --- | --- | --- | --- |
| 01 | Runner shortcut | Refuse unqualified fit on diagonal `A/X, B/Y`; list missing slots; permit explicit `negative_control` | `Study` |
| 02 | Related splits | Reject clone/retry crossing partitions and name the shared `group_id` | Function |
| 03 | Future evidence | Exclude events with `occurred_ms <= cutoff < available_ms` | Function |
| 04 | False chronology | Reject `order_v1` on `summary_only` telemetry while permitting `counts_v1` | Function. `Study` ignores the guard |
| 05 | Colliding inputs | Reject disjoint runner passes at zero budget; deduplicate shared outsider exposures | Function |
| 06 | Absent candidate | Count every outsider false name; mark conflicts `impossible`; cap search as `unresolved` | Function |
| 07 | No names issued | Report `coverage = 0`, `selective_error = None`, fail coverage gate | Function |
| 08 | Changed device | Keep threshold frozen and report familiar vs. shifted FNMR and sparsity separately | Function |
| 09 | Dropped attempts | Preserve timed-out zero-event planned trials in assignment register and denominators | Storage only. `Study.audit()` still drops the trial |
| 10 | Model mismatch | Fail compatibility check before inference on shape-preserving column swaps | Function |
| 11 | Runtime overload | Saturate bounded queue; preserve `dropped_count` and explicit `degraded` state | Function |
| 12 | Withdrawal | Revoke record in `grey_havens`; taint derived artifacts; block evaluation & log retraining action | `Study`, for the first 32 training trials only |

## Performance Baseline (`crates/halbrand-silvertine`)

Measured on Apple Silicon (`aarch64-apple-darwin`, Rust 1.101 release profile, single-threaded Criterion harness prior to Rayon multi-core batching):

| Benchmark | Workload | Median Latency | Throughput |
| --- | --- | ---: | ---: |
| `ithil_replay_10k_events` | Two-clock filter, dedup, gap segmentation on 10,000 events | 3.04 ms | 3.29 Melem/s |
| `gil_extract_order_v1_10k_events` | Segment-bounded transition matrix & key extraction on 10,000 events | 378.8 µs | 26.40 Melem/s |

The solver figures published with v0.1.0 were removed because their input left the solver nothing to do.
