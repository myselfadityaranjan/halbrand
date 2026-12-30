# Known issues

The tables list problems in both v0.1.0 and `main`. Problems fixed on `main` move to [the last section](#fixed-on-main) until the next release. Apart from [one study of public coding-agent traces](studies/swe_bench_harness/REPORT.md), every result so far comes from synthetic data.

**Do not rely on an audit recommendation, a rejection rate or a consent-withdrawal result from v0.1.0.** With v0.1.0, only open `.hb` bundles that you created yourself: evaluating one can run code hidden inside it.

"Reproduced" means the behaviour was triggered against the compiled v0.1.0 core. "From reading" means it was found in the source and has not been triggered yet.

## The audit

| Issue | What happens | Basis |
| --- | --- | --- |
| A complete block is a strict test | A block counts only if every known trial in it is named correctly. With many agents per block, a few odd trials rule out most blocks even when a model gets most names right. | Reproduced |
| The naming gate searches coarsely | It tries nine score thresholds, none above 0.9. On real coding traces it stayed shut in 66 of 72 setups. A finer search opened more, but often named too many unseen outsiders. | Reproduced |

## Importing traces

| Issue | What happens | Basis |
| --- | --- | --- |
| Most trace formats have not met real files | Only mini-swe-agent 1 and OpenHands (message lists and the first event log) were tried on published traces. The other readers follow source code and documentation, so a real file may be refused or misread. | From reading |
| The published studies used older rules | [The first study](studies/swe_bench_harness/REPORT.md) and [the error rates on real traces](docs/harness-check.md#how-often-it-is-wrong) were computed before shell commands were read as they are now. | Reproduced |
| The six actions are fixed for imported traces | `[extract]` in `study.toml` can name other actions, but `halbrand import` always writes `read`, `search`, `edit`, `run`, `test` and `other`. | From reading |
| Rules from `--tools` are not stored in the study | The report shows them, but the bundle does not keep them. A wrong rule can look like a difference between harnesses, so keep the file next to the study. | Reproduced |
| Compressed logs of Inspect cannot be read | A `.eval` file counts as an unreadable run. Turn it into JSON with `inspect log convert --to json`. | Reproduced |
| What subagents did is not read | Only the call that started them counts. | From reading |
| Some tests count as `run` | A script such as `./run_tests.sh` or `python test_foo.py`, and tests behind `docker run` or `ssh`. | Reproduced |

## Tests, benchmarks and packaging

| Issue | What happens | Basis |
| --- | --- | --- |
| Not on PyPI, npm or crates.io | Install from source, as shown in the README. | Reproduced |
| Protocol B does not run through `Study` | Enrolled-continuity comparisons are available as functions only. | From reading |
| `@halbrand/browser` is experimental | It has been tried by hand in one browser (Chrome), without a bundler and with Vite and esbuild. Its automatic tests run in Node.js. It is not on npm. | Reproduced |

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
- **Replay depended on input order.** The same records now always give the same result, and a resent event keeps its first arrival instead of being treated as a conflict.
- **A malformed late record could break an earlier cutoff.** Records that have not arrived yet are now ignored completely.
- **Large studies were not solved.** Tables too wide for enumeration are now solved as integer programs. An unfinished solve keeps the points it proved, and gives a proven range for the others.
- **`max_known_errors` had no effect.** The audit now honours it.
- **Solver benchmarks measured nothing.** They now time solvable problems and check their size.
- **Models were stored with `pickle`.** They are now JSON. The bundle format changed with this, so v0.1.0 bundles must be created again.
- **Checksums were not verified.** Every file is now checked when it is read, and edits to `study.toml` count only after `plan` runs again.
- **Withdrawal was incomplete.** Withdrawing any trial or participant now blocks every model and report that used it, and later steps leave the records out. `halbrand withdraw --delete` also removes them.
- **One missing trial blocked training.** Training is now refused only when agents share no runner. Missing trials give a warning, and a forced run is labelled a negative control in its reports.
- **Looks at the test set were not counted.** Every evaluation is logged, with a warning once a different model has been scored on the same test set.
- **Some settings had no effect.** `vary`, `group_by`, `claim` and `retention_days` now do what the docs say. Unknown settings, and settings that cannot work, are errors.
- **Related trials could cross a split unnoticed.** Splits you supply are now checked against the recorded task lineage or `group_by`, not only against their own group names.
- **Unexpected fields were dropped without warning.** Tables now reject them, and known trials must be labelled with a listed candidate.
- **Device time could be used as server time in a study.** Events marked `device_monotonic` are now refused until they are converted.
- **The browser package could not be used as published.** It had no way to load its own WebAssembly, labelled device time as server time, and could record neither scrolling nor action names such as `click`.
- **Sending a browser recording twice degraded the trial.** Events keep the time of the device, and copies are recognised by it.
- **Python and the browser could differ in the last digit.** `pointer_v1` now uses only arithmetic that every platform rounds the same way.
- **Some features measured across places where something was missing.** Scrolls after a clock ran backwards, pointer paths across other input modes, and the second action of a trial with several streams are no longer counted. A new `segment_id` is reported as a gap.
- **Settings of 0 turned empty trials into evidence.** `min_timing_pairs` and `min_path_actions` must be at least 1.
- **Losing events of one trial degraded others.** The bounded queue now counts losses for each trial.
- **Conformance tests mostly bypassed `Study`.** All 12 faults are now injected into complete studies.
- **`Study` could not be told about lost events.** Set `dropped_events` on a trial. It is then degraded and never named.
- **Results on unfamiliar conditions were averaged away.** Test results are now also reported per runner, platform and other recorded condition.
- **Halbrand could not be installed on Python 3.14.** The Rust bindings stopped at 3.13. CI now installs the wheel on Linux, macOS and Windows with Python 3.11 and 3.14.
