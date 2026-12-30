# Known issues

The tables list problems in both v0.1.0 and `main`. Problems fixed on `main` move to [the last section](#fixed-on-main) until the next release. Every result Halbrand has produced so far comes from synthetic data.

**Do not rely on an audit recommendation, a rejection rate or a consent-withdrawal result from v0.1.0.** Only open `.hb` bundles that you created yourself (see [Bundles](#bundles-and-settings)).

"Reproduced" means the behaviour was triggered against the compiled v0.1.0 core. "From reading" means it was found in the source and has not been triggered yet.

## The audit

| Issue | What happens | Basis |
| --- | --- | --- |
| One odd trial can block every task | The audit allows no wrong names at all, so a single known trial that looks like another agent can make every block impossible, even when a model would get most names right. `max_known_errors` does not relax this yet. | Reproduced |
| Large studies are not solved | On random panels the solver ran out of budget at 30 blocks and discarded the points it had already solved. | Reproduced |

## Evidence and replay

| Issue | What happens | Basis |
| --- | --- | --- |
| Input order matters | The same records can give `issued` or `degraded` depending on the order they are supplied in. | Reproduced |
| Resent events are discarded | An identical event that arrives twice is quarantined as a conflict, so the evidence disappears at later cutoffs. | Reproduced |

## Bundles and settings

| Issue | What happens | Basis |
| --- | --- | --- |
| Models are stored with `pickle` | Evaluating a bundle can run code hidden inside it. **Never evaluate a bundle from someone you do not trust.** | From reading |
| Withdrawal is incomplete | Only the first 32 training trials are linked to a model. Withdrawing any other trial, or a participant ID, does not block evaluation. | Reproduced |
| Checksums are not verified | `manifest.json` records hashes, but nothing checks them when a bundle is opened. | From reading |
| Some settings have no effect | `study.toml` fields such as `vary`, `group_by` and `max_known_errors` are accepted and then ignored. | From reading |

## Tests, benchmarks and packaging

| Issue | What happens | Basis |
| --- | --- | --- |
| Solver benchmarks measured nothing | Every block in the benchmark input was impossible, so the solver had no work to do. The published 4.75 µs and 7.52 µs figures have been removed. | Reproduced |
| Conformance tests mostly bypass `Study` | See [the conformance matrix](docs/conformance.md) for what each test actually exercises. | From reading |
| Not on PyPI, npm or crates.io | Install from source, as shown in the README. | Reproduced |
| `@halbrand/browser` is a prototype | It does not ship its WebAssembly file, and it labels device time as server time. | From reading |

## Fixed on `main`

These still affect the v0.1.0 release.

- **Missing evidence was dropped from the audit.** A block with a missing, failed, unlabelled or unassigned known trial now stays in the total and is never credited.
- **The audit key did not match the model input.** The audit now solves each view for the exact feature vector and for the readable key, and says which models each result covers. `counts_v1` keys include unlisted events, and `timing_v1`, `pointer_v1`, `scroll_v1` and `typing_v1` keys are no longer rounded.
- **An unfinished solve was reported as `no_listed_view_passes`.** It is now `unresolved`. A study without development outsiders is `outsiders_not_assessed`.
- **The action vocabulary was fixed.** Set it under `[extract]` in `study.toml`. A vocabulary that matches no recorded event is an error.
- **`Study` ignored `summary_only` sources.** Views that need event order are now `unsupported` in the audit and refused in training.
- **The rejection gate failed open.** A gate without enough calibration evidence, or without an acceptable threshold, now abstains on every trial and says why. The outsider limit is set under `[gate]` in `study.toml`.
- **Outsiders were not split by the agent behind them.** Test outsiders are now agents that were not used earlier, and `plan()` warns when there are too few.
- **Selection trials were used for calibration.** They now only choose between models.
- **Failed trials counted as collected, and were trained on.** Coverage counts completed trials only, and training skips trials without usable evidence.
- **Runner overlap was misjudged.** Two agents with two runners each, but none in common, passed as overlapping. Coverage now looks for shared runners.
- **Error limits ignored silence.** The upper error limit now counts only blocks with at least one answer.
- **The context diagnostic scored its own training rows.** It is now measured on held-out tasks and reported next to chance.
- **The `companion` demo skipped stages.** Both demos now include calibration trials and separate outsider agents for each split.
