# Settings of a study

Every study has a file `study.toml`. It says which agents are compared, what a model may see of a run, and when it may name an agent. This page lists every setting.

`halbrand import` writes the file for you. You only write one yourself for a [study from your own records](data-contract.md#build-a-study-from-your-own-records).

## An example

This file has every setting that a study needs, and a few more:

```toml title="study.toml"
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["agent-01", "agent-02", "agent-03"]
vary = ["runner"]
views = ["counts_v1", "order_v1"]
cutoffs_ms = [5000, 20000]
primary = "order_v1@20000"

[extract]
vocabulary = ["read", "search", "edit", "run", "test", "other"]

[audit]
min_complete_blocks = 20
max_outside_names = 2
```

Make an empty study from it:

<!-- run -->
```sh
halbrand new study.toml --out my-study.hb
```

<!-- printed -->
```text
Created an empty study in my-study.hb
...
```

A setting that Halbrand does not know is an error, so a misspelled one is never ignored. An error names the setting, and the line if the file cannot be read. It never repeats the value, because that could be private.

## Change a setting

Edit `study.toml` in the folder of the study, then run `halbrand plan` again. Until you do, `check`, `audit`, `fit` and `test` refuse to run.

- If a model was trained before, the change can make it out of date. `halbrand report` then leaves out the old test result and names the setting that changed.
- `seed` and `group_by` decide which tasks go into which part of the study. They cannot change after the first plan. Make a new study instead.

## The study

| Setting | Type | Default | Allowed values | What it does |
| --- | --- | --- | --- | --- |
| `version` | whole number | required | `1` | The version of this file format. |
| `recipe` | text | required | `agent` | What the study asks. `agent` asks which agent made a run. |
| `claim` | text | required | `model_family` or `model_release` | What a name in `candidates` stands for: a family of models, or one exact release. Reports repeat it. It changes no number. |
| `candidates` | list of texts | required | at least 2 names | The agents that you compare. Any other agent in the study is an outsider, which is used to test whether a model stays silent about agents that it should not name. |
| `vary` | list of texts | `[]` | names of context fields | What you changed on purpose between runs, such as `runner`, the harness. The plan warns if an agent has no run under one of the values. |
| `group_by` | list of texts | `[]` | names of context fields | Which runs belong together, for example those of one repository. Related runs stay in one part of the study and count as one. An empty list groups the runs of each task. |
| `views` | list of texts | required | at least 1 of the [views](features.md) | What a model may see of a run. |
| `cutoffs_ms` | list of whole numbers | `[]` | above 0 | The times after the start of a run at which the recording is cut off, in milliseconds. A study needs either this or `cutoffs_steps`. |
| `cutoffs_steps` | list of whole numbers | `[]` | above 0 | The same in steps, for [traces without times](#traces-without-times). |
| `primary` | text | required | a view, `@` and a cutoff | The view and the cutoff that `halbrand fit` trains with. Both must be in the lists above. |
| `outside_candidate_test` | true or false | `true` | `true` or `false` | Whether a model must be tried on outsiders before it may name anyone. With `false`, the study says nothing about outsiders. |
| `seed` | whole number | `111` | 0 to 9223372036854775807 | Decides everything that is left to chance, such as which task goes into which part. The same seed gives the same results. |

Each name in a list is one line of at most 256 characters, and some of them must be visible. A list cannot have the same name twice.

## `[extract]`: what the views count

[What each view measures](features.md) explains how the views use these.

| Setting | Type | Default | Allowed values | What it does |
| --- | --- | --- | --- | --- |
| `vocabulary` | list of texts | `["read","open","point","scroll","wait"]` | at least 1 name | The action names that the counts, order and path views give a column. No name can contain a `/`. It is an error if no recorded event has one of these names. |
| `bit_target_kind` | text | `"read"` | a name | The action that `counts_bit_v1` looks for in second place. |
| `min_timing_pairs` | whole number | `2` | at least 1 | Fewest times between events that `timing_v1` and `typing_v1` need. |
| `min_path_actions` | whole number | `2` | at least 1 | Fewest actions, not counting `point`, that `path_v1` needs. |
| `scroll_burst_pause_ms` | whole number | `500` | at least 0 | Longest pause between two scrolls of one burst, in milliseconds. |
| `allowed_typing_modes` | list of texts | `["mouse_keyboard"]` | at least 1 of `mouse_keyboard`, `touch`, `pen`, `assisted`, `programmatic` and `unknown` | Input modes that `typing_v1` accepts. |
| `allowed_pointer_modes` | list of texts | `["mouse_keyboard","programmatic"]` | at least 1 of `mouse_keyboard`, `touch`, `pen`, `assisted`, `programmatic` and `unknown` | Input modes that `pointer_v1` accepts. |

A name of an action has 1 to 48 characters: ASCII letters, digits, `-`, `_` or `.`.

## `[audit]`: what the audit asks

[The audit](feasibility.md) explains the question. The options of [`halbrand audit`](commands.md#halbrand-audit) replace the first three for one call.

| Setting | Type | Default | Allowed values | What it does |
| --- | --- | --- | --- | --- |
| `min_complete_blocks` | whole number | `1` | at least 1 | Blocks in which every run of a listed agent must get its right name. |
| `max_known_errors` | whole number | `0` | at least 0 | Runs of listed agents that may be given a wrong name. |
| `max_outside_names` | whole number | `0` | at least 0 | Outsiders that may be given a name. |
| `solver_width_cap` | whole number | `16` | 0 to 20 | Tables up to this wide are solved by trying every combination, and wider ones by a search. |
| `solver_work_limit` | whole number | `5000000000` | at least 0 | Steps of work for one table. The same limit gives the same answer on every computer. |
| `solver_time_limit_s` | whole number | `60` | at least 0 | Longest time for one table, in seconds, in case a computer is very slow. |

## `[gate]`: when a model may name an agent

| Setting | Type | Default | Allowed values | What it does |
| --- | --- | --- | --- | --- |
| `max_outsider_naming_rate` | number | `0.1` | 0 to 1 | Largest share of the outsiders for calibration that a model may give a name. If every choice of limits names more, the model stays silent. |

## `[privacy]`: what is kept

| Setting | Type | Default | Allowed values | What it does |
| --- | --- | --- | --- | --- |
| `retention_days` | whole number | `90` | at least 0 | The plan warns once the study is older than this. Halbrand never deletes a study by itself. |
| `allow_network_features` | true or false | `false` | `false` | Halbrand uses no features of the network, so this cannot be turned on. |
| `forbid_raw_content` | true or false | `true` | `true` | A study never contains messages, code or the arguments of commands, so this cannot be turned off. |

## Traces without times

Many traces record the order of actions, but not when they happened. For these, use steps:

- Write `cutoffs_steps = [5, 10, 20]` instead of `cutoffs_ms`.
- Give both time fields of an event the number of its step, and set `clock_domain` to `step_order`.

A study cannot mix steps and times. The views `timing_v1`, `scroll_v1` and `typing_v1` measure time, so a study in steps refuses them.

## Settings that no command uses

The file can also have a section `[continuity]`, with `recipe` and `claim` set to `enrolled_continuity`. No command can run such a study. [Is it still the same person?](continuity.md) shows what you can use from Python instead.

| Setting | Type | Default | Allowed values | What it does |
| --- | --- | --- | --- | --- |
| `min_samples` | whole number | `3` | at least 1 | Fewest values that a feature needs in a session before it counts. |
| `min_feature_overlap` | whole number | `1` | at least 1 | Fewest features that a session and a profile must have in common. |
| `dev_false_match_limit` | number | `0.05` | 0 to 1 | Largest share of strangers that the chosen threshold may let in. |

`claim` knows two more values that no study can use, `operator_mode` and `runner`.
