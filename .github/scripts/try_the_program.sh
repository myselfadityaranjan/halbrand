#!/usr/bin/env bash
# Runs the main commands of an installed halbrand program, without any Python.
# Usage: try_the_program.sh <new folder for its files>
set -euo pipefail

files="$(cd "$(dirname "$0")/../../crates/halbrand/tests/commands/files" && pwd)"
mkdir "$1"
cd "$1"

# Usage: expect <exit code> <words of the command>
expect() {
  local found=0
  halbrand "${@:2}" || found=$?
  if [ "$found" != "$1" ]; then
    echo "halbrand ${*:2} ended with $found, not $1"
    exit 1
  fi
}

expect 0 import "$files/small.jsonl" --out small.hb
expect 4 check "$files/small.jsonl"
expect 4 check small.hb
expect 0 plan small.hb
expect 3 diff "$files/old.jsonl" "$files/new.jsonl"
expect 0 diff "$files/new.jsonl" "$files/old.jsonl"
expect 2 check nothing-here

if command -v ldd > /dev/null && ldd "$(command -v halbrand)" | grep -i python; then
  echo "the program needs Python"
  exit 1
fi
