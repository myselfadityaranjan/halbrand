# Made-Up Studies to Try

You can try every step of Halbrand without traces of your own. Three made-up studies come with it, and because they are made up, the right answers are known.

| Study | What is in it | What it shows |
| --- | --- | --- |
| `harness` | Four coding agents on 60 tasks in two harnesses | [`halbrand check`](harness-check.md), with a YES and a NO |
| `companion` | Two agents that do the same things in another order, and three strangers | Counting cannot tell them apart, and the order can in 80% of the runs |
| `nine_agents` | Nine agents and three strangers on 30 tasks in three runners | A whole study up to the sealed test |

```sh
halbrand demo --preset harness --out demo.hb
```

This writes a study into `demo.hb`, a normal study that every other command works on. In Python, use `hb.Study.synthetic("demo.hb", preset="harness")`.

## Coding agents in two harnesses

The four agents look at files, edit, and run tests:

- **`careful`** looks at many files before its first edit and runs the tests after almost every one. It does so in both harnesses.
- **`quick`** edits at once and rarely runs the tests, also in both harnesses.
- **`twin-a`** and **`twin-b`** have the same habits. But the `terminal` harness makes `twin-a` reproduce the problem first, and the `editor` harness makes `twin-b` do that.

Everything else is chance. So the difference between `careful` and `quick` is about the agents, and the difference between the twins is about the harness:

```text
YES. What sets these agents apart in one harness does not fully carry over to the other.
  Agents            Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  twin-a vs twin-b  editor, terminal     40  within      88%       89%       89%       90%
                                             across      15%       16%       13%       14%
  -> Compare them within one harness at a time, and say which.

...

NO. What sets these agents apart holds in both harnesses.
  Agents            Harness           Tasks          5 steps  10 steps  20 steps  40 steps
  careful vs quick  editor, terminal     40  within     100%      100%      100%      100%
                                             across     100%      100%      100%      100%
```

These two answers were the same for each of 520 seeds that we tried. For the other four pairs, the answer depends on the seed, and is often that these tasks cannot tell. The same goes for the scores of the agents, which the report compares after that.

To start from traces, as with agents of your own, write the same runs as a folder of files and import it:

```python
from halbrand.niniel import write_harness_traces

write_harness_traces("traces")
```

```sh
halbrand import traces --out study.hb
halbrand check study.hb
```

[`examples/is_it_the_harness.py`](https://github.com/myselfadityaranjan/halbrand/blob/main/examples/is_it_the_harness.py) does all of this in Python.

## Seeds

`harness` and `nine_agents` have chance in them. The same seed gives the same study on every system, and another one gives another study:

```sh
halbrand demo --preset harness --seed 7 --out seven.hb
```

A seed is a whole number from 0 to 9223372036854775807, and 111 unless you say otherwise. Nothing in `companion` is random, so it refuses a seed.

In `nine_agents`, each of the nine agents has an order of three actions of its own, and swaps the first two in 8% of its runs. The seed chooses these runs. They are drawn with SplitMix64 since version 0.3. Before that they came from NumPy, so the same seed gives other swaps now.

## From Python and Rust

`halbrand.niniel` returns the same studies as tables, ready to be changed and written with `RunBundle`:

| Function | Study |
| --- | --- |
| `harness_study(seed=...)` | The four coding agents |
| `companion_agent_cohort(fit_blocks=..., test_blocks=..., calibration_blocks=...)` | The two companions, with as many tasks as you like |
| `nine_agent_benchmark(blocks=..., runners=..., seed=...)` | The nine agents, on as many tasks and runners as you like |
| `grey_havens_archive(seed=...)` | The nine agents on 7 tasks, with participants who can withdraw and a run that timed out |
| `east_west_panel()` | The 12 runs of the [worked example of the audit](feasibility.md#worked-example-eastwest-one-bit-resolution) |
| `companion_continuity_cohort(...)` | Distances between people for [Protocol B](protocols.md#protocol-b-is-it-still-the-same-person) |

In Rust, they are in `halbrand::demo`.
