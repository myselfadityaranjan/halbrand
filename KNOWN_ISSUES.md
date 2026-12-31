# Known issues

The tables list problems in both v0.1.0 and `main`. Problems fixed on `main` move to [the last section](#fixed-on-main) until the next release. Apart from [one study of public coding-agent traces](studies/swe_bench_harness/REPORT.md), every result so far comes from synthetic data.

**Do not rely on an audit recommendation, a rejection rate or a consent-withdrawal result from v0.1.0.** With v0.1.0, only open `.hb` bundles that you created yourself: evaluating one can run code hidden inside it.

"Reproduced" means the behaviour was triggered against the compiled v0.1.0 core. "From reading" means it was found in the source and has not been triggered yet.

## The audit

| Issue | What happens | Basis |
| --- | --- | --- |
| A complete block is a strict test | A block counts only if every known trial in it is named correctly. With many agents per block, a few odd trials rule out most blocks even when a model gets most names right. | Reproduced |
| Tangled tables may stay open | If hundreds of blocks compete for few keys, above all with many allowed mistakes, the solver can reach its work limit. The points it did not prove are `unresolved`, with a proved range. | Reproduced |
| The check with shuffled names is itself a matter of luck | On a study of 8 pairs of runs, 47 of 400 seeds said `bound_is_uninformative` and the others did not. Do not change the seed to get another answer. | Reproduced |
| The naming gate searches coarsely | It tries nine score thresholds, none above 0.9. On real coding traces it stayed shut in 66 of 72 setups. A finer search opened more, but often named too many unseen outsiders. | Reproduced |

## Importing traces

| Issue | What happens | Basis |
| --- | --- | --- |
| No trace of a real model was tried in most formats | Only mini-swe-agent 1 and OpenHands (message lists and the first event log) were tried on published traces. For the other formats, [the real programs ran with a scripted model](docs/data-contract.md#formats) that did a few small tasks. A long run of a real model can hold something that these files do not. Files of Claude Code, of Copilot Chat and of the benchmarks of OpenHands were not tried at all. | Reproduced |
| Halbrand reads one version of each program | [The data contract](docs/data-contract.md#programs-that-were-tried) names it. An older or newer one can write something else. | From reading |
| Work in the code mode of Codex is one action `other` | Codex then writes scripts for one tool `exec`, and the import does not look into them. So such runs hardly say what the agent did. | Reproduced |
| A stopped evaluation of Inspect lacks samples | The samples that it was working on are not in its log, and the import does not say so. | Reproduced |
| The published study used older rules | [The first study](studies/swe_bench_harness/REPORT.md) was computed before shell commands were read as they are now. | Reproduced |
| The six actions are fixed for imported traces | `[extract]` in `study.toml` can name other actions, but `halbrand import` always writes `read`, `search`, `edit`, `run`, `test` and `other`. | From reading |
| What subagents did is not read | Only the call that started them counts. | Reproduced |
| The names of OpenTelemetry spans still change | A new version of a program can name its spans in another way. If no call is known, the file is refused. If only some are, the others can be missing. The import lists operations that it does not know, but not new names in other attributes. | From reading |
| Some programs cannot be read from OpenTelemetry | Their spans do not show which calls an agent made, so the import refuses them: CrewAI traced by OpenLLMetry, LlamaIndex traced by its own package, teams of AutoGen, agents of smolagents that manage others, and agents used as tools in the OpenAI Agents SDK if OpenLLMetry traced them. | Reproduced |
| Many programs leave the arguments of a call out of OpenTelemetry | The import then asks what tools such as a shell do, and nobody can answer that well. Codex and AutoGen never write them into spans. For Codex, import its session files. For the others, [a setting](docs/data-contract.md#traces-of-opentelemetry) helps. | Reproduced |
| One OpenTelemetry file can hold one task of one agent only | The names come from the path, so all runs in a file count as repeats of one task. Split other files first. | Reproduced |
| An agent without a tool call is a failed run in OpenTelemetry | The import cannot tell it from an agent whose calls have names that Halbrand does not know. This holds also if a program only asked for a title with the span of an agent around it. | Reproduced |
| Some failures of the model's service go unnoticed in OpenTelemetry | The package of OpenTelemetry for the OpenAI Agents SDK only says that there was some error. These runs count, and the import warns that their traces do not say how the run ended. | Reproduced |
| A handoff counts as a call in some OpenTelemetry traces only | The OpenAI Agents SDK with the package of OpenTelemetry and the Microsoft Agent Framework write no span for it, and the other programs with handoffs that were tried do. If a span has no arguments for it, the import can warn about them, although nothing is missing. | Reproduced |
| Some lost spans of OpenTelemetry leave no sign | A run then counts without these calls. This happens if the span of a call is lost, nothing stands below it, and the agent's own span is there. If the span of an agent ends before its last calls, and these are lost, nothing shows it either. If a thread of a crew loses the context of the trace, and its spans name neither the crew nor a conversation, its agent looks like a run of its own. An agent that lost all of its own questions and calls and has another agent inside it looks like one that only started the other. A session of Codex that was stopped between two of its turns looks complete. | Reproduced |
| Some subagents look like runs in OpenTelemetry | This happens if a subagent has a trace of its own that does not say so, which the import knows only for OpenHands, or if another program ran it and the span of the request is missing. Links between spans (`links`) are not read. | Reproduced |
| Agents that were recorded twice in OpenTelemetry can count twice | The import refuses a run if several libraries recorded its calls. But if two libraries wrote the span of the same agent side by side, or into two traces, it counts as two runs. If a gateway writes the questions and the calls of an agent into a trace of its own, that trace can look like a second run. Trace with one library, and leave the spans of the gateway out. | Reproduced |
| Many exports of OpenTelemetry can be refused | A run counts only if its spans show which calls its agent made. One missing span refuses all runs of its trace. So jobs that were stopped are refused, and exporters that leave out the spans of HTTP requests, servers of MCP whose spans are not linked to the calls of the agent, agents whose calls are recorded by several programs, and turns of one conversation that went on at the same time. [The data contract](docs/data-contract.md#what-is-refused) says what to do. | Reproduced |
| Some tests count as `run` | A script such as `./run_tests.sh` or `python test_foo.py`. | Reproduced |
| Very large single files are refused | This holds for a file, line or sample above 512 MB, or a smaller one with millions of tiny values. Write one file for each run. | Reproduced |
| The memory limit is an estimate | One file made for this purpose can take about 4 GB. One file with a million runs can take about 9 GB, because each run needs about 9 KB until the study is written. | Reproduced |
| Packed traces have to be unpacked | Files that gzip packed are named but not read. | Reproduced |
| `--out` can need the drive of its parent folder | The study is made beside the target and then moved, so an empty mounted drive as the target itself may fail. | From reading |

## Studies

| Issue | What happens | Basis |
| --- | --- | --- |
| A lineage can come too late | If a `task_lineage` that is recorded after the first plan shows that related tasks were already split, the study is refused. Record it for at least one trial of each task before the first plan. | Reproduced |
| Few groups of related tasks settle little | With 12 groups, `check` finds a difference that exists in only one harness in about 1 of 6 studies, and never says NO. | Reproduced |
| Intervals with a few hopeless groups | If a few tasks are always wrong and the others always right, a 95% interval holds the truth in about 9 of 10 simulated studies, and in 8 of 10 if the tasks also have very different numbers of trials. | Reproduced |
| A grouping field can be needed early | If a `group_by` field differs between the runs of one task, record it for every trial before the plan. Otherwise nothing says which group a trial belongs to, and the study is refused. | Reproduced |
| The setup warning needs a few tasks | With 4 tasks it only notices a setup that is always right. With 5 to 7 tasks it missed 116 of 2,400 simulated setups that give the agent away in 8 or 9 of 10 runs. It then often warns without naming the field. | Reproduced |
| The setup warning can be wrong | If the setup has nothing to do with the agent, it still warns in up to 6% of simulated studies, and in 8% if the runs of an agent on one task share their values. | Reproduced |
| Drives without file locks | On some network drives, two programs that change a study at the same moment can still collide. Write from one program at a time there. | From reading |
| Model names that differ in case only | On most Macs and Windows PCs, `M` and `m` share one file, and reading the first one gives a checksum error. | Reproduced |
| A study from a newer version cannot be opened | If its tables have columns that this version does not know, every step asks for a newer version. Only `halbrand withdraw --delete` works, and it keeps those columns. | Reproduced |
| Large numbers in unknown fields are rounded | This holds for whole numbers with more than 64 bits in fields of `manifest.json` that Halbrand does not know. Store them as text. | Reproduced |
| Deleted data can remain on the drive | Halbrand removes the files, but it cannot clean free space, snapshots or backups. | From reading |
| `halbrand check` and `halbrand diff` read all traces each time | A folder of 5,000 public runs (1.1 GB) takes about 10 seconds. Import it once if you ask often. | Reproduced |

## Tests, benchmarks and packaging

| Issue | What happens | Basis |
| --- | --- | --- |
| Not on PyPI, npm or crates.io | Install from source, as shown in the README. | Reproduced |
| Protocol B is experimental | Comparing a person with their own earlier sessions is available as functions only, not through `Study` or the command line. It was only tried on made-up people. | From reading |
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
- **Large studies were not solved.** All 64 tables of the public SWE-bench study, with 288 blocks each, are now proved in seconds, and so are 32 tables with 334 blocks and up to 10 in 100 allowed mistakes. An unfinished solve keeps the points it proved, and gives a proven range for the others.
- **A large `solver_width_cap` gave wrong answers.** With 64 or more, a target that can be met was reported as impossible and `exact`. More than 20 is now refused. If you raised this setting, run the audit again.
- **A pass could mean nothing.** If nearly every trial is different, shuffled names pass the audit too. The audit now checks this and says so.
- **Outsiders without evidence counted as a pass.** Such a view is now `outsiders_not_assessed`.
- **A target of 0 was recommended.** Targets below 1 or above the number of blocks are now refused.
- **Confidence intervals were too narrow with few groups.** Scorecards now use an interval that allows for few groups and for groups of different sizes.
- **`max_known_errors` had no effect.** The audit now honours it.
- **Solver benchmarks measured nothing.** They now time solvable problems and check their size.
- **Models were stored with `pickle`.** They are now JSON. The bundle format changed with this, so v0.1.0 bundles must be created again.
- **Checksums were not verified.** Every file is now checked when it is read, and edits to `study.toml` count only after `plan` runs again.
- **Withdrawal was incomplete.** Withdrawing any trial or participant now blocks every model and report that used it, and later steps leave the records out. `halbrand withdraw --delete` also removes them.
- **One missing trial blocked training.** Training is now refused only when agents share no runner. Missing trials give a warning, and a forced run is labelled a negative control in its reports.
- **Looks at the test set were not counted.** Every evaluation is logged, with a warning once a different model has been scored on the same test set.
- **Some settings had no effect.** `vary`, `group_by`, `claim` and `retention_days` now do what the docs say. Unknown settings, and settings that cannot work, are errors.
- **Trials added after the first plan were ignored.** They now join the study when `plan` runs again. Every step refuses trials that have no part yet.
- **A plan that failed still fixed the splits.** It now stores everything or nothing.
- **Studies with 4 or 5 groups got no test part.** From 3 groups on, fit, calibration and test each get one.
- **Agents without a common runner could pass as comparable.** Runs that lost events or lack records now count as missing, and training checks the trials that it really uses.
- **The report did not say which model was selected.** It now puts that model first and gives the reason.
- **`cell_purity` ignored the outsider limit.** It now stays silent if it names too many calibration outsiders.
- **A test could mix old and new files.** It is now refused if the models, the training data or the splits changed since training. A report leaves out a test that belongs to an earlier training.
- **Trials without a label counted as wrong names.** They are now counted on their own.
- **Withdrawing a test trial could improve the result.** Withdrawn trials are now counted, and their block cannot pass.
- **Runs with different recordings could be compared.** Only trials with the same recording and label are now used.
- **A generator stored nothing.** `write_observations` and `write_labels` now take any iterable, and return how many rows they stored.
- **Bad records were stored.** Free text, unknown flags, negative or fractional times, and contradictory labels or context are now refused when they are written.
- **Events of unknown trials were ignored.** Every step now stops and names them.
- **A stopped write could leave a broken study.** A change now happens completely or not at all.
- **An old copy of the ledger could hide what a model was made from.** `write_ledger` now refuses it.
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
- **One failed repeat ruled out a whole task.** The audit now completes a block if every agent has a usable run in every harness and condition, and lists the runs that failed.
- **Protocol B refused many genuine people.** Every scale was at least 1, whatever the unit, so ratios barely counted. Each unit now has its own smallest scale, and one person with many samples no longer sets the scales for everybody.
- **Protocol B compared what cannot be compared.** Swapped features, values that are not numbers and profiles made before the scales were learned got a distance. They are now refused or count as missing.
- **A seed for the `companion` study was ignored.** It is now an error.
- **Hidden characters in names could change what a report shows.** An agent or harness with such a name could turn text around on the screen. Every screen now shows these characters as codes.
- **Negative counts gave an unclear `OverflowError`.** The error now names the argument and the value.
