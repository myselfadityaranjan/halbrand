"""Writes a study's trials in the form that `calibrate` and the check itself read.

python studies/harness_check/export.py TRACES trials.json
"""

from __future__ import annotations

import json
import sys
import tempfile
from pathlib import Path

import halbrand as hb
from halbrand import study
from halbrand.adapters import import_traces


def main() -> None:
    asked = []
    study.check_trials = lambda trials: (asked.append(trials) or {}, "")
    with tempfile.TemporaryDirectory() as scratch:
        import_traces(Path(sys.argv[1]).expanduser(), out := Path(scratch) / "s.hb")
        hb.Study(out).check()
    Path(sys.argv[2]).write_text(json.dumps(asked[0]))


if __name__ == "__main__":
    main()
