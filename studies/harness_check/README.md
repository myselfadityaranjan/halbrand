# How often is `halbrand check` right?

`calibrate.py` asks the check for verdicts on random samples of the traces in [../swe_bench_harness](../swe_bench_harness), including samples whose labels were shuffled so that the right answer is known. `calibration.json` counts the verdicts. [The documentation](../../docs/harness-check.md#how-often-it-is-wrong) summarises them.

```sh
python studies/harness_check/calibrate.py ~/halbrand-data/swe-bench calibration.json
```

It takes about a minute on 12 cores. The minimum of 30 tasks was chosen from this output, so it is not an independent test of that choice.
