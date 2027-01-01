# Pre-Registered Plan: Protocol B Continuity on Real Human Typing Data (CMU Keystroke Benchmark)

## Motivation

In Halbrand `v0.3.0`, Protocol B (1-to-1 biometric continuity) had only been tested on synthetic
cohorts. This study validates Protocol B — and Halbrand `v0.4.0`'s cross-device shift
normalization (`--shift-normalize`) and speed-ratio normalization (`--ratio-normalize`) — on real
human typing dynamics from a public, consented academic benchmark.

## Dataset & Privacy Guardrail

- **Dataset**: CMU Keystroke Dynamics Benchmark (`DSL-StrongPasswordData.csv`, Killourhy & Maxion,
  IEEE DSN 2009), publicly hosted by Carnegie Mellon University
  (`https://www.cs.cmu.edu/~keystroke/DSL-StrongPasswordData.csv`).
- **Size**: 51 real human subjects × 8 sessions × 50 password repetitions = **20,400 real human
  typing sessions**, each with 31 timing features (`H.*` key-hold, `DD.*` keydown-keydown, and
  `UD.*` keyup-keydown timings converted to milliseconds).
- **Zero personal data in git**: The CSV is downloaded strictly inside an ephemeral `boat.dev`
  Linux sandbox and discarded when the sandbox is deleted; only aggregate metrics (`results.json`),
  reproducible code (`run.py`), and this study report enter the repository.

## Strictly Disjoint Subject Split

Subjects are sorted deterministically by subject ID and partitioned into three **strictly
disjoint** cohorts of 17 people each (zero subject overlap across stages):

1. **Population-scale cohort (17 subjects)**: Learns per-feature population MAD scales (`scales_`)
   using all 8 sessions.
2. **Threshold-calibration cohort (17 subjects)**: Sessions 1–4 enroll each subject's median
   profile; sessions 5–8 produce genuine probes (4 probes/subject = 68 genuine) and cross-subject
   impostor probes (16 impostor probes/subject = 272 impostors). Chooses a single frozen distance
   threshold targeting `max_false_match_rate = 0.05`.
3. **Sealed evaluation cohort (17 held-out subjects)**: Sessions 1–4 enroll; sessions 5–8 produce
   68 genuine probes and 272 impostor probes scored at the frozen threshold, reporting
   subject-grouped 95% Korn-Graubard confidence intervals and lookup-vs-monotone-threshold gap.

## Experimental Conditions & Normalization Ablation

We evaluate three realistic deployment regimes across three comparators (`raw`,
`shift_normalized`, and `ratio_normalized`):

1. **Natural cross-session drift**: Unmodified sessions 5–8 recorded days/weeks after enrollment.
2. **Cross-device additive latency shift (+25 ms)**: Constant +25 ms offset applied to all timing
   features in probe sessions (simulating switching from a wired keyboard to a higher-latency
   wireless/laptop keyboard).
3. **Cross-session typing-speed shift (1.20× slower)**: Multiplicative 1.20× scaling applied to
   probe sessions (simulating fatigued or cautious later-day typing).
