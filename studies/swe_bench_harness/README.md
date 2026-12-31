# Is a difference between coding models really about the models?

This is the first study with Halbrand on real traces. It uses 3,456 public traces of four models in two harnesses, on 432 tasks of SWE-bench Verified.

- [PLAN.md](PLAN.md) has the questions and the rules for the answers. It was written before the models were compared.
- [REPORT.md](REPORT.md) has the answers.
- `results.json` has the numbers behind the report. `explore.json` has those of a later look that was not planned.

**The report used an older version of Halbrand.** Since then, Halbrand reads shell commands more exactly. If you run the study or `halbrand check` today, you get other numbers. For example, `check` now tells GPT-5 and Qwen3-Coder apart in the other harness 40%, 31%, 49% and 90% of the time after 5, 10, 20 and 40 steps. The report says 34%, 20%, 33% and 86%. What sets the two models apart in one harness still does not fully carry over to the other.

## Get the traces

This downloads about 1 GB into a folder of your choice. The traces state no licence, so this repository does not contain them. Keep them on your computer.

```sh
python -I studies/swe_bench_harness/fetch.py ~/halbrand-data/swe-bench
```

Then you can ask your own questions:

```sh
halbrand check ~/halbrand-data/swe-bench
```

[The report](REPORT.md#reproduce-it) says how to run the whole study again.
