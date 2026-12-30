#!/usr/bin/env bash
# Runs the commands in the .txt files of this folder and writes down what they print now.
# Add a line such as "$ halbrand check small.jsonl" to a file to have its output written below it.
# Read the changes with git before you commit them.
set -euo pipefail
cd "$(dirname "$0")/../../../.."
HALBRAND_REWRITE=1 cargo test --quiet --package halbrand --test commands every_command
git status --short crates/halbrand/tests/commands
