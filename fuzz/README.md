# Fuzzing

Halbrand reads files that other programs wrote and studies that other people send. None of them may crash it. These targets change such files at random, millions of times, and look for one that does.

| Target | Input | Also checked |
| --- | --- | --- |
| `trace` | A trace in any supported format | The same file always gives the same runs |
| `command` | A shell command of an agent | The same command always means the same |
| `events` | Recorded events and a request for features | No number is infinite or missing, and the order of the events does not matter |
| `settings` | `study.toml` | |
| `model` | The file of a trained model | A model stays the same when it is stored and read again |
| `study` | A study with one file replaced, and a checksum that fits | |

You need [cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html), on Linux or macOS. Run this in the root of the repository:

```bash
cargo install cargo-fuzz --version 0.13.2 --locked
python3 fuzz/seeds.py
RUSTC_BOOTSTRAP=1 cargo fuzz run --sanitizer none trace -- -max_total_time=60
```

`seeds.py` collects the inputs to start from. `RUSTC_BOOTSTRAP` lets the stable compiler use a flag that only fuzzing needs. The sanitizer looks for mistakes in unsafe code, and the crates of Halbrand have none, so leaving it out only makes everything faster.

If a target finds something, it writes the input to `fuzz/artifacts/`. Fix the cause, and add a small test with that input to the crate it belongs to. A workflow runs all targets once a week.
