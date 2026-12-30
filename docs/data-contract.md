# Data Contract & Browser WebAssembly Host

## Inspectable `.hb` Bundle Format

Halbrand avoids opaque binary codecs in favor of a plain directory (`run-01.hb/`) built on JSON, TOML, and Apache Parquet:

```text
run-01.hb/
├── manifest.json           # Study/snapshot SHA-256 checksums, seed, extractor versions
├── study.toml              # Validated study.toml v1 specification
├── assignments.parquet     # One row per planned trial (preserves timeouts & failures)
├── observations.parquet    # Content-free behavioral events (occurred_ms, available_ms)
├── context.parquet         # Experimental factors (excluded from default behavioral views)
├── labels.parquet          # Protected verified labels (self_declared rejected by default)
├── splits.parquet          # Immutable lineage-disjoint partition roles
├── withdrawal_ledger.json  # What each model and report was made from, and what was withdrawn
├── model/                  # Frozen estimators, preprocessors, and open-set gates (JSON)
└── report/                 # plan.json, audit.json, fit.json, evaluation.json
```

Every file is a table, TOML or JSON, so opening a bundle does not run code from it. Bundles from v0.1.0 stored models as Python pickles and use an older layout. Halbrand refuses to open them, so create those studies again from your own records.

### Checks on every read

- **Checksums.** `manifest.json` records a SHA-256 for every file, and each file is checked when it is read. This catches damage, hand edits and mixed-up files. It does not stop someone who also edits the manifest.
- **`study.toml`.** You can edit it, but the change counts only after you run `plan` again. If the change affects a trained model, train again too.
- **Models.** `fit.json` holds a checksum of each model file and of the training data. `evaluate()` refuses to test anything else, and `report()` leaves out an evaluation of other models.
- **Test set.** Every `evaluate()` is logged under `test_set_openings`. Reports say how often the test set was opened, and warn if it was already used to score a different model.

### Withdrawing a trial or participant

```bash
halbrand withdraw run-01.hb PARTICIPANT_OR_TRIAL_ID --reason "consent withdrawn"
```

This takes effect at once:

- Models, gates and reports that used the records are blocked. That includes calibration and selection trials, not only the ones a model was fitted on.
- Later steps leave the withdrawn trials out, so training again gives a usable model. Their blocks stay in the audit as incomplete. A test counts them as `withdrawn`, leaves them out of every share, and does not let their blocks pass.

The data stays on disk until you add `--delete`, which permanently removes the withdrawn observations, context and labels, and every model and report made from them. The design tables keep a row per trial, with no participant ID. Copies you made elsewhere are not affected.

## Example `study.toml` v1

Every setting below changes what Halbrand does. Unknown or misspelled settings are errors.

```toml
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["agent-01", "agent-02", "agent-03"]
vary = ["runner", "application_family", "action_limit"]
group_by = ["application_family", "task_lineage"]
views = ["counts_v1", "counts_bit_v1", "path_v1", "order_v1"]
cutoffs_ms = [450, 800]
primary = "path_v1@800"
outside_candidate_test = true
seed = 111

[audit]
min_complete_blocks = 1
max_known_errors = 0
max_outside_names = 0
solver_width_cap = 16
solver_time_limit_s = 10

[extract]
vocabulary = ["read", "open", "point", "scroll", "wait"]

[gate]
max_outsider_naming_rate = 0.10
```

### Traces without times

Many public agent traces record the order of actions but not when they happened. Use `cutoffs_steps = [5, 10, 20]` instead of `cutoffs_ms`, and mark events with `clock_domain = "step_order"`. Both time fields then hold the step number. Views that measure time (`timing_v1`, `typing_v1`, `scroll_v1`) are refused, and a study cannot mix steps with real times.

### Importing agent traces

`halbrand import` makes a study from a folder of agent traces. It finds out the format of each file by itself:

```sh
halbrand import traces/ --out study.hb
```

- By default, files are expected at `harness/agent/task.json`. For anything else, say where the names are, for example `--layout "{agent}_on_{harness}/{task}.traj.json"`. `*` stands for any text within one name.
- A name that the layout leaves out comes from the file, if its format says it. The import stops if neither says it, or if the path and the file name different tasks.
- If agents ran a task more than once, `{run}` in the layout says what tells the runs apart, for example `--layout "{harness}/{agent}/run-{run}/{task}.json"`. All of them are kept. Repeats of a task are never counted as more tasks. If a file holds repeats itself, as logs of Inspect do, `{run}` can still number the files.
- Every agent is expected on every task, under each harness it was used with. A missing or unreadable trace stays in the study as a failed run, and the command names examples.
- The version of the harness is stored for each run if the trace or a `{version}` in the layout says it. The command warns if a harness did not run in one version for all agents.
- Links are followed and hidden files are skipped. A folder that cannot be opened stops the import, because its runs would be missing without a trace.
- `--outsider NAME` keeps an agent for testing unknown agents only.
- Files that are not traces are ignored, and the command names some of them.
- The study is written in one go: if the command is stopped, nothing is left behind. It never writes into a folder that holds files.

#### Formats

| Format | Names in the file | Checked with |
|---|---|---|
| mini-swe-agent 1 | agent, task | 2,500 published runs |
| mini-swe-agent 2 and 3 | agent, task | source code |
| List of messages, as OpenHands and others write it | none | 1,500 published runs of OpenHands |
| OpenHands, first event log | none | 500 published runs |
| OpenHands agent SDK, a folder `events/` or a list of events | none | source code |
| OpenHands benchmarks, `output.jsonl` | agent, task | source code |
| SWE-agent, `.traj` | none | source code |
| Harbor, ATIF 1 and 2 | agent | source code, and the text of the standard |
| Claude Code, session files | agent | documentation, and Harbor's source code that reads them |
| Codex, session files | agent | source code |
| Inspect, JSON logs | agent, task | source code |
| [Halbrand's own format](#a-format-you-can-write-yourself) | all | its tests |

"Source code" and "documentation" mean that the reader was written after them and tested with small files made by hand. It has not met files from real runs yet. If one of yours is refused or read wrongly, please report it.

- The harness is named after the format if the path does not name it. The agent is then the model that the file records.
- An `output.jsonl` of OpenHands and a log of Inspect name all of their runs, so the layout needs no names: `halbrand import output.jsonl --layout "*.jsonl" --out study.hb`, or `--layout "*.json"` for a folder of logs.
- A list of messages can stand alone or in a field `messages`. It is read if the messages of the agent record its tool calls in the form of OpenAI (`tool_calls`, `function_call`) or of Anthropic (`tool_use`). With calls in another form, or with none, it is refused, because commands that the text only quotes may never have run.
- mini-swe-agent 1 is the exception, because it takes its commands from the text. Its files are known by `trajectory_format`, or by `exit_status` in `info`.
- For a folder of OpenHands events, the layout ends in the folder: `--layout "{harness}/{agent}/{task}/events"`. The run counts as failed if one of the numbered events is missing or there twice.
- A run of OpenHands also counts as failed if its `error` names a failure of the machine or of the model's service, such as `AgentRuntimeDisconnectedError` or `RateLimitError`. Any other error, such as a limit or a loop, was the agent's doing, so the run is kept.
- Inspect writes compressed `.eval` files by default. Turn them into text first with `inspect log convert --to json --output-dir logs-json logs/`.
- What a subagent did is not read, only that it was started.
- Halbrand reads the order of the actions. Many formats also record the time of each action, but a study does not use it.
- Scores and costs that a trace records are read too. They do not count in any comparison.

#### Runs made with Harbor

[Harbor](https://github.com/harbor-framework/harbor) runs many harnesses and writes one log format for all of them. Point the command at its jobs folder:

```sh
halbrand import jobs/ --layout harbor --out study.hb
```

- The tools of mini-swe-agent, OpenHands SDK, OpenCode, OpenCode 2, Terminus 2, Claude Code, Codex, Gemini CLI and SWE-agent are known. For other harnesses, the import asks what their tools do.
- The harness, model and task come from each trial's `result.json`, and so do the reward and the cost.
- A run counts as failed if the container, the API or Harbor itself cut it short. A run that hit a limit or timed out is kept, because that was the agent's doing.
- Repeated runs of a task are numbered in the order of their folders, and all of them are kept.
- A trial without a usable `result.json` cannot be placed in the study, so the command counts these and names one.
- If a trial has logs in both versions of the format, the older one is read.
- A log that goes on in other files is read as a whole. The run counts as failed if one of them is missing. Terminus 2 writes such logs with its setting `linear_history`.

#### Tools that Halbrand does not know

To compare harnesses, Halbrand sorts every tool call into one of six actions: `read`, `search`, `edit`, `run`, `test` or `other`. It knows the usual tools of the harnesses above. If it meets another tool, the import stops and lists it, because a guess could look like a difference between agents.

`--list-tools` prints all tools that were found, ready to be used as a file:

```sh
halbrand import traces/ --list-tools > tools.toml
```

Replace each `"?"` in it by what the tool does, and import with that file:

```sh
halbrand import traces/ --tools tools.toml --out study.hb
```

A file for `--tools` has a section for each harness, with a line for each tool:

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
| `"ignore"` | Planning and the like. It keeps its step number, but does not count as an action. |
| `"finish"` | The call that hands in the result. It is not a step. |
| `{ shell = "command" }` | The tool runs the shell command in its argument `command`. The command decides. |
| `{ python = "code" }` | The tool runs the Python code in its argument `code`. The code decides. |
| `{ by = "mode", values = { view = "read", write = "edit" } }` | It depends on the argument `mode`. |

- Your rules count before those of Halbrand, a full name counts before one with `*`, and a section for a harness counts before `["*"]`.
- If your harness has the same tools as another one, write `my-harness = "claude-code"` above the first section.
- The report of the import lists the rules that came from your file.
- If no call has the argument that a rule looks at, the import asks about the tool. If only some lack it, these count as `other`, and the report says how many.

The import warns if more than 10% of an agent's steps count as `other`, because then little is known about what it did.

#### How shell commands are sorted

- A command that does several things counts as the first of `test`, `edit`, `run`, `search`, `read` that it does. So `cd app && sed -i s/a/b/ x.py && pytest` is a `test`.
- Wrappers such as `sudo`, `timeout 60`, `uv run` and `bash -lc` are looked through. Python code in the command line or in a here-document counts as `edit` if it writes files.
- A target or script of a project counts as `test` if a word in its name says so, as in `make unit-tests` or `npm run test:api`. Names that say that something is only prepared, such as `test-deps` or `build-tests`, count as `run`. So does a script such as `./run_tests.sh`.
- A program that Halbrand does not know counts for nothing, and a command that starts nothing else is `other`. The report says how many commands start such a program and names some. It warns above 10%.

#### A format you can write yourself

If your harness is not in the table, write one JSON object per line into a file that ends in `.jsonl`. This is a whole study with two agents:

```json title="runs.jsonl"
{"harness": "my-harness", "agent": "model-a", "task": "fix-login", "action": "search"}
{"harness": "my-harness", "agent": "model-a", "task": "fix-login", "action": "edit", "tool": "patch"}
{"harness": "my-harness", "agent": "model-a", "task": "fix-login", "tool": "shell", "arguments": {"command": "npm test"}}
{"harness": "my-harness", "agent": "model-a", "task": "fix-login", "status": "completed", "solved": true, "score": 1, "cost_usd": 0.12}
{"harness": "my-harness", "agent": "model-b", "task": "fix-login", "run": 1, "action": "read", "step": 1, "time": "2026-01-31T12:00:00Z", "harness_version": "2.1"}
{"harness": "my-harness", "agent": "model-b", "task": "fix-login", "run": 1, "status": "completed", "solved": false}
{"harness": "my-harness", "agent": "model-b", "task": "fix-login", "run": 2, "status": "failed", "reason": "the machine stopped"}
```

Its third line names a tool without saying what the tool does, so it needs the `tools.toml` from above:

```sh
halbrand import runs.jsonl --tools tools.toml --out study.hb
```

Every line names its run:

| Field | |
|---|---|
| `harness`, `agent`, `task` | Needed on every line. |
| `run` | A number or a name that tells repeats of the same task apart. |
| `harness_version` | One line of the run is enough. |

A line is either one step or the end of a run. A step has these fields:

| Field | |
|---|---|
| `action` | `read`, `search`, `edit`, `run`, `test` or `other`. |
| `tool` | The name of the tool. Without an `action`, the rules for tools say what it does. |
| `arguments` | An object with the arguments of the tool, for rules that look at them. |
| `step` | The place of the step in the run, from 1. Without it, the order of the lines counts. Number all steps of a run or none. |
| `time` | Such as `2026-01-31T12:00:00Z`, or seconds since 1970. |

The end of a run has these:

| Field | |
|---|---|
| `status` | `completed` if the agent stopped by itself or hit a limit, `failed` if something else cut the run short. Failed runs stay in the study but are not compared. |
| `reason` | Why the run failed. |
| `score`, `solved`, `cost_usd` | How good the result was, as a number and as true or false, and what the run cost. |

- The end is optional, but write it: it is the only way to record an agent that did nothing, and a run that failed.
- Lines of different runs can be mixed. One file can hold one run or all of them, and several files can form one study.
- These files name their runs themselves, so `--layout` does not matter for them. They can lie next to traces in other formats.
- A field with another name is an error, so that a typing mistake cannot go unnoticed. Errors name the line.
- A file that does not fit the layout is taken for this format if its first line has `harness`, `agent` and `task`, or two of them and an `action`, a `tool` or a `status`. Other files are ignored, and the command names some of them.

#### In Python

To build a study yourself, read each trace directly:

```python
from pathlib import Path
from halbrand.adapters import read_trace, to_observations

actions = read_trace(Path("trace.json").read_text())
events = to_observations("task-1/openhands", actions.shared)
```

- `actions.tools` uses the harness's own tool names. `actions.shared` uses `read`, `search`, `edit`, `run`, `test` and `other`, so that harnesses can be compared.
- `read_trace(text, tools="tools.toml")` uses a file with rules for tools. `import_traces` and `list_tools` do the same as the command.
- Importers keep the type and order of actions, and never text, code, paths or commands.
- Published traces say which model ran, but you have not verified it. `halbrand import` labels them `self_declared`. If you write the labels yourself, set `source = "self_declared"` and pass `allow_self_declared=True` to `write_labels`. `plan()` then warns about them.
- A trace that does not say what the agent did is refused. The published OpenHands run for Claude Opus 4.5 is one: it records every action as `Action: unknown`.

### Trials that went wrong

Keep every planned trial in `assignments.parquet`, whatever happened to it. Set `terminal_status` if it did not finish. If the recorder lost events, for example because its queue was full, set `dropped_events` to the number lost. Such trials stay in every total, but they are not trained on and never named.

### Results by condition

`evaluate()` breaks results down by every context field that differs among the fit and test trials, under `slices`. A drop on a new platform or runner is then not hidden by the average. Each value has the counts of right, wrong, silent and unlabelled trials, the outsiders named, and two flags:

- `seen_in_fit`: the model learned from trials with this value.
- `seen_in_calibration`: its limits were chosen on trials with this value.

A field with more than 20 values among the test trials is summed up under `wide_fields`, once for the values seen in the fit trials and once for all others. The report warns about test trials whose value no fit trial had, except for the fields in `group_by`, which differ by design.

### Design settings

- **`claim`** is stated on every prediction and report. `runner` is not supported yet, and `enrolled_continuity` studies cannot run through `Study`.
- **`vary`** lists what you changed on purpose. `plan()` checks that every agent ran under every value, and warns if a factor was never recorded, never changed, or moved together with the agent.
- **`group_by`** defines related trials, `task_lineage` by default. Trials that agree on every listed field stay in one split, and uncertainty is measured across groups. Splits that you supply are checked against it too.
- **`seed` and `group_by`** cannot change once `plan()` has made the splits. Make a new study instead.
- **`[privacy] retention_days`** (90 by default) makes `plan()` warn once the study is older than that. Halbrand never deletes a study by itself.

Both `vary` and `group_by` can use any context field. Records passed to `write_context` may carry fields of your own, such as `action_limit`, as short text, numbers or true/false. Other tables reject fields they do not know.

With `outside_candidate_test = true` (the default), a model may name agents only after calibration on outsiders. `max_outsider_naming_rate` is the largest share of calibration outsiders that may be given a known name. It applies to every model. [Protocol A](protocols.md#4-name-an-agent-only-when-calibration-supports-it) explains how the limits are chosen.

### Extraction settings

`[extract]` applies to the audit, training and evaluation alike. `vocabulary` lists the action names that the counts, order and path views use, so set it to the names in your own recordings. Halbrand stops with an error if the vocabulary matches none of the recorded events, and otherwise reports how many it leaves out. Changing any setting after training means training again.

[What each view measures](features.md) explains every number, and [lists all settings](features.md#settings) with their defaults. Settings under which a trial without events would count as evidence are errors, such as `min_path_actions = 0`.

## Browser Host (`@halbrand/browser`)

!!! warning "Experimental and unpublished"
    This package is not on npm. Build it from the repository to try it.

`crates/halbrand-wasm` compiles the replay and the feature extraction to WebAssembly. `@halbrand/browser` wraps them for TypeScript: `HalbrandBrowserEngine.load()` loads them, and `BrowserSessionCollector` records events.

- It records only the action names you list, relative pointer and scroll movement, privacy boundaries, and times.
- It never collects typed text, keys, clipboard contents, form values, screenshots, or URLs.
- It gives the same features as Python, to the last digit. A test compares both on 3,000 random recordings in all views.

### From device time to server time

A device cannot know when its events reach a server, so the recorder marks its times as `device_monotonic`. A study refuses them until the server has converted each batch, with `engine.toServerClock` in JavaScript or in Python:

```python
events = hb.to_server_clock(batch, device_offset_ms=offset, received_ms=received)
```

- Both numbers count milliseconds from the start of the trial. `received_ms` is when the batch arrived, and `device_offset_ms` is what to add to a device time to get the server's.
- The offset is an estimate. An event that would then lie after its own arrival is placed at its arrival, and one that would lie up to 1 second before the start of the trial is placed at the start. An event that lies even earlier is an error, because it does not belong to the trial.
- Each event keeps its device time in `device_ms`. Because of that, a batch can safely be sent again: the copies are recognised even if the offset was estimated anew, and the times between events do not depend on how a recording was sent.

### Lost events

The recorder keeps up to `maxEvents` events in memory, 100,000 by default, and counts later ones as `droppedEvents`. Send that number along, and store it as `dropped_events` of the trial. On a server, `BoundedIngestionQueue` in `halbrand-ithil` counts what it had to refuse for each trial.
