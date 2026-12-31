# Files of real programs

The scripts here run real agent programs and keep the files that they write. A small server plays the model with a fixed script. So it is known which calls each agent made, nobody pays for a model, and no key or account is needed.

A small part of the results is in `crates/halbrand-traces/tests/fixtures/real`. `cargo test -p halbrand-traces --test real` reads it and compares it with what happened.

## Make the files again

Use a Linux machine (x86-64) that you throw away afterwards. The scripts install many packages, change `/etc/hosts` and write to `/repo` and `/root/tools`. The machine needs `sudo`, [`uv`](https://docs.astral.sh/uv/), Python 3.12, Node 24, and Docker for Harbor.

Frameworks for Python, with this folder at `/work/scripts`:

```sh
cd /work/scripts/python
sh collector.sh      # the OpenTelemetry collector 0.167.0, with a check of its checksum
sh install.sh        # an environment for each program, with the versions from versions/
sh run_all.sh        # about ten minutes, results in /work/out
```

`bash sealed.sh python3 run.py strands single parallel` runs two scenarios of one program without any network.

Agents for code and evaluations:

```sh
cd /work/scripts/harness
bash setup.sh                 # the programs in fixed versions
python3 fake_model.py 8900 &
python3 run_lib.py inspect    # also openhands and aisdk; results in out/
python3 run_cli.py codex      # also mini2, mini3, swe, gemini and opencode
python3 run_harbor.py
```

Run one of these after the other, because they share a port and a folder. `versions/` lists every package that was installed.

## Use them in the tests

Copy both folders of results to your computer and look at what Halbrand reads from them:

```sh
HALBRAND_REAL_TRACES=/path/to/out cargo test -p halbrand-traces --test real -- --ignored --nocapture
```

Then choose the scenarios for the repository at the top of `cut.py` and run it. It cuts long texts that no reader needs, such as system prompts, and leaves out logs:

```sh
python3 tests/real-traces/cut.py /path/to/python/out /path/to/harness/out
```

A cut file must give the same result as the whole one. Everything that is not read as it happened stands in the table `DIFFERENT` of `crates/halbrand-traces/tests/real.rs`, with the reason.

For a newer version of a program, change it in `python/versions/` or `harness/setup.sh`. Without its file in `python/versions/`, `install.sh` takes the newest one.

## What truth.json says

It is made from what the scripted model asked for and from what the tools wrote down themselves, and never from the trace.

| Name | Meaning |
|---|---|
| `runs` | the runs in the order in which they began, each with the `calls` that its agent made |
| `asked_as` | the name that the program gives to the tool, if it is another one |
| `order_is_fixed` | false if calls ran at the same time |
| `asked_but_never_ran`, `ran: false` | calls that the program refused, because a value is missing or there is no such tool |
| `calls_of_subagents` | what a helper did, which is no step of the agent itself |
| `ended` | how the run ended, such as `done`, `step limit`, `model error` or `killed` |
| `complete` | false if something ended the program or its run too early |

## Good to know

- The answers of the scripted model are in `python/plays.py` and at the top of `harness/fake_model.py`. `python3 python/check_model.py` tests the server without any program.
- The settings that send data to the makers of the programs are off, and `setup.sh` sends the addresses of their services to the machine itself.
- Claude Code is missing, because it needs an account.
- In smolagents, `model_error` is the run of a program that was stopped: it waits for 100 seconds and more before it asks again.
- CrewAI begins its task again after an error of the model, so the same calls are there three times.
