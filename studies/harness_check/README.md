# How often is `halbrand check` right?

[calibrate.rs](../../crates/halbrand-check/examples/calibrate.rs) asks the check for verdicts on made-up agents whose true differences are known, with unrelated and with related tasks and with a harness that is updated during the study, and on random samples of the traces in [../swe_bench_harness](../swe_bench_harness). `calibration.json` counts the verdicts. [The documentation](../../docs/harness-check.md#how-often-it-is-wrong) summarises them.

```sh
python studies/harness_check/export.py ~/halbrand-data/swe-bench trials.json
cargo run --release -p halbrand-check --example calibrate -- calibration.json trials.json
```

It takes 8 to 9 hours of processor time, so about three quarters of an hour on 12 free cores. Every answer is stored at once. If you stop it, the same command goes on where it was. Without `trials.json`, it leaves out the real traces.

In the cases that start with `related`, each agent has habits of its own in every group of tasks and every harness, and the next group has others. `named` says that the check knew the groups.

In the cases that start with `updated`, one harness is updated before the last tasks, or 14 times during the study. In the last tasks, the difference between the agents stays, is lost or turns around. With `difference in one harness`, it never changes, but the other harness does not have it. In the case `only the version matters`, the agents ran in different versions of both harnesses for most tasks, and nothing else sets them apart. These cases count the answers of whole reports, because each version can have a row of its own.

`coverage` is how often the 95% interval of the drop contains the mean drop of all studies of that kind and size, at the number of steps where it does so least often.
