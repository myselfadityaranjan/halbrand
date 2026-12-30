# Is it the agent or the harness?

Two agents behave differently in your traces. The agents may differ, or the harness makes them differ. The harness is the program that an agent runs in, such as OpenHands or mini-swe-agent. `halbrand check` tells you which one it is, before you publish the comparison.

## Run the check

You need runs of at least two agents on the same tasks, in the same two harnesses. Put one file for each run at `harness/agent/task.json`, and check the folder:

<!-- run -->
```sh
halbrand check traces
```

This writes nothing. If you want to keep the runs and the report, make a study first:

<!-- run -->
```sh
halbrand import traces --out study.hb
halbrand check study.hb
```

- [Import your traces](import.md) covers other layouts and formats.
- `--agents gpt-5,sonnet-4` looks at these agents only, and `--harnesses` does the same for harnesses.
- Without traces of your own, `halbrand demo` shows the check on [made-up agents](demos.md).

Ten tasks are the least that the check can work with. A NO often takes hundreds.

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

After 40 steps, most of the difference carries over: 90% against 99%. The report calls this not settled, because the drop is so close to 10 points. So say "GPT-5 works like this" only together with the name of the harness.

## What to do after each answer

| Answer | When | What to do |
| --- | --- | --- |
| YES (`confounded`) | The two agents have no completed runs in the same harness | Run them in the same one |
| YES (`confounded_by_version`) | They share one harness, but ran most tasks in different versions of it | Run them in the same version |
| YES (`depends_on_harness`) | At some number of steps, "across" is at least 10 points below "within", and chance does not explain it | Compare them within one harness, and name it |
| CAN'T TELL (`no_runs`) | One of the agents has no completed run with usable actions | Find out why. `halbrand import` lists the traces that it could not read |
| CAN'T TELL (`one_harness`) | They have completed runs in only one shared harness | Name it, or add a second one |
| CAN'T TELL (`too_few_tasks`) | Fewer than 10 independent tasks were run by both agents in both harnesses | Run more of the same tasks |
| CAN'T TELL (`versions_differ`) | The difference holds, but the versions of the harnesses could explain it as well | Run them in the same version of at least one harness |
| CAN'T TELL (`unclear`) | The tasks do not settle it | Run more tasks. The report says about how many |
| NO (`no_difference`) | At every number of steps, the agents are told apart less than 60% of the time | Nothing |
| NO (`holds`) | They are told apart in both harnesses, and "across" is less than 10 points below "within" at every number of steps | Nothing |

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

In mini-swe-agent, Qwen3-Coder solves 9 fewer tasks in 100 than Sonnet 4. In OpenHands, the two are almost equal. A ranking from one of the two harnesses would not hold in the other.

| Answer | When | What to do |
| --- | --- | --- |
| YES (`changes_with_harness`) | The gap differs, and chance does not explain it | Name the harness with every score |
| CAN'T TELL (`unclear`) | The tasks do not settle it | Run more tasks |
| NO (`holds`) | The 95% interval for the change stays within a tenth of the scale, such as 0.1 for scores between 0 and 1 | Nothing |

- This takes 10 independent tasks that both agents completed with a score in both harnesses. With fewer, the report does not ask the question.
- Failed runs do not count. Completed runs without any action do.
- If more runs say whether the task was solved than have a score, a solved task counts as 1 and another one as 0.

## Read a YES more closely

### Where the difference is lost

The answer is YES even if a difference is lost only at some numbers of steps. The report then says at which ones it is lost, at which ones it holds and which ones are not settled. It names two common causes if the numbers show them:

- **Both agents act alike at first in one harness.** Some harnesses open every run in the same way, for example by reading the same five files. If you only make claims about longer runs, look at the last columns.
- **The number of actions is enough to show it.** A step limit in one harness can do that, or several actions in one step.

### Versions of a harness

If two agents ran in different versions of a harness, the version could be what sets them apart. A few runs in another version change little. If most tasks were run in different versions, the answer changes. [The method page](method-check.md#versions-of-a-harness) has the exact rule.

### Related tasks

Tasks from one repository often have more in common than others. If you [name the groups](import.md#groups-of-related-tasks), each group counts once. The report then gives the number of groups instead of the number of tasks. If you name none, the report says that every task counts as unrelated to the others. Its answers are too sure if that is wrong.

This matters in the real case above. Its 500 tasks come from 12 projects. If each project counts once, GPT-5 against Qwen3-Coder is still a YES. For Qwen3-Coder against Sonnet 4, the first answer goes from YES to CAN'T TELL.

## How often it is wrong

If the harness does not matter, a false YES comes up in about 1 study in 40, or fewer. A NO often takes hundreds of tasks. If the agents are easy to tell apart, fewer can be enough. [How the harness check works](method-check.md#how-often-it-is-wrong) has the measurements.

## What it does not tell you

- **Anything about other harnesses.** A NO covers the two harnesses that were compared. If you want to say something about a model in general, add a harness, not more tasks.
- **Which agent is better.** The check says whether the gap between two scores depends on the harness, not whether the gap itself is more than chance.
- **Why the harness matters.** The prompt, the tools, the step limit or the version could each be the cause.
- **That two agents are the same.** `no_difference` covers only the type, order and number of actions.
