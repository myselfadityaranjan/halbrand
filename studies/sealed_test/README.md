# Does `halbrand check` hold up on new agents?

This study has not been carried out. No model has been run for it.

`halbrand check` was developed on the traces of [the first study](../swe_bench_harness/README.md). So it needs a test on agents and tasks that it has never seen. [PLAN.md](PLAN.md) says how that test would work: 4 new models, 3 harnesses and 80 new tasks. The rules for the answers are written down before the first run.

The programs beside the plan choose the tasks, start the runs and apply the rules. Each one says at its top how to use it. `run.py` starts paid runs only if you add `--go`.
