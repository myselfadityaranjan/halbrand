# How versions are compared

This page says how `halbrand diff` gets its answers and how often they are wrong. You do not need it to use the command. If you want to know what to run and what an answer means, read [Is the new version worse?](compare-versions.md)

In short, if nothing changed, expect a false alarm in this many comparisons:

| False alarm | About |
| --- | ---: |
| WORSE | 1 in 40 |
| BETTER | 1 in 40 |
| YES, it acts differently | 1 in 40 |
| It costs more, or less | 1 in 40 |

## Which runs are compared

**Only runs of the same task.** For each task, the mean score of the old version is taken from that of the new one. So a hard task is hard for both and cancels out. One version may have more runs than the other: five old runs of each task and one new one are fine.

**Only runs in the same harness.** If the versions have no task in common in one of the harnesses, its runs are left out, and the report says how many there are.

**Only runs in the same version of the harness.** If the harness was upgraded while you ran the tasks, most old runs may be in the old harness and most new ones in the new one. So for each task, only the runs in one version of the harness count: the one in which both sides have the most runs. The others are treated like missing runs. Runs that do not say their version are trusted to be in the same one, unless the other runs name several. With `--with-harness`, all runs count.

**Runs that are missing.** The answer must stay the same if all missing runs of one version failed and those of the other did not, and the other way round. Otherwise the report says CAN'T TELL. A run is missing in two cases:

- Only the other version ran the task.
- The task has fewer runs than its version usually has. The usual number is the largest one that at least a fifth of the tasks reach. If more than one task, and more than one in 20, has even more runs than that, some of the others may have been lost. Then the usual number of the other version counts, if it is higher.

If the tasks are too few for any answer, a few missing runs are not the reason, and the report asks for more tasks. If the results of a fifth of the runs of a version are unknown, it asks for these first.

With `--partial`, only the tasks that both versions ran are compared, and no run is missing.

**Runs that look the same.** If every run of the new version looks exactly like an old one, there is no comparison, because the wrong runs were probably read. Some agents do the same few things on every task, so that many of their runs look alike. If there are fewer than ten different runs among those of the old version, the comparison goes ahead, and a note asks you to check that the new version was run.

## How results are compared

The answer comes from the mean change over all tasks and its 95% interval. The usual interval fails for small sets of tasks. If no task changed, it has no width at all, and five tasks would "prove" that nothing got worse. So Halbrand uses three others:

- **One run of each version, solved or not.** The score interval asks for each possible loss how likely the data would be if that loss were real. It is Wilson's interval for one proportion carried over to paired runs, as [Tango (1998)](https://doi.org/10.1002/(SICI)1097-0258(19980430)17:8%3C891::AID-SIM780%3E3.0.CO;2-B) did. [Fagerland, Lydersen and Laake (2014)](https://doi.org/10.1002/sim.6148) compare such intervals and recommend this kind.
- **Other scores, and several runs for each task.** This is the interval of Student's t test, with two corrections:
    - It is never narrower than the one above would be if nothing had changed. If every one of 50 tasks lost 0.01, that is known very well for these tasks. Still, one task in 20 could lose everything without any of the 50 showing it.
    - If a few tasks changed much more than the others, the interval gets longer on their side, by the correction of Johnson (1978), *Modified t Tests and Confidence Intervals for Asymmetrical Populations*. His interval also gets shorter on the other side. Ours does not, because that brought twice as many false alarms as it should with one or two runs of each task.
- **Groups of different sizes.** A few large groups of related tasks can decide the mean, and both intervals above are then too sure of it. So Halbrand draws 5,000 random halves of the groups. The interval goes from the mean change that 2.5% of the halves stay below to the one that 2.5% exceed, as proposed by Hartigan (1969), *Using Subsample Values as Typical Values*. It gets the same two corrections. It is less certain if few tasks change: of 100 tasks that are not related, 4 losses without a gain are WORSE. If two of 101 tasks are related, it takes 6.

In all of them, some tasks and runs count less than they seem to:

- **Related tasks count once.** The changes of a group are added up, and the interval comes from the spread between groups. With fewer than five groups there is no verdict, and groups of different sizes take six.
- **Repeated runs count once.** They make the mean of a task more exact, but do not stand for more tasks.

## How actions are compared

A change of the actions counts as real if two tests agree that it is not chance:

- **By runs.** If the versions act alike, then any run of a task could as well be one of the other version. So the runs of each task are dealt out again at random, as many to each version as it had.
- **By groups.** If nothing changed on average, then a group of related tasks could as well have changed the other way round. So the changes of whole groups are turned around.

The runs are dealt out 5,000 times. With up to twelve groups, Halbrand goes through all ways to turn them around, and with more through 5,000 of them. A change is real if chance rarely brings one as large.

Neither test is enough alone. The first one takes five copies of the same run for five runs, and a change on some tasks for a change on average. The second one gives too many false alarms if one version has many runs of each task, the other has one, and a few runs are much longer than the rest.

This is done for everything together that is counted in a run, and for the number of actions and each kind of action. The latter counts how often the largest change among all kinds gets that large, so many kinds do not bring more false findings (Westfall and Young, 1993, *Resampling-Based Multiple Testing*). [Holm's method](https://www.jstor.org/stable/4615733) keeps the chance of any false finding in the two at 1 in 40. A kind of action is only listed if the 95% interval of its change does not hold zero either.

How strongly the versions differ comes from the [classifier of the harness check](method-check.md#the-idea), "within" one harness.

**Cost** is tested in the same way, on its own.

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

All other answers were CAN'T TELL, or a false BETTER as rarely as a false WORSE.

We also tried these, with 5 to 1,000 tasks:

- rare and near-certain success, and tasks of which a few are flaky and all others are always solved,
- two runs of each version, and two or five old runs against one new one,
- groups of five related tasks, and a few large groups next to single tasks,
- 2% of all runs lost,
- a margin of 1 point.

That is 944 kinds of study in all:

- If nothing changed, no kind had more than 3.1% false WORSE or 3.8% false BETTER.
- No kind called a true loss of the margin NO WORSE more than 3.6% of the time.
- The 95% interval held the true change in at least 93.8% of each kind.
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

### Scores between 0 and 1

There is one run of each version on each task. In the first rows, a score moves by up to 0.03 or 0.3 from run to run. In the last ones, the new version gets nothing on 5 tasks in 100, or everything, and the other tasks make up for that:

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

The price is that small sets of tasks say little, even if the scores hardly move. Even a loss of 0.05 on every single task takes about 80 tasks to call.

### A harness upgrade while the tasks are running

Here the agent never changed, but the new harness solves 6 tasks in 10 and the old one 8. If the old version of the agent has 10% of its runs in the new harness and the new version 90%, the plain solve rates differ by 16 points.

With shares of 10% and 90%, 30% and 70%, or 30% and 90%, and one or three runs of each task, none of 18,000 studies gave a verdict. With one new run in 20 after the upgrade, a false WORSE came up in at most 1.1%.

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

### On real traces

We let a coin decide for each task which of two agents plays the old version, so that nothing sets the versions apart. The runs are those of four coding models in mini-swe-agent on SWE-bench Verified. There were six pairs, 20 to 300 tasks, and 1,000 samples of each kind:

- a false WORSE came up in 0.5% to 3.2%,
- a false BETTER in 0.2% to 3.1%,
- a false YES in 1.5% to 2.7%,
- a false change of the cost in 1.4% to 3.3%.

These samples overlap, and other agents may behave differently.

## The number of tasks that a report asks for

If the report cannot tell, it says about how many tasks usually would. There can be two numbers, and both assume that the changes keep varying as much as they did in your study:

- **To tell a loss of the margin from no loss.** It does not depend on the change that you see, and it is large: about 700 tasks if 85 in 100 are solved and nothing changed.
- **To show a change as large as the one you see.** This one comes first if the change is larger than its usual error, and if it takes fewer tasks. If five of five tasks got lost, seven are enough to show that, and nobody needs 3,300.

We ran a new study with that many tasks each time, 1,000 for each of 133 kinds: one or three runs of each task, three solve rates and three other kinds of scores, true losses of 0, 5, 10, 20 and 40 points, and 10 to 100 tasks at first.

**The first number holds.** With a true loss of 0 or 5 points, the new study gave a verdict 74% to 89% of the time. The exception is scores where one task in 20 loses everything. A study with 10 or 20 tasks often has none of these. It then asks for too few, and the new study gave a verdict only 55% to 83% of the time.

A small study can only guess the number, though. If 85 tasks in 100 are solved and nothing changed, half of the studies with 20 tasks asked for more than 710, one in ten for 390 or fewer, and one in ten for 1,200 or more. If the true loss is smaller than the margin but not zero, it takes more tasks than the report says.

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

## Compare runs that you read yourself

The function `compare` of the Rust crate `halbrand-check` takes runs in memory, for a program that has its own records:

<!-- not run: crates/halbrand-check/tests/diff.rs compares it with an example that it runs -->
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

Input that makes no sense is an error, not a report: a run without a task, runs of several agents in one version, or a score, cost or count above 1e15. The error names the version, the task and the position of the run in its list.
