# Changelog

## 0.3.0 (not released yet)

There was no 0.2 release. Its changes are included here.

**Bundles from 0.1.0 cannot be opened.** Create them again from your recordings.

### Added

- `halbrand` is a Rust program that needs no Python: `cargo install --path crates/halbrand`. The command of the Python package runs the same code.
- `halbrand check TRACES` checks a folder of traces without writing anything, and `--agents` and `--harnesses` choose a part of the runs.
- `halbrand diff OLD NEW` says whether the new version of an agent is worse, better or no worse than a margin, as text, as Markdown for a pull request, or as JSON. [Its error rates are measured](docs/compare-versions.md#how-often-it-is-wrong).
- `halbrand report STUDY` shows what is known about a study so far.
- `halbrand new STUDY.toml` makes an empty study. `halbrand plan STUDY.toml` still works.
- `halbrand demo --traces FOLDER` writes made-up traces to try.
- `halbrand --version`, and help for every option.
- `halbrand demo --preset harness` makes a study of four coding agents in two harnesses and runs `halbrand check` on it, so you can see a YES and a NO without traces of your own. [There are other made-up studies to try](docs/demos.md), and `--seed` gives another one of the same kind.
- `halbrand check` tells whether the harness could explain the differences between agents, on one screen or as JSON. It runs in Rust, in the new crate `halbrand-check`, and [its error rates are measured](docs/harness-check.md#how-often-it-is-wrong).
- `halbrand check` says at which numbers of steps a difference between agents is lost and where it holds, and whether a shared opening or the number of actions alone explains it.
- `halbrand check` counts [related tasks](docs/harness-check.md#related-tasks) once if the study names their groups. Otherwise it says that tasks count as unrelated.
- `check` and `diff` show how far they are if they run in a terminal for more than a second. In Rust, `Study::check_some`, `check_traces` and `diff` report the same.
- `halbrand import` turns a folder of traces into a study. It reads OpenHands, mini-swe-agent, SWE-agent, Claude Code, Codex, the logs of Inspect (`.eval` or JSON), and the runs of a [Harbor](https://github.com/harbor-framework/harbor) job with `--layout harbor`.
- `halbrand import` reads [traces of OpenTelemetry](docs/data-contract.md#traces-of-opentelemetry) in OTLP JSON, as Claude Code, Codex, Gemini CLI, OpenHands, Pydantic AI, LangSmith, OpenLLMetry, OpenInference and programs that keep to the GenAI conventions write them. An export that was split into several files is read as one. A run whose spans do not show which calls its agent made is not used, and the import says why.
- The readers were [tried with files of 20 real programs](docs/data-contract.md#formats), which ran with a scripted model, so that the calls of each run are known. [The scripts](tests/real-traces/README.md) are in the repository.
- `halbrand import` keeps the score, result and cost of each run, and `halbrand check` compares the scores. `check` also repeats what the import warned about.
- `halbrand import` warns if the traces do not say how their runs ended, because failed runs then count like finished ones.
- `{group}` in `--layout`, and `group` in our own trace format, [name tasks that belong together](docs/data-contract.md#importing-agent-traces), such as those of one repository. `plan` keeps them in one part of the study, and `check` counts them as related.
- `--layout harbor` also reads files in our own format that stand beside the trials.
- `halbrand import` names every trace that is not in the study, whatever its ending. It also warns about paths that can be read in more than one way, and about one model under two provider names.
- [Using Halbrand from Python](docs/python.md): `import_traces`, `Study.from_traces`, `report_text`, `python -m halbrand`, a type for every report in `halbrand.reports`, and exact exceptions such as `NotReadyError`. All of them are still a `ValueError`.
- The Rust crate `halbrand` has every step of a study, from `Study::import` to `Study::test`, and the made-up studies.
- `manifest.json` says which version wrote each model and report.
- `evaluation.json` lists the trials of the first test and names the ones that were left out or added since then. `test` warns about them, and a task that lost a trial this way cannot pass.
- `halbrand withdraw --delete` says what the study still holds, such as the ID in the ledger.
- `halbrand plan` warns about labels with a confidence below 1.
- A [trace format of our own](docs/data-contract.md#a-format-you-can-write-yourself), with one JSON object per line, for harnesses that Halbrand does not know.
- `halbrand import` stops if it meets a tool that it does not know. `--list-tools` prints the tools in a folder as a file, and `--tools FILE` reads the file that says what they do.
- The report of an import says how many shell commands could not be told, and warns if too much of what an agent did is unclear.
- `halbrand.extract_features` extracts many views and cutoffs in one call. A check of 5,000 real traces moves 62 MB instead of 740 MB.
- `halbrand.to_server_clock` converts the times of a device, and a batch can safely be sent twice, even if the offset was estimated anew.
- [What each view measures](docs/features.md) explains every number and setting.
- Cutoffs can be counted in steps, for recordings without times.
- `halbrand withdraw` removes a trial or participant, and blocks every model and report that used it.
- `halbrand plan`, `audit`, `fit`, `test` and `compare` print one readable screen. `--json` gives the full report.
- `halbrand plan` says which runs are missing and [how many tasks each part has](docs/plan.md). It expects every listed agent to run every task in each harness and condition that any trial used, and its exit code covers all four parts. Trials that you add later join the study when `plan` runs again, until the test set was opened.
- `halbrand plan` also warns if two fields of the recording setup give the agent away together, such as the platform and the harness. `context_shortcut_pairs` lists them.
- The Rust crate `halbrand-math`: one logistic regression, one random generator and the averages that several steps share.
- A warning when the recording setup alone gives an agent away, when a part has no usable run of an agent, and when an outsider agent is named more often than the limit allows.
- The audit shuffles the names of the agents. If shuffled names pass too, it says `bound_is_uninformative`.
- The audit says `no_usable_evidence` for a view in which no known trial can be used, and an `unresolved` answer says which limit stopped it (`stopped_by`).
- `halbrand compare` shows wrong names, silence, outsiders and changed settings. It says whether both models learned from the same data and whether the difference could be chance.
- An optional table `outcomes` for the score, success and cost of each trial.
- [Every table and column](docs/data-contract.md) is documented, with a complete example that builds a study from your own records.
- `halbrand.grouped_interval`, a confidence interval that allows for few groups of related trials, and for groups of different sizes.
- Settings in `study.toml` for the action vocabulary, the naming gate and the grouping of related tasks.
- The first [study on real traces](studies/swe_bench_harness/REPORT.md).
- One wheel per system for Python 3.11 and later, including Windows and Python 3.14.
- Type information for editors and type checkers.

### Changed

- Every step of a study runs in Rust, and Python is a thin layer over it. A study of 5,000 trials needs about half the memory. Ctrl-C stops a step, and the study then stays as it was.
- `halbrand demo` shows the harness check if no preset is named, and prints the same screen as the command does.
- Every `--json` starts with `"format": 1` and the name of the command. `demo --json` prints the report of the study for every preset.
- `halbrand withdraw` says in two or three sentences what can no longer be used and what to run again.
- Errors start with `error:`.
- Halbrand needs no other Python package. pyarrow, numpy, scipy and scikit-learn are no longer installed with it.
- In the audit, a run that failed no longer rules out its task if the same agent has another usable run there. `failed_repeats` lists such runs.
- A trace that a link reaches a second time counts once, and the import warns about copied traces.
- Messages about wrong arguments name the argument and the place in it, such as `trials[0].observations[2].seq`.
- An argument of the wrong type raises `WrongTypeError`, which is a `HalbrandError` and a `TypeError`.
- `companion` refuses a seed, because nothing in it is random. `nine_agents` uses another random generator, so the same seed gives a slightly different study.
- Protocol B (experimental) runs in Rust. Features have names and units, `fit_population` needs the person of each sample, everybody has the same weight, and every feature has a scale that fits its unit.
- `halbrand check` refuses a run with a number above 1e15 instead of computing with it.
- `halbrand check` needs about a third of the processor time if the answers are clear.
- `halbrand check` counts all tasks of a study when it says how many are needed, and says if the ones that `plan` set aside would be enough.
- `halbrand fit` and `halbrand test` warn if `check` has already seen the test tasks.
- Every record is checked when it is written. Errors name the trial and the field, and never repeat the value.
- `plan`, `audit`, `fit` and `test` store everything in one change or nothing, also if they are stopped or the drive is full. Programs that write at the same time wait for each other, and a step that waits says so after a second.
- Ctrl-C also stops a training, and a step that waits for another program.
- `RunBundle.write_model` needs `sources`, the trials that the model was made from.
- Deleting withdrawn data also deletes the reason, the start time and the link between a person and a trial. The ledger keeps the withdrawn ID, so that the same data cannot come back.
- Texts in tables with a line break or more than 256 characters are refused when they are written, and so are such names of agents and fields in `study.toml`. `claim = "operator_mode"` is refused, because no step can answer it.
- Audits of any size are solved exactly, with the same answer on every machine. `solver_work_limit` replaces the time limit in most cases, `solver_width_cap` can be at most 20, and `compute_frontier` replaces `solve_frontier`.
- The audit asks first whether your own limit can be kept, which is easier to prove than the exact minimum. Tables in which many blocks share a few keys are now proved too, also with many allowed mistakes, and `solver_work_limit` is 5,000,000,000 by default.
- Studies with 3 to 5 groups of related tasks always get a fit, a calibration and a test part. Existing splits stay as they are.
- If several limits of the naming gate are equally good in calibration, the strictest are used. The outsider limit also applies to `cell_purity`.
- All steps share one logistic regression, which is solved to the optimum. A newly trained model can differ slightly from one trained before.
- The seed of `grouped_bootstrap_ci` and of the audit's shuffled names stands for other random numbers than before.
- `halbrand plan` names a field that gives the agent away only if luck is unlikely for all fields together.
- Scorecards use the new interval, as `uncertainty.accuracy`.
- `halbrand.hollin` no longer exports the classes for estimators, the gate and preprocessing. Use `Study.train` and `score_model`.
- Traces are read by Rust, in the new crate `halbrand-traces`. `halbrand.adapters.read_trace` takes the text of a trace and detects its format.
- `halbrand import` keeps repeated runs of a task, stores the version of the harness for each run, follows links, and names the files it could not read. It reads the folder in Rust, uses all processor cores, and reads large files with one run or step per line piece by piece.
- Shell commands are read as a shell reads them. Python code in a command that writes files is an `edit`, code that starts tests is a `test`, and test runners of other languages are known. A command behind `docker exec`, `ssh`, `su -c`, `tmux send-keys` and similar counts as what it starts. About 2% of the commands in the public SWE-bench traces count as something else than before, so import older studies again.
- A plan lists at most 100 recommended runs. `missing_count` still counts all that are missing.
- Repeats of a task form blocks of their own, so agents can have different numbers of repeats.
- Two different runs never share an id. Only names that would look the same when joined get a new one, such as the second run of `t` and the first run of `t/2`.
- The naming gate stays closed unless calibration data supports opening it.
- Outsiders are split by agent, so test outsiders were never seen earlier.
- Models are stored as JSON instead of pickle.
- Settings that are unknown or cannot work are errors.
- The browser package loads its own WebAssembly and marks recorded times as device time. It sends events in batches, limits its memory, counts lost events, and has types for settings and results.
- Python and the browser package give the same features to the last digit.
- Some features are corrected, so the extractor revision is `gil-1.2.0` and models must be trained again.
- Settings under which a trial without events would count as evidence are errors, and so is a pointer movement above 2^53 - 1.
- Building from source needs Rust 1.89 or newer.

### Fixed

- `halbrand check` and `halbrand diff` say which files in a folder are not traces.
- A report about many agents with long names fits on one screen, and names show invisible characters as codes.
- SIGTERM stops a command like Ctrl-C does, and leaves no unfinished study behind.
- Traces of mini-swe-agent 2 and 3 without some of their notes are no longer read as runs without actions.
- In our own trace format, two tasks with the same name in different groups are different tasks.
- `halbrand import` refuses an agent whose name no label could have before it writes anything.
- `halbrand diff` counts the same scores in a folder of traces as in the study made of it.
- `halbrand diff` refuses two studies whose `[extract]` settings differ, because their numbers would stand for different actions.
- In a sealed test, a failed attempt no longer fails its block if a repeat of the same run is named right. The audit has the same rule.
- `halbrand report --format md` shows names and warnings as code. Names in someone else's study could be links, images or mentions on a page that you post.
- The error types of the Rust crates can get new kinds in a later version without breaking a program that matches on them.
- `halbrand plan` says how many tasks are independent if some of them are repeats or related.
- The score of a run that something other than the agent ended, such as a lost connection, no longer counts. It could turn the answer of `halbrand check` into YES.
- An audit of thousands of blocks needs about a tenth of the memory, and keeps its time limit on much larger studies. `halbrand.compute_frontier` stops writing example rules after about a million names.
- A target of the audit starts at 1, and `halbrand audit --target 0` says so.
- One run with a score no longer hides whether all others solved their task. `halbrand check` and `halbrand diff` use the kind of result that more runs have, and warn if that leaves something out.
- A count that is negative or too large for the computer, such as `--target` with 20 digits, is refused by name with the allowed range, instead of ending in a traceback.
- A failed attempt no longer takes the place of a good run of the same agent and task. The score of a run that an outage or something else besides the agent cut short no longer counts, and that of every other run does, even if its log is lost.
- A chat log of an unknown harness is refused, instead of being read from the commands that its text quotes.
- `halbrand import` asks about a tool if most of its calls lack the argument that the built-in rule looks at.
- `halbrand import` reads our own format in UTF-16, names the mistake if the first line is wrong, and reads traces with huge numbers and very deep values.
- `halbrand import --out .` works in an empty folder, and `--out` can be a link to one.
- A model is stored together with the list of trials it was made from. Before, a withdrawal could miss a model if training was stopped at the wrong moment.
- A withdrawal reaches trials that are only in the observations, context, labels, outcomes or splits, and `--delete` also works on a study with columns that a newer version added.
- `withdraw --delete` also forgets whose a trial was if no table names that trial any more.
- A change of a study never writes through a link to a file outside of it.
- Small files that claim very many rows or very long texts are refused before they fill the memory. [The limits](docs/data-contract.md) are documented.
- Errors about a table name the file, the row and the field, and never show the value or its control codes.
- A single run in another version of a harness, or without a version, no longer hides that two agents ran in different versions.
- A single task in a newer version of a harness no longer turns a clear NO into CAN'T TELL.
- `halbrand check` shows the warnings about incomplete recordings that `plan` shows.
- `halbrand check` counts a tied vote as half right. Rounding in the last digit used to decide some of them, so a close answer can change to CAN'T TELL.
- `analyze_coverage` refuses costs that are not positive, and names that are empty or listed twice. It used to replace the cost by 1.
- `profile_threshold_gap` refuses negative distances, profiles without a distance, and fewer planned comparisons than measured ones.
- `study.toml` refuses empty names, a view that is listed twice, and minimums of 0 under `[continuity]`.
- `brier_calibration` gives `None` as the averages of an empty bin, and not 0.
- Several problems that could make an audit recommendation, a rejection rate or a withdrawal wrong. [KNOWN_ISSUES.md](KNOWN_ISSUES.md#fixed-on-main) lists each of them.

## 0.1.0 (2026-12-29)

First public version. Do not rely on its audit recommendations: see [KNOWN_ISSUES.md](KNOWN_ISSUES.md).
