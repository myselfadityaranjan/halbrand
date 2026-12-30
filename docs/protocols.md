# Models and the sealed test

This page explains what `halbrand fit`, `halbrand test` and `halbrand compare` do: which models there are, when a model may give a name, and what makes the test a fair one. For the steps on a real screen, read [Recognise an agent](recognise.md) first.

## What has to hold before training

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
| `white_tree` | By a decision tree with at most five levels and at least three runs in each leaf. |
| `single_feature` | By logistic regression on the one number that separates the training runs best. |
| `cell_purity` | By the agent's share among training runs that have exactly the same [key](concepts.md#key). |
| `majority` | By the agent's share of all training runs. It ignores what the agent did, so it is a baseline. |

A model learns from the `fit` part alone. Missing numbers are filled with the median, and each number is scaled by its spread. Both come from the `fit` part too. If two splits of a tree are equally good, `seed` decides. In a small study, another seed can therefore change some names.

## When a model may give a name

A model stays silent until the `calibration` part shows that its names can be trusted. After that, it gives a run a name if all three conditions hold:

1. The score of the best agent is high enough.
2. It is at least 0.10 above the score of the second best.
3. The run is not too different from the runs that the model learned from.

Calibration chooses the limits for the first and the third condition. It drops all limits under which too many outsiders get a name: more than 10%, unless `max_outsider_naming_rate` in [`study.toml`](settings.md) says otherwise. From the rest, it takes the limits with the most right names, where each wrong name cancels two right ones. If several are equal, it prefers fewer named outsiders, then more right names, and then the stricter limits.

It tries only a few limits: nine for the score, from 0.50 to 0.90, and five for the distance. In the [first study on real traces](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/REPORT.md), no limits were good enough in 66 of 72 cases, so those models stayed silent. A finer search opened more of them, but often named too many outsiders in the test.

`cell_purity` has no limits to choose. It gives a name if it learned from at least 5 runs with the same key, and at least 75% of them were from one agent. Calibration then decides whether it may speak at all, by the same two rules.

`gate.status` in the reports says how it ended:

| Status | Meaning |
| --- | --- |
| `open` | The model may give names. |
| `no_threshold_met_outsider_limit` | It names too many outsiders under all limits. |
| `no_threshold_beats_silence` | Under the limits that name few enough outsiders, its names are not right often enough. |
| `no_calibration_trials` | There are no usable calibration runs. |
| `no_calibration_outsiders` | There are no usable calibration outsiders. Set `outside_candidate_test = false` to study the listed agents alone. |
| `not_calibrated` | The model was never calibrated. `fit` always calibrates. |
| `not_used` | A `cell_purity` model from an earlier version, which was never checked. Train again. |

With any status but `open` and `not_used`, the model names nobody.

## Which model is chosen

Both models name the runs of the `selection` part and of the `outsider_dev` runs. The one with more right names wins, where a wrong name again cancels two right ones, and naming an outsider is a wrong name. `selected_because` gives the reason:

| Reason | Meaning |
| --- | --- |
| `best_on_selection` | It did better than the other model. |
| `tied` | Both did equally well, so the one from `--model` is kept. |
| `no_selection_trials` | No usable selection run of a listed agent exists, so the one from `--model` is kept. |
| `only_model` | Only one model was trained. |
| `chosen_for_test` | You named it yourself with `halbrand test --model`. |

`fit` warns if a model names more outsiders than the limit allows, here or in calibration, either in total or for one agent alone.

## What makes the test fair

`halbrand test` stops before it looks at any result if

- a setting changed since training,
- a model file is not the one that `fit` stored,
- a recording, a label, the context or the part of a training run changed,
- a test run was used in training, or is related to a run that was.

Every opening of the test set is counted. A warning appears once another model was scored on it, because you could then choose the model that fits the test by luck. After the first opening, no run can join the study.

`halbrand report` shows a test only while it still describes the study. If you change a setting or the data, the report leaves the result out and says what to run again.

## How to read the result

**Nothing is dropped without a count.** Right, wrong and silent add up to all runs of listed agents that have a label. The share of wrong names is of the names given. Runs without a label, withdrawn runs and runs that you left out are counted on their own.

**Intervals count groups, not runs.** Runs of one task are related, and so are tasks of one [group](concepts.md#group). A test with 162 runs of 6 tasks has 6 independent groups, and its intervals are wide. Outsiders count by agent. With fewer than two groups there is no interval. The method is the one of Korn and Graubard. If a few groups are always wrong and all others right, a 95% interval is too narrow: it then holds the truth in about 9 of 10 simulated studies, and in 8 of 10 if the groups also differ much in size.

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

  Run  Right  Wrong  Silent  Outsiders named
  A      125      3      34          0 of 18
  B      159      3       0          0 of 18

Named right by both: 125. Only by A: 0. Only by B: 34. By neither: 3.
Right names: B has 34 more. Two equally good runs would differ this much in 3.1% of cases.
Wrong names: as many in both runs.
```

- It uses runs with the same ID, the same recording and the same label. Others are counted and left out.
- It lists every setting that differs, and says whether both models learned from the same data.
- The 3.1% is a p-value. It asks how often two equally good models would differ this much, if the results of each group could as well have been the other way round. With 6 groups, it cannot get smaller than this.

To compare two versions of an agent, use [`halbrand diff`](compare-versions.md) instead.
