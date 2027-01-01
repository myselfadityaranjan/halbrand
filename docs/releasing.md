# Releasing Halbrand

This runbook covers cutting a tagged Halbrand release and optionally publishing packages to PyPI,
crates.io, and npm.

## 1. Version Bump & Pre-Release Verification

Before tagging `vX.Y.Z`:

1. Bump the version in `Cargo.toml` (workspace package + internal workspace crate versions),
   `pyproject.toml`, `packages/halbrand-browser/package.json`,
   `packages/halbrand-browser/package-lock.json`, `packages/halbrand-browser/README.md`,
   `README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, and `KNOWN_ISSUES.md`.
2. Refresh `Cargo.lock` and `fuzz/Cargo.lock` with `cargo check --workspace` and
   `cargo check --manifest-path fuzz/Cargo.toml`.
3. Run the full verification gate (locally or on a `boat.dev` Linux x86_64 sandbox):
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
   - `cargo test --workspace`
   - `cargo check -p halbrand-wasm --target wasm32-unknown-unknown`
   - `maturin develop && pytest && mypy python && ruff check python tests scripts`
   - `cd packages/halbrand-browser && npm run build:wasm && npm run build && npm test && npm pack --dry-run`
   - `mkdocs build --strict`
4. Merge the release PR to `main` and wait for GitHub Actions `CI` to pass cleanly.

## 2. Tag & Build GitHub Release Artifacts

Push the annotated tag to GitHub:

<!-- not run: pushes a release tag to origin -->
```sh
git tag -a v0.4.0 -m "Halbrand v0.4.0"
git push origin v0.4.0
```

The `Release` workflow (`.github/workflows/release.yml`) automatically builds and smoke-tests
wheels across all five target platforms (Linux x86_64/aarch64, macOS arm64, Windows x64) plus the
source distribution, and attaches them to a draft GitHub Release. Publish the draft release once
every matrix job is green.

## 3. Publish to Public Registries (Manual & Gated)

Registry publishing is isolated in `.github/workflows/publish-registries.yml` (`workflow_dispatch`
only — never triggered automatically on tag push). Configure the matching GitHub Environments
first:

- **PyPI (`pypi` environment)**: Configure [Trusted Publishing (OIDC)](https://docs.pypi.org/trusted-publishers/)
  on PyPI pointing to this repository and workflow `publish-registries.yml` (no API token needed).
- **crates.io (`crates-io` environment)**: Store a scoped `CARGO_REGISTRY_TOKEN` secret. The
  workflow publishes workspace crates in topological dependency order with a propagation pause
  between crates.
- **npm (`npm` environment)**: Store an `NPM_TOKEN` automation secret for `@halbrand/browser`. The
  workflow rebuilds the WebAssembly package, runs its test suite, and publishes with
  `npm publish --provenance --access public`.

Trigger `.github/workflows/publish-registries.yml` from the GitHub Actions UI with the release tag
(e.g. `v0.4.0`) and check only the registries you intend to publish.
