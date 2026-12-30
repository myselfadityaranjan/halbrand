# Contributing to Halbrand

Thank you for your interest in contributing to Halbrand.

## Development Setup

1. Install Rust (`stable` + `wasm32-unknown-unknown` target), Python 3.11+, Node 22+, and `wasm-bindgen-cli`.
2. Create a Python 3.11+ virtual environment (the `python3` that comes with macOS is 3.9) and install development dependencies:
   ```sh
   python3 -m venv .venv
   source .venv/bin/activate
   pip install -e ".[dev,docs]"
   maturin develop
   ```
3. Run the verification suite before opening a pull request:
   ```sh
   cargo test --workspace --exclude halbrand-py --locked
   cargo check -p halbrand-anor -p halbrand-ithil -p halbrand-gil -p halbrand-wasm --target wasm32-unknown-unknown
   (cd packages/halbrand-browser && npm ci && npm run build && npm test)
   ruff check python tests examples
   pytest -v
   mkdocs build --strict
   ```

## Design Principles

- **Test feasibility before scaling model complexity.** Any new attribution view or estimator must preserve full assignment denominators and explicit silence states (`abstain`, `insufficient`, `unsupported`, `degraded`).
- **Keep public APIs strictly scientific.** Internal crate/module names follow the repository's naming map; public SDK, CLI, and report schemas stay domain-neutral.
- **No raw personal telemetry in fixtures.** Every fixture under `tests/` and `python/halbrand/niniel/` must be synthetic and content-free.
