# Import your traces

A trace is the file in which a harness records what an agent did in one run. This page shows how to lay out your traces, what to do if a file or a tool is not known, and which runs count as failed.

All of it is true for `halbrand import`, `halbrand check` and `halbrand diff`. They read traces in the same way, and all three take `--layout`, `--tools` and `--cutoffs`.

## Start with one folder

Put one file for each run at `harness/agent/task.json`, and import the folder. Each import needs a new name after `--out`. If you have a `study.hb` already, for example from [Get started](start.md), choose another name:

<!-- run -->
```sh
halbrand import traces --out study.hb
```

<!-- printed -->
```text
Imported 60 tasks into study.hb

  Harness   Agent    Traces  Unreadable  Missing
  editor    careful      60           0        0
  editor    quick        60           0        0
  editor    twin-a       60           0        0
  editor    twin-b       60           0        0
  terminal  careful      60           0        0
  terminal  quick        60           0        0
  terminal  twin-a       60           0        0
  terminal  twin-b       60           0        0

Next: halbrand check study.hb
```

You do not need to say which format the files have. Halbrand finds out for each file.

- **Unreadable** counts two things: files that Halbrand cannot read, and [runs that something else ended](#runs-that-something-else-ended). Both stay in the study as failed runs. The command gives the reasons and names examples.
- **Missing** means that other agents ran the task and this one has no trace of it. Every agent is expected on every task, in each harness that it was used in.

Read the warnings before you go on. The study keeps them, and `halbrand check` repeats them. If you only want an answer and no study, `halbrand check traces` reads the same folder and writes nothing.

No traces at hand? `halbrand demo --traces traces` writes a folder of [made-up ones](demos.md).

## If your files are laid out differently

Say with `--layout` where the path names the harness, the agent and the task. Put the layout in quotes:

| A path in your folder | Layout |
|---|---|
| `mini/gpt-5/fix-login.json` | `{harness}/{agent}/{task}.json` (used if you give none) |
| `codex/gpt-5/fix-login.jsonl` | `{harness}/{agent}/{task}.jsonl` |
| `gpt-5_on_mini/fix-login.traj.json` | `{agent}_on_{harness}/{task}.traj.json` |
| `mini/gpt-5/fix-login/fix-login.traj.json` | `{harness}/{agent}/*/{task}.traj.json` |
| `mini/gpt-5/run-2/fix-login.json` | `{harness}/{agent}/run-{run}/{task}.json` |
| `mini-1.7.0/gpt-5/fix-login.json` | `{harness}-{version}/{agent}/{task}.json` |
| `mini/gpt-5/django/11099.json` | `{harness}/{agent}/{group}/{task}.json` |
| `mini/gpt-5/django__django-11099.json` | `{harness}/{agent}/{group}__{task}.json` |
| `mini/gpt-5/2026-01-31/fix-login.json` | `{harness}/{agent}/*/{task}.json` |

- `*` stands for any text within one folder name or file name.
- The ending has to fit too, such as `.jsonl`. Only `.jsonl` files in [the format of Halbrand](#a-format-you-can-write-yourself) are read with any layout.
- You can leave out a name that is recorded inside the file. For mini-swe-agent, for example, `{agent}/{task}.json` is enough. The [table of formats](#formats) says what each format records. The import stops if neither the path nor the file says a name. It also stops if the path says one task and the content of the file says another.
- If a path can be split in more than one way, the first name gets the longer part. With `{harness}_{agent}`, `open_hands_gpt-5` is the harness `open_hands` and the agent `gpt-5`. The command warns and shows how it read one path.
- `--layout harbor` is for the [jobs folder of Harbor](#runs-made-with-harbor).

If a trace does not fit the layout, it is not in the study. The command then says how many such files there are and names one. It also warns about files outside the layout that are packed, or that look like traces and cannot be read, for example because a line is damaged. Other files are ignored, and the command names some of them.

Unpack files such as `t1.json.gz` or `logs.tar.gz` first. If the layout fits a packed file, it counts as unreadable.

Links are followed, and hidden files are skipped. A link to a file that was read already is not another run, and the command says how many there are. If a run has several files, it is left out only if all of them are such links.

### Several runs of a task

If an agent ran a task more than once, `{run}` says what tells the runs apart. All of them are kept. They make the result of a task more exact, but they never count as more tasks.

If a failed run was tried again, the good run counts. The command says how many failed runs have a good one beside them. `check` still [asks what the failed ones could change](harness-check.md#runs-that-failed-or-have-no-score) before it says NO about scores.

### Groups of related tasks

Tasks from one repository are often more alike than tasks from different ones. Name the repository with `{group}`, and the tasks of a group count as related. `check` and `diff` then count each group once. Without groups, every task counts as unrelated to the others. If that is wrong, you can get a YES, a WORSE or a BETTER where CAN'T TELL would be right. That can happen often: see the measurements for [`check`](method-check.md#with-related-tasks) and for [`diff`](method-diff.md#related-tasks-without-named-groups).

Tasks of two groups are different ones, even if they have the same name. Name the group of every run or of none. A group is part of the study from the start, so you cannot add it after `halbrand plan`.

### Versions of a harness

The import stores the version of the harness for each run, if the trace or a `{version}` in the layout says it. It warns if a harness did not run in one version for all runs. `check` and `diff` [take the versions into account](harness-check.md#versions-of-a-harness).

## Formats

| Format | Recorded inside the file | Has a result | Checked with |
|---|---|---|---|
| mini-swe-agent 1 | task, and the agent if the file has the settings of the run | no | 2,500 published runs |
| mini-swe-agent 2 and 3 | agent, task | no | source code |
| List of messages, as OpenHands and others write it | nothing | no | 1,500 published runs of OpenHands |
| OpenHands, first event log | nothing | no | 500 published runs |
| OpenHands agent SDK, a folder `events/` or a list of events | nothing | no | source code |
| OpenHands benchmarks, `output.jsonl` | agent, task | if the runs were evaluated | source code |
| SWE-agent, `.traj` | nothing | no | source code |
| Harbor, ATIF 1 and 2 | agent | in a [jobs folder](#runs-made-with-harbor) | source code, and the text of the standard |
| Claude Code, session files | agent | no | documentation, and Harbor's source code that reads them |
| Codex, session files | agent | no | source code |
| Inspect, `.eval` files and JSON logs | agent, task | if one scorer was used | source code |
| [OpenTelemetry](#traces-of-opentelemetry), OTLP JSON | nothing | no | source code and documentation of the programs that write it |
| [A format you can write yourself](#a-format-you-can-write-yourself) | everything | if you write one | its tests |

A result is a score, or whether the run solved its task. If your format has none, [add scores to your runs](#add-scores-to-your-runs).

"Source code" and "documentation" mean that we wrote the import of this format from them, and tested it with small files made by hand. We never tried it on files from real runs. It may refuse your file or read it wrongly. If so, please [report it](https://github.com/myselfadityaranjan/halbrand/issues).

If the path does not name the harness, it gets the name that the file or its format says, such as `mini-swe-agent`. A list of messages and the first event log of OpenHands say none, so their layout needs `{harness}`. Traces of OpenTelemetry need `{harness}` and `{agent}`. If the path does not name the agent, it gets the name of the model in the file. Two files can name one model in two ways, such as `openai/gpt-5` and `azure/gpt-5`. These count as two agents, and the command warns.

What to know about some of them:

- **OpenHands benchmarks and Inspect** name all of their runs in the file, so the layout needs no names: `--layout "*.jsonl"` for a folder with an `output.jsonl`, or `--layout "*.eval"` for logs of Inspect.
- **OpenHands agent SDK.** The layout ends in the folder of the events: `--layout "{harness}/{agent}/{task}/events"`. The run counts as failed if one of the numbered events is missing or there twice.
- **Inspect.** The harness is the name of the solver, such as `react`. If one sample in an `.eval` file is damaged, only that run counts as failed. If the name of a part of the file is damaged, the whole file is refused, because a sample could be missing. The log of an evaluation that was stopped has the samples that were done until then.
- **A list of messages** can stand alone or in a field `messages`. The messages must record the tool calls in the form of OpenAI (`tool_calls`, `function_call`) or of Anthropic (`tool_use`, `server_tool_use`, `mcp_tool_use`). A file without such calls is refused, because a command that the text only quotes may never have run.
- **mini-swe-agent 1** writes its commands into the text, so they are read from there. Halbrand knows its files by `trajectory_format`, or by the recorded `action_regex`. Early files have neither. There, `info` must have `exit_status`, `submission` and `model_stats`, with exactly `instance_cost` and `api_calls` in the last one.
- **mini-swe-agent 2 and 3** record the commands of each message. If a message has none, its tool calls count. A file is refused if it has neither, or if none of its calls says its command.
- **Subagents.** Halbrand reads that a subagent was started, but not what it did.

Files can be large. A file with a run or a step on each line can have any size. For any other file, the limit is 512 MB, and less if it has very many small values. The same limit holds for each line and for each sample of Inspect. Halbrand reads fewer large files at the same time, so that their content takes about 4 GB of memory at most, with any number of threads. For files with millions of numbers, a Mac with much memory can take several times more, because macOS keeps large blocks for a while.

## Add scores to your runs

`halbrand diff` needs a result for every run. `check` compares scores if there are any. Many harnesses do not write the result into the trace. You can then add it to a study.

First put the runs that you want to compare into one folder. Give two versions of an agent two names, such as `my-harness/my-agent-1/` and `my-harness/my-agent-2/`. Then import the folder:

<!-- run -->
```sh
halbrand import traces --out scores.hb
```

Now write the results into the study, with Python. Here `careful` and `quick` are the two versions:

<!-- run -->
```python
import halbrand as hb

# The runs that solved their task, as task/harness/agent. Take them from your own results.
solved = {"task-01/editor/careful", "task-02/editor/careful", "task-02/editor/quick"}

study = hb.RunBundle("scores.hb")
runs = [run["trial_id"] for run in study.read_assignments()]
assert solved <= set(runs), "some names do not fit any run"
cost = {run["trial_id"]: run["cost_usd"] for run in study.read_outcomes()}
study.write_outcomes(
    {"trial_id": run, "solved": run in solved, "cost_usd": cost.get(run)} for run in runs
)
```

Then compare the versions:

<!-- run -->
```sh
halbrand diff scores.hb scores.hb --agents careful,quick
```

`print(runs)` shows the name of every run. If the layout names groups, a name starts with the group: `group/task/harness/agent`. If it has `{run}`, the number of the run comes last. For a score between 0 and 1, write `"score": 0.7` instead of `"solved"`. All scores [need the same unit](harness-check.md#if-the-runs-have-scores), so do not mix 0.7 and 70. [Files of a study](data-contract.md#outcomesparquet) describes all columns. For a pipeline that does all of this, see [Check agents in CI](pipelines.md#if-your-traces-have-no-results).

If you write the traces yourself, [the format of Halbrand](#a-format-you-can-write-yourself) has fields for the result.

## Runs that something else ended

A **failed run** is one that the machine, the model's service or the user ended. What the agent did until then says little about how it works. A run that came to its end without solving the task is not a failed run.

A run that hit a limit, filled its context window or got stuck in a loop is not a failed run either. That was the agent's doing.

| Format | A run failed if |
|---|---|
| mini-swe-agent, SWE-agent | `exit_status` names such an error, for example `RateLimitError`, `RetryError`, `KeyboardInterrupt`, `exit_api` or `exit_environment_error` |
| OpenHands, benchmarks and agent SDK | `error`, or the last event, names such an error, for example `AgentRuntimeDisconnectedError` |
| Claude Code | its last message is an error of the model's service, for example `rate_limit` |
| Codex | its last turn ended with an error, for example `usage_limit_exceeded`, or was interrupted |
| Inspect | the sample has an `error` |
| Harbor, with `--layout harbor` | `result.json` has an exception that was [not the agent's doing](#runs-made-with-harbor) |
| OpenTelemetry | the span of the agent ended with such an error, for example `openai.RateLimitError`, or with the HTTP code 401, 402, 403, 408, 429 or 500 to 599 |
| Your own format | `status` is `failed` |

An error that Halbrand does not know counts as the agent's doing, except in [older versions of Harbor](#runs-made-with-harbor).

A failed run stays in the study, with its cost and without its score. `check` leaves it out, [counts it by agent and harness, and says what it could change](harness-check.md#runs-that-failed-or-have-no-score). `diff` counts it as not solved, because the new version may be the cause. The score of every other run counts, even if its trace is missing or damaged.

In OpenTelemetry, the error is the `error.type` of the agent's span. If there is none and the status of the span is an error, it is the `exception.type` of its last exception. If a run has several agents, only the last ones count, after which no other agent started, and the spans around them.

**Some traces do not say how the run ended.** These are lists of messages, the first event log of OpenHands, single logs of Harbor, and files without an `exit_status` or a `status`. A trace of OpenTelemetry says it only if the operation of the agent's span is `invoke_agent` or similar, and if it has no error that Halbrand does not know. A run that does not say how it ended counts as complete, and the command warns and says how many there are.

- **Look in the log of the harness** for the name of an error, such as those in the table above.
- **Look for runs without a final answer.** This is a sign only if most runs of the agent have one. In some published traces, no run has one.
- **Take the failed runs out**, and add `--partial` to `halbrand diff`, because these tasks are missing on purpose.

If you cannot find out, you can go on. But then a run that was cut short looks like the work of an agent that stops early.

Two cases leave no sign at all, so check them yourself: a session of Claude Code that the user interrupted, and errors in many versions of Codex.

## Runs made with Harbor

[Harbor](https://github.com/harbor-framework/harbor) runs many harnesses and writes one log format for all of them. Point the command at its jobs folder:

<!-- not run: it needs a jobs folder of Harbor, as tests/test_harbor_import.py makes one -->
```sh
halbrand import jobs --layout harbor --out harbor.hb
```

- The harness, the model, the task, the reward and the cost come from the `result.json` of each trial. A reward that Harbor calls invalid is left out. A trial without a usable `result.json` cannot be placed in the study. The command counts these and names one.
- A run counts as failed if the container, the API or Harbor itself cut it short. A run that crashed, hit a limit or timed out does not, because that was the agent's doing.
- Harbor says in `result.json` whether the reward stays valid after an error (`policy`). If so, the error was the agent's doing. Older versions do not say it. There, these errors are the agent's doing, as in Harbor 0.32: `AgentTimeoutError`, `NonZeroAgentExitCodeError`, `ContextLengthExceededError`, `ContextWindowExceededError`, `OutputLengthExceededError`, `OutputTokenExceededError`, `AgentSafetyRefusalError` and `ContentPolicyViolationError`. A run with any other error counts as failed, unless the error came from the grading.
- Repeated runs of a task are numbered in the order of their folders, and all of them are kept. If a trial was cut short and Harbor tried it again, the reward of the first try is left out. The reward of any other trial counts, even if its log is missing.
- If a log goes on in other files, all of them are read. The run counts as failed if one is missing. Terminus 2 writes such logs with its setting `linear_history`. If a trial has logs in both versions of the format, the older one is read.
- Files in [your own format](#a-format-you-can-write-yourself) can lie next to the trials. The command warns about every other trace that is not in the folder of a trial.

Halbrand knows the tools of mini-swe-agent, OpenHands SDK, OpenCode, OpenCode 2, Terminus 2, Claude Code, Codex, Gemini CLI and SWE-agent. For other harnesses, it asks you, as described next.

## Traces of OpenTelemetry

Many programs can record what an agent does with [OpenTelemetry](https://opentelemetry.io), as **spans**. A span is one operation, such as a call of a tool, with its start, its end and the span above it. Halbrand reads spans as OTLP JSON, with one object in the file or one on each line. The collector of OpenTelemetry writes such files:

```yaml title="collector.yaml"
receivers:
  otlp:
    protocols:
      http:
exporters:
  file:
    path: traces/my-harness/my-model/task-1.jsonl
    create_directory: true
service:
  pipelines:
    traces:
      receivers: [otlp]
      exporters: [file]
```

This file ends in `.jsonl`, so import the folder with `--layout "{harness}/{agent}/{task}.jsonl"`.

We never tried this import on a file from a real run, from any program. If yours is refused or read wrongly, please [report it](https://github.com/myselfadityaranjan/halbrand/issues).

Three things decide whether your files can be used:

- **The path names the harness, the agent and the task.** A file has many names in it, but it does not say which of them are these. If the path leaves one out, the import stops and shows the names in the file.
- **Each task of each agent has a file of its own.** If a file has several runs, they count as repeats of one task, and the command warns.
- **The arguments of the calls are recorded.** Without them, a call of a shell does not say what the agent did, and the command asks you what the tool does. Arguments that were cut, hidden or stored elsewhere count as missing.

Programs do not agree yet on how a span says that it is a call of a tool, and the names still change. Halbrand knows the names of these programs, in these versions:

| Names read from | A tool call is a span with | Are the arguments of a call recorded? |
|---|---|---|
| the GenAI conventions 0.1.0 | `gen_ai.operation.name` = `execute_tool` | only if you ask for it, for example with `OTEL_INSTRUMENTATION_GENAI_CAPTURE_CONTENT=SPAN_ONLY` |
| Claude Code 2.1.349 | the name `claude_code.tool` | only with `OTEL_LOG_TOOL_DETAILS=1` |
| Codex 0.180.0 | `codex.tool.phase` = `dispatch` | never, so import its session files instead |
| Gemini CLI 0.74.1 | `gen_ai.operation.name` = `tool_call` | only with its setting `telemetry.traces`, and long ones are cut |
| OpenHands SDK 1.73.1, through Laminar | `lmnr.span.type` = `TOOL` | yes, but all tools of MCP servers are called `MCPToolAction` |
| OpenInference of 2026-12-28 | `openinference.span.kind` = `TOOL` | yes |
| OpenLLMetry 0.64.2 | the convention, or `traceloop.span.kind` = `tool` | yes |
| LangSmith 0.14.9 | the convention, or `langsmith.span.kind` = `tool` | yes, but they can only be read if they are JSON |
| AI SDK 7.1.23 | the convention, or the name `ai.toolCall` | yes |
| Pydantic AI 2.85.0 | the convention, or the name `running tool` | yes |
| Strands Agents 1.71.0 | the convention | yes |
| CrewAI 1.15.56 | the convention | yes |
| Google ADK 2.17.1 | the convention | not since version 2.13 |
| Copilot Chat of 2026-12-29 | the convention | only with its setting `captureContent`. Without it, commands are there but cut at 256 characters |
| Microsoft Agent Framework 1.29.0 | the convention | only with `ENABLE_SENSITIVE_DATA` |

"The convention" is the one in the first row. Other programs work too if they follow it. A file with spans but without a call that Halbrand knows is refused, with a list of what is in it.

Halbrand knows the tools of Claude Code, Codex and Gemini CLI in their own spans, and those of OpenHands if the path names the harness `openhands`. For all others, [say what the tools do](#tools-that-halbrand-does-not-know). In the file with your rules, the section `[otel]` counts for every trace of OpenTelemetry.

### What counts as a run

- The topmost span of an agent is one run, with everything below it. The whole trace is one run if it has no such span, or if all calls stand beside such spans. It is also one run if several of them stand right below the same lost span and the trace has no first span.
- A span that only starts agents is not an agent, so all agents right below it belong to one run. Examples are `invoke_workflow`, a crew of CrewAI, a pipeline of Google ADK, and the span that OpenInference puts around each trace of the OpenAI Agents SDK. Halbrand sees this if a span called no tool itself and has other agents right below it.
- OpenInference calls a graph of LangGraph a `CHAIN`, and many smaller steps too. Such a span starts agents if it is the first one of its trace, or if it stands around agents and not inside one.
- A run can go on in several files, because the collector can start a new one when a file is full (`rotation`). Give all of them the same names, for example with `--layout "{harness}/{agent}/{task}/*.jsonl"`. They are read as one run if each starts with `resourceSpans`, `resourceLogs` or `resourceMetrics`. Empty files are left out. Together, they can be as large as one file.

### Which calls count

- **The order** is the one in which the calls started. Calls that ran at the same time may have been asked for in another order. The command says how many there are.
- **Calls of subagents** are left out, as in every format, even if a subagent has a trace of its own. An agent is a subagent if it starts below a call, or right below an agent that called a tool. So if an agent of Google ADK hands its work over with `transfer_to_agent`, the calls of the second agent are left out. If a question to a model and calls of tools stand below a call, a subagent made these calls, even if no span says so. If the questions to the model are not in the trace, the calls count as steps of the agent itself, and the command says how many there are.
- **Handing over** work in the OpenAI Agents SDK counts as a call of the tool `handoff`, which is sorted as `other`.
- **A call that was recorded twice** counts once, if one span is inside the other and both have the same ID. If one of them has no ID, both must have the same name and come from two libraries.
- **A call to an MCP server** counts once, even if the agent and the server both recorded it. The agent may use a longer name that ends with the one of the server, such as `mcp__shop__buy` for `buy`. Only letters and digits are compared, so `get_user` is `getUser`.
- **Calls that never ran**, because their arguments were not valid, are left out.
- **Calls that belong to no agent** are left out if an agent of the same trace called a tool itself. So are calls that only an MCP server recorded, in a trace without an agent. If a span was lost, the calls below it go to the agent at the top of the trace, or to the only agent there is. If there are several, they are left out.

The command says how many calls it left out. It warns if a run may be incomplete: if a span has no end, if the span above it is not in the file, if attributes were lost, or if there is no span of the agent. It also warns if your harnesses were traced by different libraries, because the tracing can then look like a difference between agents.

Logs and metrics are skipped. The binary form of OTLP, the output of console exporters and span objects of JavaScript are refused.

## Tools that Halbrand does not know

To compare harnesses, Halbrand sorts every tool call into one of six actions: `read`, `search`, `edit`, `run`, `test` or `other`. If it meets a tool that it does not know, it stops and lists it. A guess could look like a difference between agents.

First write the list of tools into a file. Here it is called `my-tools.toml`:

<!-- run -->
```sh
halbrand import traces --list-tools > my-tools.toml
```

Then replace each `"?"` in the file by what the tool does, and import with that file:

<!-- run -->
```sh
halbrand import traces --tools my-tools.toml --out tools.hb
```

The file has a section for each harness, with a line for each tool. This is an example:

```toml title="tools.toml"
[my-harness]
open_file = "read"
send_mail = "other"
make_plan = "ignore"
shell = { shell = "command" }

# Rules for every harness. A * in a name stands for any text.
["*"]
"mcp__github__*" = "other"
```

| Rule | Meaning |
|---|---|
| `"read"`, `"search"`, `"edit"`, `"run"`, `"test"`, `"other"` | The tool always does this. |
| `"ignore"` | For planning and the like. The study does not contain this step, but the steps after it keep their numbers. |
| `"finish"` | The call that hands in the result. It is not a step. |
| `{ shell = "command" }` | The tool runs the shell command in its argument `command`. The command decides. |
| `{ python = "code" }` | The tool runs the Python code in its argument `code`. The code decides. |
| `{ by = "mode", values = { view = "read", write = "edit" } }` | It depends on the argument `mode`. |

- If your harness has the same tools as another one, write `my-harness = "claude-code"` above the first section.
- Your rules count before those of Halbrand. A full name counts before one with `*`, and the section of a harness counts before `["*"]`.
- The name of a section is the name of the harness in the table that the import prints. The command warns if a section fits no harness.
- If some calls of a tool lack the argument that a rule looks at, they count as `other`, and the command says how many. If most calls lack it, a rule of Halbrand does not fit, and the command asks you about the tool.

The command warns if more than 10% of an agent's steps count as `other`. Little is then known about what the agent did.

### How shell commands are sorted

- A command that does several things gets one name only: the one that comes first in the list `test`, `edit`, `run`, `search`, `read`. So `cd app && sed -i s/a/b/ x.py && pytest` is a `test`.
- Halbrand looks through wrappers such as `sudo`, `timeout 60`, `uv run` and `bash -lc`. Python code in the command counts as `edit` if it writes files.
- It also looks into commands that run elsewhere, as in `docker exec box pytest`, `ssh host 'cat a.py'` or `tmux send-keys 'pytest' Enter`. If only the place is named, as in `docker run -d image`, it is a `run`.
- A target of a project is a `test` if a word in its name says so, as in `make unit-tests` or `npm run test:api`. A name that says that something is only prepared, such as `test-deps` or `build-tests`, is a `run`.
- A script that has only a file name to go by, such as `./run_tests.sh` or `python test_foo.py`, is a `run`.
- What a build is told to leave out does not count, as in `./gradlew build -x test`. In `cargo run test`, the word `test` goes to your own program, so the command is a `run`.
- Halbrand skips a program that it does not know. A command that starts nothing else is `other`. The import says how many shell commands start such a program, names some, and warns above 10%.

## A format you can write yourself

If your harness is not in the table, write one JSON object for each line into a file that ends in `.jsonl`. This is a whole study with two agents:

```json title="runs.jsonl"
{"harness": "my-harness", "agent": "model-a", "task": "fix-login", "action": "search"}
{"harness": "my-harness", "agent": "model-a", "task": "fix-login", "action": "edit", "tool": "patch"}
{"harness": "my-harness", "agent": "model-a", "task": "fix-login", "tool": "shell", "arguments": {"command": "npm test"}}
{"harness": "my-harness", "agent": "model-a", "task": "fix-login", "status": "completed", "solved": true, "score": 1, "cost_usd": 0.12}
{"harness": "my-harness", "agent": "model-b", "task": "fix-login", "run": 1, "action": "read", "step": 1, "time": "2026-01-31T12:00:00Z", "harness_version": "2.1"}
{"harness": "my-harness", "agent": "model-b", "task": "fix-login", "run": 1, "status": "completed", "solved": false}
{"harness": "my-harness", "agent": "model-b", "task": "fix-login", "run": 2, "status": "failed", "reason": "the machine stopped"}
```

Its third line names a tool and not what the tool does, so it needs rules. Save the example `tools.toml` [from above](#tools-that-halbrand-does-not-know) first:

<!-- run -->
```sh
halbrand import runs.jsonl --tools tools.toml --out own.hb
```

Every line names its run:

| Field | |
|---|---|
| `harness`, `agent`, `task` | Needed on every line. |
| `run` | A number or a name that tells repeats of the same task apart. They are compared in the order of these numbers or names. |
| `group` | The [group of related tasks](#groups-of-related-tasks). Name it on every line or on none. |
| `harness_version` | One line of the run is enough. |

A line is either one step or the end of a run. A step has these fields:

| Field | |
|---|---|
| `action` | `read`, `search`, `edit`, `run`, `test` or `other`. |
| `tool` | The name of the tool. Without an `action`, the rules for tools say what it does. |
| `arguments` | An object with the arguments of the tool, for rules that look at them. |
| `step` | The place of the step in the run, from 1. Without it, the order of the lines counts. Number all steps of a run or none. |
| `time` | Such as `2026-01-31T12:00:00Z`, or seconds since 1970. An imported study counts steps and does not use it. If times matter, [build the study from your own records](data-contract.md#build-a-study-from-your-own-records). |

The end of a run has these:

| Field | |
|---|---|
| `status` | `completed` if the agent stopped by itself or hit a limit, `failed` if something else cut the run short. |
| `reason` | Why the run failed. |
| `score`, `solved`, `cost_usd` | How good the result was, as a number and as true or false, and what the run cost. The first two are not kept if `status` is `failed`. |

- The end is optional, but write it. Without it, you cannot record a failed run or an agent that did nothing.
- One file can contain one run or all of them. Lines of different runs can be mixed.
- With another ending than `.jsonl`, the layout has to fit the file.
- These files name their runs themselves, so `--layout` does not matter for them. They can lie next to traces in other formats.
- A field with another name is an error, so that you notice a typing mistake. Errors name the line.

## What the import writes

- The study is written in one go. If you stop the command, nothing is left behind. If it was killed, a folder such as `.study.hb.unfinished` stays, and the next import removes it.
- The command never writes into a folder that has files in it. Choose a new name for each study.
- The study contains the type and the order of the actions, the names from the traces and their layout, and the scores and costs. It never contains messages, code, or the arguments of tools and commands.
- `report/import.json` in the study keeps what the command found, and `halbrand import --json` prints it. It names files, tools, and the programs in shell commands that Halbrand does not know. Read it before you share a study.
- `--outsider NAME` keeps an agent apart, to test whether a model stays silent about [outsiders](concepts.md#listed-agent-and-outsider).

## If the import stops or warns

| The command says | What to do |
|---|---|
| No file matches the layout | Give a `--layout` that fits the example in the message |
| There are two runs of a task | Say with `{run}` what tells them apart |
| Almost no two agents ran the same task | The name of the task or the agent contains a number or a date that is new in every run. Use `*` for that part |
| Two names differ only in capital letters or spaces | Give them the same name, or clearly different ones |
| Two files are exactly the same | A copy is not a run of its own. Check that every file is in the right place |
| No task was run in more than one harness | Change the layout so that the same task gets the same name in every harness |
| The traces name another model than the agent | Check that the files are in the folder of the right agent |
| A folder cannot be opened | Correct its permissions. Its runs would be missing without a sign |

## In Python

`halbrand.adapters` has `import_traces`, `list_tools` and `read_trace`. The last one reads a single trace, for example to [build your own study](data-contract.md):

<!-- run -->
```python
from pathlib import Path
from halbrand.adapters import read_trace, to_observations

actions = read_trace(Path("traces/editor/careful/task-01.jsonl").read_text())
events = to_observations("task-01/editor/careful", actions.shared)
```

- `actions.tools` has the names that the harness gives its tools. `actions.shared` has `read`, `search`, `edit`, `run`, `test` and `other`, so that harnesses can be compared. Each entry of these lists is a pair: the number of the step and the name.
- For JSON that is not a trace, `read_trace` returns `None`. For a file that is not JSON, or a trace without a usable action, it raises `TracesError`.
- `to_observations` counts steps, not milliseconds. So the `study.toml` of your study needs [`cutoffs_steps`](settings.md#traces-without-times) instead of `cutoffs_ms`.
