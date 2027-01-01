# Reports as JSON

Every command prints its result as JSON if you add `--json`. This page lists every field, so that your own program can read them.

<!-- run -->
```sh
halbrand check traces --json > check.json
```

A program can then read the answer. This one is in Python:

<!-- run -->
```python
import json

with open("check.json") as file:
    report = json.load(file)

print(report["answer"])
for comparison in report["comparisons"]:
    print(*comparison["agents"], comparison["verdict"])
```

<!-- printed -->
```text
yes
careful quick holds
careful twin-a unclear
careful twin-b unclear
quick twin-a holds
quick twin-b holds
twin-a twin-b depends_on_harness
```

If you only need the answer, the [exit code](pipelines.md) is enough.

## What all reports have in common

| Field | Type | Meaning |
| --- | --- | --- |
| `format` | whole number | Always `1`. It changes if a program that reads the reports would have to change. |
| `command` | text | The command, such as `check`. |

- The other fields stand beside these two.
- A share goes from 0 to 1, so 0.25 means 25%.
- A field that has no value is `null`. A few fields are left out instead. Their type says "not always there".
- An "object of numbers" has a number for each name.
- Reports call a run a **trial** and a harness a **runner**. A **block** is a task with all its runs. A **known** run is one of a listed agent, which is an agent that a model may name. [Concepts](concepts.md) explains these words.

Most commands also store their report in the study, without `format` and `command`:

| Command | Report | File in the study |
| --- | --- | --- |
| `halbrand check` | [`CheckReport`](#checkreport) | `report/check.json` |
| `halbrand diff` | [its own fields](#halbrand-diff) | none |
| `halbrand import` | [`ImportReport`](#importreport) | `report/import.json` |
| `halbrand report` | [`StudyReport`](#studyreport) | none |
| `halbrand demo` | [`StudyReport`](#studyreport) | none |
| `halbrand new` | [its own fields](#halbrand-new) | none |
| `halbrand plan` | [`PlanReport`](#planreport) | `report/plan.json` |
| `halbrand audit` | [`AuditReport`](#auditreport) | `report/audit.json` |
| `halbrand fit` | [`FitReport`](#fitreport) | `report/fit.json` |
| `halbrand test` | [`EvaluationReport`](#evaluationreport) | `report/evaluation.json` |
| `halbrand compare` | [`ComparisonReport`](#comparisonreport) | none |
| `halbrand withdraw` | [its own fields](#halbrand-withdraw) | none |
| `halbrand continuity` | [its own fields](#halbrand-continuity) | none |

In Python, the calls of a [`Study`](python.md) return the same reports as dicts. A name such as `CheckReport` is their type in `halbrand.reports`, for editors and type checkers.

## `halbrand check`

If you check a folder of traces, there is one more field: `import`. It contains an [`ImportReport`](#importreport) without `bundle`, because no study is stored.

### `CheckReport`

| Field | Type | Meaning |
| --- | --- | --- |
| `scope` | text | `all_tasks`, or `development_tasks` if a plan keeps some tasks for later tests. |
| `answer` | [`Answer`](#answer) | The most serious answer of all comparisons. It decides the exit code. |
| `comparisons` | list of [`HarnessComparison`](#harnesscomparison) | Each pair of agents, by how they act. |
| `scores` | list of [`ScoreComparison`](#scorecomparison) | Each pair of agents, by their scores. |
| `harness_effects` | list of [`HarnessEffect`](#harnesseffect) | How different the runs of one agent are in two harnesses. |
| `versions` | object of objects of lists of texts and nulls | The versions that each agent ran in, by harness and then by agent. Null stands for runs that do not say it. |
| `not_compared` | list of [`NotCompared`](#notcompared) | Runs of two agents on the same tasks that are in no comparison, because of their versions. |
| `tests` | whole number | How many tests the answers allow for. |
| `without_actions` | whole number | Completed runs that were left out, because they have no usable actions. |
| `why_without_actions` | text or null | The most common reason for that. Null if there are no such runs, or if most of them have no recorded actions at all. |
| `lost_runs` | list of [`LostRuns`](#lostruns) | Where runs failed, have no score or are missing. Those with the most come first. |
| `outlying_scores` | list of [`OutlyingScore`](#outlyingscore) | Scores that lie so far from those they are compared with that a single one could decide an answer. |
| `too_few_scores` | list of [`TooFewScores`](#toofewscores) | Agents whose scores could not be compared, although some of their runs have one. |
| `cutoff_unit` | text | What the cutoffs count: `steps` or `ms`. |
| `tasks` | whole number | How many tasks were looked at. If the study has groups of related tasks, each group counts as one task here and everywhere below. |
| `tasks_held_back` | whole number | Tasks that a plan keeps for later tests, so they were not looked at. |
| `tasks_in_groups` | whole number or null | How many tasks are in the groups. Null without groups. |
| `warnings` | list of texts | Reasons to trust the answers less. |

### `HarnessComparison`

Could the harness explain the difference between two agents?

| Field | Type | Meaning |
| --- | --- | --- |
| `agents` | list of texts | The two agents. |
| `harnesses` | list of texts | The harnesses that they share. At most two, because more are compared two at a time. |
| `ran_in` | list of lists of texts | All harnesses of each agent. |
| `versions_apart` | list of numbers and nulls | For each harness, how much of the comparison is between runs in different versions of it, from 0 to 1. Null if that is not known. |
| `answer` | [`Answer`](#answer) | The answer. |
| `verdict` | [`Verdict`](#verdict) | The answer in more detail. |
| `finding` | text | The verdict as a sentence. |
| `advice` | text or null | What to do about it. |
| `tasks` | whole number | Tasks that both agents ran in both harnesses. |
| `tasks_needed` | whole number or null | If the answer is CAN'T TELL for lack of tasks: about how many tasks both agents have to run to settle it, [if the harness does not matter](method-check.md#the-number-of-tasks-that-a-report-asks-for). It counts the tasks that they do not finish and those that a plan keeps for later tests, so the study may already have that many. |
| `enough_with_held_back` | true or false | Whether the tasks that a plan keeps for later tests should settle the answer. If there are too few tasks to check at all, whether they would be enough for that. |
| `runs` | whole number | Runs that were compared. |
| `runs_left_out` | list of whole numbers, not always there | For each agent, how many other runs of these tasks were left out, because the other agent had no run to compare them with. The field is left out if there are none. |
| `steps` | list of [`AtCutoff`](#atcutoff) | The numbers behind the answer, one entry for each cutoff. |
| `lengths_known` | true or false | False if many runs go on after the last cutoff or may do so, and too many of them do not say how long they were. |
| `whole_runs` | [`WholeRuns`](#wholeruns) or null | How long the runs are in all. Null if one of the two runs goes on after the last cutoff in at most a tenth of the comparisons of two runs, or if `lengths_known` is false. |

### `AtCutoff`

How often a classifier says correctly which of two runs is whose, if it sees the start of each run. 0.5 is a coin toss.

| Field | Type | Meaning |
| --- | --- | --- |
| `cutoff` | whole number | How much of each run it saw. |
| `views` | list of texts | The views that it saw. |
| `within` | list of [`Estimate`](#estimate) | For each harness, how often it is right after learning from other tasks in the same harness. |
| `across` | list of [`Estimate`](#estimate) | For each harness, how often it is right after learning in the other one. |
| `drop` | [`Estimate`](#estimate) | How much lower `across` is than `within`, on average. |
| `p` | number | The chance of such a drop if there were none. |
| `real` | true or false | Whether chance does not explain the drop, allowing for all tests of the report. |
| `carries_over` | true, false or null | Whether what sets the agents apart is the same in both harnesses. Null if these tasks do not settle it. |
| `length_alone` | [`LengthAlone`](#lengthalone) or null | The result of a classifier that only sees how many actions each run had done. Null if some run does not say how long it was. |

### `LengthAlone`

The same numbers for a classifier that only counts actions.

| Field | Type | Meaning |
| --- | --- | --- |
| `within` | list of [`Estimate`](#estimate) | As above. |
| `across` | list of [`Estimate`](#estimate) | As above. |
| `drop` | [`Estimate`](#estimate) | As above. |

### `WholeRuns`

The whole runs of two agents, of which many go on after the last cutoff.

| Field | Type | Meaning |
| --- | --- | --- |
| `mean_actions` | list of lists of numbers | The mean number of actions of a run, by harness and then by agent. |
| `nine_in_ten` | whole number | Nine of ten runs have at most this many actions. |
| `length_alone` | [`LengthAlone`](#lengthalone) | What a classifier finds out from the number of actions of the whole runs. |

### `Estimate`

A number and how sure it is.

| Field | Type | Meaning |
| --- | --- | --- |
| `value` | number | The number. |
| `error` | number | Its standard error. |
| `low` | number | The lower end of its 95% interval. |
| `high` | number | The upper end. The ends are not cut off, so the interval of a share can go below 0 or above 1. |

### `ScoreComparison`

Does the gap between the scores of two agents depend on the harness?

| Field | Type | Meaning |
| --- | --- | --- |
| `agents` | list of texts | The two agents. |
| `harnesses` | list of texts | The two harnesses. |
| `tasks` | whole number | Tasks that both agents ran in both harnesses with a score. |
| `means` | list of lists of [`Estimate`](#estimate) | The mean score, by harness and then by agent. |
| `gaps` | list of [`Estimate`](#estimate) | For each harness, the score of the first agent minus that of the second. |
| `change` | [`Estimate`](#estimate) | The first gap minus the second. |
| `change_with_lost_runs` | list of [`Estimate`](#estimate) | The lowest and the highest that the change could be if every run that failed, has no score or is missing had the lowest or the highest score of these agents in these harnesses. |
| `range` | number | How far the scores of these agents in these harnesses are apart, [without a few odd ones](method-check.md#scores). A NO allows for a change of a tenth of it. |
| `sizes` | list of lists of numbers | How large the scores are, by harness and then by agent: nine of ten of those that are not 0 are at most this far from it. 0 if there are none. |
| `p` | number | The chance of such a change if there were none. |
| `verdict` | [`ScoreVerdict`](#scoreverdict) | The answer. |

### `HarnessEffect`

How different the runs of one agent are in two harnesses.

| Field | Type | Meaning |
| --- | --- | --- |
| `agent` | text | The agent. |
| `harnesses` | list of texts | The two harnesses. |
| `tasks` | whole number | Tasks that it ran in both. |
| `cutoffs` | list of whole numbers | The cutoffs. |
| `told_apart` | list of [`Estimate`](#estimate) | For each cutoff, how often a classifier says correctly which run is from which harness. |

### `NotCompared`

Runs of two agents on the same tasks that are in no comparison, because too few of these tasks ran in [the same versions of the harnesses](method-check.md#versions-of-a-harness).

| Field | Type | Meaning |
| --- | --- | --- |
| `agents` | list of texts | The two agents. |
| `harnesses` | list of texts | The harnesses. |
| `runs` | object of whole numbers | How many runs there are in each version. |

### `LostRuns`

Runs of one agent in one harness that say less than its others, or nothing.

| Field | Type | Meaning |
| --- | --- | --- |
| `agent` | text | The agent. |
| `harness` | text | The harness. |
| `runs` | whole number | All its recorded runs there. |
| `failed` | whole number | How many of them failed or are incomplete, so that their actions do not count. |
| `unscored` | whole number | How many of them are completed and have no score, although another run of the task has one. |
| `missing` | whole number | How many are missing: the agent ran the same tasks more often in another harness or version, and another agent did in this one. |

### `OutlyingScore`

A score that is more than 5 times [the range](method-check.md#scores) away from the median of the scores that it is compared with.

| Field | Type | Meaning |
| --- | --- | --- |
| `agent` | text | The agent. |
| `harness` | text | The harness. |
| `score` | number | The score. |

### `TooFewScores`

Two agents whose scores in two harnesses, or in two versions of one, were not compared, although some of these runs have one. The answer of the report is then never NO.

| Field | Type | Meaning |
| --- | --- | --- |
| `agents` | list of texts | The two agents. |
| `harnesses` | list of texts | The two harnesses, or the harness with each of the two versions. |
| `tasks` | whole number | Tasks on which both agents have a score in both harnesses. A comparison takes 10. |

## `halbrand diff`

| Field | Type | Meaning |
| --- | --- | --- |
| `answer` | text | `worse`, `cannot_tell`, `no_worse` or `better`. It decides the exit code. |
| `finding` | text | The answer as a sentence. |
| `advice` | text or null | What to do about it. |
| `old` | [version](#one-version) | The old version. |
| `new` | [version](#one-version) | The new version. |
| `comparison` | [comparison](#the-comparison) or null | What was found. Null if the two versions could not be compared. |
| `unfair` | [reason](#why-there-is-no-comparison) or null | Why they could not be compared. |
| `warnings` | list of texts | Reasons to trust the answer less. |

### One version

| Field | Type | Meaning |
| --- | --- | --- |
| `agent` | text | The agent. |
| `harnesses` | object of lists of [runs](#runs-in-one-version-of-a-harness) | The harnesses that it ran in, by name. |
| `tasks` | whole number | Its tasks. A task that it ran in several harnesses counts once. |
| `runs` | whole number | Its runs. |
| `runs_per_task` | list of whole numbers | The fewest and the most runs of one task in one harness. |
| `crashed` | whole number | Runs that did not end normally and have no score. They count as not solved. |
| `without_actions` | whole number | Runs that ended normally and have no recorded actions. |

### Runs in one version of a harness

| Field | Type | Meaning |
| --- | --- | --- |
| `version` | text or null | The version. Null for runs that do not say it. |
| `runs` | whole number | How many runs there are. |

### The comparison

If the versions ran in several harnesses, each task counts once for each harness in all fields called `tasks` below. Its name then says the harness, for example `task-01 in terminal`. `groups` counts such a task once.

| Field | Type | Meaning |
| --- | --- | --- |
| `results` | [results](#results) | Whether the new version does worse. |
| `unknown` | list of [counts](#runs-without-a-result) | Runs without a usable result: first of the old version, then of the new one. |
| `behaviour` | [behaviour](#behaviour) or null | Whether the versions act differently. Null if there is no task on which both versions have recorded actions. |
| `cost` | [change](#a-change) or null | The cost of a run in US dollars. Null if it is not known for both. |
| `harness_changes` | object of lists of lists of [runs](#runs-in-one-version-of-a-harness) | With `--with-harness`: each harness that ran in several versions, with the runs of the old and of the new version of the agent. |
| `other_harnesses` | object of lists of whole numbers | How many runs of the old and of the new version were left out, by harness, because the versions have no task in common there. |
| `look_alike` | true or false | Whether the runs of both versions look exactly the same, although too little was recorded to be sure that they are. |
| `partial` | true or false | Whether you gave `--partial`. |
| `unit` | text | What the cutoffs count: `steps` or `ms`. |

### Results

| Field | Type | Meaning |
| --- | --- | --- |
| `outcome` | text | What the result of a run is: `solved` if every score is 0 or 1, `score` for other scores, or `finished` if at least one of the versions has no scores. |
| `verdict` | text | `worse`, `better`, `no_worse`, `unclear` if there are too few tasks, `missing_results` if it depends on runs without a result, or `no_scores` if at least one of the versions has none. |
| `old` | number | The mean result of the old version. |
| `new` | number | The mean result of the new version. |
| `change` | [`Estimate`](#estimate) | New minus old. |
| `margin` | number | The loss that you accept, as a share of the range of scores. |
| `range` | [range](#the-range-of-scores) | The lowest and the highest score. |
| `tasks` | whole number | Tasks that both versions have results for. |
| `groups` | whole number | Independent groups of these tasks. |
| `single_runs` | true or false | Whether each version has one result for each task. |
| `tasks_needed` | whole number or null | If there are too few: about how many tasks tell a loss of the margin from no loss. |
| `tasks_for_this_change` | whole number or null | About how many tasks would show that a change as large as this one is real. |
| `without_crashes` | text or null | The verdict without the runs that crashed, if it would be another one. |
| `worse` | list of [tasks](#a-changed-task) | Tasks on which the new version does worse, from the largest change to the smallest. |
| `better` | list of [tasks](#a-changed-task) | Tasks on which it does better. |

### The range of scores

| Field | Type | Meaning |
| --- | --- | --- |
| `lowest` | number | The lowest score that a run can get. |
| `highest` | number | The highest one. |
| `given` | true or false | Whether you gave them with `--scores`. |

### A changed task

| Field | Type | Meaning |
| --- | --- | --- |
| `task` | text | The task. If there are several harnesses, also the harness, such as `task-01 in terminal`. |
| `old` | number | The mean result of the old version. |
| `new` | number | The mean result of the new version. |

### Runs without a result

| Field | Type | Meaning |
| --- | --- | --- |
| `unscored` | whole number | Runs that ended normally and have no score. |
| `missing` | whole number | Runs that are not there, although the other version or other tasks have them. |
| `other_harness` | whole number | Runs in another version of the harness than those of the other version of the agent. |

### Behaviour

| Field | Type | Meaning |
| --- | --- | --- |
| `verdict` | text | `different`, `alike` or `unclear`. |
| `tasks` | whole number | Tasks with recorded actions of both versions. |
| `groups` | whole number | Independent groups of these tasks. |
| `p` | number | The chance of such differences if nothing changed. |
| `told_apart` | list of [shares](#told-apart) | How often a classifier says correctly which version a run is from, for each cutoff. Empty if there are too few tasks to learn from. |
| `length` | [change](#a-change) | The number of actions of a run. |
| `actions` | object of [changes](#a-change) | The number of actions of each kind. |

### Told apart

| Field | Type | Meaning |
| --- | --- | --- |
| `cutoff` | whole number | How much of each run the classifier saw. |
| `rate` | [`Estimate`](#estimate) | How often it was right. 0.5 is a guess. |

### A change

| Field | Type | Meaning |
| --- | --- | --- |
| `tasks` | whole number | Tasks where it is known for both versions. |
| `old` | number | The mean of the old version. |
| `new` | number | The mean of the new version. |
| `change` | [`Estimate`](#estimate) or null | New minus old. Null if there are too few tasks for an interval. |
| `p` | number | The chance of such a change if nothing changed. |
| `real` | true or false | Whether chance does not explain it, allowing for all tests of the same question. |

### Why there is no comparison

| Field | Type | Meaning |
| --- | --- | --- |
| `reason` | text | `different_harness`: most tasks have no old and new run in the same harness. `harness_changed`: most have none in the same version of it. `no_shared_tasks`: the versions ran different tasks. `different_tasks`: fewer than half of all tasks were run by both. `same_runs`: the runs of both versions look exactly the same. |
| `harness` | text, not always there | The harness that changed. |
| `old` | list of texts or list of [runs](#runs-in-one-version-of-a-harness), not always there | The harnesses of the old version, or its runs in each version of the harness that changed. |
| `new` | list of texts or list of [runs](#runs-in-one-version-of-a-harness), not always there | The same for the new version. |
| `shared` | whole number, not always there | Tasks that both versions ran. Here too, a task counts once for each harness. |
| `only_old` | whole number, not always there | Tasks that only the old version ran, counted in the same way. |
| `only_new` | whole number, not always there | Tasks that only the new version ran, counted in the same way. |

## `halbrand import`

### `ImportReport`

| Field | Type | Meaning |
| --- | --- | --- |
| `bundle` | text, not always there | The folder of the new study. `halbrand check` makes none, so it has no such field. |
| `tasks` | whole number | How many tasks there are. |
| `runs` | list of [`ImportedRuns`](#importedruns) | What was read, for each harness and agent. |
| `unreadable` | list of [`UnreadableTraces`](#unreadabletraces) | The traces that could not be used, sorted by reason. |
| `tools` | list of [`ToolUse`](#tooluse) | Every tool that the agents used, and what it counts as. |
| `ignored_files` | whole number | How many files in the folder are not traces. |
| `ignored_examples` | list of texts | Some of these files. |
| `notes` | list of texts | Good to know, but without an effect on the study. |
| `warnings` | list of texts | Reasons to trust the study less. |

### `ImportedRuns`

What was read of one agent in one harness.

| Field | Type | Meaning |
| --- | --- | --- |
| `harness` | text | The harness. |
| `agent` | text | The agent. |
| `traces` | whole number | Runs with a usable trace. |
| `unreadable` | whole number | Runs whose trace could not be used. |
| `missing` | whole number | Tasks that others ran, but this agent has no trace of here. |
| `runs_per_task` | list of whole numbers | The fewest and the most runs of a task, among the tasks that it ran. |
| `versions` | object of whole numbers | How many runs used each version of the harness, as far as the traces say it. |
| `unknown_versions` | whole number | Usable traces that do not say the version. |
| `unknown_ends` | whole number | Usable traces that do not say [how the run ended](import.md#runs-that-something-else-ended). |
| `copies` | whole number | Runs whose file is exactly the same as another one. |
| `copy_example` | list of texts or null | Two such files. |
| `other_model` | text or null | A model that the traces name and that does not look like the agent. |
| `steps` | whole number | The steps of all runs together. |
| `other_steps` | whole number | How many of these count as `other`. |
| `commands` | whole number | The shell commands of all runs together. |
| `unclear_commands` | whole number | How many of these start a program that Halbrand does not know. |
| `unknown_programs` | object of whole numbers | How many commands started each of these programs. |
| `spans` | [`SpanCounts`](#spancounts) or null | What traces of OpenTelemetry leave open. Null for all other formats. |

### `SpanCounts`

What [traces of OpenTelemetry](opentelemetry.md) leave open about the runs of one agent in one harness.

| Field | Type | Meaning |
| --- | --- | --- |
| `calls` | whole number | The calls of tools that count. |
| `calls_without_arguments` | whole number | Calls whose arguments are missing, were cut or cannot be read. |
| `overlapping_calls` | whole number | Calls that ran at the same time as another one. |
| `calls_not_run` | whole number | Calls that the agent asked for, but that never ran. |
| `calls_of_subagents` | whole number | Calls that a subagent made, or that stand inside another call. They do not count as steps. |
| `calls_outside` | whole number | Calls that belong to no agent. They do not count either. |
| `traces_without_calls` | whole number | Traces, or parts of them, with work but without an agent and without the call of a tool. They are no runs. |
| `unknown_operations` | list of texts | Kinds of operations that Halbrand does not know. |
| `written_by` | list of texts | The libraries that recorded the calls. |
| `without_agent` | whole number | Runs without a span of the agent. |
| `without_agent_example` | text or null | The file of one of them. |
| `files_of_several` | whole number | Files with several runs. |
| `several_example` | text or null | One of these files. |
| `files_of_parts` | whole number | How many of these files have several runs of one conversation. |

### `UnreadableTraces`

Traces that could not be used, all for one reason.

| Field | Type | Meaning |
| --- | --- | --- |
| `harness` | text | The harness. |
| `agent` | text | The agent. |
| `reason` | text | What is wrong with them. |
| `traces` | whole number | How many there are. |
| `examples` | list of texts | Some of these files. |

### `ToolUse`

One tool of a harness.

| Field | Type | Meaning |
| --- | --- | --- |
| `harness` | text | The harness. |
| `tool` | text | The name of the tool. |
| `calls` | whole number | How often it was called. |
| `runs` | whole number | How many runs called it. |
| `known` | text or object of texts | Where its meaning comes from. `"from_trace"` means that the trace says what each call does, and `"nowhere"` that nothing does. An object has the rule under `built_in` if it is one of Halbrand, or under `from_user` if it is from your own file. |
| `incomplete` | whole number | Calls without the argument that the rule looks at. They count as `other`. |
| `problem` | text or null | Why the rule does not fit, if it does not. |
| `arguments` | list of texts | The names of the arguments in calls that could not be understood. |

## `halbrand report`

### `StudyReport`

Each command has its own report. It is null if the command did not run yet, or if its result may no longer be used.

| Field | Type | Meaning |
| --- | --- | --- |
| `manifest` | [`Manifest`](#manifest) | What the study says about itself. |
| `plan` | [`PlanReport`](#planreport) or null | The report of `halbrand plan`. |
| `check` | [`CheckReport`](#checkreport) or null | The report of `halbrand check`. |
| `audit` | [`AuditReport`](#auditreport) or null | The report of `halbrand audit`. |
| `fit` | [`FitReport`](#fitreport) or null | The report of `halbrand fit`. |
| `evaluation` | [`EvaluationReport`](#evaluationreport) or null | The report of `halbrand test`. |
| `withheld` | list of texts | Which results are left out, and why. |

### `Manifest`

The content of `manifest.json`, which [Files of a study](data-contract.md) describes.

| Field | Type | Meaning |
| --- | --- | --- |
| `schema_version` | whole number | The version of the file format. |
| `study_revision` | text | A name that you can give to this version of the study. |
| `study_sha256` | text | The checksum of the `study.toml` that the last plan accepted. |
| `input_snapshot_sha256` | text | A checksum of all tables. |
| `extractor_versions` | object of texts | The versions of Halbrand that made the study. |
| `seed` | whole number | The setting `seed`. |
| `scope` | text | What the study may be used for, in your own words. |
| `owner` | text | Who is responsible for it. |
| `created_at` | text or null | When it was made. |
| `retention_days` | whole number | The setting `retention_days`. |
| `allowed_outputs` | list of texts | Kept for older programs. |
| `view_descriptors` | object of [`ViewDescriptor`](#viewdescriptor) | Kept for older programs. |
| `artifact_checksums` | object of texts | The checksum of every other file, by its name. That of `study.toml` is in `study_sha256`. |
| `splits_made_with` | object of anything or null | The settings that divided the tasks into parts. Null if you did that yourself, or if there is no plan yet. |
| `test_set_openings` | list of [`TestOpening`](#testopening) | Every look at the test runs. |
| `changes` | whole number | How often the study was changed. |
| `written_by` | object of texts, not always there | The version of Halbrand that wrote each model and report. |
| `checked_before_split` | true or false, not always there | Whether `halbrand check` saw all tasks before some were kept for the test. |
| `imported_with` | [`ImportedWith`](#importedwith), not always there | How the traces were read, if the study was imported. |

### `TestOpening`

| Field | Type | Meaning |
| --- | --- | --- |
| `opened_at` | text | When it was. |
| `models` | object of texts | The checksum of each model that was scored, by name. |
| `trials` | list of texts, not always there | The test runs. Only the first look lists them. |

### `ImportedWith`

| Field | Type | Meaning |
| --- | --- | --- |
| `halbrand` | text | The version of Halbrand that read the traces. |
| `layout` | text | The layout of the folder. |
| `tools` | object of anything | Your own rules for tools. |
| `warnings` | whole number | How many warnings the import gave. |

### `ViewDescriptor`

What a view measures.

| Field | Type | Meaning |
| --- | --- | --- |
| `name` | text | The name of the view. |
| `revision` | text | It changes if the numbers of the view could change. |
| `feature_names` | list of texts | The names of its numbers. |
| `units` | list of texts | The unit of each. |
| `feature_meanings` | list of texts | The meaning of each. |
| `requires_adjacency` | true or false | Whether the view needs to know which events follow each other. |
| `supported_input_modes` | list of texts | The input modes that it covers. |

## `halbrand new`

| Field | Type | Meaning |
| --- | --- | --- |
| `bundle` | text | The folder of the new study. |
| `status` | text | Always `initialized`. |
| `next` | text | What to do next. |

## `halbrand plan`

### `PlanReport`

| Field | Type | Meaning |
| --- | --- | --- |
| `scope` | text | Always `study_plan`. |
| `status` | [`CoverageStatus`](#coveragestatus) | Whether runs are missing in the parts `fit` and `selection`. |
| `complete` | true or false | Whether the agents can be compared and no part lacks a run. Then the exit code is 0. |
| `assigned_trials` | whole number | All runs in the study, apart from the withdrawn ones. |
| `withdrawn_trials` | whole number | The withdrawn runs. |
| `coverage` | [`CollectionPlan`](#collectionplan) | Which runs of the parts `fit` and `selection` are there. |
| `sealed_missing_slots` | list of [`MissingSlot`](#missingslot) | The runs that the parts `calibration` and `test` lack. |
| `unrecorded_trials` | whole number | Runs of listed agents without a label or a harness. Nothing says which runs these are. |
| `runners` | list of texts | The harnesses in which every agent should run every task. |
| `conditions` | list of texts | The conditions under which every agent should run every task. |
| `context_shortcut_accuracy` | number or null | How often the recording setup alone names the right agent, from 0 to 1. Null if there are too few runs to say. |
| `context_shortcut_chance` | number or null | How often a guess would be right. |
| `context_shortcut_fields` | list of texts | The context fields that give the agent away on their own. |
| `context_shortcut_pairs` | list of lists of texts | The pairs of context fields that give it away together, and clearly more than on their own. |
| `context_shortcut_pairs_need_tasks` | whole number or null | How many tasks in `fit` and `selection` it takes to judge such pairs, if there are fewer. |
| `parts` | object of [`Part`](#part) | The parts of the study, by name. |
| `outsiders` | [`Outsiders`](#outsiders) | The runs of outsiders. |
| `factors` | object of [`FactorUse`](#factoruse) | The fields that `vary` lists, by name. |
| `splits` | [`SplitOrigin`](#splitorigin) | Who divided the tasks into parts. |
| `training_refused` | text or null | Why no model may be trained on this study, if that is so. |
| `warnings` | list of texts | All warnings, including the ones in `design_problems`. |
| `design_problems` | list of [`DesignProblem`](#designproblem) | The warnings that also apply to the results of later commands. |
| `splits_materialized` | true or false | Always `true`. |

### `CollectionPlan`

Which of the expected runs are there.

| Field | Type | Meaning |
| --- | --- | --- |
| `status` | [`CoverageStatus`](#coveragestatus) | How far the runs are. |
| `blocks` | whole number | How many tasks there are. |
| `complete_blocks` | whole number | Tasks with a usable run of every agent, in every harness and under every condition. |
| `missing_count` | whole number | How many runs are missing. |
| `has_cross_runner_overlap` | true or false | Whether the agents can be compared across harnesses, because they share some. |
| `missing_slots` | list of [`MissingSlot`](#missingslot) | The runs that are missing. |
| `next_block_missing` | list of [`MissingSlot`](#missingslot) | The missing runs of the first task that lacks any. |
| `recommendations` | list of [`RepairRecommendation`](#repairrecommendation) | What to collect next. The best ones come first, and there are at most 100. |
| `warning` | text or null | Why the agents cannot be compared, if that is so. |

### `MissingSlot`

A run that is missing.

| Field | Type | Meaning |
| --- | --- | --- |
| `block_id` | text | The task. |
| `candidate` | text | The agent. |
| `runner` | text | The harness. |
| `condition` | text | The condition. |

### `RepairRecommendation`

One or two runs to collect next, and what they are good for.

| Field | Type | Meaning |
| --- | --- | --- |
| `slots` | list of [`MissingSlot`](#missingslot) | The runs. |
| `newly_completed_agent_contrasts` | whole number | How many comparisons of two agents they complete. |
| `newly_completed_runner_contrasts` | whole number | How many comparisons of two harnesses they complete. |
| `total_new_contrasts` | whole number | Both together. |
| `estimated_cost` | number | How many runs these are. |
| `contrasts_per_unit_cost` | number | Comparisons for each run. |
| `completes_missing_factor_overlap` | true or false | Whether they are the first runs of an agent in a harness, or complete a comparison that no single run could. |

### `Part`

The runs that are kept for one purpose.

| Field | Type | Meaning |
| --- | --- | --- |
| `groups` | whole number | Independent groups of related tasks. |
| `tasks` | whole number | Tasks. |
| `agents` | whole number | Agents. |
| `trials` | whole number | Runs. |
| `usable_trials` | whole number | Runs that finished, lost no events and have all their records. |
| `missing_trials` | whole number or null | Expected runs that are missing. Null for the parts with outsiders, who are not expected to run every task. |

### `Outsiders`

The runs of agents that the study does not list.

| Field | Type | Meaning |
| --- | --- | --- |
| `trials` | whole number | Runs. |
| `agents` | whole number | Agents. |
| `excluded_trials` | whole number | Runs that are left out. |
| `excluded` | object of whole numbers | How many are left out for which reason. The names are those of [`ReasonLeftOut`](#reasonleftout). |

### `FactorUse`

How the runs used one of the fields in `vary`.

| Field | Type | Meaning |
| --- | --- | --- |
| `status` | [`FactorStatus`](#factorstatus) | What the runs say about the field. |
| `values` | whole number | How many different values were recorded. |
| `missing` | object of lists of texts | For each value that some agent never ran under, these agents. |

### `SplitOrigin`

| Field | Type | Meaning |
| --- | --- | --- |
| `made_by_halbrand` | true or false | Whether Halbrand divided the tasks. Otherwise, you did. |
| `rule` | whole number or null | The version of the rule that it used. |
| `added_trials` | whole number | Runs that joined after the first plan. |

### `DesignProblem`

A warning about the study that limits later results.

| Field | Type | Meaning |
| --- | --- | --- |
| `code` | [`WarningCode`](#warningcode) | Which warning it is. |
| `text` | text | The warning. |
| `limits` | list of [`LimitedStep`](#limitedstep) | The commands whose results it limits. |

## `halbrand audit`

### `AuditReport`

| Field | Type | Meaning |
| --- | --- | --- |
| `scope` | text | Always `development_table_only`. |
| `primary` | text | The view and cutoff that the study is about. |
| `cutoff_unit` | text | What the cutoffs count: `steps` or `ms`. |
| `dev_blocks` | whole number | Tasks that were looked at. |
| `dev_known_trials` | whole number | Runs of listed agents that were looked at. |
| `dev_outsider_trials` | whole number | Runs of outsiders that were looked at. |
| `request` | [`AuditRequest`](#auditrequest) | What a rule had to manage. |
| `views` | object of [`ViewReport`](#viewreport) | The answer for each view and cutoff, by names such as `order_v1@20`. |
| `recommendation` | [`AuditRecommendation`](#auditrecommendation) | What to do next. |
| `warnings` | list of texts | What is known to be wrong with the study. |

### `AuditRequest`

| Field | Type | Meaning |
| --- | --- | --- |
| `target` | whole number | Blocks in which every known run must get its right name. |
| `budget` | whole number | Outsiders that may be given a name. |
| `max_known_errors` | whole number | Known runs that may be given a wrong name. |

### `AuditRecommendation`

What to do next. [Every answer](feasibility.md#every-answer) explains the values of `status`. The fields from `view` on are there if `status` is `test_on_fresh_data` or `bound_is_uninformative`.

| Field | Type | Meaning |
| --- | --- | --- |
| `status` | text | `test_on_fresh_data`, `bound_is_uninformative`, `outsiders_not_assessed`, `unresolved`, `no_listed_view_passes` or `unsupported`. |
| `target` | whole number | As in `request`. |
| `budget` | whole number | As in `request`. |
| `max_known_errors` | whole number | As in `request`. |
| `views_without_evidence` | list of texts | Views that show no usable run, so that the answer says nothing about them. |
| `views` | list of texts, not always there | The views that `outsiders_not_assessed` or `unresolved` is about. |
| `view` | text, not always there | The view and cutoff to use. |
| `input` | [`InputKind`](#inputkind), not always there | What a model has to read. |
| `estimators` | list of [`EstimatorName`](#estimatorname), not always there | The models that read it. |
| `minimum` | whole number or null, not always there | As in [`AuditAnswer`](#auditanswer), like all fields below. |
| `at_most` | whole number, not always there | As there. |
| `outsiders_usable` | whole number, not always there | As there. |
| `outsiders_assigned` | whole number, not always there | As there. |
| `keys` | whole number, not always there | As there. |
| `repeated_keys` | whole number, not always there | As there. |
| `shuffle` | [`ShuffleCheck`](#shufflecheck) or null, not always there | As there. |

### `ViewReport`

What one view allows. The fields up to `safe_by_runner` are about models that read the key of a run. They mean the same as in [`KeyReport`](#keyreport).

| Field | Type | Meaning |
| --- | --- | --- |
| `status` | text | `assessed`, or `unsupported` if the view does not fit these recordings. Then only `reason` is there. |
| `reason` | text, not always there | Why the view does not fit. |
| `answer` | [`AuditAnswer`](#auditanswer), not always there | As in `KeyReport`. |
| `blocks_in_reach` | [`BlocksInReach`](#blocksinreach), not always there | As in `KeyReport`. |
| `ceiling` | [`CeilingReport`](#ceilingreport) or null, not always there | As in `KeyReport`. |
| `frontier` | [`FrontierReport`](#frontierreport), not always there | As in `KeyReport`. |
| `zero_budget_intersection` | [`ZeroBudgetReport`](#zerobudgetreport), not always there | As in `KeyReport`. |
| `safe_by_runner` | object of lists of texts, not always there | As in `KeyReport`. |
| `feature_vector` | [`KeyReport`](#keyreport), not always there | The same for models that read the numbers of the view. |
| `evidence` | [`EvidenceReport`](#evidencereport), not always there | The runs that the answers rest on. |

### `KeyReport`

What is possible for models that read one kind of input.

| Field | Type | Meaning |
| --- | --- | --- |
| `answer` | [`AuditAnswer`](#auditanswer) | Whether a rule can do what was asked. |
| `blocks_in_reach` | [`BlocksInReach`](#blocksinreach) | How many blocks some rule completes with the outsiders that were allowed. |
| `ceiling` | [`CeilingReport`](#ceilingreport) or null | What is possible if every run must get a name. Null if no known run can be used. |
| `frontier` | [`FrontierReport`](#frontierreport) | How many outsiders must be named for each number of blocks. |
| `zero_budget_intersection` | [`ZeroBudgetReport`](#zerobudgetreport) | What is possible without naming any outsider. |
| `safe_by_runner` | object of lists of texts | For each harness, the blocks whose runs in it can be named without any risk. |

### `AuditAnswer`

Whether a rule can do what was asked. Which fields are there depends on `status`. The fields from `minimum` on are there if some rule can.

| Field | Type | Meaning |
| --- | --- | --- |
| `status` | text | `test_on_fresh_data`: a rule can, and not with shuffled names. `bound_is_uninformative`: a rule can, but with shuffled names as well. `outsiders_not_assessed`: no outsider could be used. `unresolved`: the search stopped before it could decide. `does_not_pass`: no rule can. `no_usable_evidence`: no known run could be used. |
| `stopped_by` | [`StopReason`](#stopreason), not always there | What ended the search, if the answer is `unresolved`. |
| `unconfirmed_pass` | [`AuditPass`](#auditpass) or null, not always there | What was found, if the check with shuffled names is not settled. |
| `reason` | text, not always there | The most frequent reason why runs could not be used. |
| `minimum` | whole number or null, not always there | The fewest outsiders that have to be named. Null if only `at_most` was proved. |
| `at_most` | whole number, not always there | A rule is known that names this many. |
| `outsiders_usable` | whole number, not always there | Runs of outsiders that could be used. |
| `outsiders_assigned` | whole number, not always there | All runs of outsiders. |
| `keys` | whole number, not always there | How many keys the rule names. |
| `repeated_keys` | whole number, not always there | How many of these occur in more than one block. |
| `shuffle` | [`ShuffleCheck`](#shufflecheck) or null, not always there | What happened with shuffled names. Null if nothing could be shuffled. |

### `AuditPass`

What a pass is based on. The fields mean the same as in [`AuditAnswer`](#auditanswer).

| Field | Type | Meaning |
| --- | --- | --- |
| `minimum` | whole number or null | As there. |
| `at_most` | whole number | As there. |
| `outsiders_usable` | whole number | As there. |
| `outsiders_assigned` | whole number | As there. |
| `keys` | whole number | As there. |
| `repeated_keys` | whole number | As there. |
| `shuffle` | [`ShuffleCheck`](#shufflecheck) or null | As there. |

### `ShuffleCheck`

What a rule managed after the names of the agents were shuffled.

| Field | Type | Meaning |
| --- | --- | --- |
| `shuffles` | whole number | How many shuffled tables were tried. |
| `passed` | whole number | In how many of them a rule can do what was asked. |
| `undecided` | whole number | How many were not finished. |
| `stopped_by` | [`StopReason`](#stopreason) or null | What ended the search in these. |

### `BlocksInReach`

Both numbers are the same if the exact one was proved.

| Field | Type | Meaning |
| --- | --- | --- |
| `at_least` | whole number | A rule is known that completes this many blocks. |
| `at_most` | whole number | No rule completes more. |

### `CeilingReport`

How many known runs a rule can name correctly if it must name them all.

| Field | Type | Meaning |
| --- | --- | --- |
| `n` | whole number | The known runs. |
| `distinct_keys` | whole number | How many different keys they have. |
| `singleton_keys` | whole number | How many keys occur only once. |
| `best_forced_correct` | whole number | The most runs that a rule can name correctly. |
| `unavoidable_errors` | whole number | The runs that it then gets wrong. |
| `conflicting_keys` | list of texts | Keys that runs of different agents share. |

### `FrontierReport`

The fewest outsiders that a rule must name, for each number of complete blocks.

| Field | Type | Meaning |
| --- | --- | --- |
| `status` | [`FrontierStatus`](#frontierstatus) | Whether every number was proved. |
| `method` | [`FrontierMethod`](#frontiermethod) | How the table was solved. |
| `reason` | [`StopReason`](#stopreason) or null | Why some numbers are not proved. |
| `width` | whole number | How many blocks can be completed, or how many keys these have, whichever is less. |
| `subsets_examined` | whole number | How much work the search did. |
| `groups` | whole number | All blocks. |
| `negative_rows` | whole number | Runs of outsiders that could be used. |
| `max_known_errors` | whole number | As in `request`. |
| `conflicting_keys` | list of texts | Keys that runs of different agents share. |
| `blocked_groups` | list of texts | Blocks that no rule can complete, because of shared keys. |
| `incomplete_groups` | list of texts | Blocks that no rule can complete, because a run is missing. |
| `curve` | list of [`FrontierPoint`](#frontierpoint) | One entry for each number of blocks, from 0. |

### `FrontierPoint`

The last three fields are only there for the number of blocks that you asked for. They show one rule as an example, and are empty if none is known.

| Field | Type | Meaning |
| --- | --- | --- |
| `target` | whole number | The number of complete blocks. |
| `status` | [`FrontierPointStatus`](#frontierpointstatus) | Whether the minimum was proved. |
| `minimum` | whole number or null | The fewest outsiders that must be named. |
| `known_errors` | whole number or null | Known runs that the rule gets wrong. |
| `at_least` | whole number or null | If the minimum was not proved, it is not lower than this. |
| `at_most` | whole number or null | If the minimum was not proved, it is not higher than this. Null if no rule is known. |
| `groups_met` | list of texts, not always there | The blocks that the rule completes. |
| `outside_rows_named` | list of texts, not always there | The runs of outsiders that it names. |
| `required_keys` | list of texts, not always there | The keys that it names. |

### `ZeroBudgetReport`

The blocks that a rule can complete without naming an outsider or a wrong agent.

| Field | Type | Meaning |
| --- | --- | --- |
| `total_groups` | whole number | All blocks. |
| `safe_keys` | list of texts | Keys that only one listed agent and no outsider has. |
| `safe_groups` | list of texts | Blocks in which every key is safe. |
| `conflicting_keys` | list of texts | Keys that runs of different agents share. |

### `EvidenceReport`

The runs that an answer rests on.

| Field | Type | Meaning |
| --- | --- | --- |
| `blocks` | whole number | All blocks. |
| `incomplete_blocks` | object of lists of texts | Blocks that no rule can complete because runs in them cannot be used, with the reason and the id of each run. |
| `failed_repeats` | list of texts, not always there | Runs that cannot be used and are not missed, because a repeat of the same run can. |
| `known_assigned` | whole number | All known runs. |
| `known_usable` | whole number | Known runs that could be used. |
| `outsiders_assigned` | whole number | All runs of outsiders. |
| `outsiders_usable` | whole number | Runs of outsiders that could be used. |
| `vocabulary` | [`VocabularyCoverage`](#vocabularycoverage), not always there | How well the vocabulary of the study covers the recorded actions. |

### `VocabularyCoverage`

| Field | Type | Meaning |
| --- | --- | --- |
| `listed_events` | whole number | Events whose name is in the vocabulary. |
| `unlisted_events` | whole number | Events whose name is not. |
| `unlisted_kinds` | list of texts | The names that are not in it. |

## `halbrand fit`

### `FitReport`

| Field | Type | Meaning |
| --- | --- | --- |
| `scope` | text | Always `research_only`. |
| `negative_control` | true or false | Whether the study was trained although a model could learn the harness instead of the agent. |
| `primary_model` | [`EstimatorName`](#estimatorname) | The model that you asked for with `--model`. |
| `challenger_model` | [`EstimatorName`](#estimatorname) or null | The model that you asked for with `--challenger`. |
| `selected_model` | [`EstimatorName`](#estimatorname) | The model that was chosen. |
| `selected_because` | [`SelectedBecause`](#selectedbecause) or null | Why it was chosen. |
| `selection` | object of [`SelectionResult`](#selectionresult) | What each model did with the runs for choosing a model, by the name of the model. |
| `view` | text | The view that the models read. |
| `cutoff_ms` | whole number | The cutoff. It counts steps if `cutoff_unit` is `steps`. |
| `cutoff_unit` | text | What the cutoff counts: `steps` or `ms`. |
| `settings` | [`ModelSettings`](#modelsettings) | The settings that the models depend on. |
| `models` | object of [`FittedModel`](#fittedmodel) | The models, by name. |
| `training_records_sha256` | text or null | A checksum of the runs behind the models. |
| `design_problems` | list of [`DesignProblem`](#designproblem) | Warnings about the study that only the training found. |
| `unlabelled_trials` | object of whole numbers | Runs of listed agents that were not used because they have no label, by part. |
| `warnings` | list of texts | All warnings. |

### `ModelSettings`

The [settings](settings.md) of the study when the models were trained.

| Field | Type | Meaning |
| --- | --- | --- |
| `candidates` | list of texts | The listed agents. |
| `extract` | object of anything | What the section `[extract]` says. |
| `gate` | [`GateSettings`](#gatesettings) | What the section `[gate]` says. |
| `group_by` | list of texts | The setting `group_by`. |
| `outside_candidate_test` | true or false | The setting `outside_candidate_test`. |
| `primary` | text | The setting `primary`. |
| `seed` | whole number | The setting `seed`. |

### `GateSettings`

| Field | Type | Meaning |
| --- | --- | --- |
| `max_outsider_naming_rate` | number | The setting `max_outsider_naming_rate`. |

### `FittedModel`

| Field | Type | Meaning |
| --- | --- | --- |
| `artifact` | text | The file of the model, inside the study. |
| `sha256` | text or null | The checksum of this file. |
| `fit_trials` | whole number | Runs that the model learned from. |
| `fit_trials_unusable` | whole number | Runs with a label that it could not learn from. They show too little, did not finish or lost events, for example. |
| `calibration_trials` | whole number | Runs that set the limits for giving a name. |
| `gate` | [`GateReport`](#gatereport) | When the model gives a name. |

### `GateReport`

When a model gives a name. The first three limits are there for models with scores, and the next two for `cell_purity`.

| Field | Type | Meaning |
| --- | --- | --- |
| `status` | [`GateStatus`](#gatestatus) | Whether the model may give names at all. |
| `min_top_score` | number, not always there | The best score must be at least this high. |
| `min_margin_gap` | number, not always there | The best score must be this much higher than the second. |
| `max_ood_z_distance` | number, not always there | The run must not be further than this from the runs that the model learned from. |
| `min_support` | whole number, not always there | At least this many runs must have had the same key. |
| `min_purity` | number, not always there | At least this share of them must be from one agent. |
| `calibration` | [`GateCalibration`](#gatecalibration) | The runs that set these limits. |

### `GateCalibration`

The last three fields are there if limits were tried.

| Field | Type | Meaning |
| --- | --- | --- |
| `known_trials` | whole number | Known runs for calibration. |
| `outsider_trials` | whole number | Runs of outsiders for calibration. |
| `outsider_agents` | whole number, not always there | How many agents the outsiders are. |
| `correct` | whole number, not always there | Known runs that got their right name. |
| `wrong` | whole number, not always there | Known runs that got a wrong name. |
| `outsiders_named` | whole number, not always there | Runs of outsiders that got a name. |

### `SelectionResult`

What a model did with the runs for choosing a model.

| Field | Type | Meaning |
| --- | --- | --- |
| `known_trials` | whole number | Known runs. |
| `correct` | whole number | Known runs that got their right name. |
| `wrong` | whole number | Known runs that got a wrong name. |
| `silent` | whole number | Known runs that got no name. |
| `outsider_trials` | whole number | Runs of outsiders. |
| `outsiders_named` | whole number | Runs of outsiders that got a name. |
| `outsider_agents` | list of [`OutsiderAgent`](#outsideragent) | The same for each outsider. |

### `OutsiderAgent`

| Field | Type | Meaning |
| --- | --- | --- |
| `agent` | text or null | The outsider. Null for runs that nobody labelled. |
| `trials` | whole number | Its runs. |
| `named` | whole number | How many of them got a name. |

## `halbrand test`

### `EvaluationReport`

| Field | Type | Meaning |
| --- | --- | --- |
| `scope` | text | Always `sealed_evaluation_research_only`. |
| `claim` | [`ClaimLevel`](#claimlevel) | What the names of the agents stand for. |
| `vary` | list of texts | The setting `vary`. |
| `negative_control` | true or false | Whether the models were trained although they could learn the harness instead of the agent. |
| `view` | text | The view that the models read. |
| `cutoff_ms` | whole number | The cutoff. It counts steps if `cutoff_unit` is `steps`. |
| `cutoff_unit` | text | What the cutoff counts: `steps` or `ms`. |
| `candidates` | list of texts | The listed agents. |
| `settings` | [`ModelSettings`](#modelsettings) | The settings that the models depend on. |
| `training_records_sha256` | text or null | A checksum of the runs behind the models. |
| `test_records_sha256` | text | A checksum of the runs that were scored. |
| `selected_model` | [`EstimatorName`](#estimatorname) | The model whose result counts. |
| `selected_because` | [`SelectedBecause`](#selectedbecause) or null | Why it was chosen. |
| `models` | object of [`ModelResult`](#modelresult) | The result of each model, by name. |
| `test_set` | [`TestSet`](#testset) | How often the test runs were looked at, and what changed since. |
| `warnings` | list of texts | All warnings. |

### `TestSet`

| Field | Type | Meaning |
| --- | --- | --- |
| `times_opened` | whole number | How often the test runs were looked at, this time included. |
| `other_models_tested_before` | whole number | How many other models were scored on them before. |
| `excluded` | whole number | Runs that you keep out of the test. |
| `left_out` | list of [`LeftOutTrial`](#leftouttrial) | Runs that were in the first test and are not in this one. |
| `added` | list of texts | Runs that joined after the first test. |

### `LeftOutTrial`

| Field | Type | Meaning |
| --- | --- | --- |
| `trial_id` | text | The id of the run. |
| `block_id` | text | The task. |
| `outsider` | true or false | Whether it is a run of an outsider. |

### `ModelResult`

What one model did with the test runs.

| Field | Type | Meaning |
| --- | --- | --- |
| `sha256` | text | The checksum of the file of the model. |
| `gate` | [`GateReport`](#gatereport) | When the model gives a name. |
| `scorecard` | [`Scorecard`](#scorecard) | How good it is. |
| `slices` | object of objects of [`Slice`](#slice) | The results under each recording condition: first by context field, such as `runner`, then by value. Only fields with 2 to 20 values are here. A field that names single runs or tasks, such as a session id, is left out. |
| `wide_fields` | object of [`WideField`](#widefield) | The results for context fields with more values, by field. |
| `known_predictions` | list of [`Prediction`](#prediction) | What it said about each known run. |
| `outsider_predictions` | list of [`Prediction`](#prediction) | What it said about each run of an outsider. |

### `Scorecard`

| Field | Type | Meaning |
| --- | --- | --- |
| `known` | [`KnownScore`](#knownscore) | The known runs. |
| `joint_task_success` | [`JointSuccess`](#jointsuccess) | The blocks in which every known run got its right name. |
| `outsider` | [`OutsiderScore`](#outsiderscore) | The runs of outsiders. |
| `paired_sensitivity` | [`PairedSensitivity`](#pairedsensitivity) | What changes if only the harness or only the agent is another one. |
| `uncertainty` | [`Uncertainty`](#uncertainty) | How sure the shares are. |
| `calibration` | [`ScoreCalibration`](#scorecalibration) or null | How well the scores say how often the model is right. Null if there are no scores. |

### `KnownScore`

The known runs. All fields after `unlabelled` are about the runs with a label.

| Field | Type | Meaning |
| --- | --- | --- |
| `assigned` | whole number | All of them, without the withdrawn ones. |
| `withdrawn` | whole number | Runs that were withdrawn after the plan. |
| `unlabelled` | whole number | Runs without a label. Nobody can say whether a name for them is right. |
| `issued` | whole number | Runs with a label that got a name. |
| `correct` | whole number | Runs that got their right name. |
| `wrong` | whole number | Runs that got a wrong name. |
| `abstain` | whole number | Runs without a name, because the model was not sure or may not give names. |
| `insufficient` | whole number | Runs without a name, because they show too little or did not finish. |
| `unsupported` | whole number | Runs without a name, because the view does not cover them. |
| `degraded` | whole number | Runs without a name, because events contradict each other or were lost. |
| `coverage` | number | The share of runs with a label that got a name. |
| `selective_error` | number or null | The share of names that are wrong. Null if there are no names. |
| `passes_coverage_gate` | true or false | Whether `coverage` is at least 0.05. |
| `per_candidate` | object of [`AgentScore`](#agentscore) | The same for each listed agent. |

### `AgentScore`

| Field | Type | Meaning |
| --- | --- | --- |
| `assigned` | whole number | Runs of this agent. |
| `correct` | whole number | Runs that got its name. |
| `wrong` | whole number | Runs that got another name. |
| `recall` | number | `correct` divided by `assigned`. |
| `times_named` | whole number | How often a known run with a label got its name, rightly or not. |

### `JointSuccess`

| Field | Type | Meaning |
| --- | --- | --- |
| `scheduled_blocks` | whole number | All blocks. |
| `passed_blocks` | whole number | Blocks in which every known run got its right name. |
| `rate` | number | The second divided by the first. |
| `blocks` | list of texts | The blocks that passed. |

### `OutsiderScore`

The runs of outsiders. Any name for them is wrong.

| Field | Type | Meaning |
| --- | --- | --- |
| `assigned` | whole number | All of them, without the withdrawn ones. |
| `withdrawn` | whole number | Runs that were withdrawn after the plan. |
| `agents` | whole number | How many agents they are from. |
| `eligible` | whole number | Runs that show enough to be named. |
| `named_wrongly` | whole number | Runs that got a name. |
| `abstain` | whole number | As in [`KnownScore`](#knownscore), like the next three. |
| `insufficient` | whole number | As there. |
| `unsupported` | whole number | As there. |
| `degraded` | whole number | As there. |
| `naming_rate_assigned` | number or null | `named_wrongly` divided by `assigned`. |
| `naming_rate_eligible` | number or null | `named_wrongly` divided by `eligible`. |
| `by_agent` | list of [`OutsiderAgent`](#outsideragent) | The same for each outsider. |

### `PairedSensitivity`

Two runs of one block are a pair if they differ in the harness alone, or in the agent alone.

| Field | Type | Meaning |
| --- | --- | --- |
| `runner_pairs` | whole number | Pairs with the same agent in two harnesses. |
| `change_runner_all_state` | whole number | How many of them got two different answers. Silence is an answer too. |
| `change_runner_both_issued` | whole number | How many of them got two different names. |
| `agent_pairs` | whole number | Pairs with two agents in the same harness. |
| `change_agent_all_state` | whole number | As above. |
| `change_agent_both_issued` | whole number | As above. |

### `Uncertainty`

| Field | Type | Meaning |
| --- | --- | --- |
| `blocks` | whole number | Blocks with known runs. |
| `blocks_with_answers` | whole number | Blocks in which a run with a label got a name. |
| `independent_groups` | whole number | Independent groups of known runs. |
| `groups_with_answers` | whole number | Groups in which a run with a label got a name. |
| `accuracy` | [`GroupedInterval`](#groupedinterval) or null | The share of runs with a label that got their right name. |
| `selective_error` | [`GroupedInterval`](#groupedinterval) or null | The share of names that are wrong. |
| `outsider_naming` | [`GroupedInterval`](#groupedinterval) or null | The share of runs of outsiders that got a name. Each outsider is one group. |
| `zero_error_95_upper_limit` | number or null | If no name was wrong, how high the share of wrong names could still be. |

### `GroupedInterval`

A share with a 95% interval that allows for related runs.

| Field | Type | Meaning |
| --- | --- | --- |
| `estimate` | number | The share. |
| `lower` | number | The lower end. |
| `upper` | number | The upper end. |
| `alpha` | number | Always 0.05, for a 95% interval. |
| `method` | text | Always `korn_graubard`. |
| `n_groups` | whole number | Independent groups. |
| `n_trials` | whole number | Runs. |
| `effective_trials` | number | How many unrelated runs would say as much as these. |

### `ScoreCalibration`

| Field | Type | Meaning |
| --- | --- | --- |
| `all_scored` | [`Reliability`](#reliability) | All runs with a label that show enough, whether they got a name or not. |
| `named_only` | [`Reliability`](#reliability) or null | Only the runs that got a name. |
| `invalid_scores` | whole number | Runs that are left out, because their score is not from 0 to 1. |

### `Reliability`

Whether a score of 0.8 is right in 80% of cases.

| Field | Type | Meaning |
| --- | --- | --- |
| `trials` | whole number | Runs. |
| `brier_loss` | number | The mean squared distance between a score and what happened, which is 1 for right and 0 for wrong. Lower is better. |
| `expected_calibration_error` | number | The mean distance between the scores in a range and how often they were right. |
| `bins` | list of [`ReliabilityBin`](#reliabilitybin) | The ranges. |

### `ReliabilityBin`

| Field | Type | Meaning |
| --- | --- | --- |
| `lower_edge` | number | Where the range starts. |
| `upper_edge` | number | Where it ends. |
| `trials` | whole number | Runs with a score in it. |
| `mean_predicted` | number or null | The mean of their scores. |
| `observed_frequency` | number or null | The share of them that were right. |

### `Slice`

The test runs under one condition.

| Field | Type | Meaning |
| --- | --- | --- |
| `seen_in_fit` | true or false | Whether the model learned from runs under this condition. |
| `seen_in_calibration` | true or false | Whether its limits were set on runs under this condition. |
| `groups` | whole number | Independent groups of runs. |
| `known` | [`KnownCounts`](#knowncounts) | The known runs. |
| `outsiders` | [`OutsiderCounts`](#outsidercounts) | The runs of outsiders. |

### `KnownCounts`

| Field | Type | Meaning |
| --- | --- | --- |
| `assigned` | whole number | Known runs. |
| `correct` | whole number | Runs that got their right name. |
| `wrong` | whole number | Runs that got a wrong name. |
| `silent` | whole number | Runs that got no name. |
| `unlabelled` | whole number | Runs without a label. |

### `OutsiderCounts`

| Field | Type | Meaning |
| --- | --- | --- |
| `assigned` | whole number | Runs of outsiders. |
| `named` | whole number | Runs that got a name. |

### `WideField`

A context field with more than 20 values. The values are added up.

| Field | Type | Meaning |
| --- | --- | --- |
| `test_values` | whole number | How many values the test runs have. |
| `seen_in_fit` | [`Slice`](#slice) or null | The runs whose value the model learned from. |
| `not_seen_in_fit` | [`Slice`](#slice) or null | The runs whose value is new to the model. |

### `Prediction`

What a model said about one run.

| Field | Type | Meaning |
| --- | --- | --- |
| `trial_id` | text | The id of the run. |
| `block_id` | text | The task. |
| `group_id` | text or null | The group of related runs that it is in. |
| `true_label` | text or null | The agent. Null if nobody labelled the run. |
| `runner` | text or null | The harness. |
| `condition` | text or null | The condition. |
| `factors` | object of texts, not always there | The other fields that `vary` lists. Only there if there are any. |
| `state` | [`AssessmentState`](#assessmentstate) | Whether the model gave a name. |
| `pred_label` | text or null | The name that it gave. |
| `best_guess` | text or null | The agent with the best score, even if the model did not name it. |
| `raw_score` | number or null | The best score. |
| `claim` | [`ClaimLevel`](#claimlevel) | What the names of the agents stand for. |
| `reason` | text | Why it gave a name, or none. |
| `recording_sha256` | text | A checksum of the recording. |

## `halbrand compare`

### `ComparisonReport`

The two studies are called a and b, in the order of the command.

| Field | Type | Meaning |
| --- | --- | --- |
| `run_a` | text | The folder of the first study. |
| `run_b` | text | The folder of the second. |
| `model_a` | [`EstimatorName`](#estimatorname) | The model of the first study whose result counts. |
| `model_b` | [`EstimatorName`](#estimatorname) | The same for the second. |
| `changed_settings` | object of [`Change`](#change) | The settings that differ, by name. |
| `training_data` | [`TrainingData`](#trainingdata) | Whether both models learned from the same runs. |
| `negative_control_a` | true or false | Whether the first model could have learned the harness instead of the agent. |
| `negative_control_b` | true or false | The same for the second. |
| `common_assigned_trials` | whole number | Known test runs that both studies have. |
| `only_in_a` | whole number | Known test runs that only the first study has. |
| `only_in_b` | whole number | Known test runs that only the second study has. |
| `left_out` | [`LeftOut`](#leftout) | Shared runs that cannot be compared. |
| `compared_trials` | whole number | Known runs that were compared. |
| `independent_groups` | whole number | Independent groups of these runs. |
| `counts_a` | [`Counts`](#counts) | What the first model did with them. |
| `counts_b` | [`Counts`](#counts) | What the second model did with them. |
| `both_correct` | whole number | Runs that both named correctly. |
| `only_a_correct` | whole number | Runs that only the first named correctly. |
| `only_b_correct` | whole number | Runs that only the second named correctly. |
| `neither_correct` | whole number | Runs that neither named correctly. |
| `right_names` | [`PairedTest`](#pairedtest) | Whether chance explains the difference in right names. |
| `wrong_names` | [`PairedTest`](#pairedtest) | Whether chance explains the difference in wrong names. |
| `outsiders` | [`OutsiderComparison`](#outsidercomparison) | The runs of outsiders that both studies have. |
| `disagreement_count` | whole number | Runs for which the models gave different answers. |
| `disagreement_trials` | list of texts | The first 25 of these. |

### `Change`

| Field | Type | Meaning |
| --- | --- | --- |
| `a` | anything | The value in the first study. |
| `b` | anything | The value in the second. |

### `LeftOut`

| Field | Type | Meaning |
| --- | --- | --- |
| `different_recordings` | whole number | Runs with the same id but another recording. |
| `different_labels` | whole number | Runs with another label. |
| `unlabelled` | whole number | Runs without a label. |
| `known_in_one_run_only` | whole number | Runs of an agent that is an outsider in one of the studies. |

### `Counts`

| Field | Type | Meaning |
| --- | --- | --- |
| `correct` | whole number | Runs that got their right name. |
| `wrong` | whole number | Runs that got a wrong name. |
| `silent` | whole number | Runs that got no name. |

### `PairedTest`

| Field | Type | Meaning |
| --- | --- | --- |
| `groups_that_differ` | whole number | Independent groups in which the two models have different counts. |
| `p_value` | number | The chance of a difference at least this large if both are equally good. |

### `OutsiderComparison`

| Field | Type | Meaning |
| --- | --- | --- |
| `compared_trials` | whole number | Runs of outsiders that were compared. |
| `agents` | whole number | How many agents they are from. |
| `named_a` | whole number | Runs that the first model gave a name. |
| `named_b` | whole number | Runs that the second model gave a name. |

## `halbrand withdraw`

| Field | Type | Meaning |
| --- | --- | --- |
| `impact` | [`Withdrawal`](#withdrawal) | What the withdrawal affects. |
| `deleted` | [`Deletion`](#deletion), not always there | What was deleted. Only there with `--delete`. |

### `Withdrawal`

| Field | Type | Meaning |
| --- | --- | --- |
| `record_id` | text | The run or the participant. |
| `tainted_artifacts` | list of texts | The models and reports that may no longer be used. For a participant also their runs. |
| `requires_retraining` | true or false | Whether a model is among them. |
| `audit_entry` | [`WithdrawalRecord`](#withdrawalrecord) | What the study keeps about the withdrawal. |
| `not_searched` | list of texts | The tables that could not be read. If `assignments.parquet` is one of them, [runs of a participant can be missing here](data-contract.md#withdrawing-a-trial-or-participant). |

### `WithdrawalRecord`

| Field | Type | Meaning |
| --- | --- | --- |
| `record_id` | text | The run or the participant. |
| `reason` | text | The reason that you gave. |
| `affected_artifacts` | list of texts | The models and reports that may no longer be used. For a participant also their runs, until their data is deleted. |
| `action` | text | What has to follow, as a code: `delete_derived_artifacts`, or `delete_views_and_trigger_retraining_review` if a model is among them. |

### `Deletion`

| Field | Type | Meaning |
| --- | --- | --- |
| `trials` | whole number | How many runs lost their data. |
| `artifacts` | list of texts | The models and reports that were deleted. |
| `kept` | list of texts | What the study still says about these runs, in sentences. |

## `halbrand continuity`

| Field | Type | Meaning |
| --- | --- | --- |
| `action` | text | Which step ran: `enroll`, `calibrate`, `evaluate`, or `gap`. |
| `shift_normalize` | true or false | Whether additive cross-device shift normalization was enabled. |
| `ratio_normalize` | true or false | Whether multiplicative per-session ratio normalization was enabled. |
| `max_false_match` | number, not always there | The false-match limit used by `calibrate` or `gap`. |
| `threshold` | number or null, not always there | The frozen or calibrated distance threshold. |
| `evaluation` | object of anything, not always there | Cohort evaluation counts, genuine accept and false match rates, and subject-grouped 95% intervals (present when `action` is `evaluate`). |
| `gap` | object of anything, not always there | Lookup-versus-monotone-threshold gap rows (present when `action` is `gap`). |

## Values

Some fields only have certain words as their value.

### `Answer`

| Value | Meaning |
| --- | --- |
| `yes` | The harness could explain the differences. |
| `cannot_tell` | These runs do not settle it. |
| `no` | It could not. |

### `Verdict`

| Value | Meaning |
| --- | --- |
| `confounded` | The agents have no completed runs in the same harness. The answer is yes. |
| `confounded_by_version` | They share one harness, but ran most tasks in different versions of it. The answer is yes. |
| `depends_on_harness` | What sets them apart in one harness does not fully carry over to the other. The answer is yes. |
| `no_runs` | One of them has no completed run with recorded actions. |
| `one_harness` | They share only one harness. |
| `too_few_tasks` | Both ran fewer than 10 of the same independent tasks in both harnesses. |
| `versions_differ` | What sets them apart holds in both harnesses, but different versions of these could also explain it. |
| `mixed_versions` | A harness ran in several versions, each with too few tasks to look at on its own. |
| `runs_go_on` | Up to the last cutoff, the harness does not seem to matter. But many runs go on after it, and their lengths speak against a NO. |
| `unclear` | The harness may matter, but these tasks do not settle it. |
| `no_difference` | The agents act too much alike to tell apart. The answer is no. |
| `holds` | What sets them apart holds in both harnesses. The answer is no. |

### `ScoreVerdict`

| Value | Meaning |
| --- | --- |
| `changes_with_harness` | The gap changes with the harness. |
| `unclear` | These tasks do not settle it. |
| `units_differ` | The scores of an agent in a harness are so small beside the others that they could have another unit. |
| `missing_scores` | The gap is about the same only as long as runs without a score are left out. |
| `holds` | The gap is about the same in both harnesses. |

### `CoverageStatus`

| Value | Meaning |
| --- | --- |
| `crossed` | Nothing is missing. In a plan, this is only about the parts `fit` and `selection`. |
| `collect` | Runs are missing there. |
| `confounded_no_overlap` | Some agents share no harness with the others. |

### `FactorStatus`

| Value | Meaning |
| --- | --- |
| `not_recorded` | No run has the field. |
| `constant` | All runs have the same value. |
| `crossed` | Every agent ran under every value. |
| `not_crossed` | Some agent never ran under some value. |

### `SplitRole`

| Value | Meaning |
| --- | --- |
| `fit` | Models learn from these runs. |
| `selection` | They choose between models. |
| `calibration` | They decide when a model may give a name. |
| `test` | They are for the test. |
| `outsider_dev` | Runs of outsiders for the audit and for choosing a model. |
| `outsider_calibration` | Runs of outsiders for the calibration. |
| `outsider_test` | Runs of outsiders for the test. |

### `WarningCode`

| Value | Meaning |
| --- | --- |
| `no_shared_runner` | Some agents share no harness with the others. |
| `setup_names_agent` | The recording setup alone names the agent. |
| `factor_not_crossed` | Some agent never ran under some value of a field in `vary`. |
| `agent_never_ran` | An agent has no usable run in one of the parts. |
| `empty_part` | A part has no tasks. |
| `record_missing` | Runs of listed agents lack a label or a context record. |
| `setting_of_one_task` | Most harnesses or most conditions occur in one task only. |
| `factor_unused` | A field in `vary` was never recorded, or never changed. |
| `outsiders` | The runs of outsiders cannot show what the study asks. |
| `events_missing` | Recordings look incomplete. |
| `labels_not_verified` | Nobody verified some labels. |
| `retention` | The study is older than `retention_days`, or does not say how old it is. |
| `test_tasks_seen` | `halbrand check` already used the tasks that are now kept for the test. |

### `ReasonLeftOut`

| Value | Meaning |
| --- | --- |
| `no_label` | Nobody labelled the run. |
| `labelled_after_test` | It got its label after the test. |
| `agent_in_other_part` | Its agent is used for another purpose than its task. |
| `by_split_table` | You left it out in your own table of parts. |

### `LimitedStep`

| Value | Meaning |
| --- | --- |
| `audit` | `halbrand audit` |
| `fit` | `halbrand fit` |
| `evaluation` | `halbrand test` |

### `EstimatorName`

| Value | Meaning |
| --- | --- |
| `majority` | Always scores the most common agent highest. |
| `single_feature` | Uses the one feature that separates the agents best. |
| `cell_purity` | Looks up which agent usually leaves exactly this key. |
| `logistic` | Logistic regression on all features. |
| `residual_logistic` | Logistic regression trained on per-harness mean-centered features with class-conditional Mahalanobis OOD gating. |
| `white_tree` | A small decision tree. |

### `InputKind`

| Value | Meaning |
| --- | --- |
| `feature_vector` | The numbers of a view. |
| `exact_key` | The key of a run. |

### `FrontierStatus`

| Value | Meaning |
| --- | --- |
| `exact` | Every number was proved. |
| `unresolved` | Some were not. |

### `FrontierPointStatus`

| Value | Meaning |
| --- | --- |
| `exact` | The minimum was proved. |
| `impossible` | No rule completes this many blocks. |
| `unresolved` | The minimum was not proved. |

### `FrontierMethod`

| Value | Meaning |
| --- | --- |
| `group_unions` | Every set of blocks was tried. |
| `key_subsets` | Every set of keys was tried. |
| `exact_branch_and_bound` | A search that leaves out what cannot be better. |
| `enumeration_limit` | The table was too wide to try everything. |

### `StopReason`

| Value | Meaning |
| --- | --- |
| `enumeration_limit` | The table was too wide to try everything. |
| `work_limit` | The limit `solver_work_limit` was reached. |
| `time_limit` | The limit `solver_time_limit_s` was reached. |

### `GateStatus`

Whether a model [may give a name](protocols.md#when-a-model-may-give-a-name). With any value but `open`, it names nobody.

| Value | Meaning |
| --- | --- |
| `open` | The model may give names. |
| `not_calibrated` | The model was never calibrated. `fit` always calibrates. |
| `no_calibration_trials` | No known run for calibration could be used. |
| `no_calibration_outsiders` | No run of an outsider for calibration could be used. To study the listed agents alone, set `outside_candidate_test = false`. |
| `no_threshold_met_outsider_limit` | Every choice of limits names too many outsiders. |
| `no_threshold_beats_silence` | Under the limits that name few enough outsiders, its names are not right often enough. |

### `SelectedBecause`

| Value | Meaning |
| --- | --- |
| `best_on_selection` | It did best on the runs for choosing a model. |
| `tied` | Both did equally well, so the one that you asked for with `--model` was kept. |
| `only_model` | Only one model was trained. |
| `no_selection_trials` | There were no runs for choosing, so the one that you asked for with `--model` was kept. |
| `chosen_for_test` | You named it when you started the test. |

### `TrainingData`

| Value | Meaning |
| --- | --- |
| `same` | The same runs, with the same labels. |
| `different` | Other runs or labels. |
| `unknown` | An earlier version of Halbrand did not record it. |

### `ClaimLevel`

| Value | Meaning |
| --- | --- |
| `operator_mode` | A person or a program. No study can use it. |
| `runner` | A harness. No study can use it. |
| `model_family` | A family of models. |
| `model_release` | One exact release of a model. |
| `enrolled_continuity` | A person. No study can use it. |

### `AssessmentState`

| Value | Meaning |
| --- | --- |
| `issued` | The model gave a name. |
| `abstain` | The model was not sure, or may not give names. |
| `insufficient` | The run shows too little, or did not finish. |
| `unsupported` | The view does not cover this kind of recording. |
| `degraded` | Events contradict each other or were lost. |
