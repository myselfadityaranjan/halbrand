# Use Halbrand from Python

Python has a call for nearly every command. Each call returns its report as a dict, and most also store it in the folder of the study.

[Install Halbrand first](start.md#1-install-halbrand). The examples read the made-up traces that `halbrand demo --traces traces` writes.

<!-- run -->
```python
import halbrand as hb

study = hb.Study.from_traces("traces", "python.hb")
report = study.check()
print(report["answer"])
```

<!-- printed -->
```text
yes
```

The answer is `yes`, `no` or `cannot_tell`. [Is it the agent or the harness?](harness-check.md) explains what they mean. `print(hb.report_text("check", report))` prints the text that the command line shows. It does the same for `"import"`, `"plan"`, `"audit"`, `"fit"`, `"test"` and `"compare"`. For the overview of a study, use `print(study.report(as_markdown=True))`.

## Every command

`plan`, `audit`, `train` and `evaluate` are for a study that trains a model to name agents. [Recognise an agent](recognise.md) explains them in this order.

| In Python | On the command line | What you get |
| --- | --- | --- |
| `hb.import_traces(folder, out)` | `halbrand import` | [`ImportReport`](reports.md#importreport) |
| `study.check()` | `halbrand check` | [`CheckReport`](reports.md#checkreport) |
| `study.plan()` | `halbrand plan` | [`PlanReport`](reports.md#planreport) |
| `study.audit()` | `halbrand audit` | [`AuditReport`](reports.md#auditreport) |
| `study.train()` | `halbrand fit` | [`FitReport`](reports.md#fitreport) |
| `study.evaluate()` | `halbrand test` | [`EvaluationReport`](reports.md#evaluationreport) |
| `study.report()` | `halbrand report` | [`StudyReport`](reports.md#studyreport) |
| `study.withdraw(record, reason)` | `halbrand withdraw` | [`Withdrawal`](reports.md#withdrawal) |
| `study.delete_withdrawn()` | `halbrand withdraw --delete` | [`Deletion`](reports.md#deletion) |
| `hb.compare_runs("a.hb", "b.hb")` | `halbrand compare` | [`ComparisonReport`](reports.md#comparisonreport) |

`halbrand diff`, which compares two versions of an agent, has no call in Python. Run the command with `--json` and read [its fields](reports.md#halbrand-diff).

There are four ways to get a study:

- `hb.Study("study.hb")` opens one that is there.
- `hb.Study.from_traces("traces", "study.hb")` imports a folder of [traces](import.md).
- `hb.Study.from_toml("study.toml", "study.hb")` makes an empty one, for [your own records](data-contract.md#build-a-study-from-your-own-records).
- `hb.Study.synthetic("study.hb", preset="harness")` makes the study of `halbrand demo`. Without `preset`, you get `companion`, another of the [made-up studies](demos.md).

`help(hb)` lists every public name. `help(hb.Study)` shows an example, and `help(hb.Study.audit)` the arguments of one call.

If you press Ctrl-C, a call stops. If it was nearly done, its result can still be in the study. If another program is changing the same study, a call waits until that is done. After a second it says so through Python's `logging`, under the name `halbrand`.

You can use Halbrand in several threads or processes at once, such as those of `multiprocessing`. If you give a study to another process, it gets the path and opens the same folder. Each call uses all cores of the computer. To leave some for the other processes, set the environment variable [`RAYON_NUM_THREADS`](how-it-is-built.md#how-fast-it-is).

## Types for your editor

The reports have types in `halbrand.reports`. With them, an editor can complete the keys, and mypy can check them:

<!-- run -->
```python
from halbrand.reports import CheckReport


def pairs_to_watch(report: CheckReport) -> list[str]:
    pairs = report["comparisons"]
    return [" vs ".join(pair["agents"]) for pair in pairs if pair["answer"] == "yes"]


print(pairs_to_watch(report))
```

<!-- printed -->
```text
['twin-a vs twin-b']
```

## When something goes wrong

If Halbrand refuses something, the error is an `hb.HalbrandError`, which is also a `ValueError`. The message says what is wrong and what to do. Python's own errors stay as they are, such as `PermissionError` for a file that you may not open, or `TypeError` for a folder that is not a path.

<!-- run -->
```python
try:
    study.evaluate()
except hb.NotReadyError as error:
    print(error)
```

<!-- printed -->
```text
report/fit.json has not been written yet; run fit first
```

Catch one of these classes if your program should react to one kind of error only:

| Class | Meaning |
| --- | --- |
| `WrongTypeError` | An argument is of a type that cannot be used. It is also a `TypeError`. |
| `StudyNotFoundError` | The folder is not a study. It is also a `FileNotFoundError`. |
| `UnreadableStudyError` | A file of the study is missing, was changed by hand, or is of another version. |
| `NotReadyError` | Another command has to run first, or again. |
| `WithdrawnError` | The record was withdrawn, or the model was made from one that was. |
| `TracesError` | No study can be made from these traces. |
| `UnknownToolsError` | A `TracesError`: the traces use tools that Halbrand does not know. |
| `InternalError` | Halbrand has a bug. Please report it. |

## Features for a model of your own

`hb.extract_features` returns the numbers that Halbrand's own models read. With the agent and the [part](concepts.md#part) of each run, they are all that another library needs:

<!-- run -->
```python
from collections import defaultdict

study.plan()
steps = defaultdict(list)
for step in study.bundle.read_observations():
    steps[step["trial_id"]].append(step)

[table] = hb.extract_features(
    [{"trial_id": run, "observations": found} for run, found in steps.items()],
    views=["counts_v1"],
    cutoffs_ms=[10],
    options=study.bundle.read_study_config()["extract"],
)

agent = {row["trial_id"]: row["target"] for row in study.bundle.read_labels()}
part = {row["trial_id"]: row["role"] for row in study.bundle.read_splits()}
rows = [row for row in table["rows"] if part[row["trial_id"]] == "fit"]
x = [row["values"] for row in rows]
y = [agent[row["trial_id"]] for row in rows]
print(len(x), "runs with", len(table["feature_names"]), "features")
```

<!-- printed -->
```text
256 runs with 7 features
```

- `table["feature_names"]` names the columns. [What each view measures](features.md) explains them.
- An imported study counts steps, so `cutoffs_ms=[10]` means the first 10 steps here.
- Look at the runs of the part `test` once, at the very end. Only `study.evaluate()` keeps count of how often that happened.

## Single calculations

These functions work on plain values, without a study. `help` shows an example of each, such as `help(hb.grouped_interval)`.

| Function | What it is for |
| --- | --- |
| `grouped_interval` | How far a success rate can be off, if some runs are related, such as those on one task |
| `clopper_pearson_ci` | The same, if no two runs are related |
| `zero_error_upper_bound` | How high the error rate can be if you saw no error at all |
| `grouped_bootstrap_ci` | How far a ratio of two sums can be off, such as the cost of each solved task. With few groups, it is more than this says. |
| `brier_calibration` | Whether something happens as often as the probabilities of a model say |
| `extract_features` | [The numbers that a model reads](#features-for-a-model-of-your-own) |
| `replay_and_extract_batch` | The same for one view and one cutoff, with the events behind each number |
| `descriptor_for_view` | The names, units and meanings of [the numbers of a view](features.md) |
| `to_server_clock` | Turns the times of a [web page](browser.md#times-of-the-device) into times of your server |
| `analyze_coverage` | Which runs are missing until every agent did every task in every harness |
| `assign_grouped_splits` | Shares runs out between the [parts](concepts.md#part) of a study, and keeps related ones together |
| `verify_disjoint_splits` | Checks that no group of related runs is in two parts |
| `validate_assignments` | Checks [rows of `assignments.parquet`](data-contract.md#assignmentsparquet) before you write them |
| `validate_labels` | The same for the names of the agents, in `labels.parquet` |
| `parse_study_toml` | What a [`study.toml`](settings.md) says, with every setting that it leaves out |
| `compute_frontier` | How many outsiders any rule has to name by mistake to get 0, 1, 2 or more tasks right. This is [the audit](feasibility.md) for a table of your own. |
| `zero_budget_intersection` | Which tasks a rule can get right without naming any outsider |
| `empirical_ceiling` | How many runs the best rule names right if it has to name them all |
| `profile_threshold_gap` | Whether [another threshold](continuity.md#would-another-threshold-help) can help to recognise a person |

## Train in one harness and test in another

`plan` puts whole tasks into the parts of a study, with all of their runs. To keep one harness for the test, leave its runs out of every other part, and leave the other harness out of the test:

<!-- run -->
```python
harness = {row["trial_id"]: row["runner"] for row in study.bundle.read_context()}
splits = study.bundle.read_splits()
for row in splits:
    held_out = harness[row["trial_id"]] == "terminal"
    if held_out != (row["role"] in ("test", "outsider_test")):
        row["excluded_reason"] = "belongs to the other harness"
study.bundle.write_splits(splits)

study.train()
print(hb.report_text("test", study.evaluate()))
```

<!-- printed -->
```text
...
  On runner = terminal, unlike every trial it learned from: 12 right, 9 wrong, 27 silent
...
```

The model named the agent of 12 runs correctly in a harness that it had never seen, and gave 9 wrong names. A later `plan` does not change splits that you wrote yourself.

## Python ML plug-ins

Install the optional ML extras (`pip install "halbrand[ml]"`) to train non-linear Python estimators (`GradientBoostedPlugin`, `MlpPlugin`, `ContrastiveMetricPlugin`, or your own `EstimatorPlugin`) through `study.train_plugin(...)` and score them once on the sealed test split through `study.evaluate_plugin(...)`. Every plug-in serializes strictly as JSON metadata plus NumPy `.npz` numeric arrays (`allow_pickle=False`, never `pickle`), inheriting Halbrand's split isolation, column-order checks, SHA-256 verification, withdrawal lineage, and sealed-test counter.

<!-- not run: requires optional halbrand[ml] extras -->
```python
from halbrand.plugins import ContrastiveMetricPlugin

plugin = ContrastiveMetricPlugin(name="contrastive", embed_dim=16)
trained = study.train_plugin(
    plugin,
    views=["order_v1", "rhythm_v1", "trajectory_v1"],
    cutoff=800,
    ood_method="class_mahalanobis",
)
evaluated = study.evaluate_plugin("contrastive")
```
