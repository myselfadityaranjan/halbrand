# How the harness check works

This page says how `halbrand check` gets its answers and how often they are wrong. You do not need it to use the command. If you want to know what to run and what an answer means, read [Is it the agent or the harness?](harness-check.md)

In short:

- **If the harness does not matter, a false YES is rare.** The check aims for at most 1 study in 40, however many agents the study compares. With fewer than 20 tasks that are only solved or not solved, it can be [1 in 25](#scores). In our tests, 2.1% of the studies with 10 tasks had one, and fewer than 1% of the larger ones.
- **It never said NO when a difference was lost or turned around in the other harness**, in 3,240 made-up studies. If the harness only makes a difference smaller, it often says NO. A NO means that the drop is less than 10 points, not that it is zero.
- **It often cannot tell.** A NO takes at least 30 tasks, and often hundreds.
- **It looks at the start of each run.** A NO covers the first 40 steps, unless you set other cutoffs. [The length of the whole runs](#runs-that-go-on-after-the-last-cutoff) must agree with it.
- **Failed runs can make a YES wrong.** If the runs of one agent fail mostly on tasks that it cannot solve, the others look better than the agent is. The report counts these runs, but the check cannot correct for them. [We measured what they do](#with-failed-runs).
- **Do not update a harness during a study.** Each version is looked at on its own, so the answer is more often CAN'T TELL.
- **Name the groups of related tasks.** Without the names, a false YES can become common.

## The idea

Take two runs of the same task in the same harness, one by each agent. A classifier has to say which run is whose. If the two agents work differently, it is right more often than a coin toss.

The classifier learned what is typical of each agent from other tasks. It does this twice:

- **within**: it learned in the same harness in which it is tested.
- **across**: it learned in the other harness.

If what sets the agents apart is about the agents, both work equally well. If it is about the harness, "across" is worse than "within". The **drop** is the difference between the two.

## Step by step

1. Each run becomes a list of [actions](import.md#tools-that-halbrand-does-not-know): `read`, `search`, `edit`, `run`, `test` or `other`. Text, code, paths and commands are not kept.
2. For each two agents and each two harnesses, the check takes the tasks that both agents ran in both harnesses. Failed runs, incomplete runs and runs without usable actions are left out. The report counts them, and says which agents and harnesses the failed ones belong to. It does the same for missing runs.
3. The classifier sees the first 5, 10, 20 and 40 steps of the two runs. Each of these numbers is a cutoff, and each cutoff gets a result of its own. You can set others in [`study.toml`](settings.md). [Views](features.md) describes what is counted.
4. The classifier only sees the difference between the two runs. So whatever a harness does to both agents alike cancels out, and so does whatever a task does.
5. The tasks are divided into five parts. The classifier learns from four of them and is tested on the fifth, until each part was tested once. The check does this for 20 ways to divide the tasks, and takes the mean.
6. For the uncertainty, the check draws a new random sample of the tasks 50 times, and learns again each time. If the answer is a close one, it draws more samples, 200 in all.
7. The chance of such a drop comes from Student's t distribution. With few tasks, the uncertainty is itself only a guess, and this distribution allows for that. The usual normal curve does not, and it would call a few lucky tasks a clear sign.
8. One YES among many comparisons could be chance. So the check sets a stricter limit if it makes more comparisons ([Holm's method](https://www.jstor.org/stable/4615733)). A study in which no harness matters should get any YES at most 1 time in 40. This holds for the question about actions, and again for the question about scores.

A drop counts if it is at least 10 points and chance does not explain it. We fixed these 10 points before the first study on real traces.

A NO takes at least 30 independent tasks. With fewer, a few unusual tasks can hide a difference.

## Scores

The question about scores needs no classifier. For each task, the check takes the gap between the scores of the two agents in one harness and subtracts the gap in the other. The mean over all tasks is the change.

- **YES** if chance does not explain the change. This too comes from Student's t distribution, with a stricter limit for more comparisons.
- **NO** if there are at least 30 tasks and the 95% interval of the change stays within a tenth of the range of the scores. The range goes from the lowest to the highest score of the two agents in the two harnesses. So any unit will do, if all scores have the same one.
- **CAN'T TELL** otherwise.

The interval is never narrower than chance allows for small studies. Say that all of 50 tasks had the same gap in both harnesses. Still, a few other tasks could have another one. So the uncertainty is at least 1.5 divided by the number of tasks, as a share of the range.

**A few odd scores.** One score of 100 among scores from 0 to 1 would make the range 100 times as large, and every change would look small. So the range leaves out the 1 in 20 scores that lie farthest from the median, which is the score in the middle. But it never leaves out more than half of the scores that differ from the median. So if 3 of 100 runs failed a task and all others solved it, the range is still 1. If all scores are equal, or only differ by rounding, the range goes from 0 to that score, or to 1 if it is 0. The means still contain every score. The report warns about a score that is more than 5 times the range away from the median of the scores that it is compared with.

**Scores in different units.** If one harness writes 0.7 and the other one 70, the range is about 100. Then even a complete change in the first harness looks small. So the check looks at the size of the scores of each agent in each harness. If nine of ten scores that are not 0 are at most a tenth of the range, the report warns about it, and a NO becomes CAN'T TELL (`units_differ`). A score of 0 says nothing here, because it is the same in every unit. This rule also takes back the NO of an agent that really has such low scores. It does not see a mix in which more than a tenth of the scores of each agent in each harness have the larger unit.

**Runs without a score.** The check takes all scores that it knows. Before it says NO, it asks how far the runs that have none could move the change. These are:

- failed and incomplete runs, even if the agent ran the task again and got a score
- completed runs without a score
- missing runs, if an agent ran a task more often in the other harness, and the other agent did in this one. Failed runs that were tried again do not make it more often

If two versions of one harness are compared, they count like two harnesses. But nothing is missing if an agent ran the task as often in this harness as the other agent did. Then its runs were only in other versions.

It asks twice. The change is the gap between the agents in the first harness, minus the gap in the second. So it is highest if the lost runs of the first agent in the first harness and of the second agent in the second harness had the highest score of the two agents, and all other lost runs the lowest. It is lowest if it is the other way round. If one of the two intervals goes beyond a tenth of the range, the answer is CAN'T TELL (`missing_scores`). A YES never comes from this.

This is the worst case. If each agent has lost 1 run in 100 in each harness, the two changes are 4 points apart. If it is 1 in 20, they are 20 points apart, and there is no NO. The rule cannot foresee a score that is lower or higher than all known ones.

A run that does not say its version could belong to any version of its harness, so it counts in each of them.

**Too few scores.** If two agents ran in the same two harnesses, or most of their tasks in the same two versions of one, and some of these runs have a score, the question is asked. If fewer than 10 tasks have a score from both agents in both harnesses or versions, the answer is CAN'T TELL.

**How often a YES is wrong.** The t distribution fits scores with many values well. With scores of 0 and 1 and few tasks, it is a little off. We made 20,000 studies of each of 108 kinds, with 2 to 10 agents in 2 to 4 harnesses and 10 to 50 tasks. Every agent solved every task by a coin toss. The check aims for a false YES in at most 2.5% of the studies, or 1 in 40. This is the highest share that we found:

| Tasks | 2 agents in 2 harnesses | More agents or harnesses |
| --- | ---: | ---: |
| 10 | 3.3% | 3.5% |
| 12 to 17 | 2.5% | 3.8% |
| 18 to 25 | 2.7% | 3.0% |
| 30 or 50 | 2.4% | 2.6% |

So with fewer than 20 tasks, a false YES can come up in 1 study of 25. A stricter limit would avoid this, but it would also miss many right YES. If a YES about such scores matters to you, run more tasks.

**How many tasks a NO takes.** Scores that only say solved or not solved need many tasks. If two agents solved 65% of the tasks in both harnesses, 82% of the studies with 1,000 tasks said NO. With 300 tasks, fewer than 1 in 1,000 did.

The same study always gets the same answer, on every system.

## Runs that go on after the last cutoff

Agents can act alike in their first 40 steps and differ later. The check compares two runs of a task at a time, one of each agent. If both have ended by the last cutoff, it has seen all that they did. If one of them goes on in a tenth of the comparisons or fewer, the actions that it did not see can add at most 10 points to the drop. That is about what a NO allows for anyway.

If it is more than a tenth, the check gives a NO only if the lengths of the whole runs agree with it. It asks a classifier that sees nothing but the number of actions of each whole run. One of these must be true:

- It is right less than 60% of the time in each harness, and it loses less than 10 points if it learned in the other one. So the lengths hardly differ.
- The agents differ in both harnesses, and the length sets them apart in the same way in both: the 95% interval of the drop stays below 10 points.

If neither is true, the answer is CAN'T TELL (`runs_go_on`). This rule never makes a YES.

For the first point, the check uses the plain numbers and not their intervals. The intervals would be stricter, but with 100 tasks they would take away almost half of the right NOs. [The measurements](#with-long-runs) show what the rule finds and what it costs.

Some runs do not say how long they were. They count as runs that may go on. The tasks with such runs are left out when the check compares the lengths. If these are more than a tenth of the tasks, it does not compare the lengths. A NO then covers the steps up to the last cutoff and nothing more, and the report warns about it.

## Repeated runs

If agents ran a task several times, their first runs of it are compared with each other, then their second runs, and so on. An import sorts the runs by their number or name, whatever order your files have. Failed runs come last, so that a good run takes their place. If neither of two agents has a good second run of a task, their failed ones count as more attempts at the first. So a third agent that ran the task more often changes nothing.

If a harness was updated between the first and the second runs, the first runs are all in one version and the second ones in the other. So when the check compares two versions of one harness, it takes all runs of a task in a version together.

The report says how many repeats had no counterpart. All repeats of a task together count once.

## Versions of a harness

If two agents ran in different versions of a harness, the version could be what sets them apart. The check looks at the runs that it compares.

### Agents in different versions

Say that the agents were in different versions for 40% of the tasks. If only the version mattered, a classifier could be right for all of those and for half of the others. That is 70% of the time. The check only says that a difference holds if the classifier is clearly right more often than that in at least one of the two harnesses. So a few runs in another version change little.

If both agents ran at least half of their common tasks in two versions of a harness, the check also compares these versions with each other, like two harnesses. For the question about scores, a run counts here even if it failed or has no score. Tasks on which a run is [missing](#scores) do not count, as long as both agents ran more than a tenth of all tasks in both versions. So this comparison does not disappear when some runs are lost.

### A harness that was updated during the study

What sets two agents apart can hold in one version and be lost in the next. The mean over all tasks would hide that. So the check sorts the tasks by the versions that they ran in:

- **Each version with more than a tenth of the tasks has its own row**, such as `X 1.0, Y` and `X 1.1, Y`. If the agents never ran in the same version, the row names both: `X 1.0 vs 2.0, Y`. A row with fewer than 30 tasks can be a YES, but hardly ever a NO.
- **All smaller versions share one row** if they have more than a tenth of the tasks together. This row is never a NO, because a version that changes something could hide among the others.
- **All tasks together** have a row only if its answer is YES, or if [runs without a score](#scores) take back a NO about scores. Without this row, nobody would see that every run in one version failed. A small version with at least 10 tasks has a row only if its answer is YES.

If all smaller versions together have a tenth of the tasks or less, they stay with the others. Even if they change everything, they cannot move the mean by more than 10 points.

Runs that are in no row are listed below the report with their versions, and as [`not_compared`](reports.md#notcompared) in `--json`.

### Runs that do not say their version

Such a run counts like the others of the same agent in that harness, if all of those that say it name the same version. If the versions are known to differ in one harness and are not known in the other, they count as different there too. If only one version is known, the runs with it and the runs without a version each have a row if its answer is YES.

If no run of the study says its version, the report only warns about it. If you know the version, name it in the folders and add [`{version}` to the layout](import.md#if-your-files-are-laid-out-differently).

## Related tasks

If an agent has a habit in one repository only, 50 tasks from there say little more than one. So if the study names the groups of its tasks, each group counts once, however many tasks it has. The classifier never learns from one task of a group and is tested on another.

With few groups there is little to learn from. Fewer than 10 are never enough, and a NO nearly always takes at least 30.

If the tasks are related and the study does not name the groups, the check cannot notice it. Its answers are then [wrong more often](#with-related-tasks).

## Which tasks it uses

A newly imported study is checked on all of its tasks. After `halbrand plan`, the check uses only the development tasks and says how many it left alone. If they are too few, it says about how many tasks both agents have to run, or that the ones left alone should be enough.

If you check first, `plan`, `fit` and `test` warn that the test tasks have been seen.

## How often it is wrong

We asked the check about made-up agents whose differences are known. There were 200 studies of each kind and size, and 80 of those with 300 tasks. "Turned around" means that the agents swap their habits in the second harness, like the twins in the [demo](demos.md#coding-agents-in-two-harnesses).

| Tasks | The harness does not matter: false YES | Right NO | The difference exists in only one harness: right YES | The difference is turned around: right YES |
| ---: | ---: | ---: | ---: | ---: |
| 10 | 2.1% | 0% | 14% | 71% |
| 20 | 0.8% | 0.2% | 23% | 94% |
| 30 | 0.6% | 0.2% | 28% | 99% |
| 50 | 0.5% | 2.5% | 54% | 100% |
| 100 | 0.1% | 20% | 80% | 100% |
| 300 | 0.2% | 86% | 98% | 100% |

All other answers were CAN'T TELL.

These studies were made before the check had three of its rules: a NO takes 30 tasks, the chance comes from Student's t distribution, and the lengths of whole runs must agree with a NO. With these rules, there is no NO with 20 tasks, and with 10 or 20 tasks both a false YES and a right YES are a little rarer. The same is true of the next tables, except for the one [with long runs](#with-long-runs).

- **A wrong NO.** This never happened in the 3,240 studies behind the last two columns. If the difference was half as large in the second harness, 76 of 80 studies with 300 tasks said NO, because such a drop can be below 10 points.
- **CAN'T TELL.** If the harness does not matter, 80% of the studies with 100 tasks still end with this answer. The report then [asks for a number of tasks](#the-number-of-tasks-that-a-report-asks-for). If the study already has that many and one of the agents did not run them all, the report says so.
- **A false YES.** The worst kind and size had 7 in 200. We also made 80 studies with 84 comparisons each. One of them had a false YES.
- **The 95% intervals** contained the true drop at least 94% of the time. The exception is a difference that exists in only one harness. There, they are too narrow with many tasks: with 300 of them, they contained the true drop 82.5% of the time.

### The number of tasks that a report asks for

If the tasks do not settle the question, the report says about how many should. This number assumes that the harness does not matter. To see how good it is, we made 80 studies of each kind below, with 50 tasks each. Each study that ended with CAN'T TELL was made again, with new tasks and as many of them as its report had asked for:

| What is true | The report asked for (median) | Settled with that many tasks |
| --- | ---: | ---: |
| The agents are alike | 430 | 77 of 77 |
| They differ in the same way in both harnesses | 220 | 72 of 76 |
| They differ in both harnesses, but more in one, and the drop is 6 points | 250 | 18 of 72 |
| They differ in both harnesses, but more in one, and the drop is 12 points | 250 | 34 of 38 |
| The difference exists in only one harness, and the drop is 25 points | 430 | 36 of 36 |

So the number is a good guide, except if the harness matters a little. Then it is too low. The next report still says CAN'T TELL, and asks for more tasks.

### With related tasks

Here we put the tasks into groups, and gave each agent habits of its own in every group and harness. That is no difference between the agents, because the next group brings other habits. In the first three rows, each group has 5 tasks. In the last one, the groups are as uneven as the repositories in SWE-bench Verified: the largest has 46 of 101 tasks. There were 200 studies of each kind and size.

| Groups | Tasks | The harness does not matter: false YES if the groups are named | False YES if they are not | The difference exists in only one harness: right YES if the groups are named |
| ---: | ---: | ---: | ---: | ---: |
| 12 | 60 | 1 of 400 | 19 of 400 | 36 of 200 |
| 30 | 150 | 0 of 400 | 4 of 400 | 120 of 200 |
| 60 | 300 | 1 of 400 | 6 of 400 | 146 of 200 |
| 12, uneven | 101 | 0 of 400 | 112 of 400 | 34 of 200 |

So a false YES stays rare if the study names its groups. If it does not, a false YES can become common. In these studies too, the check never said NO if the difference was lost or turned around in the other harness.

The intervals are too narrow here too if a difference exists in only one harness. With 30 or 60 named groups, they contained the true drop in about 8 of 10 studies. Without the names, they did so in only 57% to 78%. With 12 uneven groups without names, they are too narrow even if the agents are alike: they contained the true drop, which is zero, in 78% of the studies.

### With a harness that is updated

Here one harness was updated once, before the last tasks, or 14 times after equally many tasks. In the last tasks, the difference between the agents stays, is lost or turns around. In a fourth kind, it never changes, but exists only in this harness. There were 200 studies of each kind with 100 tasks, and 80 with 300 tasks:

| Tasks | Versions | Last tasks | The difference stays: right NO | It is lost: right YES | It is lost: wrong NO | It turns around: right YES | It exists in only one harness: right YES |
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

All other answers were CAN'T TELL, except for 2 false YES in the 1,400 studies in which the difference stays.

- **A wrong NO** only came up if the difference was lost for a tenth of the tasks. Then the drop is up to 10 points, which counts as none. If it was lost for more of them, turned around, or existed in only one harness, the check never said NO.
- **A right NO is rarer**, because it takes enough tasks in every version. With many small versions there is none at all.
- **A right YES is rarer too**, because each version has fewer tasks and the check makes more comparisons.

In 280 more studies, the two agents ran in different versions of both harnesses for 91% of the tasks, and only the version decided how they act. The check said NO in 4 of them.

### With long runs

Here most runs go on after the last cutoff, at 40 steps. Half of them have more than 60 steps, or more than 120 where they are longer. Nothing else depends on the harness. There were 200 studies of each kind with 100 tasks, and 80 with 300 tasks:

| What the agents do | Their runs | Tasks | NO | NO, but the lengths speak against it: CAN'T TELL | YES |
| --- | --- | ---: | ---: | ---: | ---: |
| Alike | Both are equally long | 100 | 36 of 200 | 3 of 200 | 0 of 200 |
| Alike | Both are equally long | 300 | 70 of 80 | 2 of 80 | 0 of 80 |
| Alike | One agent's are longer in both harnesses | 100 | 0 of 200 | 2 of 200 | 0 of 200 |
| Alike | One agent's are longer in both harnesses | 300 | 9 of 80 | 2 of 80 | 0 of 80 |
| Alike | One agent's are longer in one harness | 100 | 0 of 200 | 9 of 200 | 1 of 200 |
| Alike | One agent's are longer in one harness | 300 | 0 of 80 | 24 of 80 | 5 of 80 |
| Alike | In each harness, another agent's are longer | 100 | 0 of 200 | 2 of 200 | 88 of 200 |
| Alike | In each harness, another agent's are longer | 300 | 0 of 80 | 0 of 80 | 80 of 80 |
| Different, but the same in both harnesses | Both are equally long | 100 | 75 of 200 | 5 of 200 | 0 of 200 |
| Different, but the same in both harnesses | Both are equally long | 300 | 78 of 80 | 2 of 80 | 0 of 80 |
| Different, but the same in both harnesses | One agent's are longer in both harnesses | 100 | 79 of 200 | 0 of 200 | 0 of 200 |
| Different, but the same in both harnesses | One agent's are longer in both harnesses | 300 | 80 of 80 | 0 of 80 | 0 of 80 |
| Different, but the same in both harnesses | One agent's are longer in one harness | 100 | 3 of 200 | 75 of 200 | 0 of 200 |
| Different, but the same in both harnesses | One agent's are longer in one harness | 300 | 1 of 80 | 79 of 80 | 0 of 80 |
| Different, but the same in both harnesses | In each harness, another agent's are longer | 100 | 0 of 200 | 71 of 200 | 0 of 200 |
| Different, but the same in both harnesses | In each harness, another agent's are longer | 300 | 0 of 80 | 80 of 80 | 0 of 80 |

All other answers were CAN'T TELL for lack of tasks.

- **It costs few right answers.** Where the runs are equally long, the rule took away 12 of 271 right NOs.
- **It finds what the first 40 steps do not show.** Where only one harness makes the runs of an agent longer, or each harness makes another agent's runs longer, a NO would be wrong. The rule took away nearly all of these.
- **A YES here is right.** Shorter runs of some agents end before step 40, so the cutoffs see the difference as well.

### With failed runs

A run can fail because of its result. Say that a harness often breaks down when an agent is stuck. Then the runs that are left look better than the agent is.

Here two agents ran in two harnesses and solved 65% of the tasks. In one harness, some of the runs in which the first agent does not solve its task fail, and have no score. In the last two columns, this agent solves only 35% there, so the gap between the agents really changes. There were 20,000 studies of each kind, about scores only:

| Tasks | Of the unsolved runs of this agent, so many fail | The gap stays: false YES | The gap stays: right NO | The gap changes: right YES | The gap changes: wrong NO |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 100 | none | 2.4% | 0% | 80% | 0% |
| 100 | 5% | 2.6% | 0% | 75% | 0% |
| 100 | 20% | 4.4% | 0% | 55% | 0% |
| 100 | 70% | 41% | 0% | 2.5% | 0% |
| 300 | none | 2.5% | 0.1% | 100% | 0% |
| 300 | 5% | 2.7% | 0% | 100% | 0% |
| 300 | 20% | 8.4% | 0% | 97% | 0% |
| 300 | 70% | 90% | 0% | 2.6% | 0% |
| 1000 | none | 2.4% | 82% | 100% | 0% |
| 1000 | 5% | 3.6% | 69% | 100% | 0% |
| 1000 | 20% | 25% | 9.0% | 100% | 0% |
| 1000 | 70% | 100% | 0% | 2.7% | 0% |

All other answers were CAN'T TELL.

- **A wrong NO never came up**, because the check asks what the lost runs could change. In the last row, this took back 7,255 wrong NOs.
- **A false YES can become common, and more tasks make it worse.** If 70% of the unsolved runs fail, the agent seems to solve 86% of the tasks instead of 65%. The check sees a real change in the scores that it has. It cannot see that the change comes from the lost runs.

So if the report warns about failed runs, find out why they failed before you trust a YES. The same is true of the question about actions, for which we did not measure it.

### On real traces

We also drew random samples of public SWE-bench Verified traces, from four models in two harnesses.

- **As they are**, the check said YES for 60% of the samples with 10 tasks, for 91% with 50 and for all with 300. It never said NO.
- **With shuffled names**, so that the harness cannot matter, 9 of 2,880 samples got a false YES.

These samples overlap, and other data may behave differently.

The [script and its output](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/harness_check) are in the repository.
