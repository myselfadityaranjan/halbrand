# Research Protocols (`hollin`)

Halbrand enforces separate data contracts, estimators, calibration procedures, and scorecards for its two research recipes inside `python/halbrand/hollin/`.

## Protocol A: Open-Set Agent Attribution

1. **Crossed Experimental Design (`westfold`)**: Require candidates to overlap across runners and conditions inside matched task blocks. Only completed trials count as collected. The status is `confounded_no_overlap` when some candidates share no runner with the rest, even through a chain of others. Diagonal designs (`A/X, B/Y`) are refused for unqualified attribution unless `allow_negative_control=True` is explicitly set.
2. **Lineage-Disjoint Partitions**: Task clones, retries, and sibling windows stay grouped inside a single partition (`fit`, `selection`, `calibration`, `test`). Models learn from `fit`, are compared on `selection`, and get their thresholds from `calibration` alone.
3. **Unfamiliar Outsiders**: `plan()` also splits outsiders by the agent behind them, so the agents in the final test were never used before it. This needs at least three outsider agents. With two, development and calibration share one. With one, none is left for the test. An outsider trial whose task and agent fall in different splits is excluded, and `plan()` reports how many were.
4. **Training-Only Frozen Preprocessing**: `FrozenPreprocessor` fits median imputation and scaling solely on `fit` rows and enforces Rust `anor` positional column-order checks before every transform.
5. **Built-In Baselines & Challenger**:
   - `majority` — training prior baseline
   - `single_feature` — best single scalar feature chosen on training rows
   - `context_only_diagnostic` — predicts labels from environment metadata alone to flag experimental shortcuts
   - `cell_purity` — exact-key empirical lookup with `min_support` and `min_purity`
   - `logistic` — regularized L2 logistic regression
   - `white_tree` — regularized decision-tree challenger (`WhiteTreeChallenger`)
6. **Open-Set Calibration (`OpenSetGate`)**: Chooses the top-score and distance thresholds on the `calibration` partition. The gate starts closed, and a closed gate abstains on every trial. `gate.status` in the fit report is one of:

    | Status | Meaning |
    | --- | --- |
    | `open` | A threshold keeps outsider naming within the limit and earns more than silence. |
    | `no_calibration_trials` | There are no usable calibration trials. |
    | `no_calibration_outsiders` | There are no usable calibration outsiders. Set `outside_candidate_test = false` to study only the listed agents. |
    | `no_threshold_met_outsider_limit` | Every threshold names too many outsiders. |
    | `no_threshold_beats_silence` | Names would be wrong too often. A wrong name costs twice what a right one earns. |

    `cell_purity` is a lookup baseline and does not use the gate.
7. **Denominator-Preserving Scorecard**: Reports `known_coverage`, `selective_error` (`None` when zero names are issued), per-candidate recall, joint block success, assigned and eligible outsider naming rates, paired runner/agent factor switches, block-grouped bootstrap CIs, an upper error limit based only on blocks with answers, and proper Brier calibration loss.

## Protocol B: 1-to-1 Enrolled Continuity

!!! warning "Experimental"
    Protocol B is a set of library functions tested on synthetic profiles. It is not available from `hb.Study` or the CLI, and it has never been run on data from real people.

1. **Disjoint-Person Separation**: Population scale floors are fitted only on development participants; never search across unrelated enrolled people.
2. **Temporal Direction**: Enrollment templates (`EnrolledReference`) are constructed strictly from earlier sessions; later sessions serve as probes.
3. **Robust Scaled Distance (`RobustContinuityComparator`)**: Computes weighted scaled Manhattan distance across valid overlapping features, emitting `unsupported` on incompatible input modes/units and `insufficient` when sample counts or feature overlap fall below thresholds.
4. **Frozen Operating Point**: `select_continuity_threshold` maximizes genuine matches under a declared development false-match limit (preferring stricter thresholds on ties) and evaluates familiar and device-shifted cohorts separately with full denominator accounting.
