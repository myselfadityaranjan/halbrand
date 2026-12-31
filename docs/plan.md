# Planning a Study

`halbrand plan` answers one question: does every agent have a run of every task in every harness? It also decides which tasks a model may learn from, and which ones stay unseen for the final test.

<!-- run -->
```sh
halbrand plan study.hb
```

<!-- not printed: tests/test_plan.py compares it with a study that lacks runs -->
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

Add `--json` for the full report, which is also stored as `report/plan.json`. The command exits with 0 if the answer is yes, with 3 if it is not, and with 2 if the study cannot be planned. The report says the same in `complete`. The report and the splits are stored together or not at all.

You need a plan only to train a model. `train()` and `audit()` make one themselves.

## Which runs are expected

Every listed agent should run every task under each `runner` and each `condition` that any listed agent used. It does not matter which part of the study showed them first: a harness that was tried on a single task is missing from all the others.

So use `runner` and `condition` only for something you can change while the task stays the same. If a value describes the task or a single run, record it in a field of your own. The plan warns if most runners or most conditions occur in one task only, and refuses a study that lacks more than 500,000 runs.

## Which runs count

A run counts if it finished, lost no events, and has a label and a context record. The others are missing until they do. If a task was run more than once in the same way, one usable run is enough. The answer stays "not yet" while a planned run has no label or no runner, because it could be a run of another harness. If that run will never have them, withdraw it.

You can register every trial at the start, and the plan shows what is left. It needs one trial of a listed agent with a label and a context record, because such records name the harnesses to compare. You can write them before the trial runs. Until a trial has a context record, it is grouped like the other runs of its task. This has two limits:

- If related tasks share a `task_lineage`, record it for at least one trial of each task before the first plan. Until then, Halbrand takes each block for a task of its own, and refuses to go on if a later record shows that it split related tasks.
- If you group by other fields, at least one trial of each task must record them before the first plan. If a field differs between the runs of one task, as `runner` does, every trial must record it.

A task keeps its group if the records that named it are withdrawn or deleted later.

Grouping by such a field spreads the runs of one task over several parts. A run is then missing only if no part has it. It is counted in the part that has other runs of this task under the same runner and condition, or else in the first part that has the task.

The status says how far the fit and selection tasks are, because a model is made from those:

| Status | Meaning |
| --- | --- |
| `crossed` | Every agent has a usable run of every fit and selection task, under every runner and condition. |
| `collect` | Runs are missing. You can train, with a warning. |
| `confounded_no_overlap` | Some agents share no runner with the others, not even through a third agent. A difference between them could come from the runner, so `train()` refuses unless you ask for a negative control. |

A model learns only from the fit tasks, so the plan also looks at those alone. It warns if agents share no runner there, or if an agent has no usable run there, because a model cannot name what it never saw. `train()` refuses in both cases. If an agent has no usable run in the calibration or test tasks, a warning says so.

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
- An outsider that was left out, for example because it had no label, is looked at again. After the test set was opened, it stays out.

Until then, `check()` and `evaluate()` refuse to go on, so that no trial is ignored without a word. A model does not know the trials that joined after it was trained. So `evaluate()` also refuses if the usable trials that it could learn from changed since, and asks you to train again before the test set is opened. Once a model was scored on the test set, nothing can join, because the result would no longer be from an unseen test. Make a new study with all trials instead.

A plan also refuses to go on if a trial's group changed after it was placed, or the label of an outsider that is in use.

## Your own splits

`RunBundle.write_splits` stores splits that you made yourself. Halbrand checks that related trials are in one part and that every trial has a row. It never adds to them. To leave a trial out, give its row an `excluded_reason`. [Train in one harness and test in another](python.md#train-in-one-harness-and-test-in-another) is an example.

## When the setup gives the agent away

If one agent always ran on a Mac and the other on Linux, a model can tell them apart without looking at what they did. The plan therefore trains small classifiers on the context records alone and tests them on tasks that they have not seen. One classifier sees all fields, and each field and each pair of fields has one of its own.

A pair can say what neither field says alone. If agent A ran on a Mac in one harness and on Linux in the other, and agent B the other way round, then platform and harness together name the agent every time. Combinations of three or more fields are not looked for one by one.

The plan warns if a classifier beats always naming the most common agent by at least 10 points, and luck does not explain it:

- **A classifier that is right in every run** needs no further proof. A model could learn the setup instead of the agent, even if it was an accident.
- **One field**: The plan swaps the agents of each task at random, many times. It names the field if fewer than 5% of these swaps go with the field as closely as the real agents do. If several fields differ between agents, they share the 5%. All runs of one agent in a task are swapped together.
- **All fields together, or a pair**: The classifier must be better in so many tasks that luck would do that less than once in 20 times.

So a field can give the agent away even if each agent has a pool of machines, if two of four agents share a platform, or if only some runs record it. But a small study has few ways to swap its agents, so luck can explain more. These are the fewest fit and selection tasks that can show a field which is not recorded in every run:

| Fields that differ between agents | 2 agents, each with its own value | 4 agents, two for each value |
| --- | --- | --- |
| 1 | 6 | 3 |
| 5 | 8 | 4 |
| 15 | 10 | 5 |

A pair is compared not only with chance, but also with each of its fields that says something on its own, so that a random field is not blamed for what its partner says.

The warning names the fields that give the agent away on their own, and then the pairs that say more, such as `platform with runner`. The best come first, and the warning shows at most three pairs. `plan.json` has all of them.

A pair always needs enough tasks, even if it is right every time, because one of many pairs is right by luck in a small study. The more fields there are, the more tasks it takes. Only independent fit and selection tasks count:

| Fields that differ between runs | Fewest tasks that can show a pair |
| --- | --- |
| 2 | 6 |
| 4 | 8 |
| 8 | 11 |
| 17 | 13 |

If there are fewer, the plan says so.

This warning, and those about agents that share no runner or never ran under a value listed in `vary`, hold for every result of the study. So the audit, the fit, the evaluation and the report repeat them. The same is true if an agent has no usable run to learn from. If it has none in the calibration tasks, the fit and the evaluation say so, and if it has none in the test tasks, the evaluation does. The evaluation looks at the runs as they are when it starts, and stores the plan again.
