# Planning a Study

`halbrand plan` answers one question: does every agent have a run of every task in every harness? It also decides which tasks a model may learn from, and which ones stay unseen for the final test.

```sh
halbrand plan study.hb
```

```text
Does every agent have a run of every task in every harness (runner)?

NOT YET. 8 runs missing, from 8 of 8 fit and selection tasks. The calibration and test tasks
lack 4 runs.

What to collect:
  Agent  Harness  Missing from
  B      Y        12 tasks (t00, t01, t03, ...)
  -> Start with B in Y on t00.

How the runs are used:
  Part         Tasks  Agents  Runs  Usable  Missing  Used for
  fit              6       2    18      18        6  learning to tell agents apart
  selection        2       2     6       6        2  choosing a model
  calibration      2       2     6       6        2  deciding when to name an agent
  test             2       2     6       6        2  the final test

The recording setup alone names the right agent in 67% of runs. Chance is 67%.
```

Add `--json` for the full report, which is also stored as `report/plan.json`. The command exits with 0 if no run is missing in any part, with 3 if any is, and with 2 if the study cannot be planned. The report says the same in `complete`. If the study cannot be planned, nothing is stored.

You need a plan only to train a model. `train()` and `audit()` make one themselves.

## Which runs count

A run counts if it finished, lost no events, and has a label and a context record. The others are missing until they do. So you can register every trial at the start, and the plan shows what is left. If related tasks share a `task_lineage`, record it for at least one trial of each task before the first plan. Until then, Halbrand takes each block for a task of its own, and refuses to go on if a later record shows that it split related tasks. If a task was run more than once in the same way, one usable run is enough.

The status says how far the fit and selection tasks are, because a model is made from those:

| Status | Meaning |
| --- | --- |
| `crossed` | Every agent has a usable run of every fit and selection task, under every runner and condition. |
| `collect` | Runs are missing. You can train, with a warning. |
| `confounded_no_overlap` | Some agents share no runner with the others, not even through a third agent. A difference between them could come from the runner, so `train()` refuses unless you ask for a negative control. |

`train()` checks this again on the fit trials that it can really use. It also refuses if an agent has no such trial, because a model cannot name what it never saw. If an agent has no usable run in the calibration or test tasks, a warning says so in every report.

## Which tasks go where

Out of 30 tasks, 16 are used to learn from, 4 to choose a model, 4 to calibrate it and 6 to test it. Related tasks stay together, as `group_by` in `study.toml` defines them, and count as one. The first plan decides this from `seed`, the names of the tasks, and which of them a listed agent ran. The same study always gets the same split.

Small studies get fewer parts:

| Independent tasks | Fit | Selection | Calibration | Test |
| --- | --- | --- | --- | --- |
| 1 | 1 | 0 | 0 | 0 |
| 2 | 1 | 0 | 0 | 1 |
| 3 | 1 | 0 | 1 | 1 |
| 4 | 2 | 0 | 1 | 1 |
| 5 | 3 | 0 | 1 | 1 |
| 6 | 3 | 1 | 1 | 1 |

With one or two, `train()` refuses, because the model could not be calibrated or tested. It also refuses if one of these parts has no task left, for example because its runs were withdrawn. The next new task of a listed agent then goes there.

Outsiders are also split by the agent behind them, as described in [Protocols](protocols.md).

## When you add trials

Write the larger tables and run `plan` again. No trial changes its part:

- A new trial of a known task joins the part of that task.
- A new task goes to the part that lacks the most tasks. Fit, test and calibration come first if one of them has no task of a listed agent.
- A new outsider agent goes to the part with the fewest outsider agents.
- An outsider whose label was missing is placed once it has one.

Until then, `check()` and `evaluate()` refuse to go on, so that no trial is ignored without a word. A model does not know the trials that joined after it was trained. So `evaluate()` also refuses if the usable trials that it could learn from changed since, and asks you to train again before the test set is opened. Once a model was scored on the test set, nothing can join, because the result would no longer be from an unseen test. Make a new study with all trials instead.

A plan also refuses to go on if a trial's group, or the label of an outsider, changed after it was placed.

## Your own splits

`RunBundle.write_splits` stores splits that you made yourself. Halbrand checks that related trials are in one part and that every trial has a row. It never adds to them. To leave a trial out, give its row an `excluded_reason`.

## When the setup gives the agent away

If one agent always ran on a Mac and the other on Linux, a model can tell them apart without looking at what they did. The plan therefore trains a small classifier on the context records alone and tests it on tasks that it has not seen.

It warns if this classifier beats always naming the most common agent by at least 10 points, and is either right every time or better in so many tasks that luck would do that less than once in 20 times. The warning names the fields that give the agent away on their own.

This warning, and those about agents that share no runner, have no usable run in a part, or never ran under a value listed in `vary`, hold for every result of the study. So the audit, the fit, the evaluation and the report repeat them.
