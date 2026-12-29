# Pre-Training Feasibility Audit (`estel`)

!!! warning "Known problems in v0.1.0"
    The method below is exact for the table it is given. In v0.1.0 `Study.audit()` can build that table incorrectly: it drops trials with missing evidence, and its keys do not always match the model input. See [known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md).

Before fitting any classifier, Halbrand evaluates whether a deterministic rule seeing *only* the declared observation view at `cutoff_ms` can satisfy your accuracy and outsider-error requirements on the development table.

## Equivalent-Point Ceiling (CORELS Bound)

Grouping rows by exact visible feature key `x`, any deterministic forced rule can get at most `sum_x max_y count(x, y)` rows right. `empirical_ceiling` reports `best_forced_correct`, `unavoidable_errors`, `singleton_keys`, and `conflicting_keys`.

## Exact Minimum *p*-Union Frontier

Fix a development panel, permitted view, and cutoff:

- Every matched task block `b` requires all known `(candidate, runner)` slots to be named correctly.
- Wrong known names are forbidden anywhere in the table; abstention is permitted.
- Every outsider trial receiving a known name costs `1`.

### Proof Sketch

1. Any visible key `k` observed under two distinct known labels must abstain; every block requiring `k` is impossible to complete.
2. Each remaining viable block `b` requires a fixed set of visible keys `K(b)` to emit their unique known labels, exposing the set of outsider trial IDs `E(b) = { o : key(o) in K(b) }`.
3. Completing a subset `S` of `k` viable blocks forces every outsider trial in `union_{b in S} E(b)` to receive a name. Conversely, issuing only the keys in `union_{b in S} K(b)` and abstaining everywhere else attains that exact cost with zero wrong known names.
4. Minimizing `|union_{b in S} E(b)|` over all subsets `S` of size `k` is the **Minimum *p*-Union** problem.

`halbrand-estel` solves this exactly via:

- **Bitset Enumeration** (`group_unions` or `key_subsets`) up to width 16.
- **Exact Branch-and-Bound** with monotone lower-bound pruning for wider panels under an explicit `bnb_node_budget`, returning `status = "unresolved"` if the budget is exhausted rather than conflating an unproved heuristic witness with a mathematical lower bound.
- **Zero-Budget Intersection Baseline** (`zero_budget_intersection`) for `O(N)` comparison when zero outsider errors are permitted.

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
