# Using Halbrand from Python

Every step of a study is a call in Python. Each step returns its report as a dict, and stores the same report in the folder of the study.

```python
import halbrand as hb

study = hb.Study.from_traces("traces", "study.hb")
report = study.check()
print(report["answer"])
print(hb.report_text("check", report))
```

`report["answer"]` is `"yes"`, `"no"` or `"cannot_tell"`. [Is it the agent or the harness?](harness-check.md) explains what they mean. `report_text` gives the text that the command line prints.

## Steps

| In Python | On the command line | What you get | File in `report/` |
| --- | --- | --- | --- |
| `hb.import_traces(folder, out)` | `halbrand import` | `ImportReport` | `import.json` |
| `study.plan()` | `halbrand plan` | `PlanReport` | `plan.json` |
| `study.check()` | `halbrand check` | `CheckReport` | `check.json` |
| `study.audit()` | `halbrand audit` | `AuditReport` | `audit.json` |
| `study.train()` | `halbrand fit` | `FitReport` | `fit.json` |
| `study.evaluate()` | `halbrand test` | `EvaluationReport` | `evaluation.json` |
| `study.report()` | `halbrand report` | `StudyReport` | |
| `study.withdraw(record, reason)` | `halbrand withdraw` | `Withdrawal` | |
| `hb.compare_runs(a, b)` | `halbrand compare` | `ComparisonReport` | |

`hb.Study("study.hb")` opens a study that is already there. `study.bundle` reads and writes its tables, as [Data Contract](data-contract.md) describes.

Ctrl-C stops a step at any time, and the study then stays as it was. If it comes in the last moment, the step may be done already.

If another program is changing the same study, a step waits until it is done. After a second it says so through Python's `logging`, under the name `halbrand`. Python prints that on the error output unless you set up logging yourself. Ctrl-C ends the wait.

The types are in `halbrand.reports`, so that an editor can complete the keys and mypy can check them:

```python
from halbrand.reports import CheckReport


def pairs_to_watch(report: CheckReport) -> list[str]:
    pairs = report["comparisons"]
    return [" vs ".join(pair["agents"]) for pair in pairs if pair["answer"] != "no"]


print(pairs_to_watch(report))
```

`help(hb)` lists every public name. Each has an example.

## When something goes wrong

Every error of the package is an `hb.HalbrandError`, which is also a `ValueError`. The message says what is wrong and what to do. Catch a class below if your program should react to one kind only:

| Class | Meaning |
| --- | --- |
| `WrongTypeError` | An argument is of a type that cannot be used. It is also a `TypeError`. |
| `StudyNotFoundError` | The folder is not a study. It is also a `FileNotFoundError`. |
| `UnreadableStudyError` | A file of the study is missing, was changed by hand, or is of another version. |
| `NotReadyError` | Another step has to run first, or again. |
| `WithdrawnError` | The record was withdrawn, or the model was made from one that was. |
| `TracesError` | No study can be made from these traces. |
| `UnknownToolsError` | A `TracesError`: the traces use tools that Halbrand does not know. |
| `InternalError` | Halbrand has a bug. Please report it. |

A file that cannot be opened or written gives the usual exceptions of Python, such as `PermissionError`.

## Train in one harness and test in another

`plan` puts whole tasks into the parts of a study, with all of their runs. To hold a harness out, leave its runs out of every part but the test, and leave the other harness out of the test:

```python
study.plan()
harness = {row["trial_id"]: row["runner"] for row in study.bundle.read_context()}
splits = study.bundle.read_splits()
for row in splits:
    held_out = harness[row["trial_id"]] == "harness-2"
    if held_out != (row["role"] in ("test", "outsider_test")):
        row["excluded_reason"] = "belongs to the other harness"
study.bundle.write_splits(splits)

study.train()
print(hb.report_text("test", study.evaluate()))
```

The evaluation then says that the model never learned from this harness. Splits that you wrote yourself are never changed by a later `plan`.

## Features of each run, for a model of your own

`hb.extract_features` returns the numbers that Halbrand's own models read. Together with the part of each run, they are all that another library needs:

```python
from collections import defaultdict

events = defaultdict(list)
for event in study.bundle.read_observations():
    events[event["trial_id"]].append(event)
[table] = hb.extract_features(
    [{"trial_id": run, "observations": found} for run, found in events.items()],
    views=["counts_v1"],
    cutoffs_ms=[10],
    options=study.bundle.read_study_config()["extract"],
)
agent = {row["trial_id"]: row["target"] for row in study.bundle.read_labels()}
part = {row["trial_id"]: row["role"] for row in splits if not row["excluded_reason"]}
rows = [row for row in table["rows"] if part.get(row["trial_id"]) == "fit"]
x = [row["values"] for row in rows]
y = [agent[row["trial_id"]] for row in rows]
```

`table["feature_names"]` names the columns, and [What each view measures](features.md) explains them. In a study with `cutoffs_steps`, such as an import, the cutoff counts steps. Look at the test runs once, at the very end: only `study.evaluate()` keeps count of how often that happened.
