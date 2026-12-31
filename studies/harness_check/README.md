# How often is `halbrand check` right?

This folder says how often `halbrand check` gives a wrong answer. [How the harness check works](../../docs/method-check.md) sums it up in words. Read on if you want the numbers, or if you want to measure them again.

The program [calibrate.rs](../../crates/halbrand-check/examples/calibrate.rs) makes up agents whose true differences are known. It asks `check` for the answer many times and counts what it gets. It also does this with random samples of the real traces in [swe_bench_harness](../swe_bench_harness/README.md). The counts are in `calibration.json`.

If `check` cannot tell, its report asks for a number of tasks. `needed.json` says how often a new study with that many tasks settled the question.

## Measure it again

Run this from the root of the repository. [swe_bench_harness](../swe_bench_harness/README.md) says how to download the traces:

```sh
python studies/harness_check/export.py ~/halbrand-data/swe-bench trials.json
cargo run --release -p halbrand-check --example calibrate -- calibration.json trials.json
```

- It takes 8 to 9 hours of processor time. That is about three quarters of an hour on 12 free cores.
- It stores every answer at once. If you stop it, the same command goes on where it was.
- Without `trials.json`, it leaves out the real traces.

This makes `needed.json`. It needs no traces:

```sh
cargo run --release -p halbrand-check --example calibrate -- needed needed.json
```

## What the names mean

- **`made up`** cases have tasks that are not related to each other.
- **`related`** cases have groups of related tasks. Each agent has habits of its own in every group and every harness.
- **`named`** says that `check` knew the groups, and `not named` that it did not.
- **`updated`** cases have a harness that was updated before the last tasks, or 14 times during the study. In the last tasks, the difference between the agents stays, is lost or turns around. With `difference in one harness`, it never changes, but the other harness does not have it.
- **`long runs`** cases have runs that go on after the last cutoff, at 40 steps. Half of the runs have more than 60 steps, or more than 120 where they are longer. In all other made-up cases, each run has 45 steps.
- **`only the version matters`** is a case in which the agents ran in different versions of both harnesses for most tasks. Nothing else sets them apart.
- **`yes`, `no` and `cannot_tell`** are the answers of whole reports. The cases about versions count these, because each version can have a row of its own. All other cases count the answers for one pair of agents.
- **`coverage`** is how often the 95% interval of the drop contains the true drop. It is given for the number of steps where this happens least often. The true drop is the mean over all studies of the same kind and size.

In `needed.json`:

- **`a little more in one harness`** and **`more in one harness`** are cases in which the agents differ in the same way in both harnesses, and in one of them also in how often they search and test.
- **`drop`** is the mean drop of the new studies, at the number of steps where it is largest. 0.1 is 10 points.
- **`unclear`** says how many of the first `studies` ended with CAN'T TELL. Each of those was made again.
- **`asked`** has three numbers of tasks. A tenth, half and nine tenths of the reports asked for no more than these.
- **`verdicts`** has the answers of the new studies.
