# Report: Protocol B Continuity on Real Human Typing Data (CMU Keystroke Dynamics Benchmark)

## Headline Findings

Executed inside an ephemeral `boat.dev` x86_64 Linux sandbox over all **20,400 real human typing
sessions** from the public, consented **CMU Keystroke Dynamics Benchmark**
(`DSL-StrongPasswordData.csv`, 51 subjects × 8 sessions × 50 repetitions, 31 timing features,
strictly disjoint 17 / 17 / 17 subject split, zero raw subject records committed to git):

| Comparator Mode | Calibrated Threshold | Natural Cross-Session Drift (GAR / FMR) | +25 ms Cross-Device Latency (GAR / FMR) | 1.20× Speed / Fatigue Shift (GAR / FMR) |
| --- | ---: | ---: | ---: | ---: |
| **`raw`** (`v0.3.0` baseline) | `0.5419` | **67.6%** / 2.9% | 23.5% / 0.0% | 42.6% / 0.0% |
| **`shift_normalized`** (`--shift-normalize`) | `0.4719` | 51.5% / **1.8%** | **51.5%** / **1.8%** *(+28.0 pts vs raw)* | 47.1% / **0.4%** |
| **`ratio_normalized`** (`--ratio-normalize`) | `0.6193` | **85.3%** / **4.4%** *(+17.7 pts vs raw)* | **73.5%** / 7.0% *(+50.0 pts vs raw)* | **85.3%** / **4.4%** *(+42.7 pts vs raw)* |

*GAR = Genuine Accept Rate (`1 - FNMR`) over 68 held-out genuine probes (17 subjects × 4 later
sessions); FMR = False Match Rate over 272 held-out impostor probes (17 × 16 cross-subject pairs),
calibrated strictly on natural sessions of 17 disjoint calibration subjects targeting `FMR <= 5%`.*

## Scientific Insights

1. **Within-session ratio normalization (`--ratio-normalize`) improves natural human continuity by
   +17.7 percentage points**: Real humans naturally speed up or slow down across days and weeks.
   Dividing each typing session by its positive median timing turns absolute millisecond timings
   into relative rhythm ratios — raising natural cross-session GAR from **67.6% → 85.3%** (FNMR
   from 32.4% → **14.7%**, 95% subject-grouped CI `[3.7%, 35.0%]`) while holding FMR at **4.4%**
   (95% CI `[1.7%, 9.2%]`), cleanly inside the 5% target.
2. **Exact invariance under cross-device and speed shifts**:
   - Under a +25 ms additive keyboard latency offset, `raw` collapses from 67.6% → **23.5% GAR**
     (locking out 76.5% of genuine people). `--shift-normalize` exhibits **exact mathematical
     invariance** (51.5% → 51.5% GAR, 1.8% FMR), while `--ratio-normalize` retains **73.5% GAR**
     (+50.0 pts over raw, though FMR rises slightly to 7.0% because an additive constant compresses
     relative ratios slightly).
   - Under a 1.20× multiplicative typing-speed shift, `raw` drops from 67.6% → **42.6% GAR**,
     while `--ratio-normalize` exhibits **exact invariance** (**85.3% → 85.3% GAR**, 4.4% FMR).
3. **Honest Small-Cohort Power Warning Confirmed on Real Data**: On the 17-subject held-out
   evaluation split, Halbrand automatically surfaced its built-in statistical power warning:
   > *"with 17 enrolled profiles, nobody can show that at most 5% of strangers match: even without
   > any false match, the 95% interval reaches 19.5%; that takes at least 72 people."*
   Indeed, the observed 95% subject-grouped intervals on FMR span `[1.7%, 9.2%]` (`ratio_normalized`)
   and `[0.8%, 7.3%]` (`raw`), confirming that proving strict `< 5%` upper bounds requires `>= 72`
   disjoint human subjects.

## Reproducibility

```sh
python studies/biometric_continuity/run.py run \
  --out studies/biometric_continuity/results.json \
  --backend boat
```

All raw CMU subject records were downloaded and deleted inside an ephemeral `boat.dev` Linux
sandbox (`0` active sandboxes remaining); only this report, `PLAN.md`, `run.py`, and aggregate
metrics in `results.json` are stored in the repository.
