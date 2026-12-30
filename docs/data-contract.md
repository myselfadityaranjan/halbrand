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
- **Test set.** Every `evaluate()` is logged under `test_set_openings`. Reports say how often the test set was opened, and warn if it was already used to score a different model.

### Withdrawing a trial or participant

```bash
halbrand withdraw run-01.hb PARTICIPANT_OR_TRIAL_ID --reason "consent withdrawn"
```

This takes effect at once:

- Models, gates and reports that used the records are blocked. That includes calibration and selection trials, not only the ones a model was fitted on.
- Later steps leave the withdrawn trials out, so training again gives a usable model. Their blocks stay in the audit as incomplete.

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

`halbrand import` makes a study from a folder of OpenHands traces (message lists or raw event logs) and mini-swe-agent v1 trajectories. The format of each file is detected:

```sh
halbrand import traces/ --out study.hb
```

- Runs made with [Harbor](https://github.com/harbor-framework/harbor) need `--layout harbor`, as described below.
- By default, files are expected at `harness/agent/task.json`. For anything else, say where the names are, for example `--layout "{agent}_on_{harness}/{task}.traj.json"`. `*` stands for any text within one name.
- If agents ran a task more than once, `{run}` in the layout says what tells the runs apart, for example `--layout "{harness}/{agent}/run-{run}/{task}.json"`. All of them are kept.
- Every agent is expected on every task, under each harness it was used with. A missing or unreadable trace stays in the study as a failed run, and the command names examples.
- The version of the harness is stored for each run if the trace or a `{version}` in the layout says it. The command warns if a harness did not run in one version for all agents.
- Links are followed and hidden files are skipped. A folder that cannot be opened stops the import, because its runs would be missing without a trace.
- `--outsider NAME` keeps an agent for testing unknown agents only.
- Files that are not traces are ignored, and the command names some of them.
- The study is written in one go: if the command is stopped, nothing is left behind. It never writes into a folder that holds files.

#### Runs made with Harbor

Harbor runs many harnesses and writes one log format for all of them. Point the command at its jobs folder:

```sh
halbrand import jobs/ --layout harbor --out study.hb
```

- mini-swe-agent, OpenHands SDK, OpenCode and OpenCode 2 can be read. Each has its own tool names, so other harnesses are refused by name instead of being guessed at.
- The harness, model and task come from each trial's `result.json`.
- A run counts as failed if the container, the API or Harbor itself cut it short. A run that hit a limit or timed out is kept, because that was the agent's doing.
- Repeated runs of a task are numbered in the order of their folders, and all of them are kept.
- A trial without a usable `result.json` cannot be placed in the study, so the command counts these and names one.
- The logs must be ATIF version 1, which Harbor writes by default until April 2027. After that, run it with `--atif-version 1`.
- What a subagent did is not in the log, only that it was started.

The mapping follows the source code of Harbor 0.32.0 and of each harness. It has not met logs from real Harbor runs yet.

#### In Python

To build a study yourself, read each trace directly:

```python
from pathlib import Path
from halbrand.adapters import read_trace, to_observations

actions = read_trace(Path("trace.json").read_text())
events = to_observations("task-1/openhands", actions.shared)
```

- `actions.tools` uses the harness's own tool names. `actions.shared` uses `read`, `search`, `edit`, `run`, `test` and `other`, so that harnesses can be compared.
- A shell command that does several things counts as the first of `test`, `edit`, `run`, `search`, `read` that it does.
- Importers keep the type and order of actions, and never text, code, paths or commands.
- Published traces say which model ran, but you have not verified it. `halbrand import` labels them `self_declared`. If you write the labels yourself, set `source = "self_declared"` and pass `allow_self_declared=True` to `write_labels`. `plan()` then warns about them.
- A trace that does not say what the agent did is refused. The published OpenHands run for Claude Opus 4.5 is one: it records every action as `Action: unknown`.

### Trials that went wrong

Keep every planned trial in `assignments.parquet`, whatever happened to it. Set `terminal_status` if it did not finish. If the recorder lost events, for example because its queue was full, set `dropped_events` to the number lost. Such trials stay in every total, but they are not trained on and never named.

### Results by condition

`evaluate()` breaks results down by every context field that differs between test trials, under `slices`. Each value says whether the model saw it in training, so a drop on a new platform or runner is not hidden by the average.

### Design settings

- **`claim`** is stated on every prediction and report. `runner` is not supported yet, and `enrolled_continuity` studies cannot run through `Study`.
- **`vary`** lists what you changed on purpose. `plan()` checks that every agent ran under every value, and warns if a factor was never recorded, never changed, or moved together with the agent.
- **`group_by`** defines related trials, `task_lineage` by default. Trials that agree on every listed field stay in one split, and uncertainty is measured across groups. Splits that you supply are checked against it too.
- **`seed` and `group_by`** cannot change once `plan()` has made the splits. Make a new study instead.
- **`[privacy] retention_days`** (90 by default) makes `plan()` warn once the study is older than that. Halbrand never deletes a study by itself.

Both `vary` and `group_by` can use any context field. Records passed to `write_context` may carry fields of your own, such as `action_limit`, as short text, numbers or true/false. Other tables reject fields they do not know.

With `outside_candidate_test = true` (the default), a model may name agents only after calibration on outsiders. `max_outsider_naming_rate` is the largest share of calibration outsiders that may be given a known name.

### Extraction settings

`[extract]` applies to the audit, training and evaluation alike. `vocabulary` lists the action names that the counts, order and path views use, so set it to the names in your own recordings. Halbrand stops with an error if the vocabulary matches none of the recorded events, and otherwise reports how many it leaves out. Changing any setting after training means training again.

Optional fields: `bit_target_kind`, `min_timing_pairs`, `min_path_actions`, `scroll_burst_pause_ms`, `allowed_typing_modes` and `allowed_pointer_modes`.

## Browser Host (`@halbrand/browser`)

!!! warning "Experimental and unpublished"
    This package is not on npm. Build it from the repository to try it.

`crates/halbrand-wasm` compiles `halbrand-anor`, `halbrand-ithil`, and `halbrand-gil` directly to WebAssembly via `wasm-bindgen`. `@halbrand/browser` wraps these bindings in a TypeScript SDK. `HalbrandBrowserEngine.load()` loads them, and `BrowserSessionCollector` records events:

- Records only the action names you list, relative pointer and scroll movement, privacy boundaries, and times.
- Never collects typed text, keys, clipboard contents, form values, screenshots, or URLs.
- Marks times as `device_monotonic`, because a device cannot know when its events reach a server. A study refuses them until the server converts them with `toServerClock`.
- Checked for identical output against the Python/Rust PyO3 host on the `west_gate` fixture suite across `counts_v1`, `counts_bit_v1`, `order_v1`, and `timing_v1`.
