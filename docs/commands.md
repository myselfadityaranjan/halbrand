# Commands

This page lists every command of `halbrand`, with its options and its exit codes. `halbrand check --help` shows the same about one command, in short.

| Command | What it does |
| --- | --- |
| [`check`](#halbrand-check) | Asks whether the harness could explain the differences between agents |
| [`diff`](#halbrand-diff) | Asks whether the new version of an agent is worse than the old one |
| [`import`](#halbrand-import) | Makes a study from a folder of traces |
| [`report`](#halbrand-report) | Shows what is known about a study so far |
| [`demo`](#halbrand-demo) | Makes a study whose answers are known, and checks it |

These are for [recognition studies](recognise.md), which train a model to name agents:

| Command | What it does |
| --- | --- |
| [`new`](#halbrand-new) | Makes an empty study from a `study.toml` |
| [`plan`](#halbrand-plan) | Says which runs are missing, and splits the tasks into parts |
| [`audit`](#halbrand-audit) | Says whether any model could name the agents, before you train one |
| [`fit`](#halbrand-fit) | Trains models and chooses one, without looking at the test tasks |
| [`test`](#halbrand-test) | Scores the trained models on the test tasks |
| [`compare`](#halbrand-compare) | Compares two tested studies on the runs that they share |
| [`withdraw`](#halbrand-withdraw) | Stops using the records of a run or a participant |
| [`continuity`](#halbrand-continuity) | Checks whether later sessions match one enrolled profile (Protocol B) |

`halbrand --version` prints the version, and `halbrand --help` prints the list of commands.

## What all commands have in common

- An error goes to the error output. It starts with `error:` and says what to do. Most errors are one line.
- `--json` prints one JSON object and nothing else. [Reports as JSON](reports.md) explains its fields.
- Every command ends with 0 if it is done, and with 2 if something is wrong. Some have more [exit codes](pipelines.md#exit-codes).
- `--help` works after every command.
- A study is a folder whose name ends in `.hb`. [Files of a study](data-contract.md) says what is in it.
- If you stop a command with Ctrl-C, the study stays as it was before.
- If another program is changing the same study, the command waits. After a second it says so.
- In a terminal, `check` and `diff` show how far they are if they take longer than a second.

## `halbrand check`

Asks whether the harness could explain the differences between agents. [Is it the agent or the harness?](harness-check.md) explains the answers.

Usage: `halbrand check [OPTIONS] <TRACES|STUDY>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<TRACES\|STUDY>` | required | A folder of traces, or a study. |
| `--agents <A,B>` | all agents | Look at these agents only. |
| `--harnesses <X,Y>` | all harnesses | Look at these harnesses only. |
| `--layout <LAYOUT>` | `{harness}/{agent}/{task}.json` | Where the path of a file names the harness, the agent and the task. [Import your traces](import.md) explains it. Only for a folder of traces. |
| `--tools <FILE>` | no file | A TOML file that says what tools do that Halbrand does not know. Only for a folder of traces. |
| `--cutoffs <N,N>` | `5,10,20,40` | The numbers of steps after which the check looks at each run. Only for a folder of traces. A study has them in its [settings](settings.md#change-a-setting). |
| `--json` | off | Print all numbers as JSON. |

A folder of traces is checked without writing anything. A study keeps the report in `report/check.json`, unless you chose `--agents` or `--harnesses`.

Exit codes: 0 if every answer is NO, 3 if any is YES, 4 if none is YES but some are CAN'T TELL.

<!-- run -->
```sh
halbrand check traces --agents careful,quick
```

## `halbrand diff`

Asks whether the new version of an agent is worse than the old one. Both versions must have run on the same tasks in the same harness. [Is the new version worse?](compare-versions.md) explains the answers.

Usage: `halbrand diff [OPTIONS] <OLD> <NEW>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<OLD>` | required | The runs of the old version: a folder of traces, or a study. |
| `<NEW>` | required | The runs of the new version: a folder of traces, or a study. |
| `--agents <OLD,NEW>` | the only agent | The agent to look at on each side. You need it if a side has several agents. One name stands for both sides. |
| `--margin <POINTS>` | `5` | The largest loss that you accept, in points of 100. Above 0 and below 100. |
| `--scores <LOWEST> <HIGHEST>` | from 0 to 1 | The lowest and the highest score that a run can get. |
| `--partial` | off | You left out tasks on purpose, so compare only the ones that both versions ran. |
| `--with-harness` | off | The harness changed as well, so judge the agent and its harness together. |
| `--layout <LAYOUT>` | `{harness}/{agent}/{task}.json` | As for `check`. |
| `--tools <FILE>` | no file | As for `check`. |
| `--cutoffs <N,N>` | `5,10,20,40` | As for `check`. |
| `--markdown` | off | Print a report for a pull request. Not together with `--json`. |
| `--json` | off | Print all numbers as JSON. |

The command writes nothing. [Tasks that a study keeps for its sealed test](compare-versions.md#compare-two-versions) are left out.

Exit codes: 0 if the new version is better or no worse, 3 if it is worse, 4 for CAN'T TELL.

<!-- run -->
```sh
halbrand diff traces-old traces-new --margin 10
```

## `halbrand import`

Makes a study from a folder of traces. [Import your traces](import.md) lists the formats and explains the layout.

Usage: `halbrand import [OPTIONS] <TRACES>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<TRACES>` | required | A folder of traces, or one file. |
| `--out <STUDY>` | required, except with `--list-tools` | The new study. The folder must be empty or not exist. |
| `--list-tools` | off | Only print the tools in the traces and what each counts as. The output can be used as the file for `--tools`. Not together with `--out`, `--outsider` or `--json`. |
| `--layout <LAYOUT>` | `{harness}/{agent}/{task}.json` | Where the path of a file names the harness, the agent and the task. `{group}`, `{run}`, `{version}` and `*` can be used too, and `harbor` stands for a jobs folder of Harbor. |
| `--tools <FILE>` | no file | A TOML file that says what tools do that Halbrand does not know. |
| `--cutoffs <N,N>` | `5,10,20,40` | The numbers of steps after which the study looks at each run. |
| `--outsider <AGENT>` | no agent | An agent that a model must not name. It is only used to test whether a model stays silent about [outsiders](concepts.md#listed-agent-and-outsider). You can give this option several times. |
| `--json` | off | Print all that was found as JSON. |

The study keeps what the command found in `report/import.json`.

<!-- run -->
```sh
halbrand import traces --out study.hb
```

## `halbrand report`

Shows what is known about a study so far, with one line for each command.

Usage: `halbrand report [OPTIONS] <STUDY>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<STUDY>` | required | The folder of the study. |
| `--format <FORMAT>` | `text` | `text` is a short text, `md` is a page in Markdown, and `json` has all numbers. |
| `--json` | off | The same as `--format json`. Not together with `--format`. |

The command writes nothing. It leaves out a result that may no longer be used, and says why.

<!-- run -->
```sh
halbrand report study.hb --format md > report.md
```

## `halbrand demo`

Makes a study whose answers are known, and checks it. [Made-up studies to try](demos.md) describes them.

Usage: `halbrand demo [OPTIONS]`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `--preset <PRESET>` | `harness` | `harness` shows how to check a comparison. `companion` and `nine-agents` show how to train a model that names agents. |
| `--out <STUDY>` | `demo.hb` | The new study. The folder must be empty or not exist. |
| `--traces <FOLDER>` | no folder | Write a folder of traces instead of a study, to try `check` and `import`. Not together with `--out`, `--preset` or `--json`. |
| `--seed <N>` | 111 | Another number makes another study. Nothing in `companion` is random, so it takes no seed. |
| `--json` | off | Print what is known about the study as JSON. |

<!-- run -->
```sh
halbrand demo --out demo.hb
```

## `halbrand new`

Makes an empty study from a `study.toml`. Use it for recordings that `halbrand import` cannot read. [Settings of a study](settings.md) lists what the file can say, and [Files of a study](data-contract.md#build-a-study-from-your-own-records) shows how to add the records.

Usage: `halbrand new [OPTIONS] <STUDY.TOML>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<STUDY.TOML>` | required | The description of the study. |
| `--out <STUDY>` | the name of the file, with .hb | The new study. The folder must be empty or not exist. |
| `--json` | off | Print the result as JSON. |

<!-- not run: this folder has no study.toml -->
```sh
halbrand new study.toml --out my-study.hb
```

## `halbrand plan`

Says which runs are missing, and splits the tasks into parts for training, calibration and the test. Run it again after you add runs or change `study.toml`. [Plan a study](plan.md) explains the parts.

Usage: `halbrand plan [OPTIONS] <STUDY>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<STUDY>` | required | The folder of the study. |
| `--json` | off | Print the full plan as JSON. |

The study keeps the plan in `report/plan.json` and the parts in `splits.parquet`.

Exit codes: 0 if the plan is complete, 3 if anything is missing.

<!-- run -->
```sh
halbrand plan study.hb
```

## `halbrand audit`

Says whether any model could name the agents, before you train one. [The audit](feasibility.md) explains the answer.

Usage: `halbrand audit [OPTIONS] <STUDY>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<STUDY>` | required | The folder of the study. |
| `--target <N>` | `min_complete_blocks` in `study.toml` | Blocks in which every run of a listed agent must get its right name. At least 1. |
| `--budget <N>` | `max_outside_names` in `study.toml` | Outsiders that may be given a name. |
| `--max-known-errors <N>` | `max_known_errors` in `study.toml` | Runs of listed agents that may be given a wrong name. |
| `--json` | off | Print the full report as JSON. |

The study keeps the report in `report/audit.json`.

<!-- run -->
```sh
halbrand audit study.hb --target 20 --budget 2
```

## `halbrand fit`

Trains models and chooses one, without looking at the test tasks. [Models and the sealed test](protocols.md) describes the models.

Usage: `halbrand fit [OPTIONS] <STUDY>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<STUDY>` | required | The folder of the study. |
| `--model <MODEL>` | `logistic` | The model to use unless the challenger does better: `majority`, `single_feature`, `cell_purity`, `logistic`, `residual_logistic` or `white_tree`. |
| `--challenger <MODEL>` | `white_tree` | A second model to compare it with: `majority`, `single_feature`, `cell_purity`, `logistic`, `residual_logistic` or `white_tree`, or `none`. |
| `--allow-negative-control` | off | Train even if a model could learn the harness instead of the agent. The result is labelled as such. |
| `--json` | off | Print the full report as JSON. |

The study keeps the models in `model/` and the report in `report/fit.json`.

<!-- run -->
```sh
halbrand fit study.hb --model white_tree --challenger none
```

## `halbrand test`

Scores the trained models on the test tasks. The study counts how often its test tasks were looked at, and every report says so.

Usage: `halbrand test [OPTIONS] <STUDY>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<STUDY>` | required | The folder of the study, after `halbrand fit`. |
| `--model <MODEL>` | all that were trained | Score this model alone: `majority`, `single_feature`, `cell_purity`, `logistic`, `residual_logistic` or `white_tree`. |
| `--json` | off | Print the full report as JSON. |

The study keeps the report in `report/evaluation.json`.

<!-- run -->
```sh
halbrand test study.hb
```

## `halbrand compare`

Compares two tested studies on the runs that they share, for example two models that were trained on the same runs. To compare two versions of an agent, use [`halbrand diff`](#halbrand-diff).

Usage: `halbrand compare [OPTIONS] <FIRST> <SECOND>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<FIRST>` | required | A study, after `halbrand test`. |
| `<SECOND>` | required | Another one. |
| `--json` | off | Print the full comparison as JSON. |

The command writes nothing.

<!-- not run: it needs two tested studies -->
```sh
halbrand compare first.hb second.hb
```

## `halbrand withdraw`

Stops using the records of a run, or of all runs of a participant. Models and reports that were made from them cannot be used any more, so make them again. [Files of a study](data-contract.md#withdrawing-a-trial-or-participant) says what is deleted and what stays.

Usage: `halbrand withdraw [OPTIONS] --reason <REASON> <STUDY> <RECORD>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<STUDY>` | required | The folder of the study. |
| `<RECORD>` | required | The id of a run (`trial_id`) or of a participant (`participant_id`). |
| `--reason <REASON>` | required | Why, for the list of withdrawals in the study. |
| `--delete` | off | Also delete the records, and the models and reports made from them, permanently. |
| `--json` | off | Print what was withdrawn and deleted as JSON. |

<!-- run -->
```sh
halbrand withdraw study.hb task-01/editor/quick --reason requested
```

## `halbrand continuity`

Runs Protocol B 1-to-1 continuity checks (enrolling profiles, calibrating a distance threshold, evaluating probes, or measuring the lookup-vs-threshold gap). [Human continuity](continuity.md) explains the method.

Usage: `halbrand continuity [OPTIONS] <INPUT>`

| Argument or option | Default | Meaning |
| --- | --- | --- |
| `<INPUT>` | required | JSON file describing features, population samples, enrolled profiles, and probes. |
| `--action <ACTION>` | `evaluate` | Step to run: `enroll`, `calibrate`, `evaluate` or `gap`. |
| `--shift-normalize` | off | Subtract per-probe median feature offset to cancel additive cross-device latency shifts. |
| `--ratio-normalize` | off | Divide each sample row by its positive median to cancel multiplicative speed shifts. |
| `--max-false-match <RATE>` | `0.05` | Maximum false-match rate allowed when choosing a distance threshold, from 0 to 1. |
| `--json` | off | Print the full report as JSON. |

<!-- not run: it needs a continuity cohort JSON file -->
```sh
halbrand continuity cohort.json --action evaluate --shift-normalize
```
