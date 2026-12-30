# How often is `halbrand check` right?

[calibrate.rs](../../crates/halbrand-check/examples/calibrate.rs) asks the check for verdicts on made-up agents whose true differences are known, with unrelated and with related tasks and with a harness that is updated during the study, and on random samples of the traces in [../swe_bench_harness](../swe_bench_harness). `calibration.json` counts the verdicts. [The documentation](../../docs/harness-check.md#how-often-it-is-wrong) summarises them.

```sh
python studies/harness_check/export.py ~/halbrand-data/swe-bench trials.json
cargo run --release -p halbrand-check --example calibrate -- calibration.json trials.json
```

It takes 6 to 7 hours of processor time, so a bit more than half an hour on 12 free cores. Every answer is stored at once. If you stop it, the same command goes on where it was. Without `trials.json`, it leaves out the real traces.

In the cases that start with `related`, each agent has habits of its own in every group of tasks and every harness, and the next group has others. `named` says that the check knew the groups.

In the cases that start with `updated`, one harness is updated before the last tasks. In its new version, the difference between the agents stays, is lost or turns around. These cases count the answers of whole reports, because each version can have a row of its own.

`coverage` is how often the 95% interval of the drop contains the mean drop of all studies of that kind and size, at the number of steps where it does so least often.
