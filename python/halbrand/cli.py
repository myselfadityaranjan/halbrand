"""The command `halbrand`. All of it is in Rust, and this only passes the arguments on."""

from __future__ import annotations

import sys
from collections.abc import Sequence

from halbrand import _core


def main(argv: Sequence[str] | None = None) -> int:
    """Runs one command and returns its exit code. `argv` is `sys.argv[1:]` unless you give it."""
    return _core.cli(sys.argv[1:] if argv is None else argv)
