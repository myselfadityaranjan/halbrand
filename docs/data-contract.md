# Files of a study

A study is a folder with your runs, your settings and every report. This page says how to fill one with your own records, what each file contains, how Halbrand protects the files, and how to delete the records of a person.

If you have traces of agents, start with [Import your traces](import.md) instead. The import fills all the tables for you.

## What is in the folder

```text
my-study.hb/
├── manifest.json           # What the study is, and the checksum of every other file
├── study.toml              # Your settings
├── assignments.parquet     # One row for each planned run, also for those that failed
├── observations.parquet    # What the agents did: types and times of actions, no content
├── context.parquet         # The conditions of each run, such as the task and the harness
├── labels.parquet          # Which agent each run is from
├── splits.parquet          # Which runs are for training and which for the test
├── outcomes.parquet        # Optional: what each run achieved and cost
├── withdrawal_ledger.json  # What each model and report was made from, and what was withdrawn
├── model/                  # Trained models
├── report/                 # The report of each command
├── .lock                   # Lets only one program write at a time
└── .pending/               # Files of a change that is not finished
```

The files are Parquet, JSON and TOML, so many other programs can read them. Opening a study never runs code from it. Studies that v0.1.0 made have an older format, and Halbrand refuses them. Make them again from your own records.

The files call a run a **trial** and a harness a **runner**.

[Settings of a study](settings.md) describes `study.toml`, and [Reports as JSON](reports.md) the files in `report/`.

## Build a study from your own records

Do this if `halbrand import` cannot read your recordings, or if they have times that matter. You need the text of a `study.toml` and four tables: assignments, observations, context and labels. This example is complete. Replace `runs` by your own records.

<!-- run -->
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
  coin toss. Below 50%, it swaps the two. It sees only the type, order and number of the actions
  in the first 5000 ms. Each number is a mean; the JSON report (--json on the command line) has it
  for each harness.
- If some tasks are related, such as tasks from one repository, the answers are too sure. Name
  their groups then, with `{group}` in the layout of an import or with `group_by` in study.toml.
- The harness alone: runs of one agent in two harnesses are told apart 100% of the time.
```

- Each `write_` method replaces its whole table and returns the number of rows. It takes any iterable of dicts, so a generator works and you need not keep all events in memory.
- Every row is checked before anything is stored. An error names the row, the run and the field, for example `observation 2: occurred_ms must be a whole number (trial 'task-0/agent-a/terminal')`. It never repeats the value, because that could be private.
- A field that a table does not have is an error, so that you notice a typing mistake. Only the context table takes fields of your own.
- You can write the tables in any order.

Keep every planned run in `assignments.parquet`, whatever happened to it. If a run did not finish, say so in `terminal_status`. If the recorder lost events, write their number into `dropped_events`. Such runs count in every total, but no model learns from them or names them.

## Tables and columns

A column marked "required" must be there in every row. For the others, the table says what is stored if you leave them out. "Empty" means that the value is not known.

- An **id** has 1 to 64 ASCII letters, digits, `-`, `_`, `/` or `.`.
- A **text** is one line of at most 256 characters.
- A **whole number** can also be a float without a fraction, such as `225.0`. Text, true/false and `225.9` are refused.
- A **number** must be finite. A whole number is refused if it has more digits than a 64-bit float can keep, such as 2^53 + 1.

### `assignments.parquet`

One row for each run that you planned, whatever became of it.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | Names the run. All other tables use this name. |
| `block_id` | id | required | Runs that should be compared with each other share a block. This is usually the task. |
| `planned_role` | one of `known`, `outsider`, `enrolled`, `nonmate` | required | `known` for the agents in `candidates`, and `outsider` for agents that a model must not name. No command uses the other two. They are for comparing the sessions of one person. |
| `source_revision` | text | `v1` | Which version of your recordings the run came from. For your own use. |
| `started_ms` | whole number, ms | 0 | When the run started, on any clock you like. For your own use. |
| `terminal_status` | one of `completed`, `timed_out`, `interrupted`, `failed`, `no_action` | `completed` | How the run ended. Only completed runs are used for training. |
| `reason` | text | empty | Why it ended that way. |
| `participant_id` | id | empty | Whose run it was, so that a person can withdraw all of their runs at once. No feature uses it. |
| `dropped_events` | whole number | 0 | How many events the recorder lost. |

### `observations.parquet`

One row for each thing that an agent did. Never put text, code, paths, commands or addresses into this table. Most of them are refused, because the names here cannot have spaces or `/`.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | The run. |
| `stream_id` | id without `/` | `main` | Tells apart recorders that count their events separately. |
| `seq` | whole number | required | The place of the event in its stream, counted from 0. A missing number means that an event was lost. |
| `event_kind` | id of at most 48 characters, without `/` | required | The type of the action, such as `read`. List the types that you use under [`vocabulary`](settings.md#extract-what-the-views-count) in `study.toml`. |
| `occurred_ms` | whole number, ms | required | When it happened, counted from the start of the run. |
| `available_ms` | whole number, ms | required | When your service knew about it, on the same scale and not before `occurred_ms`. The cutoffs are compared with this time. If you do not know it, repeat `occurred_ms`. |
| `device_ms` | whole number, ms | empty | When it happened on the clock of the device. [`to_server_clock`](browser.md#times-of-the-device) fills it in. It goes with `mapped_cross_clock` only. |
| `clock_domain` | one of `service_availability`, `mapped_cross_clock`, `step_order`, `device_monotonic` | what `study.toml` needs | Where the times come from. `service_availability` is for times of your server, with `cutoffs_ms`. `step_order` is for [traces without times](settings.md#traces-without-times), and `mapped_cross_clock` for times of a device that were converted to those of the server. A study refuses `device_monotonic`, because such times cannot be compared with a cutoff. |
| `unit` | one of `count`, `milliseconds`, `ratio`, `dimensionless`, `boolean_flag`, `pixels`, `scroll_delta` | `count` | The unit of `value`. |
| `value` | number | empty | A measurement that belongs to the event. For `scroll` events, how far. |
| `dx` | number, pixels | empty | For `pointer_move` events, how far to the right. |
| `dy` | number, pixels | empty | For `pointer_move` events, how far down. |
| `segment_id` | whole number | 0 | Goes up when recording starts again. Events of two segments never count as neighbours. |
| `input_mode` | one of `mouse_keyboard`, `touch`, `pen`, `assisted`, `programmatic`, `unknown` | `programmatic` | How the input was made. |
| `quality_flags` | list of `privacy_boundary`, `privacy_interruption`, `collection_gap`, `segment_reset`, `automated_insert`, `composition_span` | empty list | What the recorder noted. |
| `revision` | whole number from 1 | 1 | If an event is sent again with a correction, the highest number counts. |

The first four quality flags say that the event does not follow directly on the one before it:

- `privacy_boundary`: something was left out for privacy.
- `privacy_interruption`: recording was paused for privacy.
- `collection_gap`: the recorder was not running.
- `segment_reset`: the recorder started a new segment.

The other two mark a `key_press` that does not measure typing: `automated_insert` was made by a program, and `composition_span` through an input method. The file stores the list as JSON in the column `quality_flags_json`.

The same event may be there twice, because recorders send some again. [The two clocks](concepts.md#the-two-clocks) says how that is sorted out.

### `context.parquet`

At most one row for each run: the conditions under which it was made. No feature uses them. They serve to group runs and to compare them.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | The run. |
| `task_lineage` | text | required | The task, or the family of tasks that come from one source. Runs with the same lineage stay in one part of the study. |
| `application_family` | text | `default` | The kind of application or project. |
| `runner` | text | required | The harness. |
| `input_mode` | one of `mouse_keyboard`, `touch`, `pen`, `assisted`, `programmatic`, `unknown` | `programmatic` | How the agent gave its input. |
| `condition` | text | `default` | Which variant of the experiment this was. |
| `platform` | text | no text | The operating system or device. |
| `protocol` | text | no text | The procedure that was followed. |
| `source_granularity` | one of `event_stream`, `summary_only` | `event_stream` | `summary_only` if the order of the events is not known. Views that need the order cannot use such a run. |

You can add fields of your own, such as `action_limit`. They cannot have the name of a column. Each is a text of at most 128 characters, a whole number of at most 64 bits, a number, true/false or nothing. The settings [`vary` and `group_by`](settings.md#the-study) can name them. The file stores them together as JSON in the column `factors_json`.

One of these fields has a meaning: `harness_version` is the version of the harness. Fill it in if you know it. `halbrand check` then notices if a difference between two agents could be one between [two versions of a harness](harness-check.md#versions-of-a-harness).

### `labels.parquet`

Which agent each run is from. Label outsiders too. Halbrand can then check that the test uses agents that the model has not met.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | The run. |
| `interval_start_ms` | whole number, ms | 0 | The start of the part of the run that the label is about. For your own use. |
| `interval_end_ms` | whole number, ms | 0 | The end of that part, not before its start. For your own use. |
| `target` | text | required | The agent. For known runs, one of `candidates` in `study.toml`. |
| `source` | one of `verified_lab`, `self_declared`, `inferred` | `verified_lab` | How you know. `self_declared` means that the trace or the agent says so, and `write_labels` takes it only with `allow_self_declared=True`. `inferred` needs `allow_inferred=True`. `plan` warns about both. |
| `confidence` | number from 0 to 1 | 1 | How sure you are. `plan` warns about labels below 1, because they count as much as the others. |
| `segment_id` | whole number | empty | The segment that the label is about. For your own use. |

A run can have several labels, one for each part of it, but all of them must name the same agent.

### `splits.parquet`

Which command may use which run. `plan` writes this table. Write it yourself only if you want to divide the tasks in [your own way](python.md#train-in-one-harness-and-test-in-another).

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | The run. |
| `group_id` | text of any length | required | Runs of one group are related and must have the same role. |
| `role` | one of `fit`, `selection`, `calibration`, `test`, `outsider_dev`, `outsider_calibration`, `outsider_test` | required | The [part](reports.md#splitrole) that the run is in. |
| `excluded_reason` | text | empty | If there is one, no command uses the run. The report of the test says how many runs were left out of it. |

### `outcomes.parquet`

What each run achieved and cost. This table is optional and has at most one row for each run. If it is there, `halbrand check` also asks whether the gap between the scores of two agents depends on the harness. `halbrand diff` compares the scores and the costs of two versions.

| Column | Type | If left out | Meaning |
| --- | --- | --- | --- |
| `trial_id` | id | required | The run. |
| `score` | number | empty | The score of the benchmark, where more is better. |
| `solved` | true/false | empty | Whether the task was solved. |
| `cost_usd` | number, US dollars | empty | What the run cost. Not negative. |

`check` takes `score`, or `solved` as 1 or 0 if more runs have that. It warns if some runs have only the other one. A score counts however its run ended. So leave it out if [something other than the agent](import.md#runs-that-something-else-ended) ended the run, such as an outage.

### `manifest.json`

Halbrand writes this file, and `RunBundle.read_manifest()` returns it.

| Field | Meaning |
| --- | --- |
| `schema_version` | The version of the file format, which is 2 |
| `study_revision`, `owner`, `scope` | What `RunBundle.init` was given |
| `created_at` | When the study was created, in UTC |
| `retention_days`, `seed` | From the `study.toml` that the last `plan` accepted |
| `study_sha256` | The checksum of that `study.toml` |
| `artifact_checksums` | The checksum of every other file |
| `input_snapshot_sha256` | One checksum over those of all tables |
| `splits_made_with` | The settings that divided the tasks into parts, or nothing if you did that |
| `checked_before_split` | Whether `check` ran before the tasks were divided, and so has seen those of the test |
| `imported_with` | For an imported study: the version of Halbrand, the layout, the rules from your file for `--tools`, and how many warnings the import gave |
| `test_set_openings` | Every look at the test runs: when, and with which models. The first one lists the runs |
| `changes` | How often the study was changed |
| `written_by` | The version of Halbrand that wrote each model and report |
| `extractor_versions` | The versions of Halbrand and its feature extraction that created the study |
| `allowed_outputs`, `view_descriptors` | Kept for older programs |

## What is checked when a file is read

- **Checksums.** `manifest.json` has a SHA-256 checksum of every other file, and each of them is compared with it. This finds damage, changes by hand and mixed-up files. It does not stop a person who also changes the manifest.
- **Rows.** Every command checks the values by the same rules as when you write them. An error names the file, the row and the field. `RunBundle` still returns such a row, so that you can correct it and write the table again.
- **Runs.** A command stops if a row names no run, or one that is not in `assignments.parquet`. It also stops if a run has labels for two agents, or two rows of assignments, context, splits or outcomes. `plan`, `check` and `audit` warn about completed runs without events, and about streams whose `seq` does not start at 0.
- **Sizes.** A small file can claim to contain any amount of data. So there are limits: 10 million observations, 1 million rows in any other table, 64 KiB for one text, 2 GiB for a table, 256 MiB for a JSON file and 1 MiB for `study.toml`. [More limits](#more-limits) are below. Halbrand does not write more than it reads.
- **Models.** `halbrand test` refuses a model file that was changed since the training. If someone trains again while it runs, it stores nothing and says so.

You can edit `study.toml` by hand. [Change a setting](settings.md#change-a-setting) says what to do after that.

### More limits

You only reach these with very large studies, or with files that were made to need much memory:

| What | Limit |
| --- | --- |
| All texts of `observations.parquet` together | 2 GiB. A text counts for every row that has it |
| All texts of any other table together | 512 MiB, counted in the same way |
| All fields of your own in `context.parquet` together | 2 million |
| A JSON file | 10 million values in 2 million lists and objects |
| `withdrawal_ledger.json` | 10 million values in 4 million lists and objects |
| `manifest.json` | 64 MiB, and 1 million values in 10,000 lists and objects |

A study that reaches one of these limits can take 5 GB of memory.

## What happens when a file is written

- **All or nothing.** If a program is stopped while it writes, or the disk is full, the study is still the one from before. The next change cleans up what was left.
- **One at a time.** Programs that write at the same time wait for each other. After a second, a program that waits says so, and Ctrl-C stops it. Some network drives have no locks. There, write from one program at a time.
- **Files in use.** On Windows, another program can keep an old file from being replaced. You then get an error that names the file. The change is stored, and Halbrand reads the new version. Close that program and do the same again to remove the old file.
- **Links.** Halbrand never changes a file through a link, because a study that someone sends you could then change your own files. A change stops if a file or folder that it has to write is a link, and names it. Reading through a link works.
- **The manifest and the ledger.** `RunBundle` can write them back after you changed them. It refuses a manifest if the study has changed in between, if an earlier look at the test runs is missing, or if a checksum does not match. It refuses a ledger that lacks a stored entry or changes one.

## Withdrawing a trial or participant

If a person takes back their consent, or a recording must not be used, withdraw it by the id of the run or of the participant:

<!-- not run: the names stand for your own -->
```sh
halbrand withdraw my-study.hb PARTICIPANT_OR_TRIAL_ID --reason "consent withdrawn"
```

This takes effect at once:

- Every model and report that used the runs is blocked, also if it only used them to choose a model or to set its limits.
- Later commands leave the runs out, so you can train again. Their blocks count as incomplete, unless the same agent has another usable run there.
- The runs stay withdrawn, and so does every run that you add later for a person who withdrew.

A damaged or missing table does not stop a withdrawal. The command names the tables that it could not read. If `assignments.parquet` is one of them, Halbrand may not know every run of a participant. Then repair the table and withdraw the participant again. If no table that can be read knows the id, the command fails.

The data is still on the disk. To delete it, add `--delete`. This needs all tables, because it takes the rows out of them:

<!-- not run: the names stand for your own -->
```sh
halbrand withdraw my-study.hb PARTICIPANT_OR_TRIAL_ID --reason "consent withdrawn" --delete
```

This permanently removes the observations, context, labels and outcomes of the withdrawn runs, and every model and report that was made from them. If another program has one of these files open, the command can fail and name the file. Close that program and run the command again, because the data can still be on the disk until then. Copies that you made elsewhere are not affected.

Some things stay, and the command lists them:

- `assignments.parquet` keeps the id, block, role and source revision of each run, so that its block still counts as incomplete. The participant, the start time and the reason are gone.
- `splits.parquet` keeps the group and the role of each run.
- `manifest.json` keeps the ids of the runs that were in the first test.
- `withdrawal_ledger.json` keeps every withdrawn id, so that nobody adds the data again. It drops the reasons, because they can contain a name or an address, and the links between runs and participants.

If only one person withdrew, everyone can see whose runs were withdrawn. So use ids for participants that say nothing about the person.
