#!/usr/bin/env bash
# Installs the wheel in a folder with each given Python, outside the source tree, and tests it.
# Usage: test_wheel.sh <folder with one wheel> <python>...
set -euo pipefail
wheel=$(ls "$1"/*.whl)
shift
for python in "$@"; do
  work=$(mktemp -d)
  "$python" -m venv "$work/venv"
  bin="$work/venv/bin"
  if [ -d "$work/venv/Scripts" ]; then bin="$work/venv/Scripts"; fi

  # Halbrand needs no other package, so everything has to work before there is one.
  "$bin/python" -m pip install --quiet --disable-pip-version-check "$wheel"
  "$bin/python" .github/scripts/try_every_command.py "$work"
  for example in examples/*.py; do "$bin/python" "$example" > /dev/null; done

  # The tests need pytest, a type checker, and other packages to compare numbers with.
  "$bin/python" -m pip install --quiet --disable-pip-version-check "$wheel[dev]"
  # These tests need the browser build, and run in the main Python job.
  "$bin/python" -m pytest -q --ignore tests/test_west_gate_parity.py
done
