# Known issues

These problems affect v0.1.0 and `main` until each one is marked fixed here. Every result Halbrand has produced so far comes from synthetic data.

**Do not rely on an audit recommendation, a rejection rate or a consent-withdrawal result from v0.1.0.** Only open `.hb` bundles that you created yourself (see [Bundles](#bundles-and-settings)).

"Reproduced" means the behaviour was triggered against the compiled v0.1.0 core. "From reading" means it was found in the source and has not been triggered yet.

## The audit

| Issue | What happens | Basis |
| --- | --- | --- |
| Missing evidence is dropped | A known trial with no usable evidence is removed from its block instead of making the block incomplete. In one test this moved the minimum number of false names from 1 to 0 and changed the recommendation to `test_on_fresh_data`. | Reproduced |
| The audit key is not the model input | `counts_v1` keys leave out unlisted events that the model does see, so a target can be called impossible when it is not. `order_v1` keys hold the full sequence while the model sees only transition counts, so a target can look achievable when it is not. | Reproduced |
| `pointer_v1` keys are rounded | The key keeps four decimals and the model sees full precision. | From reading |
| Failed trials count as collected | `plan()` reports `crossed` even when every trial failed. | Reproduced |
| Large studies are not solved | On random panels the solver ran out of budget at 30 blocks and discarded the points it had already solved. | Reproduced |

## Evidence and replay

| Issue | What happens | Basis |
| --- | --- | --- |
| Fixed action vocabulary | Only `read`, `open`, `point`, `scroll` and `wait` are counted by default. A trial of `click`, `type` and `navigate` gives all zeros and is still reported as `issued`. | Reproduced |
| Input order matters | The same records can give `issued` or `degraded` depending on the order they are supplied in. | Reproduced |
| Resent events are discarded | An identical event that arrives twice is quarantined as a conflict, so the evidence disappears at later cutoffs. | Reproduced |
| `summary_only` is ignored by `Study` | The guard works on the extraction function but is not applied by `audit()`, `train()` or `evaluate()`. | Reproduced |

## Models and scoring

| Issue | What happens | Basis |
| --- | --- | --- |
| The rejection gate fails open | When no threshold meets the outsider limit, default thresholds are used. In one test with a 10% limit, 10 of 10 outsiders were named. | Reproduced |
| Outsiders are not split by identity | The same outsider agent can appear in development, calibration and test, so the score does not describe unfamiliar agents. | Reproduced |
| The `companion` demo is incomplete | It has no development outsiders and no calibration trials, so the frontier solver never runs. | Reproduced |
| Error limit without answers | A model that never names anyone still gets a 95% upper error limit (about 1% for 600 trials). | Reproduced |

## Bundles and settings

| Issue | What happens | Basis |
| --- | --- | --- |
| Models are stored with `pickle` | Evaluating a bundle can run code hidden inside it. **Never evaluate a bundle from someone you do not trust.** | From reading |
| Withdrawal is incomplete | Only the first 32 training trials are linked to a model. Withdrawing any other trial, or a participant ID, does not block evaluation. | Reproduced |
| Checksums are not verified | `manifest.json` records hashes, but nothing checks them when a bundle is opened. | From reading |
| Some settings have no effect | `study.toml` fields such as `vary`, `group_by`, `outside_candidate_test` and `max_known_errors` are accepted and then ignored. | From reading |

## Tests, benchmarks and packaging

| Issue | What happens | Basis |
| --- | --- | --- |
| Solver benchmarks measured nothing | Every block in the benchmark input was impossible, so the solver had no work to do. The published 4.75 µs and 7.52 µs figures have been removed. | Reproduced |
| Conformance tests mostly bypass `Study` | See [the conformance matrix](docs/conformance.md) for what each test actually exercises. | From reading |
| Not on PyPI, npm or crates.io | Install from source, as shown in the README. | Reproduced |
| `@halbrand/browser` is a prototype | It does not ship its WebAssembly file, and it labels device time as server time. | From reading |
