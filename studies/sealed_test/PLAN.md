# Sealed test plan: does `halbrand check` hold up on new agents?

**Draft, 29 December 2026.** Nothing has been bought, and no real model has been run. The plan becomes binding when it is committed, before the first paid run. Later changes are listed at the end.

## In short

- **Test:** 4 new models, each in 3 harnesses, on 80 new tasks. That is 960 runs, plus a pilot of 72.
- **Cost:** about $57 is likely, fees included, and $95.20 is the most that can be spent. The first payment is $10.80, and the rest waits for the pilot.
- **Answer:** whether the harness effect from the [first study](../swe_bench_harness/REPORT.md) is real, and whether `halbrand check` can be trusted on agents it has never seen.
- **Weak spot:** 40 + 40 tasks can confirm a large effect, but cannot show that there is none. [Decide about that](#why-40-and-40) before paying for the main test.

## Why a new test

In the first study, a classifier that told two models apart in one harness fell to about chance in the other, for all six pairs. Two things weaken that result:

1. **Harness versions differed between models.** Part of the effect may come from the version. Here every model runs on the same pinned versions.
2. **The check was developed on those same traces.** It needs a test on data it has not seen.

## Questions and decision rules

A **comparison** is one pair of models in one pair of harnesses. Four models and three harnesses give 18.

For each comparison, `halbrand check` gives its answer from 40 development tasks. Classifiers trained on those tasks are then scored on 40 sealed tasks. They answer the check's own question: of two runs of the same task in the same harness, which one is whose? They use the check's three views and four cutoffs, but [analyse.py](analyse.py) is a separate program with another library, so that a mistake in one shows in the other. The intervals are over tasks, and all four cutoffs of a comparison hold together 95% of the time. The sealed result is one of:

- **Harness matters:** at some cutoff, accuracy drops by 10 points or more in the other harness, and the interval excludes zero.
- **No large effect:** at every cutoff, the whole interval is below 10 points.
- **Open:** anything else.

| Question | Rule | What changes |
| --- | --- | --- |
| 1. Is the harness effect real? | The harness matters in at least half of the comparisons | The finding stands, without the version caveat |
| | In at most one in six, with no large effect in at least half | The docs say the first result did not repeat with pinned versions |
| | Anything else | Reported as mixed, by pair of harnesses |
| 2. Can the check be trusted? | At most 1 answer contradicts the sealed result, and at least half of the comparisons are settled | The check stays the headline |
| | 2 or more contradict it | It loses the headline until it is fixed and tested again |
| | Anything else | The docs say it is still unconfirmed on new agents |
| 3. Does training on two harnesses carry over to a third? | It closes at least half of the gap left by training on one, and the interval excludes zero | The docs recommend collecting a second harness for this purpose |
| | Otherwise | The docs say a second harness is not enough |

In question 2, YES contradicts "no large effect", and NO contradicts "harness matters". A comparison is settled if the check says YES or NO and the sealed result is not open. So a check that only ever says CAN'T TELL cannot pass.

Question 3 takes each pair of models and each harness in turn as the one left out. It keeps the cases where the harness matters between the one left out and at least one of the other two, and averages over them. The gap is how much accuracy is lost by training in one other harness instead of the one left out. Accuracy is averaged over the cutoffs here, and the interval is over tasks. With no such case, the question stays unanswered. [Say Shibboleth](https://arxiv.org/abs/2611.12386v2) found that training on two harnesses did carry over to a third, using names and writing. This asks the same of action types and order alone.

**What I expect:** the harness will still matter in most comparisons, but by less than the 16 to 44 points seen before, because part of that was probably the version.

## Design

**Models.** All are new to Halbrand, from four companies, and cheap enough for 240 runs each. Each is fixed to one host, because hosts can run the same model differently.

| Model | Host | Input | Cached input | Output |
| --- | --- | ---: | ---: | ---: |
| Claude Haiku 5.5 | Anthropic | $0.10 | $0.01 | $0.50 |
| GPT-5.6 Luna | OpenAI | $0.20 | $0.02 | $1.20 |
| Qwen3.8 Flash | Alibaba | $0.15 | $0.016 | $0.47 |
| GLM-5.3-Flash | Fireworks | $0.15 | $0.03 | $0.50 |

Prices are per million tokens, read from OpenRouter on the date above. They are for each host's normal service, not its cheaper low-priority one, which can be interrupted. They can move quickly, so they are read again before each payment.

**Harnesses.** mini-swe-agent 3.1.0, OpenHands SDK 1.73.1, and OpenCode 2.6.7. All three run through [Harbor](https://github.com/harbor-framework/harbor) 0.32.0, which writes one log format for all of them.

**Tasks.** The `2026_03` part of the [SWE-rebench leaderboard set](https://huggingface.co/datasets/nebius/SWE-rebench-leaderboard) (CC BY 4.0): 110 tasks from 79 projects, dated March to May 2026. Two come from projects in the first study and are left out. Projects are put in order by the SHA-256 of `sealed-test:<project>`, and fill the pilot (6 tasks), development (40) and sealed (40) groups in turn. A project is never in two groups. If a group fills up partway through a project, the rest of that project is left out. The 21 tasks of the remaining 15 projects are spares. The list is in [tasks.json](tasks.json).

**Runs.** One run per model, harness and task. The 12 runs of a task are made together, and tasks are taken in shuffled order. Each run stops after 45 replies, since the check reads only the first 40 steps. A run stopped by the limit counts as completed, and so does one stopped after an hour. The pilot shows how often that happens. Reasoning effort is set to medium in all three harnesses. OpenCode's web tools are off, because the other two have none. Its extra request for a session title is off too.

mini-swe-agent and OpenHands never tell the agent about a limit. OpenCode does, in the request for its last allowed reply. That is reply 45, which comes after the 40 steps that are read.

### Why 40 and 40

I simulated this design on the first study's traces with [power.py](power.py), with 72 tries per setting. To weaken the harness effect, the two harness names were swapped for both agents in some of the tasks.

| Harness effect in the simulation | Largest drop at any cutoff | Check and sealed result agree | Contradict | At least one is open |
| --- | ---: | ---: | ---: | ---: |
| As large as before | 47 points | 62 | 0 | 10 |
| Moderate | 12 points | 2 | 0 | 70 |
| None | 1 point | 0 | 0 | 72 |

So this design can confirm a large effect, but it cannot show that there is none, and a moderate effect stays open. If the effect did not repeat, all three questions would probably end without an answer.

More tasks settle it. With 100 + 100 tasks, 5 of 18 tries without an effect were settled, and with 200 + 200 all 18 were. Those with a large effect were all settled at both sizes. A moderate effect stayed open in half of them even at 200 + 200. No try gave a contradiction.

**To decide before paying for the main test:** keep 4 models and 3 harnesses, or spend the same money on fewer models and harnesses with more tasks. For example, 2 models in 2 harnesses on 240 tasks is also 960 runs, but it gives 1 comparison instead of 18 and needs more tasks than the 110 in this set. The pilot is useful either way.

## Cost

| | Likely | High |
| --- | ---: | ---: |
| Claude Haiku 5.5, 240 runs | $8 | $16 |
| GPT-5.6 Luna, 240 runs | $17 | $36 |
| Qwen3.8 Flash, 240 runs | $10 | $20 |
| GLM-5.3-Flash, 240 runs | $14 | $27 |
| **Main test, 960 runs** | **$49** | **$100** |
| Pilot, 72 runs | $4 | $7 |

- **Method.** Text volume comes from about 4,500 real runs in the first study, cut at 40 steps. The same method gives $0.36 and $0.77 per run for two older Claude models that were really billed $0.37 and $0.72.
- **Likely** assumes average run lengths and 600 tokens of hidden reasoning per step. That 600 is a guess. **High** assumes that every run uses all 40 steps and reasons as much as GPT-5 did, about 1,500 tokens per step.
- **OpenCode is priced like OpenHands**, because there are no OpenCode traces to measure yet.
- **Caching matters most.** Without it, the high case would be about $350. The pilot checks it, and the spending limit stops it.

**Payments.** OpenRouter adds 5.5% to each purchase, with a minimum of $0.80.

| Payment | Credit | Fee | Total | When |
| --- | ---: | ---: | ---: | --- |
| Pilot | $10 | $0.80 | $10.80 | After the free work below |
| Main test | the forecast, at most $80 | at most $4.40 | at most $84.40 | Only if the pilot passes |
| **Most that can be spent** | **$90** | **$5.20** | **$95.20** | |

Each API key gets a hard limit equal to its credit, with automatic top-up off. At the likely cost, the forecast is about $61 and the two payments come to about $75. About $52 of that credit is used, and the rest stays on the account. In the high case, dropping GPT-5.6 Luna brings the forecast to just under $80.

## Steps

1. **Free work.** Add an importer for Harbor's logs. Write the run and analysis scripts and try them on the old traces. Commit them with this plan and the task list. The scripts are [run.py](run.py) and [analyse.py](analyse.py), and [rehearse.py](rehearse.py) tries them on the old traces.
2. **Pilot, $10.80.** 6 tasks, 4 models and 3 harnesses. It passes if:
   - at least 90% of runs give a readable log, in every model and harness combination;
   - under 10% of actions are `other` in each combination, after which the mapping is frozen;
   - at least 70% of input tokens are billed as cached in each combination;
   - no agent is told about the step limit before reply 45, and the reasoning setting reaches every model;
   - the forecast fits, as below.
3. **Main test, at most $84.40.** Development and sealed runs are made together, so that no model changes in between.
4. **Development results.** Run `halbrand check` on the 40 development tasks and commit its answers.
5. **Open the sealed half once.** Score it, apply the rules above and write the report, whatever it says.

**Forecast rule.** The forecast is what OpenRouter billed for the pilot, divided by its 72 runs, times 960, plus 25%. The logs' own cost figures are not used, because they can be missing for new models. If it is over $80, GPT-5.6 Luna is dropped, which leaves 720 runs and 9 comparisons. If it is still over $80, the test stops there.

**Keeping it sealed.** Sealed logs go to their own folder. Until step 5, only the number of runs, their cost and whether they finished are read. SHA-256 sums of the logs are committed before step 4.

**Failed runs.** A run is repeated, at most twice, only if the container or the API failed, never because of what the agent did. A run that something outside cut off is made again: the credit limit, a wrong key or setting, or a stop by hand. A task is replaced by a spare only if its container does not start before any model has run on it. A comparison with fewer than 30 complete development or sealed tasks is reported as open.

## What it needs

- **An OpenRouter account**, created and paid for by the repository owner, who also enters the keys.
- **Docker**, which is free. On the Mac this would run on, it is installed through [Colima](https://github.com/abiosoft/colima).
- **At most 135 GB of downloads** for the 86 task images. The images share many parts, so it should be much less: the six for the pilot took 2.5 GB, and 9 GB once unpacked.
- **Machine time.** This is unknown until the pilot. If a run takes 5 to 10 minutes and 8 run at once, the main test takes 10 to 20 hours. With a fake model that answers at once, the 12 runs of a task took 3.4 minutes on the Mac, which alone is about 4.5 hours for 80 tasks.

**Main technical risk.** The task images are built for Intel and AMD processors, so an Apple Mac has to emulate them. The six pilot images start and work, but pure computing is about 33 times slower than on the Mac itself. All three agents have run in two of them against a fake model, which cost nothing. That shows that the setup works, not how real models behave. OpenCode's Intel build crashes when it is emulated, so `run.py prepare` fetches its official ARM build of the same version for such a computer. If the pilot shows that this breaks tasks, the test needs a rented Linux machine. That is not in this budget and would need a new decision.

## What it will not show

- **Which model is better.** Whether a task was solved is not scored.
- **Whether unknown agents can be named.** No setup worked in the first study, and this test is too small to settle it. The same goes for the exact audit.
- **Anything about large models, other languages or browser agents.** These are four small models on Python tasks.
- **Independent evidence 18 times over.** The comparisons share runs, so the counts are descriptive.

The tasks are older than the models, so a model may have seen a fix during training. That could shorten its runs, but it applies in all three harnesses.

Only action types, order, step counts and costs will be published, not the agents' text or code.

## Changes after the first commit

All before any paid run, on 29 and 30 December 2026:

- Questions 1 and 2 now need at least half of the comparisons to be settled. Before, a check that never answered would have passed.
- Question 3 says how cases are chosen and averaged.
- OpenCode's note on the last reply is described, and its web tools are off.
- Reasoning effort is medium. The runs of one task are made together.
- The forecast uses the bill instead of the logs.
- **A wrong price is corrected.** GLM-5.3-Flash was listed at Fireworks' low-priority price. Its normal price is twice that, which raises the likely cost from $42 to $49. The most that can be spent is the same.
- OpenCode is pinned to 2.6.7, the version its log mapping was written from.
- A comparison with too few complete sealed tasks is open.
- **Every harness now finds the project's own Python.** The images put another Python first, which cannot import some of the projects. A login shell repairs that, but a plain one does not, so harnesses that open different shells would have seen different projects. The task settings now put the right one first, and `run.py` refuses an image that is set up differently.
- **A free trial of the three real agents, against a fake model, led to five fixes:**
  - mini-swe-agent stopped after one reply, because it did not know how much text these new models can take. It is now told.
  - OpenCode's Intel build crashed under emulation. On an ARM computer, its ARM build of the same version is used. The commands it runs still use the Intel image.
  - Qwen's host only caches text that is marked for it. OpenCode marked it, and the other two did not, so they would probably have failed the caching gate. Now all three do. For Qwen, mini-swe-agent and OpenHands reach OpenRouter through LiteLLM's plain OpenAI-style route, because its OpenRouter route removes the marks. OpenRouter lists cache prices for this model but does not name it among those that support marks, so only the pilot can show that it works.
  - All three agents report an empty account as an ordinary crash, so those runs would have been kept as finished. `run.py` now looks for OpenRouter's wording in the error message, stops, and makes those runs again.
  - The test now also stops when every run of one harness crashes in a task. Before, it stopped only when all 12 runs failed.
- OpenCode's web tools are refused when used, but the model still sees them listed.
- The scripts settled some details: which tasks are spares, the one-hour limit, no session title in OpenCode, and which cut-off runs are made again.
- **`halbrand check` was rebuilt, and the analysis with it.** The old check could say YES when a harness changed both agents alike, and NO when the agents differed in only one harness. Its intervals were also too narrow. [How often it is wrong now](../../docs/harness-check.md#how-often-it-is-wrong) is measured on made-up agents. For this test, that changes three things:
  - The sealed classifiers compare two runs of the same task, instead of judging one run at a time.
  - Each cutoff is judged on its own, instead of the average over all of them.
  - The simulation of the design was repeated. The old one promised a clear answer in all 72 tries without an effect, because the old check averaged over the cutoffs and its intervals were too narrow. The new one gives none.
