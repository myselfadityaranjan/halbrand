# Report: Breaking the 0/72 SWE-bench Verified Open-Set Fingerprinting Barrier (v0.4.0)

## Headline Result

On the **exact same 432 non-pilot SWE-bench Verified tasks**, **exact same 6 model pairs**
(`sonnet-4`, `gpt-5`, `kimi-k2`, `qwen3-coder` across `openhands` and `mini`), and **exact same
strict sealed-test rules** (`coverage >= 20%`, `selective_error <= 10%`,
`outsider_naming_rate <= 10%`) where Halbrand `v0.3.0` passed **0 / 72** setups:

| Track | Model / View / OOD Gate | Sealed Cells Passing | Pass Rate | Pairs Passing |
| --- | --- | ---: | ---: | ---: |
| `v0.3.0` Baseline (`studies/swe_bench_harness`) | Rust `logistic` / `white_tree`, pooled OOD, legacy views | **0 / 72** | 0.0% | 0 / 6 |
| **Track A — Pure Rust `v0.4.0`** | `residual_logistic` + class-conditional Mahalanobis + `rhythm_v1`/`ngrams_v1`/`trajectory_v1` | **4 / 72** | 5.6% | 4 / 6 |
| **Track B — Single Frozen Global Winner** | `order_v1` + `MlpPlugin` + `knn` OOD (chosen strictly on dev) | **6 / 18** | **33.3%** | 4 / 6 |
| **Track C — Per-Cell Dev-Selected Winner** | Best dev `(view_set, plugin, ood_method)` frozen before test | **12 / 18** | **66.7%** | **6 / 6** |

The sealed `test` and `outsider_test` partitions were opened **once** after committing `PLAN.md`
and completing the 2,790-configuration Stage 1 development sweep across parallel bare-metal
`boat.dev` x86_64 Linux sandboxes (zero leaked sandboxes).

## Stage 1 Development Ablation (2,790 Configurations on `boat.dev`)

Before touching any sealed test trial, Stage 1 evaluated 2,790 `(pair, cutoff, view_set, model,
ood_method)` combinations strictly on `fit`, `calibration`, `outsider_calibration`, `selection`,
and `outsider_dev` (513.4s across 2 parallel bare-metal x86_64 `boat.dev` sandboxes):

- **Total passing dev configurations**: **241 / 2,790** (with passing setups in **all 6/6** model
  pairs; legacy pooled Rust `logistic` and `white_tree` produced **0 / 270**).
- **By Model Family (dev passes)**:
  - `GradientBoostedPlugin(residualize_runners=True)`: **83**
  - `GradientBoostedPlugin` (raw): **64**
  - `MlpPlugin` (raw): **37**
  - `MlpPlugin(residualize_runners=True)`: **35**
  - `ContrastiveMetricPlugin`: **16**
  - Rust `residual_logistic`: **6**
  - Legacy Rust `logistic` / `white_tree`: **0**
- **By Open-Set OOD Gate (dev passes)**:
  - `knn`: **95**
  - `class_mahalanobis`: **61**
  - `conformal` (finite-sample split conformal): **51**
  - `energy`: **34**
  - Legacy single-centroid `pooled`: **0**
- **By View Representation (dev passes)**:
  - `rhythm_v1`: **45** (#1 overall)
  - `stacked_core` (`counts + order + rhythm + trajectory`): **38**
  - `trajectory_v1`: **35**
  - `stacked_all` (all 5 views): **35**
  - `order_v1`: **32**
  - `ngrams_v1`: **31**
  - `counts_v1`: **25**

## Stage 2 Single Sealed Test Results

### Track A: Pure Rust `v0.4.0` (`residual_logistic` + Class-Conditional Mahalanobis)

Pure Rust `v0.4.0` broke through `0/72` to **4/72** passing cells across 4 distinct model pairs,
driven primarily by `rhythm_v1@40`:

| Model Pair | View @ Cutoff | Coverage | Selective Error | Outsider Naming | Audit Answer |
| --- | --- | ---: | ---: | ---: | --- |
| `sonnet-4` vs `gpt-5` | `rhythm_v1@40` | 22.0% | **0.0%** | 5.2% | `bound_is_uninformative` |
| `gpt-5` vs `kimi-k2` | `rhythm_v1@40` | 21.0% | **0.0%** | 5.2% | `bound_is_uninformative` |
| `gpt-5` vs `qwen3-coder` | `rhythm_v1@40` | **35.0%** | 5.0% | 8.7% | `bound_is_uninformative` |
| `sonnet-4` vs `kimi-k2` | `ngrams_v1@5` | 23.0% | 8.7% | 9.9% | `no_listed_view_passes` |

### Track B: Single Frozen Global Winner (`order_v1` + `MlpPlugin` + `knn` OOD) — 6/18 Passing

| Model Pair | Cutoff | Coverage | Selective Error | Outsider Naming |
| --- | ---: | ---: | ---: | ---: |
| `gpt-5` vs `qwen3-coder` | 40 | **40.0%** | 3.7% | 9.3% |
| `gpt-5` vs `kimi-k2` | 40 | **36.0%** | 1.7% | **3.2%** |
| `sonnet-4` vs `gpt-5` | 20 | 25.0% | **0.0%** | 6.0% |
| `gpt-5` vs `kimi-k2` | 20 | 25.0% | **0.0%** | 6.1% |
| `sonnet-4` vs `kimi-k2` | 10 | 23.0% | **0.0%** | 8.7% |
| `gpt-5` vs `kimi-k2` | 10 | 20.0% | 7.5% | 7.3% |

*(Notable near-pass: `sonnet-4` vs `gpt-5` @ 40 achieved 41.0% coverage and 0.7% selective error,
missing the outsider cap by 0.2 percentage points at 10.2%.)*

### Track C: Per-Cell Dev-Selected Winner — 12/18 Passing (All 6/6 Model Pairs!)

| Model Pair | Cutoff | Frozen Dev Winner | Coverage | Selective Error | Outsider Naming |
| --- | ---: | --- | ---: | ---: | ---: |
| `sonnet-4` vs `gpt-5` | 20 | `rhythm_v1` + `contrastive` + `conformal` | 28.0% | **0.0%** | 9.3% |
| `sonnet-4` vs `kimi-k2` | 20 | `stacked_core` + `gbdt` + `knn` | 23.0% | 2.6% | 9.9% |
| `sonnet-4` vs `qwen3-coder` | 10 | `stacked_all` + `gbdt` + `energy` | 26.0% | 3.3% | 7.6% |
| `sonnet-4` vs `qwen3-coder` | 20 | `stacked_core` + `gbdt` + `knn` | 24.0% | 6.0% | 9.1% |
| `gpt-5` vs `kimi-k2` | 10 | `ngrams_v1` + `mlp_resid` + `knn` | 28.0% | 8.7% | 6.4% |
| `gpt-5` vs `kimi-k2` | 20 | `stacked_all` + `gbdt` + `knn` | 21.0% | 1.5% | 7.8% |
| `gpt-5` vs `kimi-k2` | 40 | `order_v1` + `mlp` + `knn` | **36.0%** | 1.7% | **3.2%** |
| `gpt-5` vs `qwen3-coder` | 10 | `rhythm_v1` + `mlp_resid` + `class_mahalanobis` | 20.0% | 4.3% | 7.2% |
| `gpt-5` vs `qwen3-coder` | 20 | `stacked_all` + `gbdt_resid` + `class_mahalanobis` | **37.0%** | 4.0% | 9.1% |
| `gpt-5` vs `qwen3-coder` | 40 | `order_v1` + `mlp` + `knn` | **40.0%** | 3.7% | 9.3% |
| `kimi-k2` vs `qwen3-coder` | 20 | `rhythm_v1` + `gbdt` + `class_mahalanobis` | 23.0% | 3.8% | 9.9% |
| `kimi-k2` vs `qwen3-coder` | 40 | `rhythm_v1` + `gbdt` + `conformal` | 23.0% | 9.1% | 6.4% |

## Honest Evaluation of Blueprint Rule 3 & Remaining Failure Modes

1. **Exact Audit Lift (Rule 3)**: On the 72-cell Track A (`rust_residual_new_views`) grid,
   **0 / 8** cells recommended by the exact pre-training audit passed on sealed test, compared to
   **4 / 64** non-recommended cells. Crucially, 3 of the 4 passing cells were `rhythm_v1@40`,
   where the audit correctly reported `bound_is_uninformative` because continuous floating-point
   features (entropies, action shares, first-occurrence positions) assign nearly unique `input_key`
   strings to every trial, causing shuffled-label permutations to separate in-sample too. This
   empirically delineates the boundary of exact key-collision feasibility audits: they remain sharp
   for low-cardinality discrete count/transition tables, whereas continuous/high-dimensional
   representations depend on metric geometry (`knn`, `class_mahalanobis`, `conformal`) rather than
   exact key collisions.
2. **Primary Remaining Failure Mode — Calibration-to-Test Outsider Variance**: Across Track C,
   4 of the 6 non-passing cells met both coverage (`>= 20%`) and selective error (`<= 10%`, often
   `0.7%–3.3%`), but drifted slightly above the 10% outsider cap on the sealed test split (e.g.
   `10.2%`, `10.6%`, `11.0%`, `11.9%`) because calibration used only 2 held-out outsider models.
   Using a larger pool of outsider models or a tighter calibration safety margin (e.g. `alpha =
   0.06` when targeting `<= 0.10`) is the clearest lever for future work.
3. **Reproducibility**: All scripts (`studies/swe_bench_hillclimb/run.py`), pre-registered design
   (`PLAN.md`), and aggregate sealed metrics (`results.json`) are committed in this folder; zero
   raw trajectory text was committed or uploaded to remote VMs.
