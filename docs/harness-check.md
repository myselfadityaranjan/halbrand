# Is It the Agent or the Harness?

Two coding agents behave differently in your traces. Is that because the agents differ, or because of the harness they ran in, such as OpenHands or mini-swe-agent? `halbrand check` answers that before you publish the comparison.

<!-- run -->
```sh
halbrand check traces/
```

This writes nothing. If you want to keep the runs, make a study of them first. It stores the report too:

<!-- run -->
```sh
halbrand import traces/ --out study.hb
halbrand check study.hb
```

Both expect one file per run at `harness/model/task.json`. [Importing agent traces](data-contract.md#importing-agent-traces) covers other layouts and formats. Without traces of your own, `halbrand demo` shows the check on [made-up agents](demos.md).

## A real case

This is part of the check on public SWE-bench Verified traces of five coding models in two harnesses:

<!-- not printed: the public traces are too large to run it here -->
```text
Could the harness explain the differences between these agents?

YES. These agents share one harness but ran most tasks in different versions of it, so any
difference between them could come from the version.
  Agents               Harness
  gpt-5 vs opus-4.5    mini
  kimi-k2 vs opus-4.5  mini
  -> Run them in the same version before comparing them.

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents                Harness          Tasks          5 steps  10 steps  20 steps  40 steps
  gpt-5 vs sonnet-4     mini, openhands    500  within      90%       96%       98%       99%
                                                across      45%       31%       47%       93%
  gpt-5 vs qwen3-coder  mini, openhands    500  within      91%       96%       98%       99%
                                                across      40%       31%       49%       90%
  gpt-5 vs kimi-k2      mini, openhands    447  within      95%       96%       95%       98%
                                                across      34%       43%       54%       84%
  kimi-k2 vs sonnet-4   mini, openhands    447  within      85%       88%       88%       86%
                                                across      52%       65%       54%       56%
  ... and 2 more, listed with --json
  -> Compare them within one harness at a time, and say which.
...
```

Take two runs of the same task in the same harness, one by GPT-5 and one by Qwen3-Coder. After 10 steps, a classifier that learned from other tasks in that harness says correctly which is whose 96% of the time. One that learned in the other harness is right only 31% of the time, which is worse than a coin toss. So what looks typical of GPT-5 early in one harness is typical of Qwen3-Coder in the other.

Each number in the table is the mean of both harnesses. `--json` has them one by one: that 96% is 92% in mini-swe-agent and 99% in OpenHands.

After 40 steps, most of the difference carries over: 90% against 99%. So "GPT-5 works like this" can be a fair statement about whole runs, but not about how they start.

The Opus 4.5 rows are there because its published OpenHands traces do not record what the agent did. That leaves only mini-swe-agent, which it ran in a newer version than GPT-5 and Kimi K2 did.

The report takes the 500 tasks for unrelated, but they come from 12 projects. If each project [counts once](#related-tasks), the three pairs with GPT-5 still get a YES, and the other three get CAN'T TELL.

## What each answer means

| Answer | Verdict in `--json` | When | What to do |
| --- | --- | --- | --- |
| YES | `confounded` | The two agents have no completed runs in the same harness | Run them in the same one |
| YES | `confounded_by_version` | They share one harness, but ran most tasks in different versions of it | Run them in the same version |
| YES | `depends_on_harness` | At some number of steps, "across" is at least 10 points below "within", and chance does not explain it | Compare within one harness, and name it |
| CAN'T TELL | `no_runs` | One of the agents has no completed run with usable actions | Find out why |
| CAN'T TELL | `one_harness` | They have completed runs in only one shared harness | Name it, or add a second one |
| CAN'T TELL | `too_few_tasks` | Fewer than 10 independent tasks were run by both agents in both harnesses | Collect more tasks |
| CAN'T TELL | `versions_differ` | The difference holds, but the versions of the harnesses could explain it as well | Run them in the same version of one, and record it |
| CAN'T TELL | `mixed_versions` | A harness ran in several versions, each with too few tasks to look at on its own | Run all tasks in one version of each harness |
| CAN'T TELL | `unclear` | The tasks do not settle it | Collect more. The report says about how many |
| NO | `no_difference` | At every number of steps, the agents are told apart less than 60% of the time | Nothing |
| NO | `holds` | They are told apart in both harnesses, and "across" is less than 10 points below "within" at every number of steps | Nothing |

### Where the difference is lost

The answer is YES even if a difference is lost only at some numbers of steps. The report then says at which ones it is lost, at which ones it holds and at which ones the tasks do not settle it. Two common causes are named if the numbers show them:

- **Both agents act alike at first in one harness.** Some harnesses open every run in the same way, for example by reading the same five files. After 5 steps, the agents then cannot be told apart in that harness, although they differ as much as ever later. If you only make claims about longer runs, look at the last columns.
- **The number of actions is enough to show it.** The report learns once more from nothing but the number of actions, and says if the difference is lost there as well. A step limit in one harness can do that, or several actions in one step. `length_alone` in `--json` has the numbers.

### Versions of a harness

If two agents ran in different versions of a harness, the version could be what sets them apart. The check looks at the runs that it compares. Say the agents were in different versions for 40% of the tasks. If only the version mattered, a classifier could be right for all of those and for half of the others, so 70% of the time. A `holds` needs clearly more than that in at least one of the two harnesses. A few runs in another version therefore change little.

A run that does not say its version counts like the others of the same agent in that harness, if all of those that say it name the same one. If the versions are known to differ in one harness and are not known in the other, they count as different there too. If no run of a study says its version, the report only says so.

A harness can also be updated during a study. What sets two agents apart could then hold in one version and be lost in the next, and the mean over all tasks would hide that. So the check sorts the tasks by the versions that they ran in:

- **Each version with more than a tenth of the tasks has its own row**, such as `X 1.0, Y` and `X 1.1, Y`. If the agents never ran in the same version, the row names both: `X 1.0 vs 2.0, Y`. A row with fewer than 30 tasks can be a YES, but never a NO.
- **All smaller versions share one row** if they have more than a tenth of the tasks together. This row is never a NO, because a version that changes something could hide among the others. So a harness that changes every few tasks can get a YES, but no NO. If you can choose, run the whole study in one version.
- **All tasks together** have a row only if its answer is YES. The same goes for a small version with at least 10 tasks, and for the runs with and without a version if only one version is known.

If all smaller versions together have a tenth of the tasks or less, they stay with the others. Even if they change everything, that cannot move the mean by more than 10 points. Runs that are in no comparison are listed under the report with their versions, and as `not_compared` in `--json`.

If both agents ran at least half of their common tasks in two versions of a harness, these versions are also compared with each other, like two harnesses.

### Related tasks

Tasks from one repository often have more in common than others. If an agent has a habit in one repository only, 50 tasks from there say little more than one. So name the groups, and each group counts once, however many tasks it has. The report then gives the number of groups instead of the number of tasks. If no groups are named, it says that every task counts as unrelated to the others, and its answers are too sure if that is wrong.

Name the groups before `halbrand plan`, because they cannot change afterwards. `halbrand import` reads them from the [layout of your folders](data-contract.md#importing-agent-traces), with `{group}`. In a study of your own, list any field of the context table under [`group_by` in `study.toml`](data-contract.md#example-studytoml-v1).

With few groups there is little to learn from. Fewer than 10 are never enough, and a NO takes at least 30.

### If the runs have scores

An import keeps the score that a trace records for its run, or whether the run solved its task. Then the check asks a second question: is the gap between the scores of two agents the same in both harnesses?

| Answer | Verdict in `--json` | When | What to do |
| --- | --- | --- | --- |
| YES | `changes_with_harness` | The gap differs, and chance does not explain it | Name the harness with every score |
| CAN'T TELL | `unclear` | The tasks do not settle it | Collect more |
| NO | `holds` | The 95% interval for the change stays within a tenth of the scale, such as 0.1 for scores between 0 and 1 | Nothing |

- It needs 10 independent tasks on which both agents have a score in both harnesses. With fewer, the output has no such answer.
- A run that solved its task counts as 1 and another one as 0, if more runs record this than a score. The check warns if that leaves out any result.
- A score counts even if the agent ran out of time, did nothing or left no readable trace. Only a run that an outage or something else besides the agent cut short has no score.

### Exit codes

The command exits with 0 if every answer to both questions is NO, with 3 if any is YES, and with 4 otherwise, so it can guard a pipeline. `--json` gives the full numbers, with a 95% interval for each.

## How it works

1. Each trace becomes a list of action types: `read`, `search`, `edit`, `run`, `test` or `other`. No text, code, paths or commands are kept.
2. For each pair of agents, only tasks that both ran in both harnesses are used. Failed runs and runs without usable actions are left out, and the output says how many of the latter there are. If agents ran a task several times, their first runs of it are compared with each other, then their second runs, and so on. The output says how many repeats had no counterpart.
3. A classifier sees one run of each agent on the same task in the same harness, and says which is whose. It learns from the difference between the two runs. So whatever a harness does to both agents alike cancels out, and so does whatever a task does.
4. It learns from other tasks in the same harness ("within") or in the other one ("across"), from the first 5, 10, 20 and 40 steps.
5. For the uncertainty, the check draws the tasks anew 50 times and learns again each time. If a somewhat larger or smaller uncertainty could change the answer, it goes on to 200 times. Repeated runs of a task count once, and so do [related tasks](#related-tasks) if the study names their groups.
6. One YES among many comparisons could be chance. The limit is set so that a study in which no harness matters gets any YES at most 1 time in 40, for each of the two questions.

All of this runs in Rust, in the crate `halbrand-check`. The same study always gets the same answer, on every system.

The work is shared by all processor cores. The real case above takes about 10 seconds of processor time. Ten agents in three harnesses on 500 tasks, which makes 135 comparisons, take about 170 seconds, so half a minute on six free cores. Ctrl-C stops a check within about a second, and the study then stays as it was.

## Which tasks it uses

A study that you just imported is checked on all of its tasks. If you want to train a model later and test it on tasks that nobody has looked at, run `halbrand plan` first. `check` then uses only the development tasks and says how many it left alone. If they are too few, it says about how many tasks both agents have to run, or that the ones left alone should be enough. If you check first, `plan`, `fit` and `test` warn that the test tasks have been seen.

## How often it is wrong

We asked the check about made-up agents whose differences are known, 200 studies for each kind and size (80 with 300 tasks):

| Tasks | The harness does not matter: false YES | Right NO | The difference exists in only one harness: right YES | The difference is turned around: right YES |
| ---: | ---: | ---: | ---: | ---: |
| 10 | 2.1% | 0% | 14% | 71% |
| 20 | 0.8% | 0.2% | 23% | 94% |
| 30 | 0.6% | 0.2% | 28% | 99% |
| 50 | 0.5% | 2.5% | 54% | 100% |
| 100 | 0.1% | 20% | 80% | 100% |
| 300 | 0.2% | 86% | 98% | 100% |

All other answers were "can't tell". In particular:

- **It never said NO when the harness mattered**, in 3,240 studies of the last two kinds. It can say NO if the harness only weakens a difference: `holds` means that the drop is below 10 points, not that it is zero. When the difference was half as large in the second harness, 76 of 80 studies with 300 tasks said NO.
- **A NO takes many tasks.** Where the harness does not matter, 80% of the studies with 100 tasks still end with "can't tell". The report says about how many tasks should settle it. If the study already has that many, and one of the agents did not run them all, it says that too.
- **A false YES is rare.** The worst kind and size had 7 in 200. In 80 studies with 84 comparisons each, 1 had a false YES.
- **The 95% intervals are a little too narrow in one case.** They held the true drop at least 93% of the time, except when the difference exists in only one harness. There it was 94% with 10 tasks and 82% with 300.

**Related tasks.** We put the tasks into groups and gave each agent habits of its own in every group and harness. That is no difference between the agents, because the next group brings other habits. In three kinds of study, each group has 5 tasks. In the last one, the groups are as uneven as the projects in SWE-bench Verified: the largest has 46 of 101 tasks. There were 200 studies of each kind and size.

| Groups | Tasks | The harness does not matter: false YES if the groups are named | False YES if they are not | The difference exists in only one harness: right YES if the groups are named |
| ---: | ---: | ---: | ---: | ---: |
| 12 | 60 | 1 of 400 | 19 of 400 | 36 of 200 |
| 30 | 150 | 0 of 400 | 4 of 400 | 120 of 200 |
| 60 | 300 | 1 of 400 | 6 of 400 | 146 of 200 |
| 12, uneven | 101 | 0 of 400 | 112 of 400 | 34 of 200 |

So the promise of the check holds with related tasks if the study names their groups. If it does not, a false YES can become common. The check never said NO when the harness mattered.

**A harness that is updated during the study.** One harness is updated once, or 14 times after equally many tasks. In the last tasks, the difference between the agents stays, is lost or turns around. In a fourth kind it never changes, but exists only in this harness. There were 200 studies of each kind with 100 tasks, and 80 with 300 tasks:

| Tasks | Versions | Last tasks | The difference stays: NO | It is lost: YES | It is lost: NO | It turns around: YES | It exists in only one harness: YES |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 100 | 2 | 10% | 39% | 8% | 32% | 99% | 70% |
| 100 | 2 | 25% | 0% | 21% | 0% | 100% | 75% |
| 100 | 2 | 50% | 0% | 42% | 0% | 100% | 77% |
| 100 | 15 | 20% | 0% | 0% | 0% | 0% | 80% |
| 100 | 15 | 40% | 0% | 0% | 0% | 40% | 80% |
| 300 | 2 | 10% | 100% | 15% | 85% | 100% | 96% |
| 300 | 2 | 25% | 21% | 55% | 0% | 100% | 99% |
| 300 | 2 | 50% | 64% | 73% | 0% | 100% | 98% |
| 300 | 15 | 20% | 0% | 26% | 0% | 100% | 83% |
| 300 | 15 | 40% | 0% | 43% | 0% | 100% | 83% |

All other answers were "can't tell", except for 2 of 1,400 studies in which the difference stays and the answer was YES. In particular:

- **It never said NO if the difference was lost or turned around for at least 20% of the tasks**, and never if it exists in only one harness. If it is lost for a tenth of the tasks or less, the answer can be NO, because a drop of up to 10 points counts as none.
- **A NO is rarer.** It takes enough tasks in every version, so an update that changes nothing often ends with "can't tell". With many small versions there is no NO at all.
- **A right YES is rarer too**, because each version has fewer tasks and more rows are looked at. Without an update, a difference that exists in only one harness was found in 80% of the studies with 100 tasks.

**Agents in different versions.** In 280 more studies, the two agents ran in different versions of both harnesses for 91% of the tasks, and only the version decided how they act. The check said NO in 4 of them.

We also drew random samples of the real traces above. As they are, the check said YES for 60% of the samples with 10 tasks, 91% with 50 and all with 300, and never NO. With the names of the harnesses or of the agents shuffled, so that the harness cannot matter, 9 of 2,880 samples got a false YES. These samples overlap and come from four models and two harnesses, so other data may behave differently.

The [script and its output](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/harness_check) are in the repository.

## What it does not tell you

- **Anything about other harnesses.** A NO covers the two harnesses that were compared. If you want to say something about a model in general, more tasks do not help. Another harness does.
- **Which agent is better.** It says whether the gap between two scores depends on the harness, not whether the gap itself is more than chance.
- **Why the harness matters.** The prompt, the tools, the step limit or the harness version could each be the cause. A step limit counts, because the number of actions is part of what the classifier sees.
- **That agents are the same.** `no_difference` covers only the type, order and number of actions.
