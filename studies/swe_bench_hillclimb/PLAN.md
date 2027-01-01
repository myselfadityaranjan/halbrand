# Pre-Registered Plan: SWE-bench Verified Open-Set Fingerprinting Hillclimb (v0.4.0)

## Motivation

In Halbrand `v0.3.0` (`studies/swe_bench_harness`), 6 of 6 model pairs showed clear harness
shortcuts, while **0 of 72** `(pair, view, cutoff)` setups passed open-set attribution on the
sealed test split using the initial bag-of-counts/bigrams views (`counts_v1`, `counts_bit_v1`,
`order_v1`) and the single-centroid pooled OOD gate (`logistic` / `white_tree`).

This pre-registered study tests whether richer content-free representations, class-conditional
and conformal open-set gates, harness-residualized linear models, and safe non-pickle Python ML
plug-ins (`GradientBoostedPlugin`, `MlpPlugin`, `ContrastiveMetricPlugin`) can achieve genuine
open-set attribution on the **exact same 432 non-pilot SWE-bench Verified tasks** under the exact
same strict sealed-test rules.

## Frozen Data Partition & Integrity Rules

- **Data source**: Public SWE-bench Verified trajectories across 4 models
  (`sonnet-4`, `gpt-5`, `kimi-k2`, `qwen3-coder`) × 2 harnesses (`openhands`, `mini`).
- **Task partition**: Identical 432 non-pilot tasks (`is_pilot(task) == False`, seed `111`) used
  in `studies/swe_bench_harness`, keeping all 6 known model pairs (`C(4,2) = 6`), with the other
  2 models serving as held-out outsiders.
- **Content-free constraint**: Only the 6 shared content-free action labels
  (`read`, `search`, `edit`, `test`, `run`, `other`) extracted by `halbrand.adapters.read_trace`
  are exported to ephemeral `boat.dev` worker sandboxes; zero raw code or prompt text leaves the
  local cache.
- **Zero test-set contamination**:
  1. **Stage 1 (`dev`)**: Every `(view_set, model, ood_method)` candidate is trained strictly on
     `fit`, calibrated strictly on `calibration` + `outsider_calibration`, and ranked strictly on
     `selection` + `outsider_dev`. The sealed `test` and `outsider_test` splits are **never read**
     during Stage 1.
  2. **Stage 2 (`sealed`)**: After Stage 1 finishes, we freeze:
     - the single best global `(view_set, model, ood_method)` configuration ranked by total
       development utility (`selection_correct - 2 * selection_wrong` over cells respecting
       `outsider_dev_rate <= 10%`), plus
     - the per-cell development-selected winner (each cell independently picking its best
       development candidate with an open gate and `outsider_dev_rate <= 10%`), plus
     - the Rust `residual_logistic` baseline across all new views (`rhythm_v1`, `ngrams_v1`,
       `trajectory_v1`) for direct comparison with `v0.3.0`.
     We then open the sealed `test` + `outsider_test` split **once** and report every cell
     honestly.

## Candidate Matrix (Stage 1 Development Sweep)

- **Cutoffs (steps)**: `10`, `20`, `40` (and `5` for the 72-cell Rust comparison).
- **View sets**:
  - `counts_v1`, `order_v1`, `rhythm_v1`, `ngrams_v1`, `trajectory_v1`
  - `stacked_core`: `["counts_v1", "order_v1", "rhythm_v1", "trajectory_v1"]`
  - `stacked_all`: `["counts_v1", "order_v1", "rhythm_v1", "ngrams_v1", "trajectory_v1"]`
- **Estimators**:
  - Rust: `logistic`, `residual_logistic`, `white_tree`
  - Python ML plug-ins (`halbrand.plugins`):
    - `gbdt` (`GradientBoostedPlugin`, raw)
    - `gbdt_resid` (`GradientBoostedPlugin(residualize_runners=True)`)
    - `mlp` (`MlpPlugin`, raw)
    - `mlp_resid` (`MlpPlugin(residualize_runners=True)`)
    - `contrastive` (`ContrastiveMetricPlugin`)
- **Open-set OOD gates**: `class_mahalanobis`, `knn`, `energy`, `conformal`.

## Success Criteria & Rule 3 Audit Check

A sealed cell **passes** if and only if all three conditions hold simultaneously on the sealed
`test` and `outsider_test` splits (identical to `studies/swe_bench_harness/PLAN.md`):

1. `known.coverage >= 0.20` (names at least 20% of eligible known test runs),
2. `known.selective_error <= 0.10` (at most 10% of named known runs are wrong),
3. `outsider.naming_rate <= 0.10` (at most 10% of eligible outsider test runs receive a name).

We also evaluate whether the pre-training exact feasibility audit (`study.audit()`) achieves
positive predictive lift on the passing cells (Rule 3): comparing pass rates among cells where
the exact audit recommends testing vs. cells where the audit marks the target impossible.
