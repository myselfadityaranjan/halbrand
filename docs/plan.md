# Plan a study

`halbrand plan` answers one question: does every agent have a run of every task in every harness? If not, it says which runs to collect. It also decides which tasks a model may learn from, and which ones nobody looks at until the final test.

You need a plan only if you want to [recognise agents](recognise.md). `halbrand check` works without one. You cannot undo a plan. From then on, `halbrand check` leaves the test tasks of this study alone.

<!-- run -->
```sh
halbrand plan study.hb
```

This is the answer for a study in which agent B has not run in harness Y yet:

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

Chance is 67% here because agent A made two thirds of these runs. Always saying "A" is right that often.

| Answer | `status` in `--json` | What to do |
| --- | --- | --- |
| YES | `crossed` | Go on with `halbrand audit`. |
| NOT YET | `collect` | Collect the runs in the list, and [add them to the study](#when-you-add-runs). You can train without them, with a warning. |
| NO | `confounded_no_overlap` | Run the agents in the same harness. Some agents share none with the others, not even through a third agent, so a difference between them could come from the harness. `halbrand fit` refuses. |

The status looks at the `fit` and `selection` tasks only, because a model is made from those. If only the other parts lack runs, the answer is NOT YET, but the status is `crossed`. So let a script read `complete` or the [exit code](pipelines.md#exit-codes), which look at every part.

`--json` prints the full report, which is also stored as `report/plan.json`. `halbrand audit` and `halbrand fit` make a new plan by themselves.

## Which runs are expected

Every listed agent should run every task in each harness that any listed agent used. So if you tried a harness on one task only, the plan asks for all other tasks in this harness too. If a task was run more than once in the same way, one usable run is enough.

A run can be used if it finished and lost no events. An import takes care of the rest. If you [write the records yourself](data-contract.md#build-a-study-from-your-own-records), four more rules matter:

- A run also needs a label, which names the agent, and a context record, which names the harness as `runner`. The answer stays NOT YET while a planned run lacks one of them. If it will never have them, [withdraw](data-contract.md#withdrawing-a-trial-or-participant) the run. Then run the task again, unless the agent has another usable run of it in this harness.
- A context record can also name a `condition`, such as a step limit. Then every listed agent should run every task under each condition too.
- Use `runner` and `condition` only for things that you can change while the task stays the same. Record anything else in a field of your own. The plan warns if most runners or conditions occur in one task only.
- The plan refuses a study that lacks more than 500,000 runs.

## Which tasks go where

Out of 30 tasks, 16 are used to learn from, 4 to choose a model, 4 to calibrate it and 6 to test it. Related tasks stay together, as `group_by` in `study.toml` defines them, and count as one.

Small studies get fewer parts:

| Independent tasks | Fit | Selection | Calibration | Test |
| --- | --- | --- | --- | --- |
| 1 | 1 | 0 | 0 | 0 |
| 2 | 1 | 0 | 0 | 1 |
| 3 | 1 | 0 | 1 | 1 |
| 4 | 2 | 0 | 1 | 1 |
| 5 | 3 | 0 | 1 | 1 |
| 6 | 3 | 1 | 1 | 1 |

With one or two, `fit` refuses, because the model could not be calibrated or tested.

The first plan decides which task goes where. It uses `seed`, the names of the tasks, and which of them a listed agent ran. The same study always gets the same split.

**Outsiders** are also split by agent, so that the test has some that the model never met. This takes at least three outsider agents. With two, one of them is used both for choosing a model and for calibration, and the other for the test. With one, no outsider is left for the test. An outsider run whose agent and task belong to different parts is left out, and the plan says how many there are.

## When the setup gives the agent away

If one agent always ran on a Mac and the other on Linux, a model can tell them apart without looking at what they did. So the plan tries to name the agent from the [recording setup](concepts.md#recording-setup) alone, on tasks that it did not learn from. It uses all fields together, each field, and each pair of fields.

The simplest guess is to always give the name of the most common agent. The plan warns if the recording setup is right at least 10 points more often than this guess, and chance does not explain it:

- **If one field, or all fields together, name the right agent in every run**, the plan always warns. A model could learn the setup, even if it became like this by accident.
- **For one field**, the plan swaps the agents of each task at random, many times. It names the field if fewer than 5% of these swaps fit the field as well as the real agents do. If several fields differ between agents, they share the 5%.
- **For a pair, and for all fields together**, the setup must beat the guess in so many tasks that chance would do that less than 1 time in 20. A pair must also beat each of its fields that says something alone, so that a random field is not blamed for what the other one says.

The warning first names the fields that give the agent away alone, and then the pairs that say more, such as `platform with runner`. It shows at most three pairs, and `report/plan.json` has all of them. Every later result repeats the warning.

- **Two fields can give the agent away together, even if neither does so alone.** Say agent A ran on a Mac in one harness and on Linux in the other, and agent B the other way round. Then platform and harness together name the agent every time. Three or more fields are not searched for such a combination.
- **No warning is no proof.** In a small study, chance can explain a lot. The plan can also warn by mistake. [Known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md#answers) says how often.

A field that is not right in every run needs enough tasks. These are the fewest independent tasks in `fit` and `selection` that show a field that was recorded in only one of two harnesses:

| Fields that differ between agents | 2 agents, each with its own value | 4 agents, two for each value |
| ---: | ---: | ---: |
| 1 | 6 | 3 |
| 5 | 8 | 4 |
| 15 | 10 | 5 |

A field that is recorded in every run, but is wrong in some, can need one task fewer, or several more.

A pair needs enough tasks even if it is right in every run, because in a small study one of many pairs is right by chance. If there are fewer, the plan says so:

| Fields that differ between runs | Fewest tasks that can show a pair |
| ---: | ---: |
| 2 | 6 |
| 4 | 8 |
| 8 | 11 |
| 17 | 13 |

## Plan before you have all runs

You can do this only if you [write the records yourself](data-contract.md#build-a-study-from-your-own-records). You can register every run at the start, and the plan shows what is left. It needs one run of a listed agent with a label and a context record, because such records name the harnesses to compare. You can write them before the run starts.

Record two things early, because a later record can show that related tasks were already split, and Halbrand then refuses to go on:

- **`task_lineage`**, if tasks are related: for at least one run of each task before the first plan.
- **Any other field in `group_by`**: also for at least one run of each task. If the field differs between the runs of one task, every run must record it.

## When you add runs

**If you imported traces**, put the new files into the same folder. Import the folder again with a new name after `--out`, and plan the new study. An import never changes a study that is there. Do this before you train, because the new study divides the tasks again.

**If you write the records yourself**, write the tables again with the old and the new runs, and run `halbrand plan` again. No run changes its part:

- A new run of a known task joins the part of that task.
- A new task goes to the part that lacks the most tasks. Fit, test and calibration come first if one of them has no task of a listed agent.
- A new outsider agent goes to the part with the fewest outsider agents.

Until you plan again, `check` and `test` refuse to go on, so that no run is ignored without a word. If runs were added that the model could have learned from, `test` asks you to train again first.

Once a model was scored on the test set, `plan` lets no run join, because the test would no longer be unseen. Make a new study with all runs instead.

## Your own splits

You can also decide yourself which run goes where, and store it with `RunBundle.write_splits` in Python. Halbrand checks that related runs are in one part and that every run has a row, and never changes the table. To leave a run out, give its row an `excluded_reason`. If a run joins the test after a model was scored on it, every later test names the run and warns. [Train in one harness and test in another](python.md#train-in-one-harness-and-test-in-another) is an example.
