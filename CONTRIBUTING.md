# Contributing to Halbrand

Thank you for your interest in contributing to Halbrand.

## Development Setup

1. Install Rust (`stable` + `wasm32-unknown-unknown` target), Python 3.11+, Node 22+, and `wasm-bindgen-cli`.
2. Create a Python 3.11+ virtual environment (the `python3` that comes with macOS is 3.9) and install development dependencies:
   ```sh
   python3 -m venv .venv
   source .venv/bin/activate
   pip install maturin
   maturin develop --extras dev,docs
   ```
3. Run the verification suite before opening a pull request:
   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   cargo test --workspace --exclude halbrand-py --locked
   RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
   cargo check -p halbrand-anor -p halbrand-ithil -p halbrand-gil -p halbrand-traces -p halbrand-wasm --target wasm32-unknown-unknown
   (cd packages/halbrand-browser && npm ci && npm run build && npm test)
   ruff format --check python tests examples studies fuzz
   ruff check python tests examples studies fuzz
   mypy
   python -m mypy.stubtest halbrand._core
   pytest -v
   mkdocs build --strict
   ```
4. If you changed how Halbrand reads a file, let [the fuzzer](fuzz/README.md) try to break it for a minute.

## Code on the pages of the documentation

Tests run the code in `README.md` and `docs/`, and compare what it prints with the page. So each block needs a mark on the line above it. The mark is a comment that readers do not see:

| Mark | Above | What the test does |
| --- | --- | --- |
| `<!-- run -->` | commands, Rust or Python | It runs the block. |
| `<!-- not run: why -->` | commands, Rust or Python | It does nothing. Write the reason in place of `why`. |
| `<!-- printed -->` | the text below such a block | It compares the text with what the block printed. |
| `<!-- not printed: why -->` | the text below such a block | It does nothing. |

- In a printed text, a line with only `...` stands for any lines that you left out.
- The blocks of a page run from top to bottom in one new folder. The folder holds made-up traces in `traces`, two versions of an agent in `traces-old` and `traces-new`, and the study `study.hb`, which is an import of `traces`.
- A JSON or TOML block with a title, such as ` ```toml title="tools.toml" `, is written into the folder under that name.
- Python blocks share their variables. Each Rust block stands alone, and can go without `fn main()` if it is short. It can use the crates `halbrand` and `serde_json`.
- Only `halbrand` can be run as a command, and it must not end with exit code 2.
- No test runs JavaScript. Mark it as not run.

Commands and Rust are run by `crates/halbrand/tests/pages.rs`, and Python by `tests/test_docs_python.py`:

```sh
cargo test -p halbrand --test pages
pytest tests/test_docs_python.py
```

If the output of a command changes, the test fails and shows what is printed now. Correct the page then.

Some tables repeat what the code says, such as those in `commands.md`, `settings.md`, `reports.md`, `features.md` and `data-contract.md`. Tests compare them with the code. If you add an option, a setting or a field, the test tells you which row is missing.

## Releasing

The `Release` workflow builds one wheel each for Linux (x86_64 and arm64), macOS and Windows, plus the source package. It tests each of them before anything is published. The wheels work on Python 3.11 and every later version.

1. Set the same new version in `pyproject.toml`, `Cargo.toml` (for the workspace and for each of its crates under `[workspace.dependencies]`) and `packages/halbrand-browser/package.json`, add the date in `CHANGELOG.md`, and merge that to `main`.
2. Push a tag with that version, such as `v0.3.0`. The workflow puts the tested files on a draft GitHub release.
3. Read the draft, add the notes and publish it.

Publishing to PyPI is switched off until someone with access has done this once:

1. On PyPI, add a [trusted publisher](https://docs.pypi.org/trusted-publishers/creating-a-project-through-oidc/) for the project `halbrand`, with the workflow `release.yml` and the environment `pypi`. No password or token is stored on GitHub.
2. On GitHub, create the environment `pypi` and require an approval for it. Then set the repository variable `PUBLISH_TO_PYPI` to `true`.

Do not upload packages built on your own machine. Wheels record the folders they were built in.

## Design Principles

- **Test feasibility before scaling model complexity.** Any new attribution view or estimator must preserve full assignment denominators and explicit silence states (`abstain`, `insufficient`, `unsupported`, `degraded`).
- **Keep public APIs strictly scientific.** Internal crate/module names follow the repository's naming map; public SDK, CLI, and report schemas stay domain-neutral.
- **No raw personal telemetry in fixtures.** Every fixture under `tests/` and `python/halbrand/niniel/` must be synthetic and content-free.
