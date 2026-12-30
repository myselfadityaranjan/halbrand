# Is It the Agent or the Harness?

Two coding agents behave differently in your traces. Is that because the agents differ, or because one ran in OpenHands and the other in mini-swe-agent? `halbrand check` answers that before you publish the comparison.

```sh
halbrand import traces/ --out study.hb
halbrand check study.hb
```

`import` expects one file per run at `harness/model/task.json`. [Importing agent traces](data-contract.md#importing-agent-traces) covers other layouts and formats.

## A real case

This is the check on public SWE-bench Verified traces of five coding models in two harnesses:

```text
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not carry over to the other.
  Agents                   Harness          Tasks  Within  Across
  gpt-5 vs qwen3-coder     mini, openhands    334     88%     45%
  gpt-5 vs sonnet-4        mini, openhands    334     88%     46%
  gpt-5 vs kimi-k2         mini, openhands    302     88%     52%
  kimi-k2 vs sonnet-4      mini, openhands    302     75%     53%
  kimi-k2 vs qwen3-coder   mini, openhands    302     73%     52%
  qwen3-coder vs sonnet-4  mini, openhands    334     67%     51%
  -> Compare them within one harness at a time, and say which.

CAN'T TELL. These agents have completed runs in only one shared harness, so nothing shows
whether a difference holds elsewhere.
  Agents                   Harness
  gpt-5 vs opus-4.5        mini
  ...
```

Within one harness, the actions of GPT-5 and Qwen3-Coder tell them apart 88% of the time. A classifier that learned this in one harness does no better than a coin toss in the other. So "GPT-5 works like this" is a statement about GPT-5 in that harness, not about GPT-5.

These traces also come from different versions of each harness, depending on the model. So part of what tells two models apart within a harness may be its version.

The Opus 4.5 rows are there because its published OpenHands traces do not record what the agent did. `import` reports that, and `check` then has only one harness to go on. The Kimi K2 rows have fewer tasks because 32 of its runs did nothing: the harness refused its replies, and it gave up.

## What each answer means

| Answer | Verdict in `--json` | When | What to do |
| --- | --- | --- | --- |
| YES | `confounded` | The two agents have no completed runs in the same harness | Run them in the same one |
| YES | `depends_on_harness` | Accuracy drops by 10 points or more across harnesses, and the 95% interval excludes zero | Compare within one harness, and name it |
| CAN'T TELL | `no_runs` | One of the agents has no completed run with recorded actions | Find out why |
| CAN'T TELL | `one_harness` | They have completed runs in only one shared harness | Name it, or add a second one |
| CAN'T TELL | `too_few_tasks` | Fewer than 30 independent tasks were run by both agents in both harnesses | Collect more tasks |
| CAN'T TELL | `unclear` | The interval leaves it open | Collect more tasks |
| NO | `no_difference` | The agents cannot be told apart by 10 points or more even within a harness | Nothing |
| NO | `holds` | They can be told apart, and the drop is below 10 points | Nothing |

The command exits with 0 only if every answer is NO, and with 3 otherwise, so it can guard a pipeline. `--json` gives the full numbers.

## How it works

1. Each trace becomes a list of action types: `read`, `search`, `edit`, `run`, `test` or `other`. No text, code, paths or commands are kept.
2. For each pair of agents, only tasks that both ran in both harnesses are used. Runs without any recorded action are left out, and the output says how many.
3. A classifier learns to tell the two agents apart from the first 5, 10, 20 and 40 steps in one harness. It is tested on other tasks, in the same harness ("within") and in the other one ("across").
4. The interval comes from resampling whole tasks. Repeated runs and related tasks count once.

It uses only the study's development tasks, so a later sealed test stays unseen.

## How often it is wrong

We gave the check random samples of real traces where the right answer is known. In some, the harness labels were shuffled, so the harness could not matter. In others, the agents were shuffled, so there was nothing to tell apart.

| Tasks | Right | Unclear | Wrong |
| ---: | ---: | ---: | ---: |
| 10 | 230 | 99 | 31 |
| 20 | 306 | 45 | 9 |
| **30** | **332** | **21** | **7** |
| 50 | 355 | 5 | 0 |
| 100 | 358 | 1 | 1 |

Each row has 360 samples. The 30-task minimum was chosen from this table. The samples overlap and come from four models and two harnesses, so other data may behave differently. The [script and its output](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/harness_check) are in the repository.

## What it does not tell you

- **Which agent is better.** It looks at how agents act, not at how many tasks they solve.
- **Why the harness matters.** The prompt, the tools, the step limit or the harness version could each be the cause. If versions differ between agents, name them as different harnesses.
- **That agents are the same.** `no_difference` covers only the type and order of actions.
