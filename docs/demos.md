# Made-up studies to try

You can try every command without traces of your own. Three made-up studies come with Halbrand. Their agents are made up, so the right answers are known.

| Preset | What is in it | What to try with it |
| --- | --- | --- |
| `harness` | Four coding agents on 60 tasks in two harnesses | [`check`](harness-check.md) and [`diff`](compare-versions.md) |
| `companion` | Two agents that do the same things in another order, and three [outsiders](concepts.md#listed-agent-and-outsider) | A model that should stay silent |
| `nine-agents` | Nine agents and three outsiders on 30 tasks in three harnesses | [A recognition study](recognise.md) from the plan to the test |

Each one is a normal study, so every other command works on it.

## Coding agents in two harnesses

<!-- run -->
```sh
halbrand demo --preset harness --out demo.hb
```

This is the study that you get without `--preset`. The command writes it into `demo.hb` and prints what `halbrand check demo.hb` says about it.

The four agents look at files, edit them and run tests:

- **`careful`** looks at many files before its first edit, and runs the tests after almost every edit. It does so in both harnesses.
- **`quick`** edits early and rarely runs the tests, also in both harnesses.
- **`twin-a`** and **`twin-b`** have the same habits. But the `terminal` harness makes `twin-a` run the program first, and the `editor` harness makes `twin-b` do that.

So the difference between `careful` and `quick` is about the agents, and the difference between the twins is about the harness:

<!-- printed -->
```text
...
YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents            Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  twin-a vs twin-b  editor, terminal     40  within      88%       89%       89%       90%
                                             across      15%       16%       13%       14%
  -> Compare them within one harness at a time, and say which.

...

NO for 1 comparison (careful vs quick in editor and terminal). What sets these agents apart
holds in both harnesses.
...
```

These two answers do not depend on luck. The other four pairs, and the scores, change with [the seed](#other-studies-of-the-same-kind) and often end with CAN'T TELL. [Your first ten minutes](start.md) explains the whole screen.

To start from traces, as you do with agents of your own, write the same runs into a folder:

<!-- run -->
```sh
halbrand demo --traces traces
halbrand check traces
halbrand diff traces traces --agents careful,quick
```

[`examples/is_it_the_harness.py`](https://github.com/myselfadityaranjan/halbrand/blob/main/examples/is_it_the_harness.py) does this in Python.

## Nine agents to recognise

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
...
```

Each agent has its own order of three actions, and swaps the first two in 8% of its runs. The report calls a run a trial.

The lines for `audit` and `test` do not contradict each other. The audit asks for a rule that gets one whole task right and never gives a wrong name. There is no such rule here, because a swapped run of `agent-05` looks exactly like a normal run of `agent-06`. A model can still name most runs right, and this one gave 3 wrong names.

## The same actions in another order

<!-- run -->
```sh
halbrand demo --preset companion --out companion.hb
```

<!-- printed -->
```text
What is known about companion.hb

  plan   Did every agent run every task? YES, in 40 fit and selection tasks and 2 harnesses.
  check  Could the harness explain the differences? Not run yet.
  audit  Could any model name the agents? No view with evidence passes: no model that reads them
         could name every trial of 1 block right within the limits.
  fit    Which model? logistic was asked for first. It was not chosen on evidence, because there
         are no usable selection trials of known agents.
  test   How good is it? logistic named 0 of 80 trials right and 0 wrong, and was silent on 80.
         It named 0 of 40 outsider trials.
...
```

Both agents do each action equally often, so counting cannot tell them apart. The order of the actions could: a rule that reads it is right in 80% of the runs. The model stays silent all the same. In calibration, an outsider does in half of its runs exactly what a listed agent does. A model may give a name to at most 10% of the runs of outsiders, so here it may name nobody. [Models and the sealed test](protocols.md) explains this rule.

## Other studies of the same kind

`harness` and `nine-agents` have chance in them. The same seed gives the same study on every system, and another seed gives another study:

<!-- run -->
```sh
halbrand demo --preset harness --seed 7 --out seven.hb
```

A seed is a whole number from 0 to 9223372036854775807. Without `--seed` it is 111. Nothing in `companion` is random, so it refuses a seed.

## From Python and Rust

`hb.Study.synthetic("demo.hb", preset="harness")` writes a study in Python. In Python, the third preset is called `nine_agents`. The functions in `halbrand.niniel` return the same studies as tables, so that you can change them and write them with `hb.RunBundle`:

| Function | What it returns |
| --- | --- |
| `harness_study` | The four coding agents |
| `companion_agent_cohort` | The two agents of `companion`, with as many tasks as you like |
| `nine_agent_benchmark` | The nine agents, with as many tasks and harnesses as you like |
| `grey_havens_archive` | The nine agents on 7 tasks, with participants who can withdraw and a run that timed out |
| `east_west_panel` | The 12 runs of the example in [the audit](feasibility.md) |
| `companion_continuity_cohort` | Distances between people, for [continuity of a user](continuity.md) |

`write_harness_traces` writes the folder of traces. `help(halbrand.niniel)` lists the arguments. In Rust, the same studies are in `halbrand::demo`.
