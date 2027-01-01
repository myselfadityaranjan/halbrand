# Is the new version worse?

You changed the prompt, the model or the tools of your agent, and ran the old and the new version on the same tasks. `halbrand diff` answers two questions about them:

1. Are its results worse, better, or no worse than before?
2. Does it act differently, and in which actions?

## Compare two versions

Run both versions on the same tasks in the same harness. Put the traces of each version into a folder of its own. The agent can have the same name in both:

<!-- not printed: a picture of two folders -->
```text
traces-old/
  my-harness/my-agent/task-1.json
  my-harness/my-agent/task-2.json
traces-new/
  my-harness/my-agent/task-1.json
  my-harness/my-agent/task-2.json
```

Then name the old folder first: `halbrand diff traces-old traces-new`.

The first question needs a result for every run: a score, or whether the run solved its task. Many traces have none. Then [add scores to your runs](import.md#add-scores-to-your-runs).

To try it without traces of your own, compare two [made-up](demos.md) agents. One folder can stand on both sides. Here `quick` plays the new version of `careful`. If you have the folder `traces` already, leave out the first command:

<!-- run -->
```sh
halbrand demo --traces traces
halbrand diff traces traces --agents careful,quick
```

<!-- printed -->
```text
Is the new version (quick) worse than the old one (careful)?

WORSE. The new version solves fewer tasks.

  Per run    Old    New          Change (95% interval)
  Solved   70.8%  39.2%  -31.7 points (-42.6 to -19.8)
  Actions   21.4    9.7         -11.8 (-12.5 to -11.1)
  Cost     $0.67  $0.29      -$0.38 (-$0.42 to -$0.33)
...
```

`diff` writes nothing. Each side is a folder of [traces](import.md) or a study. If both are studies, their settings under [`[extract]`](settings.md#extract-what-the-views-count) must be the same.

Tasks that a study keeps for its sealed test are left out. A study without a [plan](plan.md) keeps none, so all of its tasks are compared. If you want to test a model on the study later, run `halbrand plan` first.

| Option | Use it if |
| --- | --- |
| `--agents OLD,NEW` | A folder has several agents |
| `--margin 3` | You accept a larger or a smaller loss than 5 points of 100 |
| `--scores 0 10` | A score can be lower than 0 or higher than 1 |
| `--partial` | You left out tasks on purpose |
| `--with-harness` | The harness changed as well, and you want one answer about both |
| `--markdown` | You want a report for a [pull request](pipelines.md) |
| `--json` | You want all numbers |

## A real case

These are public runs of two coding models in mini-swe-agent on the 500 tasks of SWE-bench Verified. The traces have no results. So we [added](import.md#add-scores-to-your-runs) those that [SWE-bench publishes](https://github.com/SWE-bench/experiments) for the same runs. Then we compared the models as if the second were a new version of the first:

<!-- not printed: the public traces are too large to run it here -->
```text
Is the new version (qwen3-coder) worse than the old one (sonnet-4)?

WORSE. The new version solves fewer tasks.

  Per run    Old    New        Change (95% interval)
  Solved   64.8%  55.4%  -9.4 points (-13.8 to -5.2)
  Actions   36.2   63.1       +26.9 (+22.6 to +31.3)
  Cost     $0.37  $0.25    -$0.12 (-$0.16 to -$0.09)

- Solved only before (80): astropy__astropy-14369, astropy__astropy-7166, django__django-11149,
  django__django-11211, django__django-11239 and 75 more
- Solved only now (33): astropy__astropy-14508, django__django-10973, django__django-11490,
  django__django-11728, django__django-11848 and 28 more

Does it act differently?

YES. After 40 steps, a classifier tells which version a run is from 85% of the time (82% to
88%). A guess is right 50% of the time.

  Actions per run   Old   New  Change (95% interval)
  read             10.0  20.1  +10.1 (+8.2 to +12.0)
  edit             10.4  19.4   +8.9 (+7.1 to +10.8)
  search            6.7  12.8    +6.1 (+5.2 to +7.1)
  run               7.8   9.0    +1.2 (+0.4 to +2.1)
  test              1.2   1.8    +0.5 (+0.2 to +0.8)
...
```

The new version solves 9 fewer tasks in 100. It also takes many more steps, mostly to read and edit, although each run costs less. The rest of the report warns that these runs do not say their version of mini-swe-agent. [Both sets were published as made with 1.0.0](https://github.com/myselfadityaranjan/halbrand/blob/main/studies/swe_bench_harness/PLAN.md#data).

But this answer treats the 500 tasks as unrelated. In fact, they come from only 12 repositories. If you name the repositories as [groups](import.md#groups-of-related-tasks), the answer is CAN'T TELL. The loss is the same 9.4 points, but the interval goes from -56.1 to +37.2. So these runs show a loss on these tasks. They do not show one on the tasks of other repositories.

## Read the first answer

The answer depends on two things:

- The **interval** says what the true change could be. In the made-up example, the new version lost 31.7 points, and the interval goes from -42.6 to -19.8. Such an interval contains the true change 95% of the time.
- The **margin** is the largest loss that you accept. It is 5 points of 100 unless you set `--margin`. Choose it before you look at the results.

| Answer | When | What to do |
| --- | --- | --- |
| WORSE (`worse`) | The whole interval is below zero, and the loss could be as large as the margin or larger | First read the note about crashed runs, if there is one. Then look at the tasks that were solved only before. If you did not expect a loss, run the tasks again |
| BETTER (`better`) | The whole interval is above zero | Use the new version |
| NO WORSE (`no_worse`) | Every loss in the interval is smaller than the margin | You can use the new version. If it is worse, then by less than the margin |
| CAN'T TELL (`unclear`) | None of these | Run more tasks. The report says [about how many](#how-many-tasks-it-takes) |
| CAN'T TELL (`missing_results`) | The answer depends on runs that are missing, that have no score, or that ran in another version of the harness | Find those runs, or make them again in the same harness |
| CAN'T TELL (`no_scores`) | At least one of the versions has no scores | [Add a score to every run](import.md#add-scores-to-your-runs). Without scores, only a version that finishes fewer runs can be called worse |

The words in code are the `verdict` in the output of `--json`.

NO WORSE is not the same as finding no difference. A handful of tasks cannot show a difference, and they cannot show that there is none either.

**A failed run counts as not solved.** A run failed if [something other than the agent ended it](import.md#runs-that-something-else-ended), such as the machine or the service of the model. A run whose trace cannot be used counts as failed too, unless its score is known. Halbrand cannot know whether the new version caused this, so it does not ignore such runs. The report says how many runs crashed, and whether the answer would be another one without them. If it would, find the cause and run these tasks again. In a study that you built yourself, a failed run can have a score. Then this score counts.

**Runs that are missing are not ignored**, because they may be missing for a bad reason. If they could change the answer, the report says CAN'T TELL and how many there are. If you left out tasks on purpose, use `--partial`.

**Other scores need a range.** If a run can get 0 to 10 points, say `--scores 0 10`. Otherwise Halbrand assumes 0 to 1. If a score lies outside, Halbrand makes the range wide enough to include it, and the report says so. The margin is a share of the range, so 5 points stand for 0.5 on a scale from 0 to 10.

## Read the second answer

- **YES**: the versions act differently. The table lists the kinds of action whose number changed clearly.
- **NO**: nothing changed clearly, and a classifier that sees one run of each version tells them apart less than 60% of the time.
- **CAN'T TELL**: nothing changed clearly, but the tasks are too few to rule it out. This is the usual answer if nothing changed. A NO takes several hundred tasks.

A different way of working is not a fault. It tells you where to look if the results changed.

A YES is about the average over all tasks. If the new version tests more on some tasks and less on others, and both cancel out, that is no change here. Failed runs and runs without recorded actions are left out of this answer.

If one version has many more runs of each task than the other, a YES can also come up although the average is the same: [in up to 15% of made-up studies](method-diff.md#two-cases-with-more-false-alarms) with 10 runs against one. So run both versions about equally often.

**One very expensive run can be missing.** The intervals for the cost and the number of actions assume that no rare run costs many times more than the others. If 2 of 100 runs run away, a study with 50 tasks may contain none of them. In [such studies](method-diff.md#two-cases-with-more-false-alarms), about 1 in 9 showed a saving that is not there. So look at the most expensive runs before you report a saving.

## When there is no fair comparison

The report then starts with CAN'T TELL and gives no numbers:

| `reason` | When | What to do |
| --- | --- | --- |
| `different_harness` | For most tasks, the two versions did not run in the same harness | Run both in the same one |
| `harness_changed` | For most tasks, the two versions did not run in the same version of the harness | Run both in the same version, or use `--with-harness` if the harness is part of the change |
| `no_shared_tasks` | No task was run by both | Use the same tasks, with the same names |
| `different_tasks` | Fewer than half of all tasks were run by both | Use the same tasks, or `--partial` if you chose them on purpose |
| `same_runs` | The runs of both versions look exactly the same | Check which runs were read |

If only a few runs were made in another version of the harness, the comparison goes ahead. Those runs count as missing.

## How many tasks it takes

To find a loss of 20 points nine times in ten, run about 100 tasks. For a loss of 10 points, run about 300. For a loss of 5 points, run about 1,000.

This is how often a loss is found, with one run of each version on each task, if the old version solves 85 tasks in 100:

| Tasks | A loss of 5 points | 10 points | 20 points |
| ---: | ---: | ---: | ---: |
| 20 | 3.5% | 9.1% | 29% |
| 50 | 9.7% | 24% | 65% |
| 100 | 15% | 44% | 91% |
| 300 | 41% | 91% | 100% |
| 1000 | 90% | 100% | 100% |

- It takes hundreds of tasks to show that nothing got lost. If nothing changed, 300 tasks say NO WORSE about four times in ten. If you can accept a larger loss, set a wider margin.
- Several runs of each task help too. 100 tasks with three runs find a loss of 5 points about as often as 300 tasks with one, if the change hits all tasks alike. New tasks are the safer choice.

If the report cannot tell, it says about how many tasks usually would. If it gives two numbers, the smaller one stands first, and it is the less certain one:

- **For the loss that you see.** Small studies often show a larger loss than the true one. So use this number only if you expected a large loss anyway.
- **For a loss of the margin.** With this number of tasks, a loss as large as the margin can usually be told from no loss. This number is often large.

[The method page](method-diff.md#the-number-of-tasks-that-a-report-asks-for) says how good both numbers are.

## How often it is wrong

If nothing changed, about 1 comparison in 40 still says WORSE. So a check that runs on each of 40 harmless pull requests will stop about one of them. About 1 in 40 says BETTER, and about 1 in 40 says that the versions act differently. All of this is only true if your tasks are unrelated or you [name their groups](import.md#groups-of-related-tasks).

[How versions are compared](method-diff.md#how-often-it-is-wrong) has the measurements.

## What it cannot tell

- **Why it is worse.** The second answer shows what else changed, not what caused it.
- **Anything about other tasks.** The answer is about tasks like yours. If 100 tasks come from three repositories, [name the groups](import.md#groups-of-related-tasks).
- **Whether it slowly got worse.** Ten changes can each cost 4 points and be NO WORSE. So compare with the last release from time to time, not only with the last version.
- **What the agents wrote.** Only the kind, order and number of actions count.
- **That a change is good.** A version can solve the same tasks with worse code.

In Rust, [`halbrand::diff`](rust.md#compare-two-versions-of-an-agent) does the same as the command.
