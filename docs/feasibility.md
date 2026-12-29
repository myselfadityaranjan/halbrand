# Pre-Training Feasibility Audit (`estel`)

!!! warning "Problems in v0.1.0"
    The v0.1.0 release drops trials with missing evidence, and its keys do not always match the model input. Both are fixed on `main`. See [known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md).

Before fitting any classifier, Halbrand evaluates whether a deterministic rule seeing *only* the declared observation view at `cutoff_ms` can satisfy your accuracy and outsider-error requirements on the development table.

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

`Study.audit()` solves this exactly in one of two ways:

- **Enumeration** in Rust (`group_unions` or `key_subsets`) up to `solver_width_cap`, 16 by default.
- **An integer program** (`hb.solve_frontier`, using SciPy's HiGHS solver) for anything wider. It solves the requested target first, then fills in the rest of the curve until `solver_time_limit_s` runs out. On random tables of 500 blocks, one target took under 3 seconds.

Points that were not proved in time are `unresolved`. They carry the range that was proved, as `at_least` and `at_most`, and the recommendation uses that range when it settles the question. Halbrand never reports an unproved value as a minimum.

`hb.compute_frontier` gives direct access to the Rust solver, which also has an exact branch-and-bound search for use without Python.

- **Zero-Budget Intersection Baseline** (`zero_budget_intersection`) for `O(N)` comparison when zero outsider errors are permitted.

## What `Study.audit()` Reports

**Missing evidence.** A block stays in the total but can never be completed if any known trial failed, has no label, has too little evidence at the cutoff, or was never assigned. `evidence.incomplete_blocks` lists the reasons. Its other rows still count: giving their key the wrong name is still an error. An outsider without usable evidence can never be named, so it costs nothing and stays in the total.

**What the model reads.** The bound only holds for models that see exactly what the key describes, so each view is solved twice:

| Result | Key | Models |
| --- | --- | --- |
| `views[...]["feature_vector"]` | Every value and validity flag in the vector | `logistic`, `white_tree`, `single_feature`, `majority` |
| `views[...]` (top level) | The readable `exact_key`, such as the full action sequence | `cell_purity` |

The two can differ. With a single action, `order_v1` has no transitions to count, so every vector is the same while the keys are not.

**Allowed mistakes.** With `max_known_errors = 0`, one trial that looks like another agent blocks every block that shares its key. Raise it to ask how a rule does if it may give that many known trials a wrong name. The proof above covers zero mistakes; the integer program handles the general case directly.

**Recommendation.** `recommendation.status` is one of:

| Status | Meaning |
| --- | --- |
| `test_on_fresh_data` | A view meets the target within the budget on this table. `input` and `estimators` say for which models. |
| `no_listed_view_passes` | Every listed view was solved, and none meets the target. |
| `outsiders_not_assessed` | The known trials can be separated, but there are no development outsiders to test against. |
| `unresolved` | The solver stopped before it could decide for the listed views. |
| `unsupported` | No listed view works with this kind of source. |

## Worked Example: East/West One-Bit Resolution

In the synthetic East/West panel (`examples/east_west_feasibility.py`), each runner independently completes one task at `450 ms` with zero outsider errors, but on *different* tasks. Completing even 1 task jointly across both runners costs at least 1 false outsider name:

| View & Cutoff | Target `k = 0` | Target `k = 1` | Target `k = 2` |
| --- | ---: | ---: | ---: |
| `counts_v1 @ 450 ms` | 0 | 1 | 2 |
| `counts_bit_v1 @ 450 ms` | 0 | 1 | 2 |
| `order_v1 @ 450 ms` | 0 | 1 | 2 |
| `counts_v1 @ 800 ms` | 0 | 1 | 2 |
| `counts_bit_v1 @ 800 ms` | 0 | **0** | **0** |
| `order_v1 @ 800 ms` | 0 | **0** | **0** |

## 1-to-1 Verification Lookup-vs.-Threshold Gap

Applying the same exact arithmetic to 1-to-1 enrolled profile comparisons (`profile_threshold_gap`) compares an unconstrained distance lookup (`best_lookup`) against a monotone distance threshold (`threshold_false_matches`). When `best_lookup` already exceeds the false-match cap, retuning a threshold cannot fix the representation; when only the monotone threshold fails, the comparator or shift normalization is the bottleneck.
