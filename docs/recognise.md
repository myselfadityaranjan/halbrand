# Recognise an agent

Can you tell which agent made a run by looking only at what it did? This page answers that question for nine agents, from the plan to the final test. It explains every screen, and it shows the mistakes that Halbrand stops or reports on the way.

The nine agents are made up, so the right answers are known, and you need no traces of your own. Real agents are much harder. In the [first study on real traces](https://github.com/myselfadityaranjan/halbrand/tree/main/studies/swe_bench_harness), the agents were four language models in two harnesses. No classifier that Halbrand trained could name them reliably. "No" is a common answer, and a useful one.

## The nine agents

Every run in this study starts with one to three `point` events, which are movements of the pointer. Then come three actions. Each agent does them in an order of its own:

| Agent | First | Second | Third |
| --- | --- | --- | --- |
| `agent-01` | read | open | read |
| `agent-02` | read | read | open |
| `agent-03` | open | read | open |
| `agent-04` | open | open | read |
| `agent-05` | read | scroll | open |
| `agent-06` | scroll | read | open |
| `agent-07` | open | scroll | read |
| `agent-08` | scroll | open | read |
| `agent-09` | read | wait | open |

Now and then an agent swaps its first two actions. Three more agents are [outsiders](concepts.md#listed-agent-and-outsider): the model never learns their names, and should give them none. All twelve worked on 30 tasks in three harnesses.

Make the study:

<!-- run -->
```sh
halbrand demo --preset nine-agents --out nine.hb
```

<!-- printed -->
```text
What is known about nine.hb

  plan   Did every agent run every task? YES, in 20 fit and selection tasks and 3 harnesses.
  check  Could the harness explain the differences? Not run yet.
  audit  Could any model name the agents? No view with evidence passes: no model that reads them
         could name every trial of 1 block right within the limits.
  fit    Which model? logistic was chosen on the selection trials, before the test.
  test   How good is it? logistic named 125 of 162 trials right and 3 wrong, and was silent on
         34. It named 0 of 18 outsider trials.

Run a step again to see more of it. All warnings: --format md. All numbers: --format json.

These agents are made up. The text above is what halbrand report nine.hb prints.
Next, the same as a page: halbrand report nine.hb --format md
```

The demo has already taken every step once, and this is the overview of the results. The rest of this page takes the steps again, one at a time. The screens use a few other words:

- A **trial** is a run, and a **runner** is a harness.
- A **known** agent is one of the nine that the model may name.
- A **model** is the small classifier that Halbrand trains to name agents.
- The **development** trials are those that a model is made from: the `fit` and `selection` parts, and the outsiders that go with them.

What the study looks at was fixed before the first step, in `nine.hb/study.toml`. These two lines matter most:

```toml
cutoffs_ms = [450, 800]
primary = "path_v1@800"
```

The model will read the [view](concepts.md#view) `path_v1` with a [cutoff](concepts.md#cutoff) of 800 milliseconds. This view counts which action followed which, and leaves out `point`. The cutoff at 450 milliseconds is there for comparison.

## Step 1: is the study complete?

<!-- run -->
```sh
halbrand plan nine.hb
```

<!-- printed -->
```text
Does every agent have a run of every task in every harness (runner)?

YES, in 20 fit and selection tasks and 3 harnesses.

How the runs are used:
  Part                  Tasks  Agents  Runs  Usable  Missing  Used for
  fit                      16       9   432     432        0  learning to tell agents apart
  selection                 4       9   108     108        0  choosing a model
  calibration               4       9   108     108        0  deciding when to name an agent
  test                      6       9   162     162        0  the final test
  outsider_dev             20       1    60      60           choosing a model
  outsider_calibration      4       1    12      12           deciding when to name nobody
  outsider_test             6       1    18      18           the final test

The recording setup alone names the right agent in 11% of runs. Chance is 11%.
180 of 270 outsider runs are left out, because their agent belongs to another part than their
task.
```

- **YES** means that you can compare the agents on equal terms. All nine did the same tasks in the same harnesses.
- **The table** shows what each run is for. All runs of a task are in the same part, so the model is tested on tasks that it has never seen.
- **The recording setup alone** is everything known about a run except what the agent did, such as its harness. If it gave the agents away, a model could learn that instead of their behaviour. It does not: 11% is one in nine, which is a blind guess.
- **Outsider runs are left out** so that the outsider in the test is new. A model must not have met it before.

[Plan a study](plan.md) explains what to do if the answer is NOT YET.

## Step 2: could any model do it?

<!-- run -->
```sh
halbrand audit nine.hb
```

<!-- printed -->
```text
Could any model name these agents? 540 development trials of known agents in 20 blocks, 60 of
outsiders.
Asked for 1 complete block, with at most 0 outsiders named and 0 known trials given a wrong
name.

No view with evidence passes: no model that reads them could name every trial of 1 block right
within the limits.
  The most that any view reaches is 0 of 20 blocks.
...
```

The audit trains no model. It asks what the best possible rule could do with the runs of the `fit` and `selection` parts.

A [block](concepts.md#block) is one task with all its runs, which makes 27 here: nine agents in three harnesses. The audit asked for one block in which all 27 get their right name, without a single wrong name in any other block. No rule can do that:

- To `path_v1`, `agent-01` and `agent-03` look the same. Both go once from read to open, and once from open to read.
- When `agent-08` swaps its first two actions, it does exactly what `agent-07` always does.

**This does not mean that every model fails.** The audit is stricter than a model needs to be. [What the answer means](feasibility.md#what-the-answer-means) says why a model can still name most runs right, as step 4 shows. So ask for what you need. Here we allow 20 wrong names in 540 runs, and want 10 complete blocks:

<!-- run -->
```sh
halbrand audit nine.hb --max-known-errors 20 --target 10
```

<!-- printed -->
```text
...
order_v1@800 is worth a test on fresh data: some rule that reads its numbers does what was
asked.
  It completes 10 of 20 blocks and names 0 of 60 usable outsiders. Models to try: logistic,
  single_feature, white_tree.
  A pass only means that failure is not certain. It does not promise a good model.
  None of 19 tables with shuffled names passes. Of the 32 keys that the rule names, 32 occur in
  more than one block.

  View               In reach  To name     Known used  Outsiders used  Answer
  counts_v1@450      0 of 20   impossible  540 of 540  60 of 60        does not pass
  counts_v1@800      0 of 20   impossible  540 of 540  60 of 60        does not pass
  counts_bit_v1@450  0 of 20   impossible  540 of 540  60 of 60        does not pass
  counts_bit_v1@800  0 of 20   impossible  540 of 540  60 of 60        does not pass
  path_v1@450        -         -           0 of 540    0 of 60         no usable trial
  path_v1@800        0 of 20   impossible  540 of 540  60 of 60        does not pass
    its exact key    10 of 20  0           540 of 540  60 of 60        test on fresh data
  order_v1@450       0 of 20   impossible  540 of 540  60 of 60        does not pass
  order_v1@800       10 of 20  0           540 of 540  60 of 60        test on fresh data
...
```

The last column is the answer for each view:

- **`order_v1@800` passes.** It also counts what followed a `point`. So it sees which action came first, and can tell `agent-01` from `agent-03`. `path_v1` leaves out `point` and cannot.
- **`counts_v1` does not pass.** Several agents do the same things in another order, and counting cannot see that.
- **`path_v1@450` has no usable run.** Only one action has arrived after 450 milliseconds, and one action has no order.
- **`path_v1@800` passes only for "its exact key".** The numbers of this view are not enough, but the full text of the actions, such as `read>open>read`, is. One model reads that text: `cell_purity`.

We tried several numbers until this page had a good example. Do not do that in your own study. If you try many, one of them passes by chance, so choose the numbers before you see an answer. [The audit](feasibility.md) explains the rest of the screen.

## Step 3: train

We still train with `path_v1`, because `primary` was fixed before the first step. In a new study, you could choose `order_v1`.

<!-- run -->
```sh
halbrand fit nine.hb
```

<!-- printed -->
```text
Trained on 432 trials, by path_v1 after 800 ms. logistic was chosen on the selection trials,
before the test.

On the trials for choosing a model:

  Model       Right  Wrong  Silent  Outsiders named
  logistic       84      4      20          0 of 60
  white_tree      0      0     108          0 of 60

logistic may name agents. In calibration it named 83 right and 3 wrong of 108 trials, and 0 of
12 outsider trials by 1 agent.
white_tree stays silent, because it named too many calibration outsiders.

Next: halbrand test nine.hb
```

Two models learned from the 432 runs of the `fit` part. Then each had to earn the right to give names, on the `calibration` part. `white_tree` gave names to outsiders there, so it has to stay silent from now on. `logistic` may give a name when it is sure enough.

Only then were the two compared, on the `selection` part. `logistic` won. The choice is stored before anybody has seen the test. [Models and the sealed test](protocols.md) lists the models and the exact rules.

## Step 4: test

<!-- run -->
```sh
halbrand test nine.hb
```

<!-- printed -->
```text
logistic was chosen on the selection trials, before the test.

  Model       Right  Wrong  Silent  Outsiders named
  logistic      125      3      34          0 of 18
  white_tree      0      0     162          0 of 18

logistic
  It may name agents. In calibration it named 83 right and 3 wrong of 108 trials, and 0 of 12
    outsider trials by 1 agent.
  Named right: 77.2% of all trials (95% interval: 69.9% to 83.4%, from 6 independent groups)
  Wrong when it gave a name: 2.3% (95% interval: 0.1% to 10.8%, from 6 independent groups)
  Weakest agent: agent-03, named right in 0 of 18 trials
  It never gave these names: agent-03
  Outsiders named: 0% of trials by 1 outsider agent (no interval: that takes at least two
    independent agents)

white_tree is for comparison only. It stays silent, because it named too many calibration
outsiders.

The test set was opened 2 times.
```

- **Named right: 77.2%** counts all 162 runs, silent ones too. A model cannot improve this number by staying silent.
- **From 6 independent groups** is a warning. There are 162 runs, but only 6 tasks. The interval depends on the tasks, so it is wide.
- **Weakest agent** is why one average is not enough. The model never named `agent-03`.
- **Outsiders named: 0%** comes from one outsider agent. That says little about others, so there is no interval.
- **Opened 2 times**, because the demo opened the test before you did. In your own study, this should say "once".

The average hides who was named. `halbrand report nine.hb --format json` has the count for each agent:

- **`agent-03`**: silent in all 18 runs. It looks like `agent-01`, so the model is equally unsure about both.
- **`agent-01`**: right in only 3 of 18 runs, and silent in the others. In those 3 runs it had swapped its first two actions. So the model never recognised the usual behaviour of this agent, only its slips.
- **`agent-08`**: wrong in 3 of 18 runs. In each of them it had swapped its actions, and looked like `agent-07`.

The audit had seen both problems before any training.

## Step 5: a better model, too late

The audit gave a hint: `cell_purity` reads the full text of the actions. So why not try it now?

<!-- run -->
```sh
halbrand fit nine.hb --model cell_purity --challenger logistic
halbrand test nine.hb
```

<!-- printed -->
```text
cell_purity was chosen on the selection trials, before the test.

  Model        Right  Wrong  Silent  Outsiders named
  cell_purity    159      3       0          0 of 18
  logistic       125      3      34          0 of 18
...
The test set was opened 3 times.

Warning: the test set was already used to score 1 other model, so it is no longer unseen;
confirm on new trials
```

159 of 162 looks much better, but look at the warning. We went back to the models after we had seen the test. Whoever does this often enough finds a model that fits the test by chance, and the test set cannot show that any more.

There are two honest ways:

- **Decide earlier.** The audit in step 2 already said that `cell_purity` could work. If you train it before the first test, no warning appears.
- **Test on new runs.** Collect new tasks, make a new study with them, and test there.

Do not expect this from `cell_purity` on real traces. It only names a run if it has seen the same text several times. Here each run has three actions, so few different texts exist. In the first study on real traces, only about 5% of the runs had the same `order_v1` numbers after 20 steps as a run of another task.

## Mistakes that Halbrand stops or reports

| Mistake | What happens |
| --- | --- |
| Each agent ran in a harness of its own | `plan` says NO, and `fit` refuses to train |
| The harness, its version or the platform gives the agent away | `plan` measures it, and every later result repeats the warning |
| The same task is used for training and for the test | Cannot happen: a task and its [group](concepts.md#group) stay in one part |
| A setting was changed after training | `test` refuses, and names the setting |
| The test set was used more than once | Every opening is counted. A second model gets a warning |
| No outsider was ever tried | Models stay silent until they were calibrated on outsiders |
| Failed runs were taken out | They stay in the study. In the test, they count as silent |
| A model used what arrived after the cutoff | Cannot happen: [later events are not visible](concepts.md#the-two-clocks) |
| Many runs, but few tasks | The intervals count independent groups, not runs |

For example, `fit` says this if one agent, `careful`, ran only in one harness and another, `quick`, only in the other:

> refusing to train: careful and quick share no runner, so a difference between them could come from the runner. Collect the missing trials, or add --allow-negative-control to train a model that is labelled as a negative control

Some things are up to you. Halbrand cannot know whether the names in your traces are true, how often you ran the audit with other numbers, or whether you looked at the test runs yourself.

## With your own traces

Import them first, and then take the same steps. Name at least three agents as outsiders, each with an `--outsider` of its own. This example names only one, because the [made-up traces](demos.md) have only four agents. Then no outsider is left for the test, and `plan` says so:

<!-- run -->
```sh
halbrand import traces --outsider quick --out outsider.hb
halbrand plan outsider.hb
halbrand check outsider.hb
halbrand audit outsider.hb
halbrand fit outsider.hb
halbrand test outsider.hb
```

- [Import your traces](import.md) explains which files Halbrand reads.
- [`halbrand check`](harness-check.md) tells you whether the agents differ in the same way in every harness. Run it after `plan`. Then it leaves the test tasks alone.
- [Responsible use](responsible-use.md) says what a name from Halbrand must not be used for.
