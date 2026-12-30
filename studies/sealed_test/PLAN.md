# Sealed test plan: does `halbrand check` hold up on new agents?

**Draft, 29 December 2026.** Nothing has been bought, downloaded or run. The plan becomes binding when it is committed, before the first paid run. Later changes are listed at the end.

## In short

- **Test:** 4 new models, each in 3 harnesses, on 80 new tasks. That is 960 runs, plus a pilot of 72.
- **Cost:** about $50 is likely, fees included, and $95.20 is the most that can be spent. The first payment is $10.80, and the rest waits for the pilot.
- **Answer:** whether the harness effect from the [first study](../swe_bench_harness/REPORT.md) is real, and whether `halbrand check` can be trusted on agents it has never seen.

## Why a new test

In the first study, a classifier that told two models apart in one harness fell to about chance in the other, for all six pairs. Two things weaken that result:

1. **Harness versions differed between models.** Part of the effect may come from the version. Here every model runs on the same pinned versions.
2. **The check was tuned on those same traces.** Its 30-task minimum was chosen from them. It needs a test on data it has not seen.

## Questions and decision rules

A **comparison** is one pair of models in one pair of harnesses. Four models and three harnesses give 18.

For each comparison, `halbrand check` gives its answer from 40 development tasks. Classifiers trained on those tasks are then scored on 40 sealed tasks. The settings are those of the check today: three views, four cutoffs, logistic regression and 95% intervals over tasks. The sealed result is one of:

- **Harness matters:** accuracy drops by 10 points or more in the other harness, and the interval excludes zero.
- **No large effect:** the whole interval is below 10 points.
- **Open:** anything else.

| Question | Rule | What changes |
| --- | --- | --- |
| 1. Is the harness effect real? | The harness matters in at least half of the comparisons | The finding stands, without the version caveat |
| | In at most one in six | The docs say the first result did not repeat with pinned versions |
| | In between | Reported as mixed, by pair of harnesses |
| 2. Can the check be trusted? | At most 1 answer contradicts the sealed result | The check stays the headline |
| | 2 or more | It loses the headline until it is fixed and tested again |
| 3. Does training on two harnesses carry over to a third? | It closes at least half of the gap left by training on one, and the interval excludes zero | The docs recommend collecting a second harness for this purpose |
| | Otherwise | The docs say a second harness is not enough |

In question 2, YES contradicts "no large effect", and NO contradicts "harness matters". CAN'T TELL and open results contradict nothing, but they are counted and reported.

Question 3 uses only comparisons where the harness matters. [Say Shibboleth](https://arxiv.org/abs/2611.12386v2) found that training on two harnesses did carry over to a third, using names and writing. This asks the same of action types and order alone.

**What I expect:** the harness will still matter in most comparisons, but by less than the 16 to 44 points seen before, because part of that was probably the version.

## Design

**Models.** All are new to Halbrand, from four companies, and cheap enough for 240 runs each. Each is fixed to one host, because hosts can run the same model differently.

| Model | Host | Input | Cached input | Output |
| --- | --- | ---: | ---: | ---: |
| Claude Haiku 5.5 | Anthropic | $0.10 | $0.01 | $0.50 |
| GPT-5.6 Luna | OpenAI | $0.20 | $0.02 | $1.20 |
| Qwen3.8 Flash | Alibaba | $0.15 | $0.016 | $0.47 |
| GLM-5.3-Flash | Fireworks | $0.075 | $0.015 | $0.25 |

Prices are per million tokens, read from OpenRouter on the date above. They can move quickly, so they are read again before each payment.

**Harnesses.** mini-swe-agent 3.1.0, OpenHands SDK 1.73.1, and OpenCode, with its version pinned at the pilot. All three run through [Harbor](https://github.com/harbor-framework/harbor) 0.32.0, which writes one log format for all of them.

**Tasks.** The `2026_03` part of the [SWE-rebench leaderboard set](https://huggingface.co/datasets/nebius/SWE-rebench-leaderboard) (CC BY 4.0): 110 tasks from 79 projects, dated March to May 2026. Two come from projects in the first study and are left out. Projects are put in order by the SHA-256 of `sealed-test:<project>`, and fill the pilot (6 tasks), development (40) and sealed (40) groups in turn. A project is never in two groups. The rest are spares.

**Runs.** One run per model, harness and task, in shuffled order. Each run stops after 45 replies, since the check reads only the first 40 steps. Reasoning effort is set to the same level in all three harnesses. A run stopped by the limit counts as completed.

**Why 40 and 40.** I simulated this design on the first study's traces, with 72 tries per setting:

| Harness effect in the simulation | Check and sealed result agree | Contradict | At least one is open |
| --- | ---: | ---: | ---: |
| As large as before (29 points) | 71 | 0 | 1 |
| Moderate (11 points) | 39 | 2 | 31 |
| None | 72 | 0 | 0 |

With only 32 development tasks, contradictions were just as rare, so losing up to 8 tasks is tolerable. The weak spot is a moderate effect, which would often stay open.

## Cost

| | Likely | High |
| --- | ---: | ---: |
| Claude Haiku 5.5, 240 runs | $8 | $16 |
| GPT-5.6 Luna, 240 runs | $17 | $36 |
| Qwen3.8 Flash, 240 runs | $10 | $20 |
| GLM-5.3-Flash, 240 runs | $7 | $13 |
| **Main test, 960 runs** | **$42** | **$86** |
| Pilot, 72 runs | $3 | $6 |

- **Method.** Text volume comes from about 4,500 real runs in the first study, cut at 40 steps. The same method gives $0.36 and $0.77 per run for two older Claude models that were really billed $0.37 and $0.72.
- **Likely** assumes average run lengths and 600 tokens of hidden reasoning per step. That 600 is a guess. **High** assumes that every run uses all 40 steps and reasons as much as GPT-5 did, about 1,500 tokens per step.
- **OpenCode is priced like OpenHands**, because there are no OpenCode traces to measure yet.
- **Caching matters most.** Without it, the high case would be about $310. The pilot checks it, and the spending limit stops it.

**Payments.** OpenRouter adds 5.5% to each purchase, with a minimum of $0.80.

| Payment | Credit | Fee | Total | When |
| --- | ---: | ---: | ---: | --- |
| Pilot | $10 | $0.80 | $10.80 | After the free work below |
| Main test | the forecast, at most $80 | at most $4.40 | at most $84.40 | Only if the pilot passes |
| **Most that can be spent** | **$90** | **$5.20** | **$95.20** | |

Each API key gets a hard limit equal to its credit, with automatic top-up off. At the likely cost, the forecast is about $53 and the two payments come to about $66. About $45 of that credit is used, and the rest stays on the account.

## Steps

1. **Free work.** Add an importer for Harbor's logs. Write the run and analysis scripts and try them on the old traces. Commit them with this plan and the task list.
2. **Pilot, $10.80.** 6 tasks, 4 models and 3 harnesses. It passes if:
   - at least 90% of runs give a readable log, in every model and harness combination;
   - under 10% of actions are `other` in each combination, after which the mapping is frozen;
   - at least 70% of input tokens are billed as cached in each combination;
   - no agent is told about the step limit, and the reasoning setting reaches every model;
   - the forecast fits, as below.
3. **Main test, at most $84.40.** Development and sealed runs are made together, so that no model changes in between.
4. **Development results.** Run `halbrand check` on the 40 development tasks and commit its answers.
5. **Open the sealed half once.** Score it, apply the rules above and write the report, whatever it says.

**Forecast rule.** The forecast is the pilot's mean cost per run, times 960, plus 25%. If it is over $80, GPT-5.6 Luna is dropped, which leaves 720 runs and 9 comparisons. If it is still over $80, the test stops there.

**Keeping it sealed.** Sealed logs go to their own folder. Until step 5, only the number of runs, their cost and whether they finished are read. SHA-256 sums of the logs are committed before step 4.

**Failed runs.** A run is repeated, at most twice, only if the container or the API failed, never because of what the agent did. A task is replaced by a spare only if its container does not start before any model has run on it. A comparison with fewer than 30 complete development tasks is reported as CAN'T TELL.

## What it needs

- **An OpenRouter account**, created and paid for by the repository owner, who also enters the keys.
- **Docker**, which is free but not installed on the Mac this would run on.
- **About 135 GB of downloads** for the 86 task images, and more disk space once unpacked.
- **Machine time.** This is unknown until the pilot. If a run takes 5 to 10 minutes and 8 run at once, the main test takes 10 to 20 hours.

**Main technical risk.** The task images are built for Intel and AMD processors, so an Apple Mac has to emulate them. If the pilot shows that this breaks tasks, the test needs a rented Linux machine. That is not in this budget and would need a new decision.

## What it will not show

- **Which model is better.** Whether a task was solved is not scored.
- **Whether unknown agents can be named.** No setup worked in the first study, and this test is too small to settle it. The same goes for the exact audit.
- **Anything about large models, other languages or browser agents.** These are four small models on Python tasks.
- **Independent evidence 18 times over.** The comparisons share runs, so the counts are descriptive.

The tasks are older than the models, so a model may have seen a fix during training. That could shorten its runs, but it applies in all three harnesses.

Only action types, order, step counts and costs will be published, not the agents' text or code.

## Changes after the first commit

None yet.
