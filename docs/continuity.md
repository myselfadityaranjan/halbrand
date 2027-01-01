# Is it still the same person?

Halbrand has functions that compare a later session of a person with earlier sessions of the same person. They look at things such as the time between two keys, and say how far the later session is from the earlier ones.

> **Protocol B (CLI & Python).** Available via `halbrand continuity` and the Python module `halbrand.continuity`, with `--shift-normalize` (additive device-latency cancellation) and `--ratio-normalize` (multiplicative typing-speed cancellation). Validated on the public consented [CMU Keystroke Dynamics Benchmark](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/biometric_continuity) (51 real human subjects, 20,400 sessions: 85.3% natural GAR at 4.4% FMR with ratio normalization). Use only for research with people who agreed to take part, and read [Responsible use](responsible-use.md) first. How somebody types or points can be personal data.

The earlier sessions of a person make a **profile**. A later session is called a **probe**. It is compared with one profile only: that of the person whom it claims to come from. The functions never search for a person among many.

## See what it can and cannot do

[`examples/continuity_device_shift.py`](https://github.com/myselfadityaranjan/halbrand/blob/main/examples/continuity_device_shift.py) takes all steps with made-up people. Then it gives everybody a new device that makes their keys 25 milliseconds slower:

```text
  same device  strangers let in     7%  (95% interval: 3% to 14%)
  same device  people locked out    1%  (95% interval: 0% to 5%)
  new device   strangers let in     7%  (95% interval: 3% to 14%)
  new device   people locked out   88%  (95% interval: 80% to 94%)
```

On the same device, almost everybody is recognised. On the new one, 88 of 100 people are not. The program did not notice another person. It noticed another keyboard. So a large distance is never proof that somebody else is typing.

## The steps

<!-- run -->
```python
import random

from halbrand.continuity import (
    RobustContinuityComparator,
    evaluate_continuity_cohort,
    select_continuity_threshold,
)

features = {"feature_names": ["key_gap", "path_efficiency"], "units": ["milliseconds", "ratio"]}
all_valid = [[True, True]] * 6
rng = random.Random(1)


def person():
    """The usual key gap and the usual pointer path of a made-up person."""
    return rng.gauss(180, 40), rng.uniform(0.4, 0.95)


def session(who):
    return [[rng.gauss(who[0], 10), rng.gauss(who[1], 0.02)] for _ in all_valid]


def compare_all(people):
    """Compares everybody with their own profile and with that of one other person."""
    for i, who in enumerate(people):
        profile = comparator.enroll(f"person {i}", session(who), all_valid, **features)
        for other in (who, people[i - 1]):
            yield comparator.compare(
                profile, session(other), all_valid, is_genuine=other is who, **features
            )


# 1. Other people show how much each feature varies.
others = [person() for _ in range(100)]
comparator = RobustContinuityComparator()
comparator.fit_population(
    [row for who in others for row in session(who)],
    all_valid * len(others),
    **features,
    people=[i for i, _ in enumerate(others) for _ in all_valid],
)

# 2. A second group chooses the threshold, and a third one tests it.
threshold = select_continuity_threshold(compare_all([person() for _ in range(100)]))
if threshold is None:
    raise SystemExit("No threshold tells these people apart.")
report = evaluate_continuity_cohort(compare_all([person() for _ in range(100)]), threshold)
low, high = report["false_match_interval"]
print(f"strangers let in: {report['false_match_rate']:.0%} (95% interval: {low:.0%} to {high:.0%})")
```

<!-- printed -->
```text
strangers let in: 1% (95% interval: 0% to 5%)
```

Use three groups that have nobody in common, as here. A threshold always looks good on the people that it was chosen for.

Samples are lists or arrays with one row for each sample and one column for each feature. The mask has the same shape and says which values count.

### 1. Other people set the scales

`fit_population` learns how much each feature varies between people. `people` names the person of each row, and everybody has the same weight, however many samples they have. The scale of a feature is usually 1.4826 times the median distance from its median. For a bell curve, this is the standard deviation.

- A scale is never smaller than a difference that matters: 1 for `milliseconds`, `count`, `pixels` and `scroll_delta`, and 0.01 for `ratio` and `boolean_flag`.
- A feature that does not vary, or was measured in only one person, is not used. You get a warning.
- You also get a warning about each feature that was measured in fewer than 20 people, because its scale is rough.

### 2. Earlier sessions make the profile

`enroll` takes the median of each feature over the earlier samples. A feature with fewer than `min_samples` values, 3 by default, stays empty. The features must have the same names, units and order as in the first step.

### 3. The distance

`compare` divides the gap between the two medians of each feature by its scale, and takes the average over the features. A distance of 1 therefore means that the two sessions lie one scale apart on average.

Without a distance, `state` and `reason` say why:

| `state` | `reason` | Meaning |
| --- | --- | --- |
| `unsupported` | `features_differ_from_reference` | Other features, or the same ones in another order |
| `unsupported` | `incompatible_feature_units` | The same features in other units |
| `unsupported` | `input_mode_differs_from_reference` | For example touch against mouse and keyboard |
| `unsupported` | `unsupported_input_mode:...` | The mode is not in `allowed_input_modes` |
| `insufficient` | `probe_samples_..._below_min_...` | Fewer samples than `min_samples` |
| `insufficient` | `overlap_..._below_min_...` | Fewer features in common than `min_feature_overlap` |

### 4. The threshold

`select_continuity_threshold` chooses the largest distance that still counts as the same person. It accepts as many probes of the right person as it can, while at most 5% of the strangers match. `max_false_match_rate` changes this limit.

If no distance keeps to this limit, the function returns `None`, for example because strangers are nearer to a profile than its own person. Then these features cannot tell the people apart, and there is nothing to test.

It warns if there are too few people to show that the limit holds. Without a single false match among 10 people, the 95% interval still reaches 30.8%. It takes 72 people to bring it down to 5%.

### 5. The test

`evaluate_continuity_cohort` counts the matches at that threshold, and every probe without a distance.

- Test each condition on its own, such as the same device and a new one. An average hides the problem in the example above.
- Compare each stranger with one profile only. The intervals treat all comparisons with one enrolled person as one piece of evidence, but do not notice a stranger who appears with several.

## Keep a profile for later

The comparator and the profiles are plain values. Save `dataclasses.asdict(comparator)` as JSON, and restore it with `RobustContinuityComparator(**stored)`. The same works for a profile with `EnrolledReference`. A profile describes a person, so protect it like any other personal data.

## Would another threshold help?

`hb.profile_threshold_gap` compares the best threshold with the best rule of any kind that sees the same distances. If even the best rule lets too many strangers in, no threshold will help, because the distances say too little. If the best rule works and only the best threshold lets too many in, change how the distance is computed.

Distances are whole numbers from 0 here. A comparison without a distance is left out of the table and counts only in `assigned_pairs`.
