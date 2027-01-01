# Study report: does the audit change decisions on real coding agents?

Run on 2026-12-31 under Halbrand 0.3.0 and the rules in [PLAN.md](PLAN.md), which were fixed before any comparison. It uses 3,456 public traces: four models, two harnesses and 432 SWE-bench Verified tasks. The 68 pilot tasks are left out. The exact aggregate numbers are in [results.json](results.json) and [explore.json](explore.json).

Some words in this report:

- A **cell** is one combination of a pair of models, a view and a cutoff. There are 72: six pairs, three views and four cutoffs.
- The **notebook** check is what an analyst might do without Halbrand. It says yes if a simple classifier tells the two models apart much better than a guess.
- The **zero-budget** check says yes if enough tasks can be named right without giving any outsider a name. The **exact audit** allows a few outsiders to get one.
- **Tolerant** means that up to 5% of the runs of known models may get a wrong name.
- A **trial** is a run. **Known** models are the two that a classifier may name, and **outsiders** are the other two.
- A **harness shortcut** is a difference that a classifier learned from the harness and not from the model.
- The **naming gate** decides when a classifier may give a name. A **threshold** is the lowest score that a name needs.

[Concepts](../../docs/concepts.md) explains these words, and the others such as view and cutoff.

## Findings

1. **The harness shortcut is real and large.** A classifier that tells two models apart on one harness falls to about chance on the other. This held for all six pairs of models. ([A later look](#a-later-look-at-the-harness-shortcut) shows that this average hides two things.)
2. **No setup worked.** In none of the 72 cells could a trained model name known agents reliably while leaving outsiders unnamed.
3. **The exact audit has not shown that it is better than a simpler check.** It disagreed with the simpler zero-budget check in 9 of 72 cells. Since no cell worked, the study cannot say which of the two was right.

So the coverage checks should lead, and the exact audit stays as an optional diagnostic.

## What the rules decided

| Rule | Result | Decision |
| --- | --- | --- |
| 1. Repeats | Every view repeats often enough at some cutoff | No view is retired |
| 2. Difference | 9 of 72 cells (12.5%), just over the 10% line | The exact audit is kept |
| 3. Being right | All 72 cells failed, so accuracy is undefined | Cannot be applied |
| 4. Harness | 6 of 6 pairs show a shortcut | Coverage across harnesses matters |

Rule 3 says when the audit may become the main result: if it predicts better than the simpler check whether a model works. No model worked, so the study cannot show this. The plan says what happens then: the coverage checks come first.

## Harness shortcut

Accuracy at telling two models apart on the same 86 test tasks, where 50% is chance. "Both" trains on both harnesses.

| Listed models | Same harness | Other harness | Both | Drop (95% interval) |
| --- | ---: | ---: | ---: | --- |
| Sonnet 4, GPT-5 | 89% | 52% | 83% | 37 points (35 to 40) |
| Sonnet 4, Kimi K2 | 79% | 56% | 72% | 23 points (20 to 25) |
| Sonnet 4, Qwen3-Coder | 68% | 52% | 66% | 16 points (13 to 20) |
| GPT-5, Kimi K2 | 85% | 56% | 80% | 29 points (26 to 32) |
| GPT-5, Qwen3-Coder | 87% | 51% | 81% | 37 points (34 to 39) |
| Kimi K2, Qwen3-Coder | 74% | 52% | 69% | 22 points (19 to 25) |

The same-harness score was higher in all 72 combinations of pair, view and cutoff. Training on both harnesses recovers most of the loss, which is what Halbrand's coverage plan asks for.

### A later look at the harness shortcut

Added on 2026-12-30, after the results above. They followed the plan, but the plan's measure has two flaws:

- **It averages over cutoffs.** Compared at each cutoff, accuracy in the other harness is often well below chance at the start of a run, and partly recovers by its end. "About chance" is the average of the two.
- **It mixes in the shift that a harness causes for everyone.** If a harness makes both models read more, a fixed threshold learned in the other harness fails, even if the models still differ in the same way.

`halbrand check` now compares two runs of the same task in the same harness, which cancels that shift, and reports each cutoff. With all the tasks that both models ran in both harnesses, the conclusion stands for all six pairs, and these are the numbers behind it:

| Models | | 5 steps | 10 steps | 20 steps | 40 steps |
| --- | --- | ---: | ---: | ---: | ---: |
| Sonnet 4, GPT-5 | Same harness | 90% | 96% | 98% | 99% |
| | Other harness | 45% | 31% | 47% | 93% |
| Sonnet 4, Kimi K2 | Same harness | 85% | 88% | 88% | 86% |
| | Other harness | 52% | 65% | 54% | 56% |
| Sonnet 4, Qwen3-Coder | Same harness | 78% | 78% | 77% | 79% |
| | Other harness | 72% | 51% | 49% | 61% |
| GPT-5, Kimi K2 | Same harness | 95% | 96% | 95% | 98% |
| | Other harness | 34% | 43% | 54% | 84% |
| GPT-5, Qwen3-Coder | Same harness | 91% | 96% | 98% | 99% |
| | Other harness | 40% | 31% | 49% | 90% |
| Kimi K2, Qwen3-Coder | Same harness | 81% | 87% | 86% | 88% |
| | Other harness | 62% | 56% | 72% | 78% |

[Is it the agent or the harness?](../../docs/harness-check.md#a-real-case) shows the whole report for GPT-5 and Qwen3-Coder.

The table uses the 500 tasks, or 447 with Kimi K2, whose other runs did nothing. They are not a sealed test, because the traces had been studied before.

## The checks

How many of the 18 cells at each cutoff each check approved. None of the approved cells worked.

| Cutoff | Notebook | Zero-budget, tolerant | Exact audit, tolerant |
| ---: | ---: | ---: | ---: |
| 5 steps | 18 | 0 | 2 |
| 10 steps | 18 | 9 | 16 |
| 20 steps | 16 | 18 | 18 |
| 40 steps | 16 | 18 | 18 |
| **All** | **68** | **45** | **54** |

- **The exact audit matters only for short cutoffs**, as the plan expected. All nine disagreements are at 5 or 10 steps, and in each the audit says yes where the zero-budget check says no.
- **From 20 steps on, the audit never finds that an outsider must be named.** So it rules nothing out there, although about 44% of `counts_v1` trials still share a feature vector with another task at 20 steps.
- **A yes from the audit is not a promise.** It only means that failure is not certain. 54 cells got a yes and none worked.
- Every solve finished, so no answer is missing.

Median share of development trials whose feature vector repeats on another task:

| View | 5 steps | 10 steps | 20 steps | 40 steps |
| --- | ---: | ---: | ---: | ---: |
| `counts_v1` | 99% | 88% | 44% | 9% |
| `counts_bit_v1` | 98% | 83% | 35% | 8% |
| `order_v1` | 96% | 49% | 6% | 3% |

## Why nothing worked

The naming gate stayed shut in 68 of 72 cells. In 66 of them, no threshold it tried kept outsider naming under 10% on calibration trials. In the other 2, no threshold did better than saying nothing. The 4 open gates reached at most 24% coverage on test tasks and failed either the coverage or error caps.

## Exploratory, after seeing the results

These numbers were not planned, and they decide nothing. The gate tries only nine score thresholds, none above 0.9, so [explore.py](explore.py) asks whether a finer search would have helped. Its output is in [explore.json](explore.json).

- With a threshold chosen on calibration trials from every score that occurs, 1 of 72 cells works (`white_tree`, 0 for `logistic`).
- The finer search also names too many outsiders on test tasks in 23 cells for `logistic` and 8 for `white_tree`. The test outsider is a model the calibration never saw.
- Even with a threshold chosen on the test trials themselves, the score alone never names more than 38% of known trials within both error limits.

## Limits

- Harness versions differ between models, so part of what looks like a model difference may be the harness version.
- Four models and two harnesses are too few to generalise. The cells share traces, so the counts are descriptive.
- Only the type and order of actions are used. Models may be easier to tell apart from content or timing, which this study does not read.
- Qwen3-Coder replaced Claude Opus 4.5, whose OpenHands run records no actions. PLAN.md lists every change.
- In the harness's own tool names, none of the 72 cells worked either. They are in `results.json` but stay out of the rules.

## Reproduce it

This downloads about 1 GB. The traces state no licence, so they are not included here, and `results.json` holds aggregate numbers only.

```sh
pip install numpy scikit-learn
python -I studies/swe_bench_harness/fetch.py ~/halbrand-data/swe-bench
python studies/swe_bench_harness/analyse.py ~/halbrand-data/swe-bench results.json
python studies/swe_bench_harness/explore.py ~/halbrand-data/swe-bench explore.json
```
