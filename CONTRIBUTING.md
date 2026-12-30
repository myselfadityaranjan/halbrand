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
   (cd packages/halbrand-browser && npm ci && npm run build && npm test && npm run test:browser)
   ruff format --check python tests examples studies fuzz
   ruff check python tests examples studies fuzz
   mypy
   python -m mypy.stubtest halbrand._core
   pytest -v
   mkdocs build --strict
   ```
4. If you changed how Halbrand reads a file, let [the fuzzer](fuzz/README.md) try to break it for a minute.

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
