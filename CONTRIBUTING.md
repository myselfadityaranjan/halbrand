# Contributing

You can help in four ways:

- **Try Halbrand on your own traces.** Most formats were never tried on files from real runs. If one is refused or read wrongly, [open an issue](https://github.com/myselfadityaranjan/halbrand/issues/new/choose).
- **Report a wrong answer.** Made-up data that shows the problem is best. Never post private traces.
- **Improve the documentation.** Tell us where you got lost.
- **Change the code.** The rest of this page is about that. For a large change, open an issue first.

Report a security problem [in private](SECURITY.md).

## Set up the project

You need:

- Rust, the newest stable version, with the target `wasm32-unknown-unknown`
- Python 3.11 or newer (the `python3` that comes with macOS is older)
- Node.js 22.3 or newer, and Chrome for the tests in a browser
- wasm-bindgen-cli 0.2.131, exactly this version

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version 0.2.131
python3 -m venv .venv
source .venv/bin/activate
pip install maturin
maturin develop --extras dev,docs
(cd packages/halbrand-browser && npm ci && npm run build)
```

Run `maturin develop` again after each change of the Rust code, or Python uses the old one. Run `npm run build` again if you changed the replay or the features.

[How Halbrand is built](docs/how-it-is-built.md) says what each crate does.

## Check your change

Run what fits your change first. GitHub runs everything on your pull request.

Rust:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --exclude halbrand-py --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo check --locked -p halbrand --no-default-features
cargo check --locked --manifest-path fuzz/Cargo.toml
```

The browser package:

```sh
cargo check --locked -p halbrand-anor -p halbrand-ithil -p halbrand-gil -p halbrand-traces -p halbrand-wasm --target wasm32-unknown-unknown
(cd packages/halbrand-browser && npm run build && npm test && npm run test:browser)
```

Python and the documentation. Build the browser package before `pytest`, because one test compares the two:

```sh
ruff format --check python tests examples studies fuzz
ruff check python tests examples studies fuzz
mypy
python -m mypy.stubtest halbrand._core
pytest
mkdocs build --strict
```

Some changes need one more step:

| If you changed | Do this |
| --- | --- |
| What a command prints | Run `crates/halbrand/tests/commands/rewrite.sh`, and read the changes with `git diff` before you commit them. |
| How Halbrand reads a file | Let [the fuzzer](fuzz/README.md) try to break it for a minute. |
| A rule of `check` or `diff` | Measure how often it is wrong: [harness check](studies/harness_check/README.md), [versions](studies/diff_check/README.md). |
| Something that must be fast | Compare `cargo bench -p halbrand-silvertine` before and after. |
| Something that users notice | Add a line to [CHANGELOG.md](CHANGELOG.md). |

## Rules for the code

- **Every run counts.** If a run cannot be used, say so and say why. Never leave it out in silence.
- **An unclear answer is an answer.** Report "can't tell" rather than a guess.
- **Test data is made up.** Tests and the studies of `halbrand demo` must not contain anything from real people or private traces.
- **Internal names stay inside.** The crates have names of their own, such as `halbrand-hollin` for the models. [How Halbrand is built](docs/how-it-is-built.md#the-crates) explains them. Users see words such as harness, study and step instead, also in the names of Python modules.

## Rules for the documentation

- Write short sentences in plain English. Many readers are not native speakers.
- Put each fact on one page, and link to it from the others. `tests/test_docs_links.py` follows every link.
- Use the words of the [concepts](docs/concepts.md) for the things that they name.

## Code on the pages of the documentation

Tests run the code in `README.md` and `docs/`, and compare what it prints with the page. So each block needs a mark on the line above it. The mark is a comment that readers do not see:

| Mark | Above | What the test does |
| --- | --- | --- |
| `<!-- run -->` | commands, Rust or Python | It runs the block. |
| `<!-- not run: why -->` | commands, Rust or Python | It does nothing. Write the reason in place of `why`. |
| `<!-- printed -->` | the text below such a block | It compares the text with what the block printed. |
| `<!-- not printed: why -->` | the text below such a block | It does nothing. |

- In a printed text, a line with only `...` stands for any lines that you left out.
- The blocks of a page run from top to bottom in one new folder. The folder contains made-up traces in `traces`, two versions of an agent in `traces-old` and `traces-new`, and the study `study.hb`, which is an import of `traces`.
- A JSON or TOML block with a title, such as ` ```toml title="tools.toml" `, is written into the folder under that name.
- Python blocks share their variables. Each Rust block stands alone, and can go without `fn main()` if it is short. It can use the crates `halbrand` and `serde_json`.
- Only `halbrand` can be run as a command, and it must not end with exit code 2.
- JavaScript on these pages is not run. Mark it as not run. The tests of the browser package run the examples of its own README.

Commands and Rust are run by `crates/halbrand/tests/pages.rs`, and Python by `tests/test_docs_python.py`:

```sh
cargo test -p halbrand --test pages
pytest tests/test_docs_python.py
```

If the output of a command changes, the test fails and shows what is printed now. Correct the page then.

Some tables repeat what the code says, such as those in `commands.md`, `settings.md`, `reports.md`, `features.md`, `data-contract.md` and `opentelemetry.md`. Tests compare them with the code. If you add an option, a setting, a field or a reason to refuse a trace, the test tells you which row is missing.

## Make a release

The workflow `Release` builds and tests the wheels for Linux (x86_64 and arm64), macOS and Windows, and the source package.

1. Put the new version into these files:
   - `pyproject.toml`
   - `Cargo.toml`, once for the workspace and once for each crate under `[workspace.dependencies]`
   - `packages/halbrand-browser/package.json`, and the name of the package file in the `README.md` next to it
   - `KNOWN_ISSUES.md`, in the first sentence. Go through the page too, and change the date there.
   - `CHANGELOG.md`, in the first heading, with the date of the release
2. Write the version into the lock files. Nothing else should change in them:

   ```sh
   cargo update --workspace
   cargo update --workspace --manifest-path fuzz/Cargo.toml
   (cd packages/halbrand-browser && npm install --package-lock-only)
   ```

3. Run `maturin develop` and `pytest tests/test_packaging.py`. The test names every place that you forgot.
4. Merge this to `main`.
5. Push a tag with the version, such as `v0.3.0`. The workflow puts the tested files on a draft of a GitHub release.
6. Read the draft, add the notes and publish it.

Do not upload packages that you built on your own computer. They contain the names of your folders.

Publishing to PyPI is switched off. To switch it on, someone with access does this once:

1. On PyPI, add a [trusted publisher](https://docs.pypi.org/trusted-publishers/creating-a-project-through-oidc/) for the project `halbrand`, with the workflow `release.yml` and the environment `pypi`. This needs no password or token on GitHub.
2. On GitHub, create the environment `pypi` and require an approval for it. Then set the repository variable `PUBLISH_TO_PYPI` to `true`.
