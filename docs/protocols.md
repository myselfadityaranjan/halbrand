# Research protocols

Halbrand has two recipes, each with its own rules. Protocol A asks which agent made a recording. Protocol B asks whether a later session fits one enrolled profile.

## Protocol A: which agent was it?

`Study.train()`, `Study.evaluate()` and `hb.compare_runs()` follow these steps, and so do `halbrand fit`, `halbrand test` and `halbrand compare`. The code is in the Rust crate `halbrand-hollin`.

### 1. Compare agents under the same conditions

Every agent must share runners and conditions with the others inside the same tasks. Only trials that finished without losing events count as collected. If some agents share no runner with the rest, even through a chain of others, the plan says `confounded_no_overlap` and training is refused. `train()` asks the same question again about the fit trials that hold enough evidence. With `allow_negative_control=True` you can train anyway. The reports of `fit`, `test` and `compare` are then marked as a negative control.

`plan()` also reports `context_shortcut_accuracy`: how often the agent can be guessed from the recording setup alone, on tasks that were not used to learn it. A high share means that agents and setups are mixed up. If it is clearly above chance, the plan and every later report warn about it. [Planning a study](plan.md) explains all checks.

### 2. Keep related trials together

Copies, retries and other trials of one task stay in one split. [Planning a study](plan.md) says how many tasks each split gets. Each has one purpose:

| Split | Purpose |
| --- | --- |
| `fit` | Models learn from these trials. |
| `calibration`, `outsider_calibration` | They decide when a model may name an agent. |
| `selection`, `outsider_dev` | They choose between models. |
| `test`, `outsider_test` | They are sealed until `evaluate()`. |

Outsiders are trials of agents that the model does not know. They are also split by the agent behind them, so the outsiders in the test are new. This needs at least three outsider agents. With two, development and calibration share one. With one, none is left for the test. An outsider trial whose task and agent fall in different splits is excluded, and `plan()` says how many were.

### 3. Learn from the fit trials alone

Gaps in the features are filled with the median, and each feature is scaled by its spread. Both come from the fit trials. A trial whose features have another order, unit or cutoff than in training is refused.

A trial of a known agent without a label cannot be used. `plan()` warns about them, and `unlabelled_trials` in `fit.json` counts them for each split. Outsiders are used with or without a label.

| Model | How it scores an agent |
| --- | --- |
| `majority` | By the agent's share of the fit trials. It is a baseline that ignores the evidence. |
| `single_feature` | By logistic regression on the one feature that separates the fit trials best. |
| `cell_purity` | By the agent's share among fit trials with exactly the same evidence. |
| `logistic` | By logistic regression on all features, with an L2 penalty. |
| `white_tree` | By a decision tree with at most five levels and at least three trials in each leaf. If two splits are equally good, `seed` decides. In a small study, another seed can therefore give some trials another name. |

### 4. Name an agent only when calibration supports it

A model may answer with silence, and it does so until calibration shows that its names can be trusted. This rule is the gate. It names a trial if the best score is high enough, is at least 0.10 above the second best, and the trial is not too far from the fit trials.

Calibration tries nine limits for the best score, from 0.50 to 0.90 in steps of 0.05. For the distance it tries 4.5 standard deviations, and the distances within which 90%, 95%, 99% and all of the known calibration trials lie. It drops all limits that name more than `max_outsider_naming_rate` of the calibration outsiders. Among the rest it takes the limits that earn the most, where a wrong name costs twice what a right one earns. If several earn the same, it takes the ones with the fewest outsiders named, then the most right names, and then the strictest limits.

`cell_purity` has nothing to choose. It names a trial if at least 5 fit trials had the same evidence and at least 75% of them were from one agent. The same check applies: if it names too many calibration outsiders, or if its names are not worth more than silence, it stays silent.

`gate.status` in the reports is one of:

| Status | Meaning |
| --- | --- |
| `open` | The model may name agents. |
| `not_calibrated` | The model was never calibrated. `train()` always calibrates. |
| `no_calibration_trials` | There are no usable calibration trials. |
| `no_calibration_outsiders` | There are no usable calibration outsiders. Set `outside_candidate_test = false` to study only the listed agents. |
| `no_threshold_met_outsider_limit` | Every choice of limits names too many outsiders. |
| `no_threshold_beats_silence` | No limits give names that are right often enough. |
| `not_used` | A `cell_purity` model from an earlier version, which was never checked. Train again. |

A model with any status but `open` and `not_used` names nobody.

### 5. Select one model before the test

Both models are applied to the `selection` and `outsider_dev` trials, with their gates as calibrated. The one whose right names minus twice its wrong names is larger is selected, and naming an outsider is a wrong name. `selected_because` says how it came about:

| Reason | Meaning |
| --- | --- |
| `best_on_selection` | It did better than the other model. |
| `tied` | Both did equally well, so the one you asked for first is kept. |
| `no_selection_trials` | There were no usable `selection` trials of known agents, so the one you asked for first is kept. Outsiders alone do not select a model. |
| `only_model` | Only one model was trained. |
| `chosen_for_test` | You named it yourself with `--model` when you started the test. |

`selection` in `fit.json` counts right, wrong and silent answers, and shows for each outsider agent how many of its trials were named. The gate has not seen these outsiders, so it may not hold for them. The report warns you if a model names more of them than the limit allows, either all together or one agent alone. The calibration outsiders are checked in the same way, since the gate itself only looks at all of them together.

The warning gives the total, lists the three worst agents and counts the others. As long as the total is within the limit, one name from an agent is no reason for a warning, because an agent with a few trials is over the limit after a single name.

### 6. Test once, on what was planned

`evaluate()` stops before it looks at any result if

- a setting changed since training,
- a model file is not the one that `fit.json` describes,
- a recording, a label, the context or a split of the training trials changed,
- a test trial was used in training, or is related to a trial that was.

`report()` shows an evaluation only while it still describes the study. It leaves the evaluation out, and says why, if the models, the settings in `study.toml`, the selected model, the training data or the test data are not the same any more. The settings are the ones that shape a model (`candidates`, `extract`, `gate`, `group_by`, `outside_candidate_test`, `primary` and `seed`), and also `claim` and `vary`. An edit of `study.toml` counts at once, even before you run `plan` again. Data are the recordings, labels, context and splits. If you chose the model yourself for the test, a later selection does not matter. `compare` refuses such a run. The message says whether to run `fit` and `test` again or only `test`. That counts as one more opening of the test set.

No test trial is dropped without a count:

- **Right, wrong, silent.** Shares are of all labelled trials. The error rate is of the names given, and it is empty if there are none.
- **Unlabelled.** Nobody can say whether a name is right, so these trials are counted on their own.
- **Withdrawn.** They are counted, take no part in any share, and their block cannot pass.
- **Left out.** `excluded_reason` in `splits.parquet` takes a trial out of the test. The evaluation says how many there are. If a trial was in the first test and a later one leaves it out, every later evaluation names it and warns, and its block cannot pass. If the trial is withdrawn after that, it counts as withdrawn and is not named any more. If you also take its row out of `assignments.parquet`, nothing says which block it was in. The evaluation then warns how many such trials there are, because their blocks can pass. Trials that joined after the first test are named as well.
- **Outsiders.** Named trials are counted in total and for each outsider agent, with the same warning as in step 5.
- **Blocks.** A block passes if every known trial that was planned for it got the right name.
- **Pairs.** `paired_sensitivity` compares trials of one block that differ only in the runner, or only in the agent. Repeats are not pairs. Neither are trials with another `condition` or another value of a field in `vary`. Differences in other context fields are not checked, so list everything that you changed on purpose in `vary`.
- **Conditions.** `slices` holds the same counts for every recording condition.
- **Scores.** `calibration` says whether a score of 0.8 is right in 80% of cases, for all scored trials and for the named ones alone. A score that is not between 0 and 1 is left out and counted under `invalid_scores`.

Intervals treat related trials as one piece of evidence: known trials by `group_by`, outsiders by agent. They use the method of Korn and Graubard, which stays honest with a handful of groups. If all groups agree, each group counts as one trial, so that a perfect small test does not look certain. There is no interval with fewer than two groups.

A large group next to small ones counts for more than each of them, but not for as much as its size suggests. The interval works with the number of equal groups that would say as much, so it gets wide if one group holds most of the trials. In simulated tests with 3 to 12 groups, one of them up to 200 times as large as each of the others, a 95% interval held the truth in at least 95% of cases. It can still be too narrow if a few groups are all wrong and the rest all right: then it holds in about 9 of 10 studies, and in 8 of 10 if the sizes also differ a lot.

### 7. Compare two runs on the trials they share

`compare` takes the selected model of each run. It uses trials with the same ID, the same recording and the same label. The others are counted under `left_out`, `only_in_a` and `only_in_b`. It lists every setting that differs, `claim` and `vary` included, and says whether both models were trained on the same data and whether a run is a negative control. The p-value asks how often two equally good runs would differ this much, if each group of related trials could as well have come out the other way round.

## Protocol B: is it still the same person?

!!! warning "Experimental"
    Protocol B is a set of library functions, tested only on made-up people. It has never been run on data from real people, and it is not available from `hb.Study` or the command line. Use it only for research with people who agreed to take part.

A later session, the probe, is compared with the one profile that it claims to belong to. It is never searched for among many. [`examples/continuity_device_shift.py`](https://github.com/myselfadityaranjan/halbrand/blob/main/examples/continuity_device_shift.py) runs all steps.

```python
from halbrand.hollin import (
    RobustContinuityComparator,
    evaluate_continuity_cohort,
    select_continuity_threshold,
)

features = {"feature_names": ["key_gap", "path_efficiency"], "units": ["milliseconds", "ratio"]}
comparator = RobustContinuityComparator()
comparator.fit_population(values, mask, **features, people=person_of_each_row)
profile = comparator.enroll("person 1", earlier, earlier_mask, **features)
result = comparator.compare(profile, later, later_mask, is_genuine=True, **features)
```

Samples are lists or arrays with one row per sample and one column per feature. A mask has the same shape and holds true and false, or 1 and 0. A value counts only if its mask is true and it is a finite number.

The comparator and the profiles are dataclasses of plain values. To keep them until a later session, save `dataclasses.asdict(comparator)` as JSON, and restore it with `RobustContinuityComparator(**stored)`. The same works for `EnrolledReference`. What you restore is checked when you use it.

### 1. Other people set the scales

`fit_population` learns how much each feature varies, from people who are neither enrolled nor tested. `people` names the person of each row. Everybody has the same weight, however many samples they have. The scale of a feature is

- the median distance from its median, times 1.4826, which is the standard deviation if the values follow a bell curve,
- or the standard deviation itself if more than half of the values are the same,
- but at least the smallest difference that matters in its unit: 1 for `milliseconds`, `count`, `pixels` and `scroll_delta`, and 0.01 for `ratio` and `boolean_flag`. `dimensionless` has no such limit.

A feature that does not vary, or was measured in only one person, is not used. You get a warning about it, and also about every feature that was measured in fewer than 20 people, because its scale is rough then. Fewer than 2 people are refused.

### 2. Earlier sessions make the profile

`enroll` takes the median of each feature over the earlier samples. A feature with fewer than `min_samples` values stays empty. The features must have the names, the units and the order of the population.

### 3. The distance is an average over the features

`compare` takes the gap between the medians of the probe and the profile, divides it by the scale of the feature, and averages this over all features that both have. So a distance of 1 means that they usually lie one scale apart, whether a feature is a time or a ratio. Without a distance, `reason` says why:

| `state` | `reason` |
| --- | --- |
| `unsupported` | `features_differ_from_reference`: other features, or the same ones in another order |
| `unsupported` | `incompatible_feature_units` |
| `unsupported` | `input_mode_differs_from_reference`, for example touch against mouse and keyboard |
| `unsupported` | `unsupported_input_mode:...`: the mode is not in `allowed_input_modes` |
| `insufficient` | `probe_samples_..._below_min_...`: fewer samples than `min_samples` |
| `insufficient` | `overlap_..._below_min_...`: fewer features in common than `min_feature_overlap` |

### 4. The threshold is chosen before the test

`select_continuity_threshold` matches as many genuine probes as it can within a limit on false matches, 5% unless you say otherwise. The strictest threshold wins a tie, and there is none if no genuine probe can be matched. Choose it on one group of people and test it on another.

It warns if there are too few enrolled people to show that the limit holds. Without a single false match among 10 people, the 95% interval still reaches 30.8%. It takes 72 people to bring it down to 5%.

### 5. The test counts everybody

`evaluate_continuity_cohort` counts matches at that threshold, and every probe without a distance. Evaluate each condition on its own, such as the same device and a new one. The 95% intervals treat all comparisons with one enrolled person as one piece of evidence. If a stranger is compared with several profiles, that is not taken into account, so compare each stranger with one. `warnings` says what so few people cannot show.
