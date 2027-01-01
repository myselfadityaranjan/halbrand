# How Halbrand is built

Read this page if you want to know whether you can trust Halbrand, or if you want to change it. You do not need it to use Halbrand.

Halbrand is one library in Rust. You can use it in four ways, and all of them run the same code:

- the program `halbrand` in a terminal
- the Python package `halbrand`
- the Rust crate `halbrand`
- the browser package `@halbrand/browser`, which records events and computes features, and has none of the commands

## Where things run

- **Everything runs on your computer.** The program, the Python package and the Rust crate have no code that opens a network connection. The browser package loads its own WebAssembly file, and gives the recorded events only to your own code.
- **Python is a thin layer.** It turns your arguments into Rust values and the answers into Python values. It needs no other Python package. The command `halbrand` of the Python package calls the same Rust code as the program.
- **The browser package** contains the replay and the features as WebAssembly. The recorder around it is written in TypeScript.
- **A study is a folder** with JSON and Parquet files. [Files of a study](data-contract.md) lists them.

The same traces, settings and seed give the same answer each time. Halbrand has its own random numbers for this, which are the same on every computer. The audit stops after a fixed amount of work, so a slow computer gives the same answer as a fast one. A time limit is there only as a last resort.

## What happens to a trace

1. `halbrand-traces` reads the files and keeps the type and order of the actions.
2. `halbrand-bundle` stores them as a study.
3. `halbrand-ithil` replays a run up to a cutoff. It leaves out everything that was not known at that moment.
4. `halbrand-gil` turns the replayed actions into numbers, the features.
5. `halbrand-check` compares agents within a harness and across harnesses, or two versions of an agent.

If you want to train a model that names agents, three more parts follow:

1. `halbrand-westfold` plans the study. It finds missing runs and decides which tasks are for training and which are for the test.
2. `halbrand-estel` runs the audit. It asks what any model could do with these features.
3. `halbrand-hollin` trains the models, decides when they may give a name, and runs the sealed test.

## The crates

| Crate | What it does |
| --- | --- |
| `halbrand` | Every command as one library, the program, and the made-up studies |
| `halbrand-anor` | Settings, records and file formats that all parts share |
| `halbrand-bundle` | Creates, reads, checks and changes `.hb` studies |
| `halbrand-traces` | Reads the traces of agents, and the shell commands in them |
| `halbrand-ithil` | Replays events as they were known at a given moment, holds the events that arrive at a server (`BoundedIngestionQueue`), and converts the times of a device (`to_server_clock`) |
| `halbrand-gil` | Turns events into features |
| `halbrand-check` | The harness check, and the comparison of two versions |
| `halbrand-westfold` | Plans a study and splits its tasks |
| `halbrand-estel` | The audit, and the intervals |
| `halbrand-hollin` | Models, the naming gate, the sealed test, and the continuity of a user |
| `halbrand-math` | Logistic regression, distributions, random numbers and averages |
| `halbrand-py` | The bridge to Python, `halbrand._core` |
| `halbrand-wasm` | The bridge to the browser |
| `halbrand-silvertine` | Benchmarks |

If you use Halbrand from Rust, [depend on `halbrand`](rust.md). It has all the commands of the program. You need `halbrand-check` too if you want to [compare runs that you read yourself](rust.md#compare-runs-that-you-read-yourself).

The Python code is in `python/halbrand`. The browser package is in `packages/halbrand-browser`.

## Rules that the code keeps

- **No unsafe Rust.** The compiler refuses it in every crate. Only the two bridges contain some, which PyO3 and wasm-bindgen generate.
- **No silent overflow.** In the program, the Python package and the browser package, a number that gets too large stops the work. A program of your own that uses the crates [decides that itself](rust.md#add-the-crate).
- **No code in files.** Models are stored as JSON, so opening a study never runs anything from it.
- **All or nothing.** A command stores all its files in one change. If you stop it before that, the study is as it was.
- **Checked when written, checked when read.** Halbrand refuses records that make no sense, and files whose checksum does not fit.

## How it is tested

| Kind of test | What it does | Where |
| --- | --- | --- |
| Unit tests | Try one rule at a time | `crates/*/src`, `crates/*/tests`, `tests/` |
| Property tests | Try a rule on random input, and look for the smallest input that breaks it | `proptest!` in most crates |
| A second version | Compare the replay, the features and the audit with slow versions that follow the rules word by word | `replay_reference.rs`, `view_reference.rs`, `frontier.rs` |
| Other software | Compare the models with scikit-learn, and the audit with an integer program in SciPy | `tests/test_models.py`, `tests/test_solver.py` |
| Expected output | Compare what commands print with stored text | `crates/halbrand/tests/commands` |
| Damage | Change files of a study and of traces. The answer must be a clear error or stay the same. | `damage.rs`, `hostile.rs` |
| Stops | Look at the study at each moment at which a command could be killed | `crates/halbrand/tests/stops.rs` |
| Fuzzing | Change files at random and look for a crash | [`fuzz/`](https://github.com/myselfadityaranjan/halbrand/blob/main/fuzz/README.md) |
| Parity | Python and the browser must give the same text for the same recording, to the last digit | `tests/test_west_gate_parity.py` |
| Browser | Record pages in Chrome, and look at what was recorded and sent | `packages/halbrand-browser/test/browser` |
| Conformance | Put 12 faults into complete studies, each of which must be noticed | [Conformance](conformance.md) |
| Documentation | Run the commands on these pages, and compare what they print. Compare the tables with the code. | `crates/halbrand/tests/pages.rs` |
| Mutation | Break the code on purpose and see whether a test fails | By hand, with [cargo-mutants](https://mutants.rs/) |

GitHub runs these tests for every pull request and once a week. There are three exceptions:

- Fuzzing runs once a week, for 20 minutes per kind of input.
- Mutation tests take hours. Nobody runs them automatically.
- The Rust tests run on Linux. On macOS and Windows, the Python tests run on the finished package, with Python 3.11 and 3.14.

## How often the answers are wrong

Tests show that the code follows its rules. They do not show that the rules give good answers. So we also measure how often an answer is wrong, on made-up agents whose true differences are known and on shuffled real traces:

- [the harness check](method-check.md)
- [the comparison of two versions](method-diff.md)

The programs that measure this are in `crates/halbrand-check/examples`. Their results are in [`studies/`](https://github.com/myselfadityaranjan/halbrand/tree/main/studies), with the commands to repeat them.

Nobody knows how well Halbrand works on other agents and harnesses. All real traces so far come from one public set. [Known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md) lists the other limits.

## How fast it is

We measured this with the traces of 5,000 public runs, 1.1 GB in all, on an Apple M5 Max, with 5 threads:

| Command | Time | Processor time | Most memory |
| --- | --- | --- | --- |
| `halbrand check` on the folder of traces | 6 seconds | 27 seconds | 270 MB |
| `halbrand import` | 2 seconds | 6 seconds | 210 MB |
| `halbrand check` on the imported study | 5 seconds | 22 seconds | 177 MB |

Halbrand uses all cores of the computer. To leave some for other programs, set the environment variable `RAYON_NUM_THREADS`, for example to 5 as here.

Two commands can take minutes if a study has many agents, harnesses or fields:

- **`halbrand check` compares every two agents in every two harnesses.** With 200 tasks and 4 harnesses, 6 agents took about 20 seconds and 12 agents almost 2 minutes. `--agents` and `--harnesses` limit what is compared.
- **`halbrand plan` looks at every two fields of `context.parquet`.** With 10,000 runs, 40 fields took 6 seconds and 195 fields 2 minutes.

To time single parts, such as the replay of 10,000 events, run `cargo bench -p halbrand-silvertine`.

## Where the ideas come from

[Prior art](PRIOR_ART.md) names the papers and programs that Halbrand builds on, and says what Halbrand adds.

## Change something

[CONTRIBUTING.md](https://github.com/myselfadityaranjan/halbrand/blob/main/CONTRIBUTING.md) says how to set up the project and which checks to run.
