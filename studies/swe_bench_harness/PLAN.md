# Study plan: does the audit change decisions on real coding agents?

Written on 2026-12-29, before any comparison between agents was run on this data. Only the file layout of one trace per run had been inspected. Changes after this commit are listed at the end.

## Question

Halbrand's audit works out, before training, the fewest unlisted agents that any model must misname to complete a set of tasks. It has only been tried on synthetic data. On real traces:

1. Do the audit's keys repeat often enough for the bound to mean anything?
2. Does the exact audit reach different decisions from two cheaper checks?
3. When they differ, which one predicts what a trained model then does on held-out tasks?
4. How much of an apparent difference between models is really the harness?

## Data

Public [SWE-bench Verified submissions](https://github.com/SWE-bench/experiments): four models, each run on two harnesses, over up to 500 shared tasks. `fetch.py` lists the exact runs.

| | OpenHands | mini-swe-agent |
| --- | --- | --- |
| Claude Sonnet 4 | 2025-05-24 | v1.0.0 |
| GPT-5 | 2025-08-07 | v1.7.0 |
| Kimi K2 | 2025-07-16 | v1.7.0 |
| Qwen3-Coder 480B (replaces Claude Opus 4.5, see change 1) | 2025-08-05 | v1.0.0 |

- **Blocks** are tasks. **Runners** are harnesses. A planned trial with no trace stays in the study as failed.
- Each study lists two models as candidates. The other two are outsiders, one before the test and one only in it. That gives six studies.
- The traces have no timestamps, so the step number stands in for time. Views that use timing are not used.
- Only the type and order of actions are read. No text, code, paths or commands are stored.

**Two vocabularies.** Every action is recorded twice: under the harness's own tool name, and as one of the shared actions `read`, `search`, `edit`, `run`, `test` or `other`.

**Pilot tasks.** Tasks whose SHA-256 of `pilot:<task>` is divisible by 8 (about 60) are used to write and check the importer, and are left out of every result.

**Importer check.** On pilot tasks, `other` must be under 10% of shared actions in every one of the eight runs. The mapping is then frozen.

## Settings

- Views: `counts_v1`, `counts_bit_v1`, `path_v1`, `order_v1`. Cutoffs: 5, 10, 20 and 40 steps.
- Six pairs, two vocabularies, four views and four cutoffs give 192 cells.
- Halbrand's default splits with seed 111, default gate, and default models (`logistic`, with `white_tree` as challenger).

## The three checks

All see development tasks only, and each gives a yes or no per cell. The target is to complete 10% of development tasks. The budget is 10% of development outsider trials.

- **Notebook.** What an analyst would do without Halbrand: five-fold cross-validated accuracy of a logistic regression on the known trials, ignoring tasks. Yes if it beats the larger class share by 10 points.
- **Zero-budget check.** Yes if the target can be completed without naming any outsider.
- **Exact audit.** Yes if the fewest outsiders that must be named is within budget. An unfinished solve counts as yes or no only if its proven range settles it.

The last two are run twice: **strict**, with no known trial misnamed, and **tolerant**, with up to 5% of known development trials misnamed. Tolerant is primary, because the outcome below also allows some mistakes. For the audit, the bound for the feature vector is used, since both models read that.

**Outcome.** A cell works if, on test tasks, the selected model names at least 20% of known trials, is wrong on at most 10% of those it names, and names at most 10% of outsiders.

## Decision rules

1. **Repeats.** A development trial repeats if another development trial of any agent on a different task has the same key. If the median share over the six pairs is under 10% at all four cutoffs, in the shared vocabulary, the exact bound is retired for that view.
2. **Difference.** Count the cells where the tolerant exact audit and the tolerant zero-budget check disagree. If that is under 10% of cells, the optimizer is dropped and only the zero-budget check ships.
3. **Being right.** The audit becomes the headline only if rule 2 finds a difference, and its balanced accuracy at predicting the outcome is at least 0.10 above both other checks. If it is not, the audit stays as an optional diagnostic and the coverage checks lead.
4. **Harness.** Train on one harness and test on the other, against training and testing on the same one, on the same test tasks. A drop of 10 points or more in forced-choice accuracy, with a 95% interval over tasks that excludes zero, counts as a harness shortcut.

If every cell has the same outcome, rule 3 cannot be applied, and the report will say so.

## What I expect

Short prefixes will collide between models, which makes strict targets impossible. Long prefixes will almost never repeat, which makes the bound trivially zero. If so, the exact audit can matter only in a narrow band between them.

## Limits known in advance

- Harness versions differ between models, so part of any "model" difference may be the harness version.
- Four models and two harnesses are too few to generalise. The 192 cells share the same traces and are not independent, so the results are descriptive and come without significance tests.
- Tasks come from 12 repositories, and almost half from one of them. Tasks of one repository are related, but are treated as separate groups.
- Test tasks are scored for many cells. That is acceptable for comparing the checks, but not for claiming that any one model works.

## Changes after the first commit

All of these were made on 2026-12-29 from pilot tasks only, before any comparison between agents.

1. **One run cannot be read.** The published OpenHands run for Claude Opus 4.5 records every action as `Action: unknown`. All 66 of its pilot traces are refused by the importer. It is replaced by Qwen3-Coder 480B, which ran on both harnesses in August 2025.
2. **Own tool names are reported separately.** mini-swe-agent has a single tool, `bash`, so under the harness's own tool names all models look the same there. Those 96 cells are settled before the study starts. Rules 2 and 3 therefore use only the 96 cells in the shared vocabulary.
3. **What counts as an action.** Submitting the answer is not an action. Nor is a mini-swe-agent reply without exactly one command, because the harness rejects it: all 95 pilot replies with several commands got a format error. In the shared vocabulary, `think` is left out but still uses up a step number.
4. **The importer check passed** for all eight runs now used. The largest share of `other` was 0.3%. The command mapping is frozen as of commit `29c031d`; reading Qwen's event log did not change it.
5. **Choices the plan left open**, settled before the analysis was written:
   - The target is 10% of development tasks, rounded up. The budget is 10% of development outsider trials, and the tolerance is 5% of development known trials, both rounded down.
   - The study vocabulary lists every shared action, including `other`. `counts_bit_v1` checks whether the second action is `read`, which is the default. For own tool names it checks for `execute_bash`.
   - A trial repeats (rule 1) when its feature vector does, since that is what the bound uses. Repeats of the exact action sequence are also reported.
   - The notebook check uses standardised features, a plain logistic regression and shuffled folds with seed 111.
   - The harness test (rule 4) uses the same regression in the shared vocabulary. It trains on all tasks outside the test. For each pair of models, the drop is averaged over the 16 views and cutoffs and both directions, with a bootstrap over test tasks. A harness shortcut is declared for a pair, and the report says how many of the six show one.
6. **`path_v1` is dropped.** It is `order_v1` without pointer events, and coding agents have none, so the two gave identical results in every pilot cell. Counting both would weigh the same evidence twice. That leaves three views and 72 shared cells, and the harness test averages over 12 views and cutoffs.
7. **A correction to change 2.** Own-tool-name cells are not fully settled in advance. mini-swe-agent traces that end before the cutoff still differ in length. They stay out of the rules, because length is all they can show there.

## Changes after the results

8. **A bug in the frozen command mapping was fixed.** Text after an inline `#` was read as commands. None of the 139,738 shell commands in these traces changes action, and a full rerun gave a byte-identical `results.json`.
