# Examples

Each file runs by itself, makes up its own agents and leaves nothing behind. [Install Halbrand](../README.md#install-and-try-it) first, then run one from the root of the repository:

<!-- not run: CI runs every example -->
```sh
python examples/is_it_the_harness.py
```

| File | What it shows |
| --- | --- |
| [is_it_the_harness.py](is_it_the_harness.py) | From a folder of traces to the answer: is it the agent, or the harness it ran in? Start here. |
| [quickstart_nine_agents.py](quickstart_nine_agents.py) | A whole recognition study: can a model name nine agents by the order of what they do? |
| [east_west_feasibility.py](east_west_feasibility.py) | How to find out, before any training, that no rule can name the agents without a mistake. |
| [continuity_device_shift.py](continuity_device_shift.py) | Experimental: does a later session still fit one person, even on another device? |

The commands `halbrand demo` and `halbrand demo --traces traces` make the same agents without Python. [Made-up studies to try](../docs/demos.md) describes them.
