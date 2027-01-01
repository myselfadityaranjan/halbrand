# Is it the agent or the harness?

A harness is the program around a model, such as OpenHands or mini-swe-agent. It gives the model its tools and runs what the model asks for. An agent is what you compare. Most often this is the model, such as GPT-5, without its harness.

Say that two agents behave differently in your traces. The agents may differ, or the harness makes them differ. Use `halbrand check` to find out which one it is, before you publish the comparison.

## Run the check

You need runs of at least two agents on the same tasks, in the same two harnesses. Put one file for each run at `harness/agent/task.json`, and check the folder:

<!-- run -->
```sh
halbrand check traces
```

This writes nothing. If you want to keep the runs and the report, make a study first. If you have `study.hb` from [Get started](start.md), leave out the first line:

<!-- run -->
```sh
halbrand import traces --out study.hb
halbrand check study.hb
```

- [Import your traces](import.md) covers other layouts and formats.
- `--agents gpt-5,sonnet-4` looks at these agents only, and `--harnesses` does the same for harnesses.
- Without traces of your own, `halbrand demo` shows the check on [made-up agents](demos.md).

The check needs at least 10 tasks. A NO nearly always takes at least 30, and often 300 or more.

## A real case

These are public runs of two coding models on the 500 tasks of SWE-bench Verified, checked with `--agents gpt-5,qwen3-coder`:

<!-- not printed: the public traces are too large to run it here -->
```text
Could the harness explain the differences between these agents?

YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents                Harness          Tasks          5 steps  10 steps  20 steps  40 steps
  gpt-5 vs qwen3-coder  mini, openhands    500  within      91%       96%       98%       99%
                                                across      40%       31%       49%       90%
  gpt-5 vs qwen3-coder: lost at 5, 10 and 20 steps; not settled at 40 steps.
  The number of actions alone shows this for gpt-5 vs qwen3-coder. A step limit in one harness
  can do that, or several actions in one step.
  -> Compare them within one harness at a time, and say which.
...
```

Take two runs of the same task in the same harness, one by GPT-5 and one by Qwen3-Coder. A classifier has to say which run is whose. A coin toss is right 50% of the time.

- **within**: the classifier learned from other tasks in the same harness. After 10 steps, it is right 96% of the time. So the two agents clearly work differently.
- **across**: the classifier learned in the other harness. After 10 steps, it is right 31% of the time, which is worse than a coin toss. What looks typical of GPT-5 in one harness is typical of Qwen3-Coder in the other.

The answer is YES if "across" is at least 10 points below "within" at any number of steps, and chance does not explain it. After 10 steps, the drop is 65 points. After 40 steps, it is only 9. That is too close to 10, so the report calls it not settled.

So say "GPT-5 works like this" only together with the name of the harness. Name its version too, if you know it. Here, [GPT-5 ran in mini-swe-agent 1.7.0 and Qwen3-Coder in 1.0.0](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/PLAN.md#data), so a part of the difference could come from the version. The traces name only the first of these versions, and none for OpenHands. The report warns about both.

## What to do after each answer

Each number of steps is a [cutoff](concepts.md#cutoff): the check looks at a run up to there.

| Answer | When | What to do |
| --- | --- | --- |
| YES (`confounded`) | The two agents have no completed runs in the same harness | Run them in the same one |
| YES (`confounded_by_version`) | They share one harness, but ran most tasks in different versions of it | Run them in the same version |
| YES (`depends_on_harness`) | At some cutoff, "across" is at least 10 points below "within", and chance does not explain it | [Compare them within one harness](start.md#after-yes), and name it |
| CAN'T TELL (`no_runs`) | One of the agents has no completed run with usable actions | Find out why. `halbrand import` lists the traces that it could not read |
| CAN'T TELL (`one_harness`) | They have completed runs in only one shared harness | Name it, or add a second one |
| CAN'T TELL (`too_few_tasks`) | Fewer than 10 independent tasks were run by both agents in both harnesses | Run both agents on more tasks. If you named groups, take tasks from other groups, because each group counts once |
| CAN'T TELL (`versions_differ`) | The difference holds, but the versions of the harnesses could explain it as well | Run them in the same version of at least one harness, and [record it](import.md#versions-of-a-harness) |
| CAN'T TELL (`mixed_versions`) | A harness ran in several versions, each with too few tasks to look at on its own | Run both agents on all tasks in one version of each harness |
| CAN'T TELL (`runs_go_on`) | Up to the last cutoff, the answer would be NO. But many runs go on after it, and their lengths speak against a NO | [Use a later cutoff](#runs-that-go-on-after-the-last-cutoff) |
| CAN'T TELL (`unclear`) | The tasks do not settle it | Run more tasks. The report says [about how many](method-check.md#the-number-of-tasks-that-a-report-asks-for), if the harness does not matter |
| NO (`no_difference`) | At every cutoff, the agents are told apart less than 60% of the time | Say that they act alike in the type, order and number of their first actions, and up to which cutoff. Do not say that they are the same |
| NO (`holds`) | They are told apart in both harnesses, and "across" is less than 10 points below "within" at every cutoff | Report the difference, name both harnesses, and say up to which cutoff you looked |

The words in code are the `verdict` in the output of `--json`. The [exit code](pipelines.md#exit-codes) of the command says the same to a script.

## If the runs have scores

If the traces say how well each run did, the check asks a second question: is the gap between the scores of two agents the same in both harnesses?

Here are Qwen3-Coder and Sonnet 4 on the same 500 tasks, with the results that SWE-bench publishes for these runs:

<!-- not printed: the public traces are too large to run it here -->
```text
And the differences between their scores?

YES. The gap between the scores of these agents changes with the harness.
  Agents                   Harness    Tasks          Scores     Gap      Change (95%)
  qwen3-coder vs sonnet-4  mini         500  0.554 vs 0.648  -0.094            -0.086
                           openhands         0.696 vs 0.704  -0.008  [-0.134, -0.038]
```

In mini-swe-agent, Qwen3-Coder solves 9 fewer tasks in 100 than Sonnet 4. In OpenHands, the two are almost equal. A ranking from one of the two harnesses may be wrong in the other. This YES counts each task as unrelated to the others. If you name the repositories that the tasks come from, [it becomes CAN'T TELL](#related-tasks).

| Answer | When | What to do |
| --- | --- | --- |
| YES (`changes_with_harness`) | The gap differs, and chance does not explain it | Name the harness with every score |
| CAN'T TELL (`unclear`) | The tasks do not settle it | Run more tasks |
| CAN'T TELL (`units_differ`) | The scores of an agent in a harness are so much smaller than the others that they may have another unit, such as 0.7 and 70% | Write all scores in the same unit, and check again |
| CAN'T TELL (`missing_scores`) | The answer would be NO, but the runs without a score could change it | [Find out why they have none](#runs-that-failed-or-have-no-score), and run them again |
| NO (`holds`) | The 95% interval for the change stays within a tenth of the range of the scores, such as 0.1 for scores from 0 to 1 | Report the gap, and name both harnesses |

- This takes 10 independent tasks on which both agents have a score in both harnesses, and a NO takes 30. If there are fewer than 10, although some of the runs have a score, the answer is CAN'T TELL. The output of `--json` lists these agents as `too_few_scores`. If one harness never gives scores, `--harnesses` checks the others alone.
- The range goes from the lowest to the highest score of the two agents in the two harnesses. A few scores that lie far from the others do not count for it. The report warns about such scores, because a wrong one can change the answer.
- **All scores need the same unit.** Whether you write 0.7 or 70% changes nothing, but do not mix the two. If nearly all scores of an agent in a harness are less than a tenth of the range, the report warns about it, and there is no NO. It cannot notice every mix.
- A score counts even if the agent ran out of time, did nothing or left no readable trace. Only a run that [something else ended](import.md#runs-that-something-else-ended) has no score.
- If some runs have a score and others only say whether the task was solved, the check uses the one that more runs have. Solved counts as 1, and not solved as 0.

## What the check does not see

### Runs that go on after the last cutoff

The check looks at the first 40 steps of each run, or up to the last cutoff that you set. Two agents can start alike and work differently later.

The check compares two runs of a task at a time, one of each agent. If at least one of the two goes on after the last cutoff in more than a tenth of these comparisons, the check also looks at the number of actions of the whole runs. The answer is a NO only if these numbers agree with it. If not, it is CAN'T TELL (`runs_go_on`), with the mean numbers and what to do:

<!-- not printed: these made-up traces are not in the repository -->
```text
CAN'T TELL. In their first 40 steps, the harness does not seem to matter. But many runs go on
after that, and their lengths tell these agents apart in at least one harness.
  Agents              Harness          Tasks          5 steps  10 steps  20 steps  40 steps
  agent-a vs agent-b  mini, openhands    300  within      49%       53%       50%       52%
                                              across      49%       48%       50%       52%
  agent-a vs agent-b: The mean number of actions of a whole run is 50 vs 199 in mini and 200 vs
  50 in openhands.
  -> Look at more of each run, with a later cutoff in study.toml. Write `cutoffs_steps = [5, 10,
     20, 40, 220]` there, or read the traces with `--cutoffs 5,10,20,40,220`.
```

To look at more of each run, name a later cutoff:

- For a folder of traces, use `--cutoffs 5,10,20,40,220` with `check` or `import`.
- For a study, change `cutoffs_steps` in its [`study.toml`](settings.md#change-a-setting).

A NO never says anything about actions after the last cutoff, except how many there were. The report names the cutoff in every NO.

Some runs do not say how long they were, for example because their events contradict each other. The check leaves out the tasks with such runs when it looks at whole runs. If these are more than a tenth of the tasks, it cannot say anything about whole runs, and the report warns about it.

### Runs that failed or have no score

A run failed if [something other than the agent ended it](import.md#runs-that-something-else-ended), such as the machine or the service of the model. The check leaves out its actions, because a run that was cut short says little about its agent. The same is true of a run that lost events.

This can hide a difference, or show one that is not there. If an agent only fails on hard tasks in one harness, the other runs look better than the agent is. So the report has a warning that counts these runs by agent and harness:

<!-- not printed: these made-up traces are not in the repository -->
```text
Warning: Failed and incomplete runs are left out, except for known scores: 663 of 1500 of
agent-a in mini. If the agent or the harness made them fail, the answers may be wrong.
```

The report also counts two other kinds of runs in this way:

- **Completed runs without a score**, if another run of the same task has one.
- **Missing runs.** An agent has no run of a task in one harness, or fewer than you would expect: it ran the task more often in another harness, and another agent did in this one. Two versions of a harness that both agents used for most tasks count like two harnesses.

For scores, the check also asks how far these runs could move the answer. It gives each of them the lowest or the highest score of the two agents, whichever changes the gap more. If a NO does not survive this, it becomes CAN'T TELL (`missing_scores`). This never makes a YES. A failed run counts here even if it was tried again, because nobody knows how good the lost attempt was.

There is no such rule for a YES. It is about the scores that are known, and it can come from the lost runs alone. In made-up studies with 300 tasks, two agents were equally good, and one of them failed in one harness in 20% of the runs that did not solve their task. Then [8.4% of the studies](method-check.md#with-failed-runs) had a false YES. If 70% of these runs failed, 90% had one.

So a NO about scores takes nearly complete scores. If one agent has no score for 10 of 100 runs in one harness, that alone can move the change by up to 10 points, and a NO allows for less than that.

The check only knows the scores that it has seen. Say that all known scores are between 0.5 and 1, and the lost runs would have got 0. Then it expects too little, and a NO can be wrong.

For actions, the check cannot know what such a run would have done. If there are many, find out why before you trust the answer.

## Read a YES more closely

### Where the difference is lost

The answer is YES even if a difference is lost at one cutoff only. The report says at which cutoffs it is lost, at which ones it holds and which ones are not settled. It names two common causes if the numbers show them:

- **Both agents act alike at first in one harness.** Some harnesses open every run in the same way, for example by reading the same five files. If you only make claims about longer runs, look at the last columns.
- **The number of actions is enough to show it.** A step limit in one harness can do that, or several actions in one step.

### Versions of a harness

If two agents ran in different versions of a harness, the version could be what sets them apart. A few runs in another version change little. If most tasks were run in different versions, the answer changes.

If a harness was updated during your study, a difference can hold in one version and be lost in the next. So each version with more than a tenth of the tasks has its own row in the report, such as `X 1.0, Y` and `X 1.1, Y`. A harness that changes every few tasks can get a YES, but never a NO. If you can choose, run the whole study in one version.

[The method page](method-check.md#versions-of-a-harness) has the exact rules.

### Related tasks

Tasks from one repository are often more alike than tasks from different ones. If you [name the groups](import.md#groups-of-related-tasks), each group counts once. The report then gives the number of groups instead of the number of tasks. If you name none, every task counts as unrelated to the others. If that is wrong, a YES can come from chance, and the intervals are too narrow.

This matters in the real cases above. Their 500 tasks come from 12 repositories. If each repository counts once, GPT-5 against Qwen3-Coder is still a YES. For Qwen3-Coder against Sonnet 4, the answer about their actions and the one about their scores both go from YES to CAN'T TELL.

## How often it is wrong

If the harness does not matter, a false YES comes up in about 1 study in 40, or fewer. For scores that only say solved or not solved, it is up to 1 in 25 if there are fewer than 20 tasks. This is only true if the tasks are unrelated or you named their groups, and if runs do not [fail because of their result](#runs-that-failed-or-have-no-score). Without the names, up to 91 of 200 made-up studies got a false YES. [How the harness check works](method-check.md#how-often-it-is-wrong) has the measurements.

## What it does not tell you

- **Anything about other harnesses.** A NO covers the two harnesses that were compared. If you want to say something about a model in general, add a harness, not more tasks.
- **Which agent is better.** The check says whether the gap between two scores depends on the harness, not whether the gap itself is more than chance.
- **Why the harness matters.** The prompt, the tools, the step limit or the version could each be the cause.
- **That two agents are the same.** `no_difference` covers only the type, order and number of actions up to the last cutoff.
