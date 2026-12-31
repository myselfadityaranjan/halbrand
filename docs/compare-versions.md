# Is the New Version Worse?

You changed the prompt, the model or the harness version of your agent, and ran the old and the new version on the same tasks. Halbrand answers two questions about them:

1. Does the new version get worse results, better ones, or no worse ones?
2. Does it act differently, how strongly, and in which actions?

## What to run

Run both versions on the same tasks in the same harness, and name both folders of traces. Studies work too:

<!-- run -->
```sh
halbrand diff traces-old traces-new
```

Nothing is written. Tasks that a study keeps for its sealed test are left out. A study without a [plan](plan.md) keeps none, so all of its tasks are compared. If you want to test a model on it later, run `halbrand plan` first.

If a folder holds several agents, `--agents OLD,NEW` chooses one for each side. You can try that on [made-up agents](demos.md), as if `quick` were the new version of `careful`:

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
...
```

The command exits with 0 if the new version is better or no worse, with 3 if it is worse, and with 4 if it cannot tell. With fewer than about 100 tasks, 4 is common. To stop a script only if the new version is worse, write `halbrand diff old new || [ $? -eq 4 ]`.

| Option | Meaning |
| --- | --- |
| `--margin 5` | The [margin](#how-to-read-the-first-answer), in points of 100 |
| `--scores 0 10` | The range of the scores |
| `--partial` | You left out runs on purpose |
| `--with-harness` | The harness is part of the change |
| `--markdown` | Prints a report for a pull request |
| `--json` | Prints all numbers |

From Rust, use `halbrand::diff` for folders. The function `compare` in the crate `halbrand-check` takes runs that you read yourself:

```rust
use halbrand_check::diff::{compare, Report, Versions};
use halbrand_check::{CheckError, Effort, Run};

/// These runs are made up. Read your own here.
fn run(version: &str, task: usize) -> Run {
    let solved = match version {
        "prompt-v1" => task % 10 != 0,
        _ => task % 4 != 0,
    };
    let tests = match version {
        "prompt-v1" => 2 + task % 3,
        _ => task % 2,
    };
    Run {
        agent: version.into(),
        harness: "mini".into(),
        harness_version: Some("1.7.0".into()),
        task: format!("task-{task}"),
        // Give related tasks the same group. These are not related.
        group: format!("task-{task}"),
        score: Some(if solved { 1.0 } else { 0.0 }),
        cost_usd: Some(0.20 + 0.03 * tests as f64),
        actions: [("read", 6 + task % 5), ("edit", 3), ("test", tests)]
            .map(|(action, times)| (action.to_string(), times as u64))
            .into(),
        ..Run::default()
    }
}

pub fn report() -> Result<Report, CheckError> {
    let versions = Versions {
        old: (0..100).map(|task| run("prompt-v1", task)).collect(),
        new: (0..100).map(|task| run("prompt-v2", task)).collect(),
        ..Versions::default()
    };
    compare(versions, Effort::default())
}

pub fn main() -> Result<(), CheckError> {
    print!("{}", report()?);
    Ok(())
}
```

`cargo run --release -p halbrand-check --example two_versions` prints this:

<!-- not printed: crates/halbrand-check/tests/diff.rs compares it with the example -->
```text title="The report"
Is the new version (prompt-v2) worse than the old one (prompt-v1)?

WORSE. The new version solves fewer tasks.

  Per run    Old    New         Change (95% interval)
  Solved   90.0%  75.0%  -15.0 points (-25.7 to -5.1)
  Actions   14.0   11.5           -2.5 (-2.7 to -2.3)
  Cost     $0.29  $0.21     -$0.07 (-$0.08 to -$0.07)

- Solved only before (20): task-12, task-16, task-24, task-28, task-32 and 15 more
- Solved only now (5): task-10, task-30, task-50, task-70 and task-90

Does it act differently?

YES. How strongly is not known, because these runs have no features.

  Actions per run  Old  New  Change (95% interval)
  test             3.0  0.5    -2.5 (-2.7 to -2.3)

- Old: prompt-v1, 100 runs of 100 tasks. New: prompt-v2, 100 runs of 100 tasks. Harness: mini
  1.7.0.
- A run of the new version costs 26% less.
- If nothing changed, about 1 comparison in 40 still says WORSE, and about 1 in 40 says YES to
  the second question.
```

`report.to_markdown()` gives the same report to paste into a pull request, and `serde_json::to_string(&report)` gives all numbers.

What a run can say about itself:

| Field | Meaning | If you leave it out |
| --- | --- | --- |
| `task` | Runs are only compared with runs of the same task | The comparison is refused |
| `group` | Related tasks have the same group. All of them together count once | The task is related to no other |
| `score` | How well the run did. More is better, and 1 and 0 stand for solved and not solved | It has no known result |
| `completed` | Whether the run ended normally | It did |
| `actions` | How often the run did each kind of action | It says nothing on how the agent acts |
| `cost_usd` | What the run cost | Its cost is not compared |
| `harness`, `harness_version` | Where it ran | The version is unknown, and the report says so |
| `features` | One vector for each entry of `Versions::measures`. `Trials::measure` makes both from recorded events | The report does not say how strongly the versions differ |

## A real case

These are public runs of two coding models in mini-swe-agent on the 500 tasks of SWE-bench Verified, compared as if the second model were a new version of the first. The traces do not say which tasks were solved, so the scores were added from the published results:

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

The new one solves 9 tasks in 100 less, and the true loss is most likely between 5 and 14. It also takes many more steps, mostly to read and edit, although each run costs less.

## How to read the first answer

| Answer | `verdict` | When | What it means |
| --- | --- | --- | --- |
| WORSE | `worse` | The whole interval is below zero, and it reaches the margin | It is worse, perhaps by more than you accept |
| BETTER | `better` | The whole interval is above zero | It is better |
| NO WORSE | `no_worse` | The interval ends before the margin | If it is worse, then by less than the margin |
| CAN'T TELL | `unclear` | None of these | There are too few tasks. The report says [about how many](#how-many-tasks-it-takes) would do |
| CAN'T TELL | `missing_results` | The answer depends on runs whose result is unknown, or that ran in another version of the harness | Find those runs first, or run them again in the same harness |
| CAN'T TELL | `no_scores` | Not both versions have scores | Add scores. Without them, only a version that finishes fewer runs can be called worse |

The **interval** holds the true change 95% of the time. The **margin** is the largest loss that you accept. It is 5 points unless you set `margin`, and 5% of the range for other scores. Choose it before you look at the results.

The **range** of other scores is something only you know. If a run can get 0 to 10 points, set `scores` to `Some([0.0, 10.0])`. If you leave it out, 0 to 1 is assumed, or as far as the scores of these runs go. One extreme score then makes the margin larger, so the report says which range it took.

NO WORSE is not the same as finding no difference. A handful of tasks can never show a difference, and they do not show either that there is none.

**A run that crashed counts as failed**, unless it has a score. Crashing more often is a way of being worse. The report says how many runs crashed, and what the answer would be without them if it would be another one.

**A run that is missing** is not left out silently either, because it may be missing for a bad reason. The answer must stay the same if all missing runs of one version failed and those of the other did not, and the other way round. If it does not, the report says CAN'T TELL and how many runs are missing. A run is missing in two cases:

- Only the other version ran the task.
- The task has fewer runs than its version usually has. The usual number is the largest one that at least a fifth of the tasks reach. If more than one task, and more than one in 20, has even more runs than that, some of the others may have been lost. Then the usual number of the other version counts, if it is higher.

If the tasks are too few for any answer, a few such runs are not the reason, and the report asks for more tasks. If the results of a fifth of the runs of a version are unknown, it asks for these first.

One version may have more runs than the other: five old runs of each task and one new one are fine. If you left out runs on purpose, set `partial`. Then only the tasks that both versions ran are compared.

**Runs in different versions of the harness are not compared.** If the harness was upgraded while you ran the tasks, the old version of the agent may have most of its runs in the old harness, and the new version in the new one. So for each task, only the runs in one version of the harness count: the one in which both versions of the agent have the most runs. The others are treated like missing runs, and the report says how many there are. If you want to compare agent and harness together, set `with_harness`. Runs that do not say their version are trusted to be in the same one, unless the other runs name several.

Runs in different harnesses are not compared either. If the versions have no task in common in one of the harnesses, its runs are left out, and a note says how many there are.

## How to read the second answer

- **YES**: they act differently. The table lists the kinds of action whose number changed clearly.
- **NO**: nothing changed clearly, and a classifier that sees one run of each version on the same task is right less than 60% of the time.
- **CAN'T TELL**: nothing changed clearly, but the tasks are too few to rule it out. This is the usual answer if nothing changed. A NO takes several hundred tasks.

A YES is about the average over tasks like yours. If the new version tests more on some tasks and less on others, and both happen equally often, that is no change here. A YES also takes at least eight tasks that are not related. With fewer, even a change that goes the same way in all of them could be chance.

A different way of working is not a fault. It tells you where to look if the results changed, and it often shows long before the results do.

Runs that crashed and runs without recorded actions are left out of this answer.

## When there is no fair comparison

The report then starts with CAN'T TELL and gives no numbers:

| `reason` | When | What to do |
| --- | --- | --- |
| `different_harness` | Most tasks have no two runs, one of each version, in the same harness | Run both in the same one |
| `harness_changed` | Most tasks have no two runs, one of each version, in the same version of a harness | Run both in the same version, or set `with_harness` if the harness is part of the change |
| `no_shared_tasks` | No task was run by both | Use the same tasks, with the same names |
| `different_tasks` | Fewer than half of all tasks were run by both | Use the same tasks, or set `partial` if you chose them on purpose |
| `same_runs` | Every run of the new version looks exactly like an old one | Check which runs were read |

Some agents do the same few things on every task, so that two of their runs often look the same. If there are fewer than ten different runs among those of the old version, the comparison goes ahead, and a note asks you to check that the new version was run.

Input that makes no sense is an error, not a report: a run without a task, runs of several agents in one version, or a score, cost or count above 1e15. The error names the version, the task and the position of the run in its list.

## How it works

**Results.** For each task, the mean score of the old version is taken from that of the new one. So a hard task is hard for both and cancels out. The answer comes from the mean of these changes and its 95% interval. The usual interval fails where agents are often tested. If no task changed, it has no width at all, and five tasks would "prove" that nothing got worse. So we use three others:

- **One run of each version, solved or not.** The score interval asks for each possible loss how likely the data would be if that loss were real. It is Wilson's interval for one proportion carried over to paired runs, as [Tango (1998)](https://doi.org/10.1002/(SICI)1097-0258(19980430)17:8%3C891::AID-SIM780%3E3.0.CO;2-B) did. [Fagerland, Lydersen and Laake (2014)](https://doi.org/10.1002/sim.6148) compare such intervals and recommend this kind.
- **Other scores, and several runs for each task.** This is the interval of Student's t test, with two corrections. It is never narrower than the one above would be if nothing had changed. If every one of 50 tasks lost 0.01, that is known very well for these tasks, and still one task in 20 could lose everything without any of the 50 showing it. And if a few tasks changed much more than the others, the interval gets longer on their side, by the correction of Johnson (1978), *Modified t Tests and Confidence Intervals for Asymmetrical Populations*. His interval also gets shorter on the other side. Ours does not, because with one or two runs of each task that brought twice as many false alarms as it should.
- **Groups of different sizes.** A few large groups of related tasks can decide the mean, and both intervals above are then too sure of it. So we draw 5,000 random halves of the groups. The interval goes from the mean change that 2.5% of the halves stay below to the one that 2.5% exceed, as proposed by Hartigan (1969), *Using Subsample Values as Typical Values*. So it says the same as the test by groups below. It gets the same two corrections. It is less certain if few tasks change: of 100 tasks that are not related, 4 losses without a gain are WORSE. If two of 101 tasks are related, it takes 6.

In all of them, some tasks and runs count less than they seem to:

- **Related tasks count once.** The changes of a group are added up, and the interval comes from the spread between groups. With fewer than five groups there is no verdict, and groups of different sizes take six.
- **Repeated runs count once.** They make the mean of a task more exact, but do not stand for more tasks.

**Actions.** A change counts as real if two tests agree that it is not chance:

- **By runs.** If the versions act alike, then any run of a task could as well be one of the other version. So the runs of each task are dealt out again at random, as many to each version as it had.
- **By groups.** If nothing changed on average, then a group of related tasks could as well have changed the other way round. So the changes of whole groups are turned around.

The runs are dealt out 5,000 times. With up to twelve groups, we go through all ways to turn them around, and with more through 5,000 of them. A change is real if chance rarely brings one as large. Neither test is enough alone. The first one takes five copies of the same run for five runs, and a change on some tasks for a change on average. The second one gives too many false alarms if one version has many runs of each task, the other has one, and a few runs are much longer than the rest.

This is done for all features together, and for the number of actions and each kind of action. The latter counts how often the largest change among all kinds gets that large, so many kinds do not bring more false findings (Westfall and Young, 1993, *Resampling-Based Multiple Testing*). [Holm's method](https://www.jstor.org/stable/4615733) keeps the chance of any false finding in the two at 1 in 40. A kind of action is only listed if the 95% interval of its change does not hold zero either. How strongly the versions differ comes from [the classifier of the harness check](harness-check.md#how-it-works).

**Cost** is tested in the same way, on its own.

If a few groups all change the same way, that can still be chance: with six groups it happens in 2 of 64 cases. So a change of the cost takes seven groups. A change of the actions takes eight, because two tests ask about them. With fewer, the table shows no interval and says that there are too few.

The same runs always get the same report, on every system.

## How often it is wrong

If nothing changed, expect a false alarm in this many comparisons:

| False alarm | About |
| --- | ---: |
| WORSE | 1 in 40 |
| BETTER | 1 in 40 |
| YES, it acts differently | 1 in 40 |
| It costs more, or less | 1 in 40 |

So a check that runs on each of 40 harmless pull requests will stop about one of them. If that is too many, run the tasks again before you act on a WORSE.

The numbers behind this come from made-up versions whose true change is known. Most tasks here are solved 85 times in 100 by the old version, and a few are much harder than the rest. Each cell stands for 2,000 comparisons, or 1,000 with 1,000 tasks:

**One run of each version on each task**

| Tasks | Nothing changed: false WORSE | Nothing changed: right NO WORSE | A loss of 5 points: found | 10 points: found | 20 points: found |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 5 | 0% | 0% | 0% | 0% | 0% |
| 10 | 0% | 0.1% | 0.1% | 0.3% | 2.2% |
| 20 | 0.7% | 1.5% | 3.5% | 9.1% | 29% |
| 50 | 2.8% | 6.8% | 9.7% | 24% | 65% |
| 100 | 2.9% | 12% | 15% | 44% | 91% |
| 300 | 2.6% | 37% | 41% | 91% | 100% |
| 1000 | 2.7% | 87% | 90% | 100% | 100% |

**Three runs of each version on each task**

| Tasks | Nothing changed: false WORSE | Nothing changed: right NO WORSE | A loss of 5 points: found | 10 points: found | 20 points: found |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 5 | 0% | 0% | 0% | 0% | 0.2% |
| 10 | 0% | 0.1% | 0.1% | 0.4% | 7.2% |
| 20 | 0.1% | 1.4% | 2.0% | 11% | 60% |
| 50 | 1.4% | 21% | 20% | 62% | 99% |
| 100 | 2.5% | 46% | 42% | 91% | 100% |
| 300 | 2.9% | 89% | 86% | 100% | 100% |
| 1000 | 0% | 98% | 98% | 100% | 100% |

All other answers were CAN'T TELL, or a false BETTER as rarely as a false WORSE. So:

- **Small sets of tasks find only large changes.** With 20 tasks and one run each, even a loss of 20 points is missed seven times in ten. With 5 tasks there is hardly ever a verdict.
- **It takes hundreds of tasks to show that nothing got lost.** With one run each and no change at all, 300 tasks say NO WORSE four times in ten. If you can accept a larger loss, set a wider margin.
- **More runs help, and new tasks are the safest way to spend them.** Here, 100 tasks with three runs find a loss of 5 points as often as 300 tasks with one, because the change hits all tasks alike. If it hits some tasks and not others, repeats help less.

We also tried rare and near-certain success, tasks of which a few are flaky and all others always solved, two runs of each version, two or five old runs against one new one, groups of five related tasks, a few large groups next to single tasks, 2% of all runs lost, and a margin of 1 point, with 5 to 1,000 tasks. That is 944 kinds of study in all:

- If nothing changed, no kind had more than 3.1% false WORSE or 3.8% false BETTER.
- No kind called a true loss of the margin NO WORSE more than 3.6% of the time.
- The 95% interval held the true change in at least 93.8% of each kind.
- Lost runs cost certainty. With 2% lost on each side, 100 tasks find a loss of 10 points in 30% of the studies instead of 44%.

**A few large groups of related tasks** can move the mean on their own. Here each group, or single task, gains or loses 20 points on top of the true change, as a coin decides. The old version solves 6 tasks in 10:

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

**Scores between 0 and 1**, with one run of each version on each task. In the first rows, a score moves by up to 0.03 or 0.3 from run to run. In the last ones, the new version gets nothing on 5 tasks in 100, or everything, and the other tasks make up for that:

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

Over 150 kinds of such studies, 24 of them with a few large groups of related tasks, a false WORSE came up in at most 2.7%, a false BETTER in at most 3.7%, and a NO WORSE despite a loss of 0.05 in at most 3.7%. The price is that small sets of tasks say little, even if the scores hardly move. Even a loss of 0.05 on every single task takes about 80 tasks to call.

**A harness upgrade while the tasks are running.** Here the agent never changed, but the new harness solves 6 tasks in 10 and the old one 8. If the old version of the agent has 10% of its runs in the new harness and the new version 90%, the plain solve rates differ by 16 points. With shares of 10% and 90%, 30% and 70%, or 30% and 90%, and one or three runs of each task, none of 18,000 studies gave a verdict. With one new run in 20 after the upgrade, a false WORSE came up in at most 1.1%.

For the second answer, the made-up versions read more and edit less than before, or do not differ:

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

**On real traces**, we let a coin decide for each task which of two agents plays the old version, so that nothing sets the versions apart. The runs are those of four coding models in mini-swe-agent on SWE-bench Verified. Over all six pairs and 20 to 300 tasks, 1,000 samples each, a false WORSE came up in 0.5% to 3.2%, a false BETTER in 0.2% to 3.1%, a false YES in 1.5% to 2.7% and a false change of the cost in 1.4% to 3.3%. These samples overlap, and other agents may behave differently.

### How many tasks it takes

If the report cannot tell, it says about how many tasks usually would. There can be two numbers, and both assume that the changes keep varying as much as they did in your study:

- **To tell a loss of the margin from no loss.** It does not depend on the change that you see, and it is large: about 700 tasks if 85 in 100 are solved and nothing changed.
- **To show a change as large as the one you see.** This one comes first if the change is larger than its usual error, and if it takes fewer tasks. If five of five tasks got lost, seven are enough to show that, and nobody needs 3,300.

We ran a new study with that many tasks each time, 1,000 for each of 133 kinds: one or three runs of each task, three solve rates and three other kinds of scores, true losses of 0, 5, 10, 20 and 40 points, and 10 to 100 tasks at first.

**The first number holds.** With a true loss of 0 or 5 points, the new study gave a verdict 74% to 89% of the time. The exception is scores where one task in 20 loses everything. A study with 10 or 20 tasks often has none of these. It then asks for too few, and the new study gave a verdict only 55% to 83% of the time. A small study can only guess the number, though. If 85 tasks in 100 are solved and nothing changed, half of the studies with 20 tasks asked for more than 710, one in ten for 390 or fewer, and one in ten for 1,200 or more. If the true loss is smaller than the margin but not zero, it takes more tasks than the report says.

**The second number is only as good as the change you see.** In a small study, a change often looks larger than it is. This is how it went with one run of each task, if 85 in 100 are solved by the old version:

| Tasks at first | True loss | Unclear studies that gave the second number | Half of these asked for no more than | A new study of that size showed the change |
| ---: | ---: | ---: | ---: | ---: |
| 20 | none | 27% | 79 | 0.4% |
| 20 | 10 points | 38% | 79 | 32% |
| 20 | 20 points | 56% | 79 | 78% |
| 20 | 40 points | 86% | 57 | 99.5% |
| 50 | none | 24% | 240 | 1.5% |
| 50 | 10 points | 51% | 180 | 72% |
| 50 | 20 points | 77% | 160 | 99% |

So take the second number if you believe in a large loss anyway, for example because you know which tasks broke. If the larger study does not show it, the loss was mostly luck.

The [script and its output](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/diff_check) are in the repository.

## What it cannot tell

- **Why it is worse.** The second answer shows what else changed, not what caused it.
- **Anything about other tasks.** The answer holds for tasks like yours. If 100 tasks come from three projects, say so with `group`, or it is too sure of itself.
- **Whether it got slowly worse.** Ten changes can each cost 4 points and be NO WORSE. Compare with the last release from time to time, not only with the last version.
- **What the agents wrote.** Only the kind, order and number of actions count.
- **That a change is good.** A version can solve the same tasks with worse code.
