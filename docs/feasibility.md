# Pre-Training Feasibility Audit (`estel`)

!!! warning "Problems in v0.1.0"
    The v0.1.0 release drops trials with missing evidence, and its keys do not always match the model input. Both are fixed on `main`. See [known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md).

The audit runs before any training. It asks whether some rule that sees only a view of a trial, up to the cutoff, could name the listed agents well enough without also naming strangers. If no rule can do that on the development trials, no model that reads the same view can either.

You can try it on [made-up agents](demos.md). Here, `quick` plays the stranger:

<!-- run -->
```sh
halbrand demo --traces traces
halbrand import traces --outsider quick --out study.hb
halbrand audit study.hb --target 20 --budget 2
```

This asks for 20 blocks in which every trial of a listed agent gets its right name, while at most 2 outsiders are given a name. It prints one screen, and writes the full report to `report/audit.json`. Add `--json` to print the full report instead.

<!-- printed -->
```text
Could any model name these agents? 240 development trials of known agents in 40 blocks, 80 of
outsiders.
Asked for 20 complete blocks, with at most 2 outsiders named and 0 known trials given a wrong
name.

order_v1@10 is worth a test on fresh data: some rule that reads its numbers does what was asked.
  It completes 20 of 40 blocks and names 0 of 80 usable outsiders. Models to try: logistic,
  single_feature, white_tree.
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

Full report: study.hb/report/audit.json
```

## What a Pass Means

A pass means that failure is not certain. It is not a promise that a model will work. [In the first study on real traces](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/REPORT.md), the audit passed 54 of 72 cases and no model worked in any of them.

One reason is that long traces are nearly all different. If every trial has a key of its own, a rule can learn the trials by heart and "name" anything. So the audit asks the same question again after shuffling the names among the trials of each block in the same harness and condition. It does this 19 times, always in the same way for the same `seed`:

- If no shuffled table passes, the names carry information that this view can see. The answer is `test_on_fresh_data`.
- If any shuffled table passes, the pass says nothing about the agents. The answer is `bound_is_uninformative`.
- If none passes but some were not finished, the answer is `unresolved`.

The report also says how many keys of the rule occur in more than one block. The others can only help if they turn up again.

Choose the target before you look at the answers. If you try many targets, some will pass by luck.

## Equivalent-Point Ceiling (CORELS Bound)

Grouping rows by exact visible feature key `x`, any deterministic forced rule can get at most `sum_x max_y count(x, y)` rows right. `empirical_ceiling` reports `best_forced_correct`, `unavoidable_errors`, `singleton_keys`, and `conflicting_keys`.

## Exact Minimum *p*-Union Frontier

Fix a development panel, permitted view, and cutoff:

- Every matched task block `b` requires all known `(candidate, runner)` slots to be named correctly.
- Wrong known names are forbidden anywhere in the table, unless `max_known_errors` allows some; abstention is permitted.
- Every outsider trial receiving a known name costs `1`.

### Proof Sketch

1. Any visible key `k` observed under two distinct known labels must abstain; every block requiring `k` is impossible to complete.
2. Each remaining viable block `b` requires a fixed set of visible keys `K(b)` to emit their unique known labels, exposing the set of outsider trial IDs `E(b) = { o : key(o) in K(b) }`.
3. Completing a subset `S` of `k` viable blocks forces every outsider trial in `union_{b in S} E(b)` to receive a name. Conversely, issuing only the keys in `union_{b in S} K(b)` and abstaining everywhere else attains that exact cost with zero wrong known names.
4. Minimizing `|union_{b in S} E(b)|` over all subsets `S` of size `k` is the **Minimum *p*-Union** problem.

The solver is written in Rust and is exact:

- **Narrow tables** are solved by trying every combination of blocks or of keys, up to `solver_width_cap`.
- **Wider tables** are solved by branch and bound. The solver asks whether some rule stays within a given number of outsiders, and proves for each number that it is too small or finds a rule. For the proof, every key shares its outsiders among the blocks that need it. No rule can be cheaper than the blocks with the smallest shares. If agents compete for a key, naming it has a price of its own, because a rule can give it to only one of them. Allowed mistakes have a price for the same reason: there are only so many.

On 64 tables from public SWE-bench traces, each with 288 blocks, all 18,496 points were proved in 4 seconds together, and the slowest table took 0.6 seconds. The question is harder if 5 or 10 in 100 known trials may get a wrong name. On 32 such tables, with 334 blocks and 2 or 3 agents, all 10,720 points were proved in 21 seconds together, and the slowest table took 5 seconds.

Hundreds of blocks that compete for few keys are the hard case, above all with many allowed mistakes. Some targets then stay open at the default limit, and more work helps only slowly.

Memory grows with the size of the study. An audit of 2,000 blocks with 16,000 trials of known agents, 2,000 outsiders and 12 views took about 530 MB, of which Python and the input took 260 MB.

If the solver reaches a limit, the points that it did not prove are `unresolved`. They carry the range that was proved, as `at_least` and `at_most`. The audit uses that range when it settles the question. An unproved value is never reported as a minimum. A point whose two ends meet is `exact`.

| Setting under `[audit]` | Default | Meaning |
| --- | ---: | --- |
| `min_complete_blocks` | 1 | The target. It must be at least 1 and at most the number of blocks. |
| `max_outside_names` | 0 | The budget: outsiders that may be given a name. |
| `max_known_errors` | 0 | Known trials that may be given a wrong name. |
| `solver_width_cap` | 16 | Widest table that is solved by trying every combination, at most 20. |
| `solver_work_limit` | 5000000000 | Steps of work for each table, about 10 seconds. The same limit gives the same answer on every machine. |
| `solver_time_limit_s` | 60 | Longest time for each table, in case a machine is very slow. If it is reached, the report says so. |

The 19 tables with shuffled names share one more limit of the same size, so each of them gets a nineteenth of the steps and of the time.

`hb.compute_frontier` gives direct access to the solver. Each solved point comes with an example of a rule: `groups_met`, `required_keys` and `outside_rows_named`. One for every target can be far longer than the table, so together they hold about a million names at most. In large tables, such as 1,000 blocks that all look different, only the first points and `first_target` have one. The audit only writes the example for its own target.

- **Zero-Budget Intersection Baseline** (`zero_budget_intersection`) for `O(N)` comparison when zero outsider errors are permitted.

## What `Study.audit()` Reports

**Missing evidence.** A block needs at least one usable run of every agent in every harness and condition. A run is not usable if it failed, lost events or has too little evidence at the cutoff. A block without such a run, or with a run that has no label, stays in the total but can never be completed. `evidence.incomplete_blocks` lists the reasons. Its other rows still count: giving their key the wrong name is still an error.

**Repeated runs.** If an agent ran a task several times, every usable run needs its right name, and the runs that are not usable are left out. `evidence.failed_repeats` lists them.

**Outsiders.** An outsider without usable evidence can never be named, so it costs nothing and stays in the total.

**What the model reads.** The bound only holds for models that see exactly what the key describes, so each view is solved twice:

| Result | Key | Models |
| --- | --- | --- |
| `views[...]["feature_vector"]` | Every value and validity flag in the vector | `logistic`, `white_tree`, `single_feature`, `majority` |
| `views[...]` (top level) | The readable `exact_key`, such as the full action sequence | `cell_purity` |

The two can differ. With a single action, `order_v1` has no transitions to count, so every vector is the same while the keys are not.

**Allowed mistakes.** With `max_known_errors = 0`, one trial that looks like another agent blocks every block that shares its key. Raise it to ask how a rule does if it may give that many known trials a wrong name. The proof above covers zero mistakes. The solver handles the general case.

**Answer.** Each view has an `answer` for both kinds of model, and `recommendation` holds the best one. `status` is one of:

| Status | Meaning |
| --- | --- |
| `test_on_fresh_data` | A rule meets the target within the budget, and rules for shuffled names do not. `input` and `estimators` say for which models. |
| `bound_is_uninformative` | A rule meets the target within the budget, but so do rules for shuffled names. Collect more tasks. If more blocks are in reach, you can also ask for more of them, but choose the number before you look at new data. |
| `outsiders_not_assessed` | The known trials can be separated, but no development outsider could be used to test against. |
| `unresolved` | The solver stopped before it could decide for the listed views. The answer of a view says what stopped it (`stopped_by`). If the view passes and only shuffled tables were not finished, it also holds the `pass`. |
| `no_listed_view_passes` | Every listed view with evidence was solved, and none meets the target. A single view says `does_not_pass`. |
| `unsupported` | No listed view works with this kind of source. |

A view in which not one trial of a known agent can be used says `no_usable_evidence`, with the most common `reason`. Nothing was solved there, so it neither passes nor fails. The recommendation names such views under `views_without_evidence`, whatever its status is.

A pass always lists how many outsiders were assigned and how many could be used. `majority` is not offered if the study lists two or more agents. It gives every trial the same name, so it cannot complete a block.

The audit stops with an error, and the command with exit code 2, if the target is below 1 or above the number of blocks, or if not a single trial of a known agent can be used. The message then names the most common reason.

## Worked Example: East/West One-Bit Resolution

In the made-up East/West panel ([`examples/east_west_feasibility.py`](https://github.com/myselfadityaranjan/halbrand/blob/main/examples/east_west_feasibility.py)), each runner independently completes one task at `450 ms` with zero outsider errors, but on *different* tasks. Completing even 1 task jointly across both runners costs at least 1 false outsider name:

| View & Cutoff | Target `k = 0` | Target `k = 1` | Target `k = 2` |
| --- | ---: | ---: | ---: |
| `counts_v1 @ 450 ms` | 0 | 1 | 2 |
| `counts_bit_v1 @ 450 ms` | 0 | 1 | 2 |
| `order_v1 @ 450 ms` | 0 | 1 | 2 |
| `counts_v1 @ 800 ms` | 0 | 1 | 2 |
| `counts_bit_v1 @ 800 ms` | 0 | **0** | **0** |
| `order_v1 @ 800 ms` | 0 | **0** | **0** |

## 1-to-1 Verification Lookup-vs.-Threshold Gap

`hb.profile_threshold_gap` asks the same question about people who claim an enrolled profile. It compares the best threshold on a distance (`threshold_false_matches`) with the best rule of any kind on the same distances (`best_lookup`). If even the best rule matches too many strangers, no threshold will help, because the distances do not hold enough. If only the threshold does, the way the distance is computed is to blame.

Distances are whole numbers from 0. A profile without a distance is left out of the table and counts only in `assigned_pairs`.
