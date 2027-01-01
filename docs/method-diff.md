# How versions are compared

This page says how `halbrand diff` gets its answers and how often they are wrong. You do not need it to use the command. If you want to know what to run and what an answer means, read [Is the new version worse?](compare-versions.md)

If nothing changed, expect a false alarm in this many comparisons. If some of your tasks are related, this is true only if you [name their groups](#related-tasks-without-named-groups):

| False alarm | About |
| --- | ---: |
| WORSE | 1 in 40 |
| BETTER | 1 in 40 |
| YES, it acts differently | 1 in 40 |
| It costs more, or less | 1 in 40 |

The last two are more frequent [in two cases](#two-cases-with-more-false-alarms): if one version has many more runs of each task than the other, or if a few runs cost far more than the rest.

## Which runs are compared

**Only runs of the same task.** For each task, Halbrand subtracts the mean score of the old version from that of the new one. So a hard task is hard for both and cancels out. One version may have more runs than the other: five old runs of each task and one new one are fine for this answer. For the question whether it acts differently, [many more runs of one version can give a false YES](#two-cases-with-more-false-alarms).

**Only runs in the same harness.** If the versions have no task in common in one of the harnesses, its runs are left out, and the report says how many there are.

**Only runs in the same version of the harness.** If the harness was upgraded while you ran the tasks, most old runs may be in the old harness and most new ones in the new one. So for each task, only the runs in one version of the harness count: the one in which both sides have the most runs. The others are treated like missing runs. If some runs do not say their version and all others name the same one, Halbrand assumes that all ran in it. If the others name several, the runs without a version are only compared with each other. With `--with-harness`, all runs count.

**Runs that are missing.** Nobody knows how these would have ended. So Halbrand asks for the answer twice more: once as if all missing runs of the old version had solved their task and those of the new one had not, and once the other way round. If the answer changes, the report says CAN'T TELL. A run is missing in two cases:

- Only the other version ran the task.
- The task has fewer runs than is usual for its version. The usual number is the largest one that at least a fifth of the tasks reach. Say that a version ran 2 of its 10 tasks three times and the others twice. Then three is usual, and each of the other 8 tasks lacks a run.

A few tasks may have more runs than the usual number. That is fine for one task, or for up to 1 task in 20. If there are more, the other tasks have probably lost runs. Then Halbrand takes the higher of the two versions' usual numbers.

If the tasks are too few for any answer, a few missing runs are not the reason, and the report asks for more tasks. If the results of a fifth of the runs of a version are unknown, it asks for these first.

With `--partial`, only the tasks that both versions ran are compared, and no run is missing.

**Runs that look the same.** If the runs of both versions look exactly the same, there is no comparison, because the wrong runs were probably read. Halbrand does not notice copies of old runs if one version has more runs of a task than the other. Some agents do the same few things on every task, so that many of their runs look alike. If there are fewer than ten different runs among those of the old version, the comparison goes ahead, and a note asks you to check that the new version was run.

## How results are compared

The answer comes from the mean change over all tasks and its 95% interval. The usual interval fails for small sets of tasks. If no task changed, it has no width at all, and five tasks would "prove" that nothing got worse. So Halbrand uses three others:

- **One run of each version, solved or not.** The score interval asks for each possible loss how likely the data would be if that loss were real. It is Wilson's interval for one proportion carried over to paired runs, as [Tango (1998)](https://doi.org/10.1002/(SICI)1097-0258(19980430)17:8%3C891::AID-SIM780%3E3.0.CO;2-B) did. [Fagerland, Lydersen and Laake (2014)](https://doi.org/10.1002/sim.6148) compare such intervals and recommend this kind.
- **Other scores, and several runs for each task.** This is the interval of Student's t test, with two corrections:
    - It is never narrower than the one above would be if nothing had changed. Say that each of 50 tasks lost 0.01. The loss on these tasks is then certain. Still, 1 task in 20 could lose everything without any of the 50 showing it.
    - If a few tasks changed much more than the others, the interval gets longer on their side, by the correction of Johnson (1978), *Modified t Tests and Confidence Intervals for Asymmetrical Populations*. His interval also gets shorter on the other side. Ours does not, so it is the more careful one.
- **Groups of different sizes.** A few large groups of related tasks can decide the mean, and both intervals above are then too sure of it. So Halbrand draws 5,000 random halves of the groups. Each half has a mean change of its own. The interval leaves out the lowest 2.5% and the highest 2.5% of these, as proposed by Hartigan (1969), *Using Subsample Values as Typical Values*. It gets the same two corrections. It is less certain if few tasks change: of 100 tasks that are not related, 4 losses without a gain are WORSE. If two of 101 tasks are related, it takes 6.

In all of them, some tasks and runs count less than they seem to:

- **Related tasks count once.** The changes of a group are added up, and the interval comes from the spread between groups. With fewer than five groups, the answer is always CAN'T TELL. If the groups differ in size, it takes six.
- **Repeated runs count once.** They make the mean of a task more exact, but do not stand for more tasks.

## How actions are compared

A change of the actions counts as real if two tests agree that it is not chance:

- **By runs.** If the versions act alike, then any run of a task could as well be one of the other version. So the runs of each task are dealt out again at random, as many to each version as it had.
- **By groups.** If nothing changed on average, then a group of related tasks could as well have changed the other way round. So the changes of whole groups are turned around.

The runs are dealt out 5,000 times. With up to twelve groups, Halbrand goes through all ways to turn them around, and with more through 5,000 of them. A change is real if chance rarely brings one as large.

Each test makes a mistake that the other one does not make:

- **By runs** counts five copies of one run as five runs. It also reports a change on average if only some tasks changed.
- **By groups** gives too many false alarms in one case: one version has many runs of each task, the other has one, and a few runs are much longer than the rest.

Three things are tested in this way:

1. **Everything together that is counted in a run.**
2. **The number of actions, and each kind of action.** With many kinds, one of them often changes by chance. So each change is compared with the largest one that chance brings among all kinds (Westfall and Young, 1993, *Resampling-Based Multiple Testing*).
3. **The cost.**

The first two say whether the versions act differently. [Holm's method](https://www.jstor.org/stable/4615733) keeps the chance of any false finding in these two at 1 in 40. The report lists a kind of action only if the 95% interval of its change also leaves out zero.

How strongly the versions differ comes from the [classifier of the harness check](method-check.md#the-idea), "within" one harness.

If a few groups all change the same way, that can still be chance: with six groups it happens in 2 of 64 cases. So a change of the cost takes seven groups. A change of the actions takes eight, because two tests ask about them. With fewer, the table shows no interval and says that there are too few.

The same runs always get the same report, on every system.

## How often it is wrong

These numbers come from made-up versions whose true change is known. Most tasks here are solved 85 times in 100 by the old version, and a few are much harder than the rest. Each cell stands for 2,000 comparisons, or 1,000 with 1,000 tasks.

One run of each version on each task:

| Tasks | Nothing changed: false WORSE | Nothing changed: right NO WORSE | A loss of 5 points: found | 10 points: found | 20 points: found |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 5 | 0% | 0% | 0% | 0% | 0% |
| 10 | 0% | 0.1% | 0.1% | 0.3% | 2.2% |
| 20 | 0.7% | 1.5% | 3.5% | 9.1% | 29% |
| 50 | 2.8% | 6.8% | 9.7% | 24% | 65% |
| 100 | 2.9% | 12% | 15% | 44% | 91% |
| 300 | 2.6% | 37% | 41% | 91% | 100% |
| 1000 | 2.7% | 87% | 90% | 100% | 100% |

Three runs of each version on each task:

| Tasks | Nothing changed: false WORSE | Nothing changed: right NO WORSE | A loss of 5 points: found | 10 points: found | 20 points: found |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 5 | 0% | 0% | 0% | 0% | 0.2% |
| 10 | 0% | 0.1% | 0.1% | 0.4% | 7.2% |
| 20 | 0.1% | 1.4% | 2.0% | 11% | 60% |
| 50 | 1.4% | 21% | 20% | 62% | 99% |
| 100 | 2.5% | 46% | 42% | 91% | 100% |
| 300 | 2.9% | 89% | 86% | 100% | 100% |
| 1000 | 0% | 98% | 98% | 100% | 100% |

If nothing changed, all other answers were CAN'T TELL or a false BETTER, which was as rare as a false WORSE. If there was a loss, nearly all other answers were CAN'T TELL. At most 2.8% were a wrong NO WORSE.

We also tried these, with 5 to 1,000 tasks:

- rare and near-certain success, and tasks of which a few are flaky and all others are always solved,
- two runs of each version, and two or five old runs against one new one,
- groups of five related tasks, and a few large groups next to single tasks,
- 2% of all runs lost,
- a margin of 1 point.

That is 944 kinds of study in all. If tasks were related, the study named their groups:

- If nothing changed, no kind had more than 3.1% false WORSE or 3.8% false BETTER.
- If the true loss was as large as the margin, at most 3.6% of the studies of each kind said NO WORSE.
- The 95% interval contained the true change in at least 93.8% of each kind.
- Lost runs cost certainty. With 2% lost on each side, 100 tasks find a loss of 10 points in 30% of the studies instead of 44%.

### A few large groups of related tasks

Such groups can move the mean on their own. Here each group, or single task, gains or loses 20 points on top of the true change, as a coin decides. The old version solves 6 tasks in 10:

| Tasks | Runs of each | Nothing changed on average: false WORSE | false BETTER | A loss of 5 points: wrong NO WORSE | 20 points: found |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 group of 40, and 80 single tasks | 1 | 1.3% | 2.0% | 2.0% | 59% |
| | 3 | 2.0% | 1.8% | 2.1% | 81% |
| 2 groups of 30, and 80 single tasks | 1 | 1.5% | 2.1% | 2.1% | 61% |
| | 3 | 1.9% | 2.5% | 2.8% | 85% |
| 3 groups of 25, and 60 single tasks | 1 | 1.5% | 2.0% | 2.0% | 54% |
| | 3 | 1.4% | 3.3% | 3.3% | 78% |
| 4 groups of 50, and 200 single tasks | 1 | 1.8% | 2.0% | 2.1% | 93% |
| | 3 | 2.3% | 1.9% | 1.8% | 100% |

### Related tasks without named groups

If a study does not name its groups, `diff` treats every task as unrelated to the others. Here each group gains or loses some points, as a coin decides, and nothing changed on average. The uneven groups are as uneven as the repositories in SWE-bench Verified, and the last row has the sizes of those repositories. The table shows how often each kind got a false WORSE:

| Groups that nobody named | Tasks | Each group moves by 5 points | 10 points | 20 points |
| --- | ---: | ---: | ---: | ---: |
| 60 groups of 5 | 300 | 2.4% | 2.8% | 4.6% |
| 12 groups of 5 | 60 | 2.7% | 2.8% | 4.3% |
| 12 uneven groups | 101 | 2.8% | 5.3% | 14% |
| 12 uneven groups | 500 | 6.5% | 17% | 35% |

A false BETTER was about as frequent. With named groups, neither came up in more than 2.4%. But then the studies with 12 uneven groups never got an answer: all of them ended with CAN'T TELL. If you have so few groups, add tasks from new ones.

### Scores between 0 and 1

There is one run of each version on each task. With little noise, a score moves by up to 0.03 from run to run, and with much noise by up to 0.3. In the rows "Rare large losses", the new version scores 0 on 5 tasks in 100. In the rows "Rare large gains", it scores 1 on them. All other tasks change by the same amount, so that the mean change is the one in the table:

| What changes | Tasks | Nothing changed on average: false WORSE | false BETTER | right NO WORSE | A loss of 0.05: found | 0.1: found |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Little noise | 50 | 0% | 0% | 0% | 0% | 100% |
| | 100 | 0% | 0% | 100% | 100% | 100% |
| Much noise | 50 | 0.8% | 1.4% | 21% | 23% | 76% |
| | 100 | 2.7% | 2.5% | 50% | 52% | 98% |
| | 300 | 2.5% | 2.0% | 92% | 95% | 100% |
| Rare large losses | 50 | 0.3% | 0% | 7.8% | 25% | 92% |
| | 100 | 0.4% | 0.4% | 43% | 76% | 100% |
| | 300 | 0.8% | 3.7% | 89% | 96% | 100% |
| Rare large gains | 50 | 0% | 0.3% | 25% | 7.8% | |
| | 100 | 0.4% | 0.4% | 76% | 43% | |
| | 300 | 0.1% | 0.8% | 99% | 92% | |

Over 150 kinds of such studies, 24 of them with a few large groups of related tasks, a false WORSE came up in at most 2.7%, a false BETTER in at most 3.7%, and a NO WORSE despite a loss of 0.05 in at most 3.7%.

The price is that small sets of tasks say little, even if the scores hardly move. If every task lost 0.05, it would still take about 80 tasks before the report says WORSE.

### A harness upgrade while the tasks are running

Here the agent never changed, but the new harness solves 6 tasks in 10 and the old one 8. If the old version of the agent has 10% of its runs in the new harness and the new version 90%, the plain solve rates differ by 16 points.

We gave the old version 10% or 30% of its runs in the new harness, and the new version 70% or 90%. With one or three runs of each task, none of 18,000 studies said WORSE, BETTER or NO WORSE. If 1 in 20 runs of the new version used the new harness, and none of the old version, a false WORSE came up in at most 1.1%.

### Whether it acts differently

The made-up versions read more and edit less than before, or do not differ:

| Runs of each task, old and new | Tasks | Alike: false YES | A small change: found | A larger one: found |
| --- | ---: | ---: | ---: | ---: |
| 1 and 1 | 10 | 2.4% | 5.0% | 18% |
| 1 and 1 | 20 | 2.4% | 9.4% | 57% |
| 1 and 1 | 50 | 2.4% | 37% | 99% |
| 1 and 1 | 100 | 3.4% | 80% | 100% |
| 3 and 3 | 10 | 0.5% | 6.6% | 54% |
| 3 and 3 | 20 | 1.9% | 30% | 99% |
| 3 and 3 | 50 | 2.9% | 93% | 100% |
| 5 and 1 | 10 | 1.0% | 3.6% | 24% |
| 5 and 1 | 20 | 1.0% | 12% | 79% |
| 5 and 1 | 50 | 1.2% | 59% | 100% |
| 10 and 1 | 10 | 1.3% | 4.1% | 26% |
| 10 and 1 | 20 | 1.7% | 13% | 84% |
| 10 and 1 | 50 | 1.5% | 63% | 100% |

In the small change, reading rises from 32% to 37% of all actions, and editing falls from 15% to 12%. In the larger one, they go to 42% and 9%. A NO is rare: 6 of 100 studies with 100 tasks and 40 of 100 with 300 said so when the versions were alike.

Runs are not always as independent as in this table. So we also tried versions that do not differ on average, but look as if they did:

| What the runs are like | Tasks | False YES, at most | False change of the cost, at most |
| --- | --- | ---: | ---: |
| The five runs of a task are copies of one run | 10 to 50 | 2.6% | 2.6% |
| Each task has its own difference, one run each | 10 to 50 | 2.6% | 2.0% |
| Each task has its own difference, five runs each | 10 to 50 | 1.9% | 2.8% |
| Each group of ten tasks has its own difference | 80 to 200 | 2.5% | 2.9% |
| The same with two or four groups | 20 and 40 | 0% | 0% |

### Two cases with more false alarms

**Many runs against one.** There are too many false YES if two things come together: one version has many more runs of each task than the other, and each version works in its own way on each task. The table shows how often this happened to versions that do not differ on average. An outside reviewer measured it, in 300 to 1,000 studies for each row:

| Runs of each task, old and new | Tasks | False YES |
| --- | ---: | ---: |
| 10 and 1 | 20 | 14.7% |
| 10 and 1 | 50 | 12.5% |
| 10 and 1 | 100 | 7.7% |
| 5 and 1 | 20 | 6.1% |
| 1 and 5 | 20 | 7.7% |
| 1 and 1 | 20 | 2.6% |
| 3 and 3 | 50 | 2.6% |

If the versions differ less from task to task, there are fewer: 5.4% with 10 runs against one and 20 tasks. In all of these studies, the two versions do work differently on each single task. Only the average is the same. If you need an exact answer about the average, run both versions equally often.

**Rare runs that cost far more.** The intervals for the cost and the number of actions assume that no rare run costs many times more than the others. Say that a run costs $0.45 on average. In the new version, 98 of 100 runs cost 11.5% less, and 2 of 100 run away and cost $3, so that the mean is the same. A study with 50 tasks may contain no such run. The same reviewer let the report judge 1,000 studies of each size. It showed a saving that is not there in 11.2% of those with 50 tasks, in 7.0% with 100 and in 5.1% with 200.

### On real traces

We let a coin decide for each task which of two agents plays the old version, so that nothing sets the versions apart. The runs are those of four coding models in mini-swe-agent on SWE-bench Verified. There were six pairs, 20 to 300 tasks, and 1,000 samples of each kind:

- a false WORSE came up in 0.5% to 3.2%,
- a false BETTER in 0.2% to 3.1%,
- a false YES in 1.5% to 2.7%,
- a false change of the cost in 1.4% to 3.3%.

These samples overlap, and other agents may behave differently.

## The number of tasks that a report asks for

If the report cannot tell, it says about how many tasks usually would. There can be two numbers, and both assume that the changes keep varying as much as they did in your study:

- **To tell a loss of the margin from no loss.** This number does not depend on the change that you see, and it is large: about 700 tasks if 85 in 100 are solved and nothing changed.
- **To show a change as large as the one you see.** The report gives this number only if the change is larger than its standard error, and if the number is the smaller of the two. Say that five of five tasks got lost. Then seven tasks are enough to show a loss that large. It would take 3,300 to tell a loss of 5 points from no loss.

We ran a new study with that many tasks each time, 1,000 for each of 133 kinds: one or three runs of each task, three solve rates and three other kinds of scores, true losses of 0, 5, 10, 20 and 40 points, and 10 to 100 tasks at first.

**The number for a loss of the margin is good.** With a true loss of 0 or 5 points, the new study had an answer other than CAN'T TELL 74% to 89% of the time. The exception is scores where one task in 20 loses everything. A study with 10 or 20 tasks often has none of these. It then asks for too few, and the new study had an answer only 55% to 83% of the time.

A small study can only guess the number, though. If 85 tasks in 100 are solved and nothing changed, half of the studies with 20 tasks asked for more than 710, one in ten for 390 or fewer, and one in ten for 1,200 or more. If the true loss is smaller than the margin but not zero, it takes more tasks than the report says.

**The number for the change that you see is only as good as that change.** In a small study, a change often looks larger than it is. This is how it went with one run of each task, if 85 in 100 are solved by the old version:

| Tasks at first | True loss | Unclear studies that gave this number | Half of these asked for no more than | A new study of that size showed the change |
| ---: | ---: | ---: | ---: | ---: |
| 20 | none | 27% | 79 | 0.4% |
| 20 | 10 points | 38% | 79 | 32% |
| 20 | 20 points | 56% | 79 | 78% |
| 20 | 40 points | 86% | 57 | 99.5% |
| 50 | none | 24% | 240 | 1.5% |
| 50 | 10 points | 51% | 180 | 72% |
| 50 | 20 points | 77% | 160 | 99% |

So use this number only if you expected a large loss anyway, for example because you know which tasks broke. If the larger study does not show it, the loss was mostly chance.

The [script and its output](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/diff_check) are in the repository.
