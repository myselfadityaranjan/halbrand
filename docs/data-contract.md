# Data Contract & Browser WebAssembly Host

## Inspectable `.hb` Bundle Format

A study is a plain folder (`run-01.hb/`) with JSON, TOML and Apache Parquet files, which many other programs can read too:

```text
run-01.hb/
├── manifest.json           # What the study is, and the checksum of every other file
├── study.toml              # Your settings
├── assignments.parquet     # One row per planned trial, also for those that failed
├── observations.parquet    # What the agent did: types and times of actions, no content
├── context.parquet         # The conditions of each trial, such as the task and the harness
├── labels.parquet          # Which agent made each trial
├── splits.parquet          # Which trials are for training and which for testing. This never changes
├── outcomes.parquet        # Optional: what each trial achieved and cost
├── withdrawal_ledger.json  # What each model and report was made from, and what was withdrawn
├── model/                  # Trained models (JSON)
├── report/                 # plan.json, check.json, audit.json, fit.json, evaluation.json
├── .lock                   # Lets only one program write at a time
└── .pending/               # Files of a change that is not finished
```

Every file is a table, TOML or JSON, so opening a bundle does not run code from it. Bundles from v0.1.0 stored models as Python pickles and use an older layout. Halbrand refuses to open them, so create those studies again from your own records.

### Checks on every read

- **Checksums.** `manifest.json` records a SHA-256 for every file, and each file is checked when it is read. This catches damage, hand edits and mixed-up files. It does not stop someone who also edits the manifest.
- **Links.** Halbrand never changes a file through a link, because a study that someone sends you could then change your own files. A change stops if a file or folder that it has to write is a link, and names it. Reading a file through a link works.
- **Rows.** Every step checks the values that it reads by the same rules as when you write them. An error names the file, the row and the field, and never repeats the value, because it can be private. `RunBundle` still returns such a row, so that you can correct it and write the table again.
- **Sizes.** A small file can claim to hold any amount of data, so there are limits: 10 million observations, 1 million rows in any other table, 64 KiB for one text, 2 GiB for a table, 256 MiB for a JSON file and 1 MiB for `study.toml`. The texts of all rows together may have 2 GiB in the observations and 512 MiB in any other table, and a text counts for every row that has it. All context records together may have 2 million fields of your own. A JSON file may have 10 million values in 2 million lists and objects, or 4 million in `withdrawal_ledger.json`. `manifest.json` may have 64 MiB, and 1 million values in 10,000 lists and objects. Halbrand does not write more than it reads. A study that reaches one of these limits can take 5 GB of memory.
- **`study.toml`.** You can edit it, but the change counts only after you run `plan` again. If the change affects a trained model, train again too. Until then, `report()` leaves out the old evaluation and names the setting that changed. An error in this file names the setting, and the line if the file cannot be read, but not the value.
- **Models.** `fit.json` holds a checksum of each model file and of the training data. `evaluate()` refuses to test anything else, and `report()` leaves out an evaluation that belongs to another training.
- **Test set.** Every `evaluate()` is logged under `test_set_openings`, with the checksums of the models that it scored. If someone trains again while it runs, it stores nothing and says so. Reports say how often the test set was opened, and warn if it was already used to score a different model. The first opening also lists the trials of the test set. Later evaluations compare theirs with it, and name every trial that was left out or added since. The opening, the evaluation and the plan it rests on are stored in one change.
- **Trials.** `plan`, `check`, `audit`, `train` and `evaluate` stop if a table has rows of a trial that is not in `assignments.parquet`. They also stop if a row names no trial, if the labels of a trial disagree, or if a trial has two rows of assignments, context, splits or outcomes. Such rows can no longer be written, but older studies can have them. `plan` and `audit` warn about completed trials without events, and about events that are not counted from 0.

### Changes are all or nothing

- If a program is stopped while it writes, or the disk is full, the study is still the one from before the change. The next change cleans up what was left.
- Programs that write at the same time wait for each other. After a second, a program that waits says so, and Ctrl-C stops it. On a file system without locks, such as some network drives, write from one program at a time.
- If another program keeps an old file from being replaced, for example because it has the file open on Windows, you get an error that names the file. The change is stored, and Halbrand reads the new version. Close that program and do the same again to get rid of the old file.
- If you read `manifest.json` with `RunBundle`, change it and write it back, Halbrand refuses it if the study has changed in between. It also refuses a manifest without the earlier `test_set_openings` or with other `artifact_checksums`. Fields that Halbrand does not know are kept, but it rounds whole numbers in them that do not fit into 64 bits, so store those as text.
- If you do the same with the ledger, you can only add to it. Halbrand refuses a ledger that lacks a stored entry or changes one, so an old copy cannot hide what a report was made from. `register_lineage` replaces an entry.

### Withdrawing a trial or participant

<!-- not run: the names stand for your own -->
```bash
halbrand withdraw run-01.hb PARTICIPANT_OR_TRIAL_ID --reason "consent withdrawn"
```

This takes effect at once:

- Models, gates and reports that used the records are blocked. That includes calibration and selection trials, not only the ones a model was fitted on.
- Later steps leave the withdrawn trials out, so training again gives a usable model. Their blocks stay in the audit as incomplete, unless the same agent has another usable run there. A test counts them as `withdrawn`, leaves them out of every share, and does not let their blocks pass.

A withdrawal reaches every trial that a table names, also one that was dropped from the assignments since. A trial that was withdrawn once stays withdrawn, and so does every trial that you add later for someone who withdrew.

A damaged or missing table does not stop a withdrawal. The result lists it under `not_searched`. If it lists `assignments.parquet`, Halbrand may not know every trial of a participant, so repair the table and withdraw the participant again. If nothing that can be read knows the ID, the command fails and names the tables that it could not read. `--delete` needs all tables, because it has to take the rows out of them.

The data stays on disk until you add `--delete`, which permanently removes the withdrawn observations, context, labels and outcomes, and every model and report made from them. This also works if a newer version of Halbrand added columns to the study. If another program has one of these files open, the command can fail and name the file. Close that program and run the command again, because data can still be on the disk until then. Copies you made elsewhere are not affected.

These things stay after `--delete`, and the command lists them:

- `assignments.parquet` keeps the ID, block, role and source revision of each trial, so that its block still counts as incomplete. The participant, the start time and the reason are gone.
- `splits.parquet` keeps the group and the role of each trial.
- `manifest.json` keeps the IDs of the trials that were in the first test.
- `withdrawal_ledger.json` keeps every withdrawn ID, so that nobody adds the data again. It drops the reasons, because they can hold a name or an address, and the links between trials and participants. If only one person withdrew, the withdrawn trials are plainly theirs. Use participant IDs that say nothing about the person.

## Build a study from your own records

Use this if `halbrand import` cannot read your recordings. You need one `study.toml` and four tables: assignments, observations, context and labels. This example is complete. Replace `runs` with your own log.

```python
import halbrand as hb

STUDY = """
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["agent-a", "agent-b"]
views = ["counts_v1", "order_v1"]
cutoffs_ms = [1500, 5000]
primary = "order_v1@5000"
outside_candidate_test = false

[extract]
vocabulary = ["read", "search", "edit", "run", "test"]
"""

# Made-up runs: both agents did 60 tasks in two harnesses. They differ in one harness only.
habits = {
    ("agent-a", "terminal"): ["search", "read", "edit", "test"],
    ("agent-b", "terminal"): ["read", "edit", "run", "test"],
    ("agent-a", "editor"): ["read", "edit", "test"],
    ("agent-b", "editor"): ["read", "edit", "test"],
}
runs = [
    {
        "id": f"task-{task}/{agent}/{harness}",
        "task": f"task-{task}",
        "agent": agent,
        "harness": harness,
        "actions": actions,
    }
    for task in range(60)
    for (agent, harness), actions in habits.items()
]

bundle = hb.RunBundle.init("my-study.hb", STUDY)
bundle.write_assignments(
    {"trial_id": run["id"], "block_id": run["task"], "planned_role": "known"} for run in runs
)
bundle.write_observations(
    {
        "trial_id": run["id"],
        "seq": seq,
        "event_kind": action,
        "occurred_ms": 1000 * seq,
        "available_ms": 1000 * seq + 20,
    }
    for run in runs
    for seq, action in enumerate(run["actions"])
)
bundle.write_context(
    {
        "trial_id": run["id"],
        "task_lineage": run["task"],
        "runner": run["harness"],
        "harness_version": "1.4",
    }
    for run in runs
)
bundle.write_labels({"trial_id": run["id"], "target": run["agent"]} for run in runs)
bundle.write_outcomes({"trial_id": run["id"], "solved": True, "cost_usd": 0.12} for run in runs)
```

Then ask whether the harness could explain the difference between the agents:

<!-- not run: tests/test_bundle_records.py runs it after the Python code above -->
```sh
halbrand check my-study.hb
```

<!-- not printed: tests/test_bundle_records.py compares it -->
```text
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents              Harness           Tasks          1500 ms  5000 ms
  agent-a vs agent-b  editor, terminal     60  within      75%      75%
                                               across      50%      50%
  agent-a vs agent-b: At 1500 and 5000 ms, their runs in editor are alike.
  Runs are alike at first if a harness opens all of them in the same way.
  -> Compare them within one harness at a time, and say which.

And the differences between their scores?

NO. The gap between their scores is about the same in both harnesses.
  Agents              Harness   Tasks          Scores     Gap      Change (95%)
  agent-a vs agent-b  editor       60  1.000 vs 1.000  +0.000            +0.000
                      terminal         1.000 vs 1.000  +0.000  [-0.050, +0.050]

- Within and across: how often a classifier says correctly which of two runs of a task is whose,
  if it learned from other tasks in the same harness (within) or in the other (across). 50% is a
  coin toss, and less points the other way. It sees only the type, order and number of actions.
  Each number is the mean of both harnesses, and `--json` has both.
- If some tasks are related, such as tasks from one repository, the answers are too sure. Name
  their groups then, with `{group}` in the layout of an import or with `group_by` in study.toml.
- The harness alone: runs of one agent in two harnesses are told apart 100% of the time.
```

- Each `write_` method replaces its whole table and returns the number of rows. It takes any iterable of dicts, so you can pass a generator and need not hold all events in memory as dicts.
- Every row is checked before anything is stored. An error names the row, the trial and the field, for example `observation 2: occurred_ms must be a whole number (trial 'task-0/agent-a/terminal')`. It does not repeat the value, which could be private.
- Fields that a table does not have are refused, so a misspelled name cannot go unnoticed. Only the context table takes fields of your own.
- The tables can be written in any order. `plan` makes the splits, and `audit` and `train` run it if you have not.

## Tables and columns

A column marked "required" must be there in every row. For the others, the table says what is stored if you leave them out; "empty" means that the value is not known.

- An **id** has 1 to 64 ASCII letters, digits, `-`, `_`, `/` or `.`.
- A **text** is one line of at most 256 characters.
- A **whole number** can also be given as a float without a fraction, such as `225.0`. Text, true/false and `225.9` are refused.
- A **number** must be finite. A whole number is refused if it has more digits than a 64-bit float can keep, such as 2^53 + 1.

### `assignments.parquet`

One row for each trial you planned, whatever became of it. A trial is one run of one agent on one task.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | Names the trial. All other tables use it. |
| `block_id` | id | required | Trials that should be compared with each other share a block, usually one task. |
| `planned_role` | one of `known`, `outsider`, `enrolled`, `nonmate` | required | `known` for the agents in `candidates`, `outsider` for agents that a model must not name. The other two are for comparing one person's sessions and cannot run through `Study` yet. |
| `source_revision` | text | `v1` | Which version of your recordings this came from. For your own records. |
| `started_ms` | whole number, ms | 0 | When the trial started, on any clock you like. For your own records. |
| `terminal_status` | one of `completed`, `timed_out`, `interrupted`, `failed`, `no_action` | `completed` | How the trial ended. Only completed trials are used for training. |
| `reason` | text | empty | Why it ended that way. |
| `participant_id` | id | empty | Whose trial it was, so that a person can withdraw all of their trials at once. Never used as a feature. |
| `dropped_events` | whole number | 0 | How many events the recorder lost. |

### `observations.parquet`

One row for each thing the agent did. This table is not for content such as text, code, paths, commands or addresses. Most of it is refused, because names here cannot have spaces or `/`.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | The trial. |
| `stream_id` | id without `/` | `main` | Tells apart recorders that count their events separately. |
| `seq` | whole number | required | The place of the event in its stream, counted from 0. A missing number means that an event was lost. |
| `event_kind` | id of at most 48 characters, without `/` | required | The type of action, such as `read`. List the ones you use under `vocabulary` in `study.toml`. |
| `occurred_ms` | whole number, ms | required | When it happened, counted from the start of the trial. |
| `available_ms` | whole number, ms | required | When your service knew about it, on the same scale and not before `occurred_ms`. `cutoffs_ms` is compared with this time. Use `occurred_ms` again if you do not know. |
| `device_ms` | whole number, ms | empty | When it happened on the device's own clock. `halbrand.to_server_clock` fills it in, so that a recording that is sent twice counts once. It goes with `mapped_cross_clock` only. |
| `clock_domain` | one of `service_availability`, `mapped_cross_clock`, `step_order`, `device_monotonic` | what `study.toml` needs | Where the times come from. `step_order` is for [step numbers](#traces-without-times), `mapped_cross_clock` for device times converted to server time. A study refuses `device_monotonic`, because such times cannot be compared with a cutoff. |
| `unit` | one of `count`, `milliseconds`, `ratio`, `dimensionless`, `boolean_flag`, `pixels`, `scroll_delta` | `count` | The unit of `value`. |
| `value` | number | empty | A measurement that belongs to the event. For `scroll` events, how far. |
| `dx` | number, pixels | empty | For `pointer_move` events, how far to the right. |
| `dy` | number, pixels | empty | For `pointer_move` events, how far down. |
| `segment_id` | whole number | 0 | Counts up when recording starts again. Events of two segments are never read as neighbours. |
| `input_mode` | one of `mouse_keyboard`, `touch`, `pen`, `assisted`, `programmatic`, `unknown` | `programmatic` | How the input was made. |
| `quality_flags` | list of `privacy_boundary`, `privacy_interruption`, `collection_gap`, `segment_reset`, `automated_insert`, `composition_span` | empty list | What the recorder noted, see below. |
| `revision` | whole number from 1 | 1 | If an event is sent again with a correction, the highest number counts. |

The first four quality flags say that the event does not follow directly on the one before it: something was left out for privacy, recording was paused for privacy, the recorder was not running, or it started a new segment. `automated_insert` marks a `key_press` made by a program, and `composition_span` one made through an input method. Neither is used to measure typing. The list is stored as JSON in the column `quality_flags_json`.

The same event may be there twice, because recorders send some again. [Concepts](concepts.md#two-clock-visibility-contract-ithil) says how that is sorted out.

### `context.parquet`

At most one row for each trial: the conditions it ran under. Features never use them. They serve to group, compare and control.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | The trial. |
| `task_lineage` | text | required | The task, or the family of tasks that come from one source. Trials with the same lineage stay in one split. |
| `application_family` | text | `default` | The kind of application or project. |
| `runner` | text | required | The harness that ran the agent. |
| `input_mode` | one of `mouse_keyboard`, `touch`, `pen`, `assisted`, `programmatic`, `unknown` | `programmatic` | How the agent gave its input. |
| `condition` | text | `default` | Which variant of the experiment this was. |
| `platform` | text | no text | The operating system or device. |
| `protocol` | text | no text | The procedure that was followed. |
| `source_granularity` | one of `event_stream`, `summary_only` | `event_stream` | `summary_only` if the order of the events is not known. Views that need the order cannot use such a trial. |

A row can have more fields, of any name, such as `action_limit`. Each holds a text of at most 128 characters, a whole number of at most 64 bits, a number, true/false or nothing. `vary` and `group_by` in `study.toml` can use them. They are stored together as JSON in the column `factors_json`. Halbrand gives one of them a meaning: `harness_version`, the version of the harness. `check` compares it, so that a difference between two [versions of a harness](harness-check.md#versions-of-a-harness) is not taken for one between agents. Fill it in if you know it.

### `labels.parquet`

Which agent made each trial. Label outsiders too, so that Halbrand can check that a test uses agents the model has not met.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | The trial. |
| `interval_start_ms` | whole number, ms | 0 | The part of the trial that the label is about. For your own records. |
| `interval_end_ms` | whole number, ms | 0 | The end of that part, not before its start. For your own records. |
| `target` | text | required | The agent. For known trials, one of `candidates` in `study.toml`. |
| `source` | one of `verified_lab`, `self_declared`, `inferred` | `verified_lab` | How you know. `self_declared` needs `allow_self_declared=True`, and `inferred` needs `allow_inferred=True`. `plan` warns about both. |
| `confidence` | number from 0 to 1 | 1 | How sure you are. `plan` warns about labels below 1, because they count as much as the others. |
| `segment_id` | whole number | empty | The segment that the label is about. For your own records. |

A trial can have several labels, one for each part of it, but they must all name the same agent.

### `splits.parquet`

Which trials are for which step. `plan` writes this table. Write it yourself only if your splits are given.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | The trial. |
| `group_id` | text of any length | required | Trials of one group are related and must have the same role. |
| `role` | one of `fit`, `selection`, `calibration`, `test`, `outsider_dev`, `outsider_calibration`, `outsider_test` | required | The step that may use the trial. `check` and `audit` use `fit`, `selection` and `outsider_dev`. |
| `excluded_reason` | text | empty | If there is one, no step uses the trial. The evaluation counts the test trials that are left out this way. |

### `outcomes.parquet`

What each trial achieved and cost. This table is optional and has at most one row for each trial. `halbrand import` fills it with what the traces say. If it is there, `check` also asks whether the gap between two agents' scores depends on the harness. It takes `score`, or `solved` as 1 or 0 if more trials have that. The two cannot be compared with each other, so it warns if some trials have only the other one. A score counts however its trial ended, so leave it out if an outage or something else besides the agent ended the trial. `diff` compares the same results. `read_outcomes()` returns an empty list for a study without it.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | The trial. |
| `score` | number | empty | The score of the benchmark, where more is better. |
| `solved` | true/false | empty | Whether the task was solved. |
| `cost_usd` | number, US dollars | empty | What the run cost. Not negative. |

### `manifest.json`

Halbrand writes this file. `RunBundle.read_manifest()` returns it.

| Field | Meaning |
| --- | --- |
| `schema_version` | The version of the bundle format, which is 2 |
| `study_revision`, `owner`, `scope` | What `RunBundle.init` was given |
| `created_at` | When the study was created, in UTC |
| `retention_days`, `seed` | From the accepted `study.toml` |
| `study_sha256` | The checksum of the accepted `study.toml` |
| `artifact_checksums` | The checksum of every other file |
| `input_snapshot_sha256` | One checksum over those of all tables |
| `splits_made_with` | The settings that made the splits, or nothing if you supplied them |
| `checked_before_split` | Whether `check` ran before the tasks were split, and so has seen the test tasks |
| `imported_with` | For an imported study: the version of Halbrand, the layout, the rules from your file for `--tools`, and how many warnings the import gave |
| `test_set_openings` | Every look at the test set: when, and with which models. The first one lists the trials. |
| `changes` | How often the study was changed |
| `written_by` | The version of Halbrand that wrote each model and report |
| `extractor_versions` | The versions of Halbrand and its feature extraction that created the study |
| `allowed_outputs`, `view_descriptors` | Kept for older programs |

## Example `study.toml` v1

Every setting below changes what Halbrand does. Unknown or misspelled settings are errors. Each name in a list must be one line of at most 256 characters, some of them visible, and must be there only once.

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
solver_work_limit = 5000000000
solver_time_limit_s = 60

[extract]
vocabulary = ["read", "open", "point", "scroll", "wait"]

[gate]
max_outsider_naming_rate = 0.10
```

### Traces without times

Many public agent traces record the order of actions but not when they happened. Use `cutoffs_steps = [5, 10, 20]` instead of `cutoffs_ms`, and mark events with `clock_domain = "step_order"`. Both time fields then hold the step number. Views that measure time (`timing_v1`, `typing_v1`, `scroll_v1`) are refused, and a study cannot mix steps with real times.

### Importing agent traces

`halbrand import` makes a study from a folder of agent traces. It finds out the format of each file by itself:

<!-- run -->
```sh
halbrand import traces/ --out study.hb
```

- By default, files are expected at `harness/agent/task.json`. For anything else, say where the names are, for example `--layout "{agent}_on_{harness}/{task}.traj.json"`. `*` stands for any text within one name. A name takes as much of the path as it can. If the layout can split a path in more than one way, the command warns and shows how it read one.
- A name that the layout leaves out comes from the file, if its format says it. The import stops if neither says it, or if the path and the file name different tasks.
- If agents ran a task more than once, `{run}` in the layout says what tells the runs apart, for example `--layout "{harness}/{agent}/run-{run}/{task}.json"`. All of them are kept, and `check` never counts them as more tasks. If a file holds repeats itself, as logs of Inspect do, `{run}` can still number the files.
- `{group}` in the layout names tasks that belong together, such as those of one repository, for example `--layout "{harness}/{agent}/{group}/{task}.json"`, or `{group}__{task}` for names such as `django__django-11099`. Each trial keeps its group as the context field `group`, and the import writes `group_by = ["group"]` into `study.toml`. So the tasks of a group stay in one part of the study and count as related. Tasks of two groups are different ones, even if they have the same name. The import stops if only some of the runs name a group.
- A failed run that was tried again does not count against the good one: agents are compared by their usable runs, first with first and second with second. The command says how many failed runs have a good one beside them.
- If an outage or something else besides the agent cut a run short, its score is left out. The score of any other run counts, even if its trace is missing or damaged.
- Every agent is expected on every task, under each harness it was used with. A missing or unreadable trace stays in the study as a failed run, and the command names examples. The import stops if there are more than 20 planned runs for each trace, because then the name of the agent or the task is most likely new in every run.
- The version of the harness is stored for each run if the trace or a `{version}` in the layout says it. The command warns if a harness did not run in one version for all agents.
- Links are followed and hidden files are skipped. A link to a file that was read already does not count as another run, and the command says how many there are. A run of several files is only left out if all of them are such links.
- The command warns about files that hold exactly the same. A copied trace is not a run of its own.
- A folder that cannot be opened stops the import, because its runs would be missing without a trace.
- `--outsider NAME` keeps an agent for testing unknown agents only.
- A file with traces whose path does not fit the layout is not in the study. The command finds it by what it holds, whatever its ending. It says how many such files there are, and names a layout that fits them too if only the ending differs.
- Packed files, such as `t1.json.gz` or `logs.tar.gz`, have to be unpacked first. If the layout fits such a file, it counts as unreadable.
- The command warns about files that the layout does not fit if they are packed, or if they look like traces but cannot be read, for example because a line is damaged. Any other file that Halbrand cannot read as a trace is ignored, and the command names some of them.
- The study is written in one go: if you stop the command, nothing is left behind. If it is killed, a folder such as `.study.hb.unfinished` stays, which the next import removes. It never writes into a folder that holds files.
- `report/import.json` in the study keeps what the command found. `halbrand check` repeats its warnings.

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
| Inspect, `.eval` files and JSON logs | agent, task | source code |
| [OpenTelemetry](#traces-of-opentelemetry), OTLP JSON | none | source code and documentation of the programs that write it |
| [Halbrand's own format](#a-format-you-can-write-yourself) | all | its tests |

"Source code" and "documentation" mean that the reader was written after them and tested with small files made by hand. It has not met files from real runs yet. If one of yours is refused or read wrongly, please report it.

- The harness is named after the format if the path does not name it. The agent is then the model that the file records. Traces of OpenTelemetry are the exception: the path must name both.
- Two files can name the same model in two ways, such as `openai/gpt-5` and `azure/gpt-5`. These count as two agents, and the command warns about them.
- An `output.jsonl` of OpenHands and a log of Inspect name all of their runs, so the layout needs no names: `halbrand import output.jsonl --layout "*.jsonl" --out study.hb`, or `--layout "*.eval"` for a folder of logs.
- A list of messages can stand alone or in a field `messages`. It is read if the messages of the agent record its tool calls in the form of OpenAI (`tool_calls`, `function_call`) or of Anthropic (`tool_use`, `server_tool_use`, `mcp_tool_use`). With calls in another form, or with none, it is refused, because commands that the text only quotes may never have run.
- mini-swe-agent 1 is the exception, because it takes its commands from the text. Its files are known by `trajectory_format`, or by the recorded `action_regex`. Early ones have neither, so their `info` must hold `exit_status`, `submission` and `model_stats` with exactly `instance_cost` and `api_calls`. Any other list of messages without recorded calls is refused, even if it says how the run ended.
- mini-swe-agent 2 and 3 note the commands of each message. If a message lacks these notes, the calls in it count. A trace is refused if none of its messages has either, or if there are calls but none of them says its command.
- For a folder of OpenHands events, the layout ends in the folder: `--layout "{harness}/{agent}/{task}/events"`. The run counts as failed if one of the numbered events is missing or there twice.
- Inspect names the solver as the harness, such as `react`. Rules for tools can stand under that name.
- In an `.eval` file of Inspect, each sample is read by itself. One that is damaged is a failed run, and the others count. If the name of a part is damaged, the whole file is refused, because a sample could be missing. A log of an evaluation that was stopped has the samples that were done until then.
- A file can have any size if each of its lines is a run or a step, as in an `output.jsonl` of OpenHands or in Halbrand's own format. Any other file, each line and each sample can have up to 512 MB, or less if it holds very many small values, because these need far more memory than their text. If files are large, the import reads fewer of them at the same time, so that their content takes about 4 GB of memory at most, with any number of threads. On a Mac with much memory, the program can take several times more for files with millions of numbers, because macOS keeps large blocks for a while after they were freed.
- What a subagent did is not read, only that it was started.
- Halbrand reads the order of the actions. Many formats also record the time of each action, but a study does not use it.
- Scores and costs that a trace records are stored in the [outcomes](#outcomesparquet) of the study. `check` compares the scores. A run that was cut short keeps its cost, but not its score.

#### Runs that something else ended

A run counts as failed if its trace says that the machine, the model's service or the user ended it. What the agent did until then says little about how it works. A run that hit a limit, filled its context window or got stuck in a loop is kept, because that was the agent's doing.

| Format | A run failed if |
|---|---|
| mini-swe-agent, SWE-agent | `exit_status` names such an error, for example `RateLimitError`, `RetryError`, `KeyboardInterrupt`, `exit_api` or `exit_environment_error` |
| OpenHands, benchmarks and agent SDK | `error`, or the last event, names such an error, for example `AgentRuntimeDisconnectedError` |
| Claude Code | its last message is an error of the model's service, for example `rate_limit` |
| Codex | its last turn ended with an error, for example `usage_limit_exceeded`, or was interrupted |
| Inspect | the sample has an `error` |
| OpenTelemetry | the agent's span ended with such an error, for example `openai.RateLimitError`, or with the HTTP code 401, 402, 403, 408, 429 or 500 to 599 |
| Harbor, with `--layout harbor` | `result.json` has an exception that was not the agent's doing |
| Halbrand's own format | `status` is `failed` |

- An error that Halbrand does not know counts as the agent's doing, except in [trials of an older Harbor](#runs-made-with-harbor).
- The error of an agent in OpenTelemetry is the `error.type` of its span. If there is none and the status of the span is an error, it is the `exception.type` of its last exception. If a run has several agents, only the last ones count, after which no other agent started, with the spans around them. In a run without an agent, the topmost steps count like agents.
- Lists of messages, the first event log of OpenHands and single logs of Harbor do not say how a run ended, and neither does a trace without an `exit_status` or a `status`. A trace of OpenTelemetry says it only if the operation of these spans is `invoke_agent` or similar, and if none of them has an error that Halbrand does not know. Runs that do not say it count as complete. The import warns and says how many there are, so that you can take out those that something else ended.
- A session of Claude Code does not mark that the user interrupted it, and many versions of Codex leave errors out of the session file. The import cannot see this, so check such runs yourself.

#### Runs made with Harbor

[Harbor](https://github.com/harbor-framework/harbor) runs many harnesses and writes one log format for all of them. Point the command at its jobs folder:

<!-- not run: it needs a jobs folder of Harbor, as tests/test_harbor_import.py makes one -->
```sh
halbrand import jobs/ --layout harbor --out study.hb
```

- The tools of mini-swe-agent, OpenHands SDK, OpenCode, OpenCode 2, Terminus 2, Claude Code, Codex, Gemini CLI and SWE-agent are known. For other harnesses, the import asks what their tools do.
- The harness, model and task come from each trial's `result.json`, and so do the reward and the cost. A reward that Harbor calls invalid is left out.
- A run counts as failed if the container, the API or Harbor itself cut it short. A run that crashed, hit a limit or timed out is kept, because that was the agent's doing.
- Harbor writes into `result.json` whether an error leaves the reward valid (`policy`), which means that it was the agent's doing. Older versions do not write this. Then these errors count as the agent's doing, as in Harbor 0.32: `AgentTimeoutError`, `NonZeroAgentExitCodeError`, `ContextLengthExceededError`, `ContextWindowExceededError`, `OutputLengthExceededError`, `OutputTokenExceededError`, `AgentSafetyRefusalError` and `ContentPolicyViolationError`. A run with any other error counts as cut short, unless the error came from the grading.
- Repeated runs of a task are numbered in the order of their folders, and all of them are kept. If a trial was cut short and Harbor tried it again, its reward is left out. The reward of any other trial always counts, even if its log is missing.
- A trial without a usable `result.json` cannot be placed in the study, so the command counts these and names one.
- If a trial has logs in both versions of the format, the older one is read.
- Files in [Halbrand's own format](#a-format-you-can-write-yourself) can stand beside the trials, and are read as well. The command warns about every other trace that is not in the folder of a trial, such as a log without its `result.json`.
- A log that goes on in other files is read as a whole. The run counts as failed if one of them is missing. Terminus 2 writes such logs with its setting `linear_history`.

#### Traces of OpenTelemetry

Many programs can send what an agent does as spans of [OpenTelemetry](https://opentelemetry.io). The import reads such spans as OTLP JSON, with one object in the file or one per line. The file exporter of the OpenTelemetry collector writes this form:

```yaml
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

Spans have no common names for a tool call yet, and the names that exist still change. The import knows those of these programs, in the version that is named here:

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

No file from any of these programs was available when the reader was written. It follows their source code and documentation, and its tests use small files made by hand. Other programs work too if they keep to the convention. If a file has spans but no call that the import knows, it is refused with a list of what it holds. Please report such a file.

- **Record the arguments.** Without them, a call of a shell says nothing about what the agent did. If most calls of a tool lack them, the import asks what the tool does. Arguments that were cut, hidden or stored elsewhere count as missing.
- **Name the harness, the agent and the task in the path.** The file does not say which of its names are those, so the import never takes them from there. If the path leaves one out, the import stops and shows what the file says, such as `gen_ai.agent.name`, `service.name` and the conversation.
- **Write each task of each agent into a file of its own**, best with one trace for each run. A file with several runs counts as repeats of the same task, and the import warns about it.
- **Let each run have ids of its own.** A file is refused if several of its runs have the same ids. The Python SDK takes them from the module `random`, so this happens if a program calls `random.seed(42)` when it starts. Then write each run into a file of its own, and number the files with `{run}` in the layout.
- A run can go over several files, because the collector can start a new file when one is full, if `rotation` is set. Give all of them the same names, for example with `--layout "{harness}/{agent}/{task}/*.jsonl"`, and they are read as one if each starts with `resourceSpans`, `resourceLogs` or `resourceMetrics`. Empty files among them are left out, and one that is packed or cannot be opened makes the run a failed one. Together they can hold as much as one file.
- The order of the calls is the order in which they started, whatever the order in the file. For calls that ran at the same time, this may not be the order in which the agent asked for them. The import says how many there are.
- Some clocks count only milliseconds. Calls that began in the same moment and took longer than that ran side by side, so they count in the order `read`, `search`, `edit`, `run`, `test` and `other`, and then in the order of their names. If one of them ended in that moment, another can have come after it, and the run is refused.
- The agent can call the tool `buy` of an MCP server by a longer name that ends with it, such as `mcp__shop__buy` or `shop.buy`. Only letters and digits are compared, so `admin_tools_list` is the tool `admin.tools.list`, and `get_user` is `getUser`. Some programs take out letters such as `ö` and `ß`, so `mcp__shop__gr__e` is the tool `größe`.
- Calls that never ran because their arguments were not valid are left out, and the import warns about them.
- When an agent of the OpenAI Agents SDK hands its work over to another one, this counts as a call of the tool `handoff`, which is sorted as `other`.
- The import warns about runs that may be incomplete although nothing speaks against them: a call has no end, or the span above the agent is missing, so that nothing shows whether it was a crew that started more agents.
- The import warns if the harnesses were traced by different libraries. A difference can then come from the tracing and not from the agents.
- The built-in rules for the tools of Claude Code, Codex and Gemini CLI hold for their own spans. Those of OpenHands hold if the path names the harness `openhands`. For other programs, name the tools in a [tools file](#tools-that-halbrand-does-not-know). Its section `[otel]` holds for all traces of OpenTelemetry.
- Logs and metrics are skipped. The binary form of OTLP, the output of console exporters and span objects of JavaScript are refused.

##### What is a run

The spans of a program can be lost, and one trace can hold several runs. So the import follows a few fixed rules, and does not guess what is more likely:

- **Each topmost agent is a run**, with everything below it. It is read also if spans above it are missing, unless one of the reasons below applies.
- **A span that only starts agents is one run together with them**, also if each of them names a conversation of its own. This is a span such as `invoke_workflow`, or an agent that has other agents right below it, but calls no tool and asks no model itself. Examples are a crew of CrewAI and a pipeline of Google ADK. A step that OpenInference marks as `CHAIN` or LangSmith as `chain` counts like this if agents stand in it, or if it is the first span of its trace and a question to a model stands in it. If a job is traced as such a step, it is one run as well. Give each of its runs a trace of its own then.
- **A trace without an agent is one run** if it holds a question to a model and calls of tools. This holds also for a service that another program asked. Calls alone belong to nobody, also with steps around them, because a gateway or a thread of an agent can have written them.
- **Each conversation is a run of its own in such a trace** if all of its questions and calls name one with the same attribute, such as `session.id`. Everything that names the same one is one run, also if it stands in several steps. A step marked as `CHAIN` or `chain` that stands around several conversations, but around no agent, is no run, but a job that started them.
- **Only the outermost call of a tool counts.** What happens inside it was not a step of the agent. An agent inside a call is a subagent, and so is one that another program ran for the agent. Their calls are left out. The same holds for a subagent of OpenHands, which has a trace of its own. The import says for each harness how many calls were left out. If one harness leaves more of the work to subagents than another, the two can look different although the agents did the same.
- **A graph of LangGraph is one run with all of its steps**, also with those of the graphs that its nodes start, whatever conversations these name. OpenInference marks a step as an agent if its name contains `agent`, but this makes it no agent of its own. A graph inside the call of a tool is a subagent. Several graphs below one job are a run each only if OpenInference marked a step in each of them.
- **A span is an agent as well if questions to a model, calls of tools and agents stand right below it**, because it does the work of one. The agents below it can be its subagents then.
- **A call beside an agent belongs to nobody.** So does what a server or a gateway of MCP recorded. Such calls are left out and counted. If all work in the trace names its conversation, this holds for each conversation on its own: what names another one than the agent can be a run without an agent.
- **An agent without a call is a failed run.** A trace, or a conversation in it, that has neither an agent nor the call of a tool is no run. The same holds for a part of it below a missing span. This can be a question that a gateway passed on, or a run that ended before its first call. The import says how many there are.

##### What is refused

A run is used only if its spans show which calls its agent made. Otherwise it stays in the study as a run that cannot be read, and the import says why:

| The import says that | This happens if | What you can do |
|---|---|---|
| the span of its agent is missing or has no end | the program was stopped, for example by a time limit, or did not send its last spans | end the program so that all spans are sent, or write a span `invoke_agent` around the agent |
| spans are missing that can have stood in it | another span is missing, and what stands below it began while the run went on, or was written by another program | export all spans of the trace, also those that say nothing about an agent, such as HTTP requests |
| a span lost attributes, so nothing says whether it was a call, an agent or something else | a span had more attributes than the limit | raise `OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT` |
| the span above several of its agents is missing | nothing shows whether they are one crew or several runs | export that span, or write a trace for each run |
| its agent can be only a part of a graph, a crew or a conversation | the span around it is missing, and it is a node of LangGraph or has a `graph.node.id`, or its own span says that it works for a crew or after another agent. A thread that lost the context of the trace writes a trace of its own | export all spans of the trace, and pass the context on to threads, so that the whole run stands in one trace. Or write a span `invoke_workflow` around it |
| it can be a subagent | it began below a missing span while something else in its trace went on | export all spans, or write a trace for each run |
| several steps of its trace made calls and none is marked as an agent | a job without an agent started several graphs or chains, or a service answered several requests in one trace | write a span `invoke_agent` around each run, or name its conversation |
| an agent or a graph in another agent made calls, but no call started it | an agent that works itself has another one right inside it, which can be a subagent or can have taken over. Google ADK writes this if an agent calls `transfer_to_agent` | start subagents in the call of a tool. Put agents that work together side by side below a span `invoke_workflow`, not inside one another |
| another program made calls for its agent, but no call or agent stands around them | the agent sent a request to a service, and the calls can be steps of the agent or of the service | write a span `execute_tool` around the request, or a span `invoke_agent` in the service |
| several programs recorded its calls, and their clocks can differ | the calls have more than one `service.name`, or were made for several requests, as those of a crew whose agents run as services of their own | record all calls of an agent in one program, for example with a span `execute_tool` around each request. If one instance of a service answered all requests, name it with `service.instance.id` |
| two calls began in the same moment and one ended in it | the clock was too coarse to show whether the other one came after it | record the times of spans more exactly |
| its spans name several conversations, but not all of them say which | only some spans of a job name their conversation | name it in all spans, with the same attribute |
| another run in the file names the same conversation | both went on at the same time, or by different clocks, so they can be parts of one workflow whose threads lost the context of the trace. Turns that come one after the other are runs of their own | keep the whole run in one trace, or write a file for each run |
| a call was recorded that can be one of its own | a server, a thread or somebody else recorded a call in any trace of the file while the run went on, or by another clock, and its span does not stand below the call of an agent | pass the context of the trace on, so that a call stands below its agent and what a server recorded below the call, or leave out the spans of MCP |
| two calls at the same time can be one that was recorded twice | two libraries traced the same tools, or a client of MCP recorded a call beside the agent and not inside its call | trace with only one library, or link the span of the client below the call |
| the operation of a call is not known | a span names a tool, but its operation is new | report it, please. Until Halbrand knows it, write such runs in [Halbrand's own format](#a-format-you-can-write-yourself) |

- The attribute for the name of a conversation is `gen_ai.conversation.id`, and `session.id` and others are known as well. Set it on the first span of each run. It counts for all spans below, but not for those below a missing span.
- If the span above an agent is missing, nothing shows when the run began and ended. Then missing spans and calls of nobody count against it whenever they began. This does not hold if another program started the agent, which the `flags` of its span say.
- A workflow whose own span is missing looks like a job that started several runs. So several agents of one trace are refused then, also if each of them names a conversation of its own.
- Nothing in a file proves that a missing span was no call. An agent can call several tools at once, and it can call one before the model has ended its answer. So a run is refused also if the missing span can have been a step inside one of its calls.
- Only a link shows that a server and an agent recorded the same call. The same name at the same time does not, because the agent can have called the tool once more and lost that call.
- A graph of LangGraph is as good as an agent if the span above it is missing. It is known by several steps right below it. A single one can be all that is in a node.
- If something in a run went on after the span of its agent or its request had ended, nothing shows when the run was over. Then all that began later counts against it. If the agent is the first span of its trace, each missing span of the trace counts, because all of a trace stands below its first span.
- Two machines can have different clocks, and both can run the same program. So times are compared only between spans of one program, and within one request that it answered. What came from elsewhere counts against a run whenever it began. If a program names its instance with `service.instance.id` or `host.id`, all requests to that one have the same clock. Give each program a name of its own.
- A client of MCP can keep the context in which it was started, so its server records the calls of all later runs in the trace of the first one. So a call that a server recorded counts against each run of the file, unless its span stands below the call of an agent or of a subagent.
- Links from a span to others (`links`) are not read. Only its parent counts.
- Some losses leave no trace in a file, so the import cannot notice them. They stand in the [known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md#importing-traces).

#### Tools that Halbrand does not know

To compare harnesses, Halbrand sorts every tool call into one of six actions: `read`, `search`, `edit`, `run`, `test` or `other`. It knows the usual tools of the harnesses above. If it meets another tool, the import stops and lists it, because a guess could look like a difference between agents.

`--list-tools` prints all tools that were found, ready to be used as a file:

<!-- run -->
```sh
halbrand import traces/ --list-tools > tools.toml
```

Replace each `"?"` in it by what the tool does, and import with that file:

<!-- run -->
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
- A section needs the name that the report or `--list-tools` shows for the harness. The import warns about a section whose name fits no harness in the traces.
- The report of the import lists the rules that came from your file, and `imported_with` in the study's manifest keeps them.
- If most calls of a tool lack the argument that a rule of Halbrand looks at, the import asks about the tool. If fewer lack it, these count as `other`, and the report says how many. A rule in your own file holds as long as one call fits it.

The import warns if more than 10% of an agent's steps count as `other`, because then little is known about what it did.

#### How shell commands are sorted

- A command that does several things counts as the first of `test`, `edit`, `run`, `search`, `read` that it does. So `cd app && sed -i s/a/b/ x.py && pytest` is a `test`.
- Wrappers such as `sudo`, `timeout 60`, `uv run` and `bash -lc` are looked through. Python code in the command line or in a here-document counts as `edit` if it writes files.
- A command that runs in a container, on another machine, as another user or in a terminal counts as what it does there, as in `docker exec box pytest`, `ssh host 'cat a.py'`, `su -c pytest me` or `tmux send-keys 'pytest' Enter`. If only the place is named, as in `docker run -d image` or `ssh host`, it is a `run`. If a program there is not known, the report counts it like any other unknown program.
- A target or script of a project counts as `test` if a word in its name says so, as in `make unit-tests` or `npm run test:api`. Names that say that something is only prepared, such as `test-deps` or `build-tests`, count as `run`. So does a script such as `./run_tests.sh`, and a program of the project that is started as `./test`.
- What a build is told to leave out does not count, as in `./gradlew build -x test`. Neither do words for a program of the project, as in `cargo run test`.
- A program that Halbrand does not know counts for nothing, and a command that starts nothing else is `other`. The report says how many commands start such a program and names some. It warns above 10%.

#### A format you can write yourself

If your harness is not in the table, write one JSON object per line into a file that ends in `.jsonl`. With another ending, the layout has to fit the file. This is a whole study with two agents:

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

<!-- run -->
```sh
halbrand import runs.jsonl --tools tools.toml --out study.hb
```

Every line names its run:

| Field | |
|---|---|
| `harness`, `agent`, `task` | Needed on every line. |
| `run` | A number or a name that tells repeats of the same task apart. |
| `group` | Tasks that belong together, such as those of one repository, have the same group. Tasks of two groups are different ones, even if they have the same name. Name it on every line or on none. |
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
| `score`, `solved`, `cost_usd` | How good the result was, as a number and as true or false, and what the run cost. The first two are not kept for a run that something other than the agent cut short. |

- The end is optional, but write it: it is the only way to record an agent that did nothing, and a run that failed.
- Lines of different runs can be mixed. One file can hold one run or all of them, and several files can form one study.
- These files name their runs themselves, so `--layout` does not matter for them. They can lie next to traces in other formats.
- A field with another name is an error, so that a typing mistake cannot go unnoticed. Errors name the line.
- A file that does not fit the layout is taken for this format if one of its first ten lines has `harness`, `agent` and `task`, or if the first one has two of them and an `action`, a `tool` or a `status`. A mistake in the first line is then an error, like one in any other line.

#### In Python

To read a trace yourself, for example to [build your own study](#build-a-study-from-your-own-records):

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

`evaluate()` breaks results down by every context field that differs among the fit and test trials, under `slices`. A drop on a new platform or runner is then not hidden by the average. A field that names trials or tasks, such as a session ID, a start time or an issue number, is no condition and is left out. Halbrand recognises one by its values: most fit trials have a value that no other group of related trials has. The same is true of a field that is the only one in `group_by`. Each value has the counts of right, wrong, silent and unlabelled trials, the outsiders named, and two flags:

- `seen_in_fit`: the model learned from trials with this value.
- `seen_in_calibration`: its limits were chosen on trials with this value.

A field with more than 20 values among the test trials is summed up under `wide_fields`, once for the values seen in the fit trials and once for all others. The report warns once for each field in which some test trials have a value that no fit trial had.

### Design settings

[Planning a Study](plan.md) explains what `plan()` does with these.

- **`claim`** is stated on every prediction and report. `runner` is not supported yet, and `enrolled_continuity` studies cannot run through `Study`.
- **`vary`** lists what you changed on purpose. `plan()` checks that every agent ran under every value, and warns if a factor was never recorded, never changed, or moved together with the agent.
- **`group_by`** defines related trials, `task_lineage` by default. A trial that does not record one of the fields has the value of the other trials of its block. Trials that agree on every listed field stay in one split, and uncertainty is measured across groups. Splits that you supply are checked against it too.
- **`seed` and `group_by`** cannot change once `plan()` has made the splits. Make a new study instead. A plan that fails makes no splits.
- **`[privacy] retention_days`** (90 by default) makes `plan()` warn once the study is older than that. Halbrand never deletes a study by itself.

Both `vary` and `group_by` can use any context field. Records passed to `write_context` may carry fields of your own, such as `action_limit`, as short text, numbers or true/false. They cannot have the name of a column. Other tables reject fields they do not know.

With `outside_candidate_test = true` (the default), a model may name agents only after calibration on outsiders. `max_outsider_naming_rate` is the largest share of calibration outsiders that may be given a known name. It applies to every model. [Protocol A](protocols.md#4-name-an-agent-only-when-calibration-supports-it) explains how the limits are chosen.

### Extraction settings

`[extract]` applies to the audit, training and evaluation alike. `vocabulary` lists the action names that the counts, order and path views use, so set it to the names in your own recordings. Halbrand stops with an error if the vocabulary matches none of the recorded events, and otherwise reports how many it leaves out. Changing any setting after training means training again.

[What each view measures](features.md) explains every number, and [lists all settings](features.md#settings) with their defaults. Settings under which a trial without events would count as evidence are errors, such as `min_path_actions = 0`.

## Browser Host (`@halbrand/browser`)

!!! warning "Experimental and unpublished"
    This package is not on npm. Build it from the repository to try it.

`@halbrand/browser` records a web page, sends the recording to your server, and extracts features in JavaScript. `crates/halbrand-wasm` compiles the replay and the feature extraction to WebAssembly for it. [Its README](https://github.com/myselfadityaranjan/halbrand/blob/main/packages/halbrand-browser/README.md) shows how to use it, step by step.

- It records clicks, key presses, pointer movement, scrolling and the action names you list: when each happened, how far it moved, and with what kind of device.
- It never records which key was pressed, text, clipboard contents, form values, screenshots, positions or addresses.
- It gives the same features as Python, to the last digit. A test compares both on 3,000 random recordings in all views.

### From device time to server time

A device cannot know when its events reach a server, so the recorder marks its times as `device_monotonic`. A study refuses them until the server has converted them. Convert each batch once, when it arrives, with `engine.toServerClock` in JavaScript or in Python:

```python
received_ms = (time.time() - trial_start) * 1000  # trial_start is time.time() at the start
events = hb.to_server_clock(
    batch["events"],
    device_offset_ms=received_ms - batch["sent_ms"],
    received_ms=received_ms,
)
```

- `batch` is what `sendBatches()` sent. `sent_ms` is the time on the page's clock at that moment.
- Both numbers count milliseconds from the start of the trial. `received_ms` is when the batch arrived, and `device_offset_ms` is what to add to a device time to get the server's. They may have a fraction, and are rounded to the nearest millisecond.
- The offset is an estimate. An event that would then lie after its own arrival is placed at its arrival, and one that would lie up to 1 second before the start of the trial is placed at the start. An event that lies even earlier is an error, because it does not belong to the trial.
- Each event keeps its device time in `device_ms`. Because of that, a batch can safely be sent again: the copies are recognised even if the offset was estimated anew, and the times between events do not depend on how a recording was sent.

### Lost events

Every batch says in `recorded_events` how many events its page has recorded so far. For each `stream_id`, take the highest of these numbers. Add them up, subtract the number of different events that you have stored, and store the result as `dropped_events` of the trial. This counts events that did not fit into the page's memory (`maxEvents`, 100,000 by default) and those that could not be sent before the page was closed. If no batch arrives after an event was recorded, its loss cannot be counted.

On a server, `BoundedIngestionQueue` in `halbrand-ithil` counts what it had to refuse for each trial.
