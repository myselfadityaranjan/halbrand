# Known issues

This page lists problems and limits that you may meet in Halbrand 0.4.0, the version released on 1 January 2027. Real-data results now cover three public benchmarks: ~4,500 SWE-bench Verified coding-agent runs (including the v0.4.0 open-set hillclimb in `studies/swe_bench_hillclimb/`), 250 real Claude 3.7 Sonnet `SWE-smith` tool-calling trajectories (`studies/public_traces/`), and 20,400 real human typing sessions from the public CMU Keystroke Dynamics Benchmark (`studies/biometric_continuity/`).

## Reading traces

- **Some formats have not been tried on long runs of real models.** OpenHands, mini-swe-agent 1, and OpenAI/Anthropic tool-calling trajectories (`SWE-bench/SWE-smith-trajectories`, 250/250 parsed with 0.02% `other` share using `tools.toml`) were verified on published real-LLM runs. For the other formats and 15 OpenTelemetry programs, we ran the real programs against a scripted fake model ([`tests/real-traces`](tests/real-traces/README.md)). Non-standard untagged fenced-block transcripts (`SWE-smith/ticks`) and custom `role: "ai"` transcripts (`nebius`) are refused cleanly with `TracesError`. Claude Code, Copilot Chat, and OpenHands benchmarks (`output.jsonl`) were written from source code and documentation only. If your file is refused or read wrongly, please [tell us](https://github.com/myselfadityaranjan/halbrand/issues/new/choose).
- **An import knows six actions only:** `read`, `search`, `edit`, `run`, `test` and `other`. For other actions, [build the study from your own records](docs/data-contract.md).
- **Some published OpenHands runs do not say what the agent did.** Every action in them is recorded as `Action: unknown`. Halbrand refuses these files. In the public set, this is one of the five agents in OpenHands, with 489 traces.
- **The work of subagents is not read.** Only the call that started them counts. We know this from the code.
- **Some tests count as `run`.** Halbrand knows the usual commands, such as `pytest` and `npm test`. It does not know what your own script does, such as `./run_tests.sh` or `python test_foo.py`.
- **A single run of more than 512 MB is refused.** So is a smaller file with many millions of tiny values.
- **A few files need much memory.** A file of 38 MB with 4.8 million small objects took 3.4 GB. An import of 200,000 runs in Halbrand's own format took 1.1 GB, and one of 100,000 small runs from OpenTelemetry took 2 GB.
- **Packed files are not read.** Halbrand names files that end in `.gz`. Unpack them first.
- **`import --out` cannot be the top folder of another drive.** You see `Cross-device link`. Name a new folder on that drive, such as `--out /Volumes/data/study.hb`.
- **`check` and `diff` read all traces each time.** For the 5,000 public runs (1.1 GB), `check` takes [about 6 seconds with 5 threads](docs/how-it-is-built.md#how-fast-it-is). If you import the traces first, `check` needs about a fifth less.

## Traces of OpenTelemetry

Halbrand uses a run only if its spans show which calls the agent made. [What is refused](docs/opentelemetry.md#what-is-refused) lists the reasons and what to do. These problems remain:

- **Many real files may be refused.** A run is not used if it was stopped, if one of its spans may be missing, or if several libraries, programs or servers recorded its calls and the spans do not show which of them belong together. All complete runs of [Codex and Gemini CLI](docs/opentelemetry.md#codex-and-gemini-cli) are refused.
- **What a library leaves out can look like a difference between harnesses.** Some record no handoffs, some lack the arguments of certain calls, one does not show which calls a subagent made, and one misses most calls of CrewAI. The import does not notice all of this. [Choose a library](docs/opentelemetry.md#choose-a-library) says what we found.
- **Calls that never ran can count.** If an agent calls a tool with arguments that are not valid, some programs record a call and others do not. Halbrand can [leave it out](docs/opentelemetry.md#which-calls-count) only if the spans say that it never ran. A harness whose spans do not say so then seems to make more calls.
- **Some lost spans leave no sign.** The run then counts without the calls in them. This happens in these cases:
  - The span of a call was lost, and nothing stands below it.
  - The span of an agent ended before its last calls, and these were lost.
  - An agent lost all of its own questions and calls and has another agent inside it. It then looks like a span that only started the other one.
  - Several agents worked together, and the program was stopped between two of them. The ones that had ended look like a complete run. The import warns that the span above them is missing.
  - A session of Codex was stopped right after one of its turns. The turns that had ended count as a complete run.
  - A thread lost the context of the trace, and its spans name neither the group of agents nor its conversation. Its agent then looks like a run of its own.
  - A run without the span of an agent ended before its first call, and its trace also holds another run. If that one has the span of an agent, the import does not mention the lost run.
- **Some subagents look like runs.** This happens if a subagent has a trace of its own. Halbrand notices it only for OpenHands, because it does not read links between spans. It also happens if every span above the subagent was lost. The import warns about a missing span, unless the span of the subagent says that another program asked for it.
- **Some calls that were recorded twice count twice.** This happens if two libraries recorded them beside each other under different names. If two libraries wrote the span of the same agent beside each other, it counts as two runs. So does a run whose questions and calls a gateway wrote into a second trace. Leave out the spans of the gateway then.
- **The names of the spans still change.** If a new version of a program gives its spans other names, Halbrand refuses the file or misses some calls. The import lists operations that it does not know, but it does not notice new names in other places. We know this from the code.
- **An agent that called no tool counts as a failed run.** Halbrand cannot tell it from an agent whose calls have names that it does not know. The same happens if a program only asked for a title and wrote the span of an agent around the question.
- **Some failures of the model's service go unnoticed.** Many programs do not say in the span of the agent that the service failed. When a service answered with the HTTP code 429, the runs of the OpenAI Agents SDK, Microsoft Agent Framework, Strands Agents, Agno and OpenHands counted as complete. So did those in the spans that LangSmith and CrewAI itself write. With Pydantic AI, this happens after a code 500. The import warns that these traces do not say how the run ended.
- **A handoff in the OpenAI Agents SDK counts as a call without arguments**, if OpenInference recorded it. The import can warn about it, although nothing is missing.

## Answers

- **Few groups of related tasks settle little.** With 12 groups, `check` noticed a difference that exists in only one harness in 36 of 200 made-up studies. It never said NO. Use tasks from more groups.
- **Failed runs can give a false YES about scores.** If one agent fails in one harness mostly on tasks that it cannot solve, its other runs look too good there. `check` counts such runs and warns, but still says YES. [We measured how often](docs/method-check.md#with-failed-runs).
- **Uneven groups make uneven parts.** `plan` never splits a group. The public runs cover 500 tasks from 12 repositories, and one repository has 231 of them. Grouped by repository, 403 tasks went into the fit part and 9 into the test. Look at the table that `plan` prints before you train.
- **The audit is strict.** It can say that no view passes, while a model still names most runs right. [The page on the audit](docs/feasibility.md#what-the-answer-means) says why. In the demo `nine-agents`, no view passes, and the model names 125 of 162 runs right and 3 wrong.
- **The audit can stop before it is done.** This happens if hundreds of tasks share few keys. In a made-up study, it looked for the answer for each number of tasks from 0 to 300. After 5 seconds, it had done its fixed amount of work and had 24 of these 301 answers. The others were `unresolved`, with a proved range for each. A higher `solver_work_limit` lets the audit search longer.
- **The audit's check with shuffled names depends on luck.** In a study with 8 pairs of runs, 47 of 400 seeds gave `bound_is_uninformative`, and the others did not. Do not change the seed to get another answer.
- **A legacy single-centroid linear model often stays silent on coding traces, and outsider calibration variance remains with few outsider models.** In `v0.3.0` ([`studies/swe_bench_harness`](studies/swe_bench_harness/README.md)), 0/72 setups passed with legacy views and pooled OOD gating. In `v0.4.0` ([`studies/swe_bench_hillclimb`](studies/swe_bench_hillclimb/REPORT.md)), pure Rust `residual_logistic` + class-conditional Mahalanobis + new views reached **4/72**, while safe Python ML plug-ins (`halbrand[ml]`) reached **6/18** (frozen global winner) and **12/18** (per-cell dev-selected winners across all 6/6 model pairs). With only two held-out outsider models in calibration, several otherwise accurate cells still drift slightly above the 10% outsider cap on the sealed test split (10.2%–11.9%).
- **An interval can be too narrow if a few groups nearly always fail.** We made up studies with 6 to 30 groups. Between 1 in 30 and 1 in 5 groups are wrong in 98% of their runs, and the others are right in 98%. A 95% interval should contain the truth in 95 of 100 studies. In the worst case, it did so in only 70 with 10 runs in each group, and in only 34 with 60 runs. Almost all of the other studies had no bad group by chance, and an interval cannot know that there are some. If a study had at least one, the interval contained the truth in at least 97 of 100 studies. That fell to 83 with groups of 1 to 60 runs, and to 72 with groups of 1 to 231 runs.
- **`plan` can miss that the setup gives the agent away.** It always warned if a recorded field named the agent in every run. If the field did so in 9 of 10 runs, `plan` missed it in about 80% of made-up studies with 4 tasks in `fit` and `selection`, in 24% to 44% with 5 tasks, and in less than 2% with 10 tasks. These studies had 2 agents and 2 harnesses.
- **`plan` can also warn without a reason.** If the setup had nothing to do with the agent, it still warned in up to 11% of made-up studies with 4 or more tasks. With 2 or 3 tasks and many such fields, it warned much more often, because a field can then easily name every agent right by chance.

## Studies

- **Name related tasks before the first plan.** If you record a `task_lineage` later, and it joins tasks that are already in different parts, `plan`, `check`, `audit`, `fit` and `test` refuse the study. Then you need a new study.
- **A field in `group_by` may be needed for every run.** If it differs between the runs of one task, record it for all of them before you plan.
- **Model names must differ in more than upper and lower case.** This concerns `RunBundle.write_model` in Python. On most Macs and Windows PCs, `M` and `m` are one file, and reading the first one fails with a checksum error.
- **A study from a newer version may not open.** If its tables have columns that your version does not know, the commands ask for the version that wrote it. `halbrand withdraw --delete` still works.
- **Very large whole numbers in your own fields of `manifest.json` are rounded.** This happens to numbers with more than 64 bits. Store them as text.
- **The report of an import can contain a word from a command.** If Halbrand does not know the program that a command starts, it keeps its name in `report/import.json`. In a broken command, this can be any word, even a password. Read this file before you share a study.
- **Some network drives have no file locks.** There, let only one program change a study at a time. We know this from the code.
- **Deleted data can stay on the drive.** Halbrand deletes the files. It cannot reach free space, snapshots or backups.

## Packages

- **Halbrand is not on PyPI, npm or crates.io yet** (automated gated publishing workflows are ready in `.github/workflows/publish-registries.yml`; see [Releasing Halbrand](docs/releasing.md)). Install a wheel from [GitHub Releases](https://github.com/myselfadityaranjan/halbrand/releases) or [build from source](README.md).
- **Human continuity (Protocol B) requires large subject cohorts for tight FMR bounds.** `halbrand continuity` and `halbrand.continuity` are validated on the public consented CMU Keystroke Dynamics Benchmark (51 subjects, 20,400 sessions: 85.3% natural GAR at 4.4% FMR with `--ratio-normalize`; [`studies/biometric_continuity`](studies/biometric_continuity/REPORT.md)), where the 17-subject test split confirms that proving a strict 95% upper bound below 5% FMR requires at least 72 disjoint subjects. Read [Is it still the same person?](docs/continuity.md) first.
- **`@halbrand/browser` is experimental.** It was tried in Chrome only, and touch and pen were simulated. Its [README](packages/halbrand-browser/README.md#limits) lists what it does not see.
