# How often is `halbrand check` right?

[calibrate.rs](../../crates/halbrand-check/examples/calibrate.rs) asks the check for verdicts on made-up agents whose true differences are known, with unrelated and with related tasks, and on random samples of the traces in [../swe_bench_harness](../swe_bench_harness). `calibration.json` counts the verdicts. [The documentation](../../docs/harness-check.md#how-often-it-is-wrong) summarises them.

```sh
python studies/harness_check/export.py ~/halbrand-data/swe-bench trials.json
cargo run --release -p halbrand-check --example calibrate -- calibration.json trials.json
```

It takes about 5 hours of processor time, so about half an hour on 12 free cores. Every answer is stored at once. If you stop it, the same command goes on where it was. Without `trials.json`, it leaves out the real traces.

In the cases that start with `related`, each agent has habits of its own in every group of tasks and every harness, and the next group has others. `named` says that the check knew the groups.

`coverage` is how often the 95% interval of the drop contains the mean drop of all studies of that kind and size, at the number of steps where it does so least often.
