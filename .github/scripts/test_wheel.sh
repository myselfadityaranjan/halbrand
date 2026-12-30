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
  "$bin/python" -m pip install --quiet --disable-pip-version-check "$wheel" pytest
  "$bin/python" -c "import sys, halbrand; print(sys.version, halbrand.__file__); assert 'site-packages' in halbrand.__file__"
  "$bin/halbrand" demo --out "$work/demo.hb" > /dev/null
  "$bin/halbrand" audit "$work/demo.hb" --json > /dev/null
  # This test needs the browser build, and runs in the main Python job.
  "$bin/python" -m pytest -q --deselect tests/test_west_gate_parity.py::test_west_gate_python_and_wasm_hosts_are_bit_identical
done
