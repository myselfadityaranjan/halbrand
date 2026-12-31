# How often is a comparison of two versions right?

This folder says how often `halbrand diff` gives a wrong answer. [How versions are compared](../../docs/method-diff.md) sums it up in words. Read on if you want the numbers, or if you want to measure them again.

The program [calibrate_versions.rs](../../crates/halbrand-check/examples/calibrate_versions.rs) makes up two versions of an agent whose true change is known. It asks for the answer many times and counts what it gets. Run it from the root of the repository:

```sh
run="cargo run --release -p halbrand-check --example calibrate_versions --"
$run results results.json
$run scores scores.json
$run related related.json
$run harness harness.json
$run needed needed.json
$run behaviour behaviour.json
$run strength strength.json
```

`results`, `behaviour` and `real` take about ten minutes each with 4 threads, and the others up to two.

## The files

Each file is a list of rows. The numbers in a row are percent of all studies that it counts.

| File | What it contains |
| --- | --- |
| `results.json` | The first answer, for each size of study, number of runs, solve rate, true change and margin. `coverage` is how often the 95% interval contains the true change. The last rows have a few large groups of related tasks next to single ones, and each group moves its own way on top of the true change |
| `scores.json` | The same for scores between 0 and 1. `change` is the true change of the mean score |
| `related.json` | The first answer if nothing changed on average, but each group of related tasks moves by some points one way or the other. `apart` is how many points, `groups` is how many tasks each group has, and `named` says whether the study names the groups. The last groups have the sizes of the 12 repositories in SWE-bench Verified |
| `harness.json` | The first answer if only the harness changed, while both versions of the agent were running. `upgraded` is the share of runs in the new harness, for the old and the new version. `refused` counts the studies without any number, and what is missing from 100% is CAN'T TELL |
| `needed.json` | The numbers of tasks that a report asks for if it cannot tell. [Its fields](#the-fields-of-neededjson) are explained below |
| `behaviour.json` | How often the second answer is YES, and how often the cost counts as changed. The cost never truly changes. `repeats` are the runs of each task by the old and the new version, and `runs` says how alike they are |
| `strength.json` | The same with the classifier, which can also lead to a NO (`alike`) |
| `real.json` | The answers for real runs, where a coin decides for each task which of two agents plays the old version. No difference is left, so every answer but `no_worse` is a false alarm |

### The fields of `needed.json`

A report can give two numbers of tasks. Each has a field of its own:

- **`margin`** is the number that tells a loss of the margin from no loss.
- **`this_change`** is the number that shows a change as large as the one in the study. It is left out if fewer than 50 studies gave it.

Both have the same three fields:

- **`asked`** is the share of the unclear studies that give this number.
- **`tasks`** has three numbers. A tenth, half and nine tenths of the reports asked for no more than these.
- **`settled`** is how often a new study with that many tasks had an answer.

## Measure on real runs

`real.json` needs runs that have scores: `$run real real.json trials.json`. The runs are those of [../swe_bench_harness](../swe_bench_harness) in mini-swe-agent. `trials.json` comes from [../harness_check/export.py](../harness_check/export.py), with `score` and `cost_usd` added to each trial from the per-task results that [SWE-bench/experiments](https://github.com/SWE-bench/experiments) publishes for the same runs.
