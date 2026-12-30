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

Nothing is written. If a folder holds several agents, `--agents OLD,NEW` chooses one for each side. You can try that on [made-up agents](demos.md), as if `quick` were the new version of `careful`:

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

These are public runs of two coding models in mini-swe-agent on the 500 tasks of SWE-bench Verified, compared as if the second model were a new version of the first:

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
89%). A guess is right 50% of the time.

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
| CAN'T TELL | `missing_results` | The answer depends on runs whose result is unknown | Find those runs first |
| CAN'T TELL | `no_scores` | Not both versions have scores | Add scores. Without them, only a version that finishes fewer runs can be called worse |

The **interval** holds the true change 95% of the time. The **margin** is the largest loss that you accept. It is 5 points unless you set `margin`, and 5% of the range for other scores. Choose it before you look at the results.

The **range** of other scores is something only you know. If a run can get 0 to 10 points, set `scores` to `Some([0.0, 10.0])`. If you leave it out, 0 to 1 is assumed, or as far as the scores of these runs go. One extreme score then makes the margin larger, so the report says which range it took.

NO WORSE is not the same as finding no difference. A handful of tasks can never show a difference, and they do not show either that there is none.

**A run that crashed counts as failed**, unless it has a score. Crashing more often is a way of being worse. The report says how many runs crashed, and what the answer would be without them if it would be another one.

**A run that is missing** is not left out silently either, because it may be missing for a bad reason. The answer must stay the same if all missing runs of one version failed and those of the other did not, and the other way round. If it does not, the report says CAN'T TELL and how many runs are missing. A run is missing in two cases:

- Only the other version ran the task.
- The task has fewer runs than were planned. If every task of a version has the same number of runs, that was the plan. If not, some got lost, and the plan is the usual number of the version that has more runs: the largest that at least a fifth of its tasks reach.

If you left out runs on purpose, set `partial`. Then only the tasks that both versions ran are compared. One version may have more runs than the other: five old runs of each task and one new one are fine.

## How to read the second answer

- **YES**: they act differently. The table lists the kinds of action whose number changed clearly.
- **NO**: nothing changed clearly, and a classifier that sees one run of each version on the same task is right less than 60% of the time.
- **CAN'T TELL**: nothing changed clearly, but the tasks are too few to rule it out. This is the usual answer if nothing changed. A NO takes several hundred tasks.

A different way of working is not a fault. It tells you where to look if the results changed, and it often shows long before the results do.

Runs that crashed and runs without recorded actions are left out of this answer.

## When there is no fair comparison

The report then starts with CAN'T TELL and gives no numbers:

| `reason` | When | What to do |
| --- | --- | --- |
| `different_harness` | The versions ran in different harnesses | Run both in the same one |
| `harness_changed` | The harness ran in another version, whatever the agents are called | Run both in the same version, or set `with_harness` if the harness is part of the change |
| `no_shared_tasks` | No task was run by both | Use the same tasks, with the same names |
| `different_tasks` | Fewer than half of all tasks were run by both | Use the same tasks, or set `partial` if you chose them on purpose |
| `same_runs` | Every run of the new version looks exactly like an old one | Check which runs were read |

Some agents do the same few things on every task, so that two of their runs often look the same. If there are fewer than ten different runs among those of the old version, the comparison goes ahead, and a note asks you to check that the new version was run.

Input that makes no sense is an error, not a report: a run without a task, runs of several agents in one version, or a score, cost or count above 1e15.

## How it works

**Results.** For each task, the mean score of the old version is taken from that of the new one. So a hard task is hard for both and cancels out. The answer comes from the mean of these changes and its 95% interval. The usual interval fails where agents are often tested. If no task changed, it has no width at all, and five tasks would "prove" that nothing got worse. So we use two others:

- **One run of each version, solved or not.** The score interval asks for each possible loss how likely the data would be if that loss were real. It is Wilson's interval for one proportion carried over to paired runs, as [Tango (1998)](https://doi.org/10.1002/(SICI)1097-0258(19980430)17:8%3C891::AID-SIM780%3E3.0.CO;2-B) did. [Fagerland, Lydersen and Laake (2014)](https://doi.org/10.1002/sim.6148) compare such intervals and recommend this kind.
- **Other scores, and several runs for each task.** This is the interval of Student's t test, with two corrections. It is never narrower than the one above would be if nothing had changed. If every one of 50 tasks lost 0.01, that is known very well for these tasks, and still one task in 20 could lose everything without any of the 50 showing it. And if a few tasks changed much more than the others, the interval moves to their side, after Johnson (1978), *Modified t Tests and Confidence Intervals for Asymmetrical Populations*.

In both, some tasks and runs count less than they seem to:

- **Related tasks count once.** The changes of a group are added up, and the interval comes from the spread between groups. With fewer than five groups of equal size there is no verdict.
- **Repeated runs count once.** They make the mean of a task more exact, but do not stand for more tasks.

**Actions.** If the versions act alike, then any run of a task could as well be one of the other version. So the runs of each task are dealt out again at random, as many to each version as it had. This happens 4,999 times, and a change is real if a random deal rarely changes as much. One such test covers all features together, and one the number of actions and each kind of action. The second one counts how often the largest change among all kinds gets that large, so many kinds do not bring more false findings (Westfall and Young, 1993, *Resampling-Based Multiple Testing*). [Holm's method](https://www.jstor.org/stable/4615733) keeps the chance of any false finding in the two tests at 1 in 40. How strongly the versions differ comes from [the classifier of the harness check](harness-check.md#how-it-works).

**Cost** has a test of its own of the same kind.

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
| 5 | 0% | 0.1% | 0% | 0% | 0.7% |
| 10 | 0.1% | 0.2% | 0.4% | 0.8% | 9.1% |
| 20 | 0.1% | 2.3% | 2.9% | 12% | 61% |
| 50 | 2.0% | 22% | 23% | 64% | 99% |
| 100 | 2.7% | 46% | 43% | 91% | 100% |
| 300 | 2.9% | 89% | 86% | 100% | 100% |
| 1000 | 0% | 98% | 98% | 100% | 100% |

All other answers were CAN'T TELL, or a false BETTER as rarely as a false WORSE. So:

- **Small sets of tasks find only large changes.** With 20 tasks and one run each, even a loss of 20 points is missed seven times in ten. With 5 tasks there is hardly ever a verdict.
- **It takes hundreds of tasks to show that nothing got lost.** With one run each and no change at all, 300 tasks say NO WORSE four times in ten. If you can accept a larger loss, set a wider margin.
- **More runs help, and new tasks are the safest way to spend them.** Here, 100 tasks with three runs find a loss of 5 points as often as 300 tasks with one, because the change hits all tasks alike. If it hits some tasks and not others, repeats help less.

We also tried rare and near-certain success, five old runs against one new one, groups of five related tasks, and 2% of all runs lost, with 5 to 1,000 tasks. That is 630 kinds of study in all:

- If nothing changed, no kind had more than 3.8% false WORSE or 3.5% false BETTER.
- No kind called a true loss of 5 points NO WORSE more than 3.5% of the time.
- The 95% interval held the true change in at least 93% of each kind.
- Lost runs cost certainty. With 2% lost on each side, 100 tasks find a loss of 10 points in 30% of the studies instead of 44%.

**Scores between 0 and 1**, with one run of each version on each task. In the first rows, a score moves by up to 0.03 or 0.3 from run to run. In the last ones, the new version gets nothing on 5 tasks in 100, or everything, and the other tasks make up for that:

| What changes | Tasks | Nothing changed on average: false WORSE | false BETTER | right NO WORSE | A loss of 0.05: found | 0.1: found |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Little noise | 50 | 0% | 0% | 0% | 0% | 100% |
| | 100 | 0% | 0% | 100% | 100% | 100% |
| Much noise | 50 | 0.8% | 1.4% | 21% | 23% | 77% |
| | 100 | 2.7% | 2.5% | 51% | 52% | 98% |
| | 300 | 2.5% | 2.0% | 92% | 95% | 100% |
| Rare large losses | 50 | 1.0% | 0% | 7.8% | 48% | 92% |
| | 100 | 3.3% | 0.4% | 43% | 89% | 100% |
| | 300 | 2.9% | 3.7% | 89% | 96% | 100% |
| Rare large gains | 50 | 0% | 1.0% | 46% | 7.8% | |
| | 100 | 0.4% | 3.3% | 86% | 43% | |
| | 300 | 0% | 2.9% | 97% | 92% | |

Over 126 kinds of such studies, a false WORSE came up in at most 3.3%, a false BETTER in at most 3.7%, and a NO WORSE despite a loss of 0.05 in at most 3.7%. The price is that small sets of tasks say little, even if the scores hardly move. Even a loss of 0.05 on every single task takes about 80 tasks to call.

For the second answer, the made-up versions read more and edit less than before, or do not differ:

| Runs of each task, old and new | Tasks | Alike: false YES | A small change: found | A larger one: found |
| --- | ---: | ---: | ---: | ---: |
| 1 and 1 | 10 | 2.6% | 5.0% | 19% |
| 1 and 1 | 20 | 2.5% | 10% | 59% |
| 1 and 1 | 50 | 2.6% | 38% | 99% |
| 1 and 1 | 100 | 3.6% | 81% | 100% |
| 3 and 3 | 10 | 2.7% | 17% | 87% |
| 3 and 3 | 20 | 3.2% | 46% | 100% |
| 3 and 3 | 50 | 3.4% | 96% | 100% |
| 5 and 1 | 10 | 2.2% | 6.2% | 34% |
| 5 and 1 | 20 | 2.4% | 17% | 86% |
| 5 and 1 | 50 | 2.2% | 65% | 100% |
| 10 and 1 | 10 | 2.1% | 7.6% | 40% |
| 10 and 1 | 20 | 2.4% | 19% | 90% |
| 10 and 1 | 50 | 2.2% | 69% | 100% |

In the small change, reading rises from 32% to 37% of all actions, and editing falls from 15% to 12%. In the larger one, they go to 42% and 9%. A false YES is as rare with five or ten old runs against one new one as with one run each. A false change of the cost came up in at most 2.4%. A NO is rare: 6 of 100 studies with 100 tasks and 40 of 100 with 300 said so when the versions were alike.

**On real traces**, we let a coin decide for each task which of two agents plays the old version, so that nothing sets the versions apart. The runs are those of four coding models in mini-swe-agent on SWE-bench Verified. Over all six pairs and 20 to 300 tasks, 1,000 samples each, a false WORSE came up in 0.5% to 3.2%, a false BETTER in 0.2% to 3.1%, a false YES in 1.5% to 2.9% and a false change of the cost in 1.5% to 3.5%. These samples overlap, and other agents may behave differently.

### How many tasks it takes

If the report cannot tell, it says about how many tasks usually would. That number is for telling a loss of the margin from no loss at all. It assumes that the changes keep varying as much as they did in your study.

We ran a new study with that many tasks each time, for 36 kinds of studies. It gave a verdict 76% to 91% of the time. A small study can only guess the number, though. If 85 tasks in 100 are solved and nothing changed, about 700 tasks are enough. Half of the studies with 20 tasks asked for more than 710, one in ten for 390 or fewer, and one in ten for 1,200 or more. With 100 tasks, those two were 580 and 900.

If the true loss is smaller than the margin but not zero, it takes more tasks than the report says.

The [script and its output](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/diff_check) are in the repository.

## What it cannot tell

- **Why it is worse.** The second answer shows what else changed, not what caused it.
- **Anything about other tasks.** The answer holds for tasks like yours. If 100 tasks come from three projects, say so with `group`, or it is too sure of itself.
- **Whether it got slowly worse.** Ten changes can each cost 4 points and be NO WORSE. Compare with the last release from time to time, not only with the last version.
- **What the agents wrote.** Only the kind, order and number of actions count.
- **That a change is good.** A version can solve the same tasks with worse code.
