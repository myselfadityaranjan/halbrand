# How often is a comparison of two versions right?

[calibrate_versions.rs](../../crates/halbrand-check/examples/calibrate_versions.rs) compares made-up versions whose true change is known, and counts the answers. [The documentation](../../docs/compare-versions.md#how-often-it-is-wrong) summarises them.

```sh
run="cargo run --release -p halbrand-check --example calibrate_versions --"
$run results results.json
$run scores scores.json
$run needed needed.json
$run behaviour behaviour.json
$run strength strength.json
```

Each takes up to three minutes with 6 threads. The numbers are percent of all studies in a row.

| File | What it holds |
| --- | --- |
| `results.json` | The first answer, for each size of study, number of runs, solve rate and true change. `coverage` is how often the 95% interval holds the true change |
| `scores.json` | The same for scores between 0 and 1. `change` is the true change of the mean score |
| `needed.json` | The number of tasks that a report asks for if it cannot tell: the one that a tenth, half and nine tenths of the studies stay below (`needed`), and how often a new study with that many tasks can tell (`settled`) |
| `behaviour.json` | How often the second answer is YES, and how often the cost counts as changed. The cost never truly changes. `repeats` are the runs of each task by the old and the new version |
| `strength.json` | The same with the classifier, which can also lead to a NO (`alike`) |
| `real.json` | The answers for real runs, where a coin decides for each task which of two agents plays the old version. No difference is left, so every answer but `no_worse` is a false alarm |

`real.json` needs runs that have scores: `$run real real.json trials.json`. The runs are those of [../swe_bench_harness](../swe_bench_harness) in mini-swe-agent. `trials.json` comes from [../harness_check/export.py](../harness_check/export.py), with `score` and `cost_usd` added to each trial from the per-task results that [SWE-bench/experiments](https://github.com/SWE-bench/experiments) publishes for the same runs.
