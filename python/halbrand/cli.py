"""The command `halbrand`. All of it is in Rust, and this only passes the arguments on."""

from __future__ import annotations

import signal
import sys
from collections.abc import Sequence

from halbrand import _core


def main(argv: Sequence[str] | None = None) -> int:
    """Runs one command and returns its exit code. `argv` is `sys.argv[1:]` unless you give it.

    What the command prints goes to the output of the process, and not through `sys.stdout`.
    """
    return _core.cli(sys.argv[1:] if argv is None else argv)


def program() -> int:
    """Runs the command that this process was started for."""
    # They act on the command while it runs. After that, they must not change how it ended.
    for late in (signal.SIGINT, signal.SIGTERM):
        signal.signal(late, signal.SIG_IGN)
    return main()
