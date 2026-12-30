# How often is `halbrand check` right?

[calibrate.rs](../../crates/halbrand-check/examples/calibrate.rs) asks the check for verdicts on made-up agents whose true differences are known, and on random samples of the traces in [../swe_bench_harness](../swe_bench_harness). `calibration.json` counts the verdicts. [The documentation](../../docs/harness-check.md#how-often-it-is-wrong) summarises them.

```sh
python studies/harness_check/export.py ~/halbrand-data/swe-bench trials.json
cargo run --release -p halbrand-check --example calibrate -- calibration.json trials.json
```

It takes about 35 minutes on 12 cores. Without `trials.json`, it leaves out the real traces.

`coverage` is how often the 95% interval of the drop contains the mean drop of all studies of that kind and size, at the number of steps where it does so least often.
