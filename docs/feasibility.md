# The audit: could any model do it?

`halbrand audit` tells you whether it is worth training a model at all. It trains nothing. It takes the runs that you have, up to a [cutoff](concepts.md#cutoff), and works out the best that any rule could do with them. If even the best rule fails, a better model will not help. You need another [view](concepts.md#view), a later cutoff, or an easier question.

[Recognise an agent](recognise.md) shows the audit as one step of a whole study.

## What the answer means

**It passes: "worth a test on fresh data".** Failure is not certain. That is all. The best rule knows the right name of every run that it was made for. A model has to give the right names to new runs, without knowing them. The [first study on real traces](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/swe_bench_harness) tried 72 combinations of agents, view and cutoff. The audit passed 54 of them, and no model worked in any.

**It does not pass.** On these runs, no model that reads this view can do what you asked. But look at what you asked. The audit counts [blocks](concepts.md#block), and a block is only complete if every run of it gets its right name. A model can miss that everywhere and still name most runs. In the study of [nine agents](recognise.md), no view passes, and yet a model later names 125 of 162 runs right and 3 wrong.

**It cannot say.** A rule does what you asked, but rules for shuffled names do it too. So the pass says nothing about the agents. This is common in long runs, because each of them is different. A rule can then learn every run by heart. Look at a view with an earlier cutoff, or collect more tasks. In your next study, you can also ask for more blocks.

## Run it

This example uses [made-up agents](demos.md). `quick` plays the outsider. The screen says "trial" for a run, and "known" for a listed agent. If you have the folder `traces` already, leave out the first command:

<!-- run -->
```sh
halbrand demo --traces traces
halbrand import traces --outsider quick --out audit.hb
halbrand audit audit.hb --target 20 --budget 2
```

<!-- printed -->
```text
Could any model name these agents? 240 development trials of known agents in 40 blocks, 80 of
outsiders.
Asked for 20 complete blocks, with at most 2 outsiders named and 0 known trials given a wrong
name.

order_v1@10 is worth a test on fresh data: some rule that reads its numbers does what was asked.
  It completes 20 of 40 blocks and names 0 of 80 usable outsiders. Models to try: logistic,
  residual_logistic, single_feature, white_tree.
  A pass only means that failure is not certain. It does not promise a good model.
  None of 19 tables with shuffled names passes. Of the 119 keys that the rule names, 18 occur in
  more than one block.

  View              In reach  To name     Known used  Outsiders used  Answer
  counts_v1@5       0 of 40   impossible  240 of 240  80 of 80        does not pass
  counts_v1@10      1 of 40   impossible  240 of 240  80 of 80        does not pass
  counts_v1@20      28 of 40  0           240 of 240  80 of 80        4 of 19 shuffles pass too
  counts_v1@40      28 of 40  0           240 of 240  80 of 80        19 of 19 shuffles pass too
  counts_bit_v1@5   0 of 40   impossible  240 of 240  80 of 80        does not pass
  counts_bit_v1@10  4 of 40   impossible  240 of 240  80 of 80        does not pass
  counts_bit_v1@20  34 of 40  0           240 of 240  80 of 80        19 of 19 shuffles pass too
  counts_bit_v1@40  34 of 40  0           240 of 240  80 of 80        19 of 19 shuffles pass too
  order_v1@5        0 of 40   impossible  240 of 240  80 of 80        does not pass
  order_v1@10       22 of 40  0           240 of 240  80 of 80        test on fresh data
    its exact key   38 of 40  0           240 of 240  80 of 80        19 of 19 shuffles pass too
  order_v1@20       40 of 40  0           240 of 240  80 of 80        19 of 19 shuffles pass too
  order_v1@40       40 of 40  0           240 of 240  80 of 80        19 of 19 shuffles pass too

In reach: blocks where some rule names all trials correctly within these limits.
To name: the fewest outsiders that such a rule names for 20 complete blocks.

Full report: audit.hb/report/audit.json
```

- **View** is what the rule may see. Most models read the numbers of a view. The line **its exact key** is about models that read the full text of the actions, and appears if its answer differs.
- **In reach** is how many blocks some rule completes within your limits.
- **To name** is the price: how many outsiders the cheapest rule gives a name to if it has to reach your target.
- **Known used** and **Outsiders used** say how many runs had enough evidence at the cutoff.
- **Answer** is what the view is good for:
    - `test on fresh data`: a rule does what you asked, and rules for shuffled names do not.
    - `does not pass`: no rule does what you asked.
    - `19 of 19 shuffles pass too`: a rule does what you asked, but so did a rule in each of 19 tries with shuffled names. The view says nothing here.
- **Of the 119 keys that the rule names, 18 occur in more than one block** warns you. The other 101 keys were seen in one task only. They help a model only if they turn up again.

`--json` prints the full report, which is also stored as `report/audit.json`.

## Ask for what you need

| Option | The question | Default |
| --- | --- | --- |
| `--target` | How many blocks must be complete? | 1 |
| `--budget` | How many outsiders may be given a name? | 0 |
| `--max-known-errors` | How many runs of listed agents may be given a wrong name? | 0 |

With no wrong name allowed, a single odd run can spoil every block that shares its key. So set `--max-known-errors` to a number that you could live with. The same limits can be stored in [`study.toml`](settings.md).

Choose the numbers before you look at the answer. If you try many, some will pass by chance.

## Every answer

`recommendation.status` in the report has the best answer of all views:

| Status | Meaning |
| --- | --- |
| `test_on_fresh_data` | A rule does what you asked, and rules for shuffled names do not. `estimators` names the models to try. |
| `bound_is_uninformative` | A rule does what you asked, but so do rules for shuffled names. Collect more tasks, or ask for more blocks in your next study. |
| `outsiders_not_assessed` | The listed agents can be told apart, but no outsider could be used to test against. |
| `unresolved` | The search stopped at a limit before it could decide. `stopped_by` says which one. |
| `no_listed_view_passes` | Every view with evidence was solved, and none does what you asked. |
| `unsupported` | No view works with this kind of recording. |

A single view can also say `does_not_pass`, or `no_usable_evidence` if not one run of a listed agent could be used. The second is neither a pass nor a failure.

The [exit code](pipelines.md#exit-codes) does not depend on the answer. You get an error if there is no answer, for example because the target is above the number of blocks, or because no run can be used with any view.

## How it works

The audit reads the `fit` and `selection` runs of the listed agents, and the `outsider_dev` runs. It never looks at the test.

**Runs with the same key get the same answer.** A rule sees nothing but the [key](concepts.md#key) of a run. So it has to give every run with this key the same name, or none. If two agents share a key, one of them is named wrongly or both stay without a name. If an outsider shares it, the outsider gets the name too.

**Each view is solved twice**, because models read different things:

| Key | Models that read it | In the report |
| --- | --- | --- |
| The numbers of the view | `logistic`, `white_tree`, `single_feature` | `feature_vector` |
| The full text of the actions | `cell_purity` | the top level of the view |

**Missing runs are not forgotten.** A block needs a usable run of every listed agent in every harness. Without one it can never be complete, but it stays in the total. A run cannot be used if it failed, lost events, or had done too little at the cutoff. If an agent ran a task several times, every usable run needs its right name. `evidence` in the report lists the reasons.

**Shuffled names are the control.** The audit shuffles the names among the runs of each block, within the same harness and condition, and solves the table again. It does this 19 times, always in the same way for the same `seed`. One shuffled table that passes is enough to make the answer `bound_is_uninformative`. This check is itself a matter of luck to some degree, so do not change the seed to get another answer.

## How long it takes

An audit of 334 tasks from public traces, with 2,004 runs of three listed agents and 668 of an outsider, takes about 1 second of processor time and 240 MB on a computer with an Apple M5 Max. With 200 wrong names allowed, the same audit takes about 35 seconds of processor time and 260 MB.

Tables in which hundreds of blocks compete for few keys are the hard case. Each table has a limit for the work and one for the time, and the 19 shuffled tables share one more limit of the same size. [Settings](settings.md) lists them. If a limit is reached, the audit reports the range that it has proved, as `at_least` and `at_most`. It never shows an unproved number as a minimum.

## Why the answer is exact

This part is for readers who want to check the method. First take the case without wrong names:

1. If two agents share a key, no rule may name it. Every block that needs this key is impossible.
2. Every other block *b* needs a fixed set of keys *K(b)*, each with one right name. These keys give a name to a fixed set of outsiders *E(b)*.
3. To complete a set of blocks *S*, a rule has to name all their keys, and so all outsiders in the union of their sets *E(b)*. A rule that names these keys and nothing else pays exactly this price.
4. So the cheapest way to complete *k* blocks is the choice of *k* blocks whose union of outsiders is smallest.

The last step is known as the minimum *p*-union problem. Small tables are solved by trying every combination. Larger ones are solved by a search that leaves out a branch only if it proves that nothing in it can be cheaper.

If wrong names are allowed, a rule may also name a key that two agents share. It then pays for the runs of the other agent out of `--max-known-errors`. The same search handles both prices.

## A worked example: East and West

Agents A and B and an outsider C each did three things on two tasks, in the harnesses X and Y. How often must C be given a name, whatever the rule? These are the counts for 0, 1 and 2 complete tasks:

| What the rule sees | Only X | Only Y | Both |
| --- | --- | --- | --- |
| `counts_v1` at 450 ms | 0, 0, 1 | 0, 0, 1 | 0, 1, 2 |
| `order_v1` at 450 ms | 0, 0, 1 | 0, 0, 1 | 0, 1, 2 |
| `counts_v1` at 800 ms | 0, 0, 1 | 0, 0, 1 | 0, 1, 2 |
| `order_v1` at 800 ms | 0, 0, 0 | 0, 0, 0 | 0, 0, 0 |

After 450 ms, one task can be completed for free in each harness. But it is not the same task in both. So a study of one harness looks fine, and no rule works in both without naming the outsider at least once. After 800 ms, the order of the actions tells all three apart, and counting them still does not.

[`examples/east_west_feasibility.py`](https://github.com/myselfadityaranjan/halbrand/blob/main/examples/east_west_feasibility.py) computes this table.

## In Python

These functions solve tables of your own, without a study:

| Function | What it finds |
| --- | --- |
| `hb.compute_frontier` | The fewest outsiders that must be named, for each number of complete blocks |
| `hb.zero_budget_intersection` | The blocks that can be completed without naming any outsider |
| `hb.empirical_ceiling` | The most runs that can be named right if every run must get a name |

<!-- run -->
```python
import halbrand as hb

tasks = {
    "task-1": [("key-1", "A"), ("key-2", "B")],
    "task-2": [("key-1", "A"), ("key-3", "B")],
}
report = hb.compute_frontier(tasks, {"outsider-1": "key-2"})
print([point["minimum"] for point in report["curve"]])
```

<!-- printed -->
```text
[0, 0, 1]
```

One task is free, because `task-2` does not need `key-2`. Both together cost one outsider.
