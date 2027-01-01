# Models and the sealed test

This page explains what `halbrand fit`, `halbrand test` and `halbrand compare` do: which models there are, when a model may give a name, and what makes the test a fair one. For the steps on a real screen, read [Recognise an agent](recognise.md) first.

## What a study needs before training

`halbrand fit` refuses to train if the study cannot support a model:

- **Some agents share no harness with the others**, not even through a third agent. A difference between them could then come from the harness. `--allow-negative-control` trains anyway, and every report says that the model is a [negative control](concepts.md#negative-control).
- **A listed agent has no usable run to learn from.**
- **There are too few tasks** to train, calibrate and test. It takes three independent ones, and three are far too few for a useful answer.

[Plan a study](plan.md) shows how to find and fix these problems.

## The models

`fit` trains two models: `logistic`, and `white_tree` as a second opinion. Choose others with `--model` and `--challenger`. `--challenger none` trains one model only.

| Model | How it scores an agent |
| --- | --- |
| `logistic` | By logistic regression on all numbers of the view, with an L2 penalty. |
| `residual_logistic` | By logistic regression trained on per-harness mean-centered features, paired with class-conditional Mahalanobis OOD distance and adaptive threshold/margin calibration. |
| `white_tree` | By a decision tree with at most five levels and at least three runs in each leaf. |
| `single_feature` | By logistic regression on the one number that separates the training runs best. |
| `cell_purity` | By the agent's share among training runs that have exactly the same [key](concepts.md#key). |
| `majority` | By the agent's share of all training runs. It ignores what the agent did, so it is a baseline. |

A model learns from the `fit` part alone. Missing numbers are filled with the median, and each number is scaled by its spread. Both come from the `fit` part too. If two splits of a tree are equally good, `seed` decides. In a small study, another seed can therefore change some names.

## When a model may give a name

A model stays silent until the `calibration` part shows that its names can be trusted. After that, it gives a run a name if three things are true:

1. The score of the best agent is high enough.
2. It is at least 0.10 above the score of the second best.
3. The run is not too different from the runs that the model learned from.

Calibration chooses the limits for the first and the third condition. It drops all limits under which too many outsiders get a name: more than 10%, unless `max_outsider_naming_rate` in [`study.toml`](settings.md) says otherwise. For the rest, it counts points: a right name gives one point, and a wrong name takes two away. The limits with the most points win. If they do not have more than 0 points, the model stays silent. If several are equal, fewer named outsiders win, then more right names, and then the stricter limits.

It tries only a few limits: nine for the score, from 0.50 to 0.90, and five for the distance. The [first study on real traces](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/swe_bench_harness) tried 72 combinations of agents, view and cutoff. In 66 of them no limits were good enough, so the model stayed silent. With a finer search, more models may give names, but they often name too many outsiders in the test.

`cell_purity` has no limits to choose. It gives a name if it learned from at least 5 runs with the same key, and at least 75% of them were from one agent. Calibration then decides whether it may give names at all. It must not name too many outsiders, and it needs more than 0 points.

`gate.status` in the reports says how it ended. With `open`, the model may give names. [The other values](reports.md#gatestatus) say why it may not.

## Which model is chosen

Both models name the runs of the `selection` part and the `outsider_dev` runs. Again, a right name gives one point, and a wrong name takes two away. A name for an outsider is a wrong name. The model with more points is chosen. If both have the same, it is the one from `--model`. `selected_because` in the reports [gives the reason](reports.md#selectedbecause).

`fit` warns if a model names more outsiders than the limit allows, here or in calibration, either in total or for one agent alone.

## What makes the test fair

`halbrand test` stops before it looks at any result if

- a setting changed since training,
- a model file is not the one that `fit` stored,
- a recording, a label, the context or the part of a training run changed,
- a test run was used in training, or is related to a run that was.

Every opening of the test set is counted. If you score a second model on it, a warning appears: whoever tries many models finds one that fits the test by luck. After the first opening, `plan` lets no run join the study. If you [divide the runs yourself](plan.md#your-own-splits), one still can. Then every later test names it, and warns that this is not the test that was planned.

`halbrand report` shows a test only while it still describes the study. If you change a setting or the data, the report leaves the result out and says what to run again.

## How to read the result

**Nothing is dropped without a count.** Right, wrong and silent add up to all runs of listed agents that have a label. The share of wrong names counts only the runs that got a name. Runs without a label, withdrawn runs and runs that you left out are counted on their own.

If a run was in the first test and a later one leaves it out, every later test names it and warns, and its block cannot be complete. If you withdraw the run after that, it counts as withdrawn and is not named any more. If you also take its row out of `assignments.parquet`, nothing says which block it was in. The test then warns how many such runs there are, because their blocks can count as complete.

**Intervals count groups, not runs.** Runs of one task are related, and so are tasks of one [group](concepts.md#group). A test with 162 runs of 6 tasks has 6 independent groups, and its intervals are wide. Outsiders count by agent. With fewer than two groups there is no interval. The method is the one of Korn and Graubard. An interval cannot know about a kind of group that is not in the test. If 1 in 20 groups is nearly always wrong, more than half of all tests with 12 groups have no such group. Their intervals can be [far too narrow](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md#answers).

`report/evaluation.json` has more than the screen shows:

| Field | What it tells you |
| --- | --- |
| `per_candidate` | The counts for each listed agent |
| `joint_task_success` | How many [blocks](concepts.md#block) are complete, which is what the [audit](feasibility.md) asks about |
| `slices` | The same counts for each harness, version, platform or other condition, and whether the model had learned from it |
| `paired_sensitivity` | How often the answer changes if only the harness changes, or only the agent |
| `calibration` | Whether a score of 0.8 is right in 80% of the cases |

## Compare two tested studies

`halbrand compare` puts the chosen models of two studies side by side, on the runs that both have tested. Here the second study uses another model:

<!-- run -->
```sh
halbrand demo --preset nine-agents --out first.hb
halbrand demo --preset nine-agents --out second.hb
halbrand fit second.hb --model cell_purity
halbrand test second.hb
halbrand compare first.hb second.hb
```

<!-- printed -->
```text
A: first.hb with logistic
B: second.hb with cell_purity
Changed: model, from logistic to cell_purity
Both models were trained on the same data.

162 trials compared, in 6 independent groups.

  Study  Right  Wrong  Silent  Outsiders named
  A        125      3      34          0 of 18
  B        159      3       0          0 of 18

Named right by both: 125. Only by A: 0. Only by B: 34. By neither: 3.
Right names: B has 34 more. Two equally good models would differ this much in 3.1% of cases.
Wrong names: as many by both models.
```

- A trial on this screen is one run of an agent.
- It uses runs with the same ID, the same recording and the same label. Others are counted and left out.
- It lists every setting that differs, and says whether both models learned from the same data.
- The 3.1% is a p-value. It asks how often two equally good models would differ this much, if the results of each group could as well have been the other way round. With 6 groups, it cannot get smaller than this.

To compare two versions of an agent, use [`halbrand diff`](compare-versions.md) instead.
