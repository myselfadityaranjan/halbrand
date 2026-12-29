# Research Protocols (`hollin`)

Halbrand enforces separate data contracts, estimators, calibration procedures, and scorecards for its two research recipes inside `python/halbrand/hollin/`.

## Protocol A: Open-Set Agent Attribution

1. **Crossed Experimental Design (`westfold`)**: Require candidates to overlap across runners and conditions inside matched task blocks. Diagonal designs (`A/X, B/Y`) are refused for unqualified attribution unless `allow_negative_control=True` is explicitly set.
2. **Lineage-Disjoint Partitions**: Task clones, retries, and sibling windows stay grouped inside a single partition (`fit`, `selection`, `calibration`, `test`).
3. **Training-Only Frozen Preprocessing**: `FrozenPreprocessor` fits median imputation and scaling solely on `fit` rows and enforces Rust `anor` positional column-order checks before every transform.
4. **Built-In Baselines & Challenger**:
   - `majority` — training prior baseline
   - `single_feature` — best single scalar feature chosen on training rows
   - `context_only_diagnostic` — predicts labels from environment metadata alone to flag experimental shortcuts
   - `cell_purity` — exact-key empirical lookup with `min_support` and `min_purity`
   - `logistic` — regularized L2 logistic regression
   - `white_tree` — regularized decision-tree challenger (`WhiteTreeChallenger`)
5. **Open-Set Calibration (`OpenSetGate`)**: Selects top-score, margin-gap, and OOD standardized distance ceilings on the dedicated `calibration` partition.
6. **Denominator-Preserving Scorecard**: Reports `known_coverage`, `selective_error` (`None` when zero names are issued), per-candidate recall, joint block success, assigned and eligible outsider naming rates, paired runner/agent factor switches, block-grouped bootstrap CIs, and proper Brier calibration loss.

## Protocol B: 1-to-1 Enrolled Continuity

!!! warning "Experimental"
    Protocol B is a set of library functions tested on synthetic profiles. It is not available from `hb.Study` or the CLI, and it has never been run on data from real people.

1. **Disjoint-Person Separation**: Population scale floors are fitted only on development participants; never search across unrelated enrolled people.
2. **Temporal Direction**: Enrollment templates (`EnrolledReference`) are constructed strictly from earlier sessions; later sessions serve as probes.
3. **Robust Scaled Distance (`RobustContinuityComparator`)**: Computes weighted scaled Manhattan distance across valid overlapping features, emitting `unsupported` on incompatible input modes/units and `insufficient` when sample counts or feature overlap fall below thresholds.
4. **Frozen Operating Point**: `select_continuity_threshold` maximizes genuine matches under a declared development false-match limit (preferring stricter thresholds on ties) and evaluates familiar and device-shifted cohorts separately with full denominator accounting.
