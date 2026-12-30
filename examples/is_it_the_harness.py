"""From a folder of traces to the answer: is it the agent, or the harness it ran in?

The traces are made up, so the right answers are known. "careful" and "quick" work differently
wherever they run. "twin-a" and "twin-b" have the same habits, but each harness makes one of them
start by running the program.

With traces of your own, one command does the same: halbrand check traces
"""

from __future__ import annotations

import tempfile
from pathlib import Path
from statistics import mean

import halbrand as hb
from halbrand.niniel import write_harness_traces


def main() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        traces = Path(tmp) / "traces"
        print(f"Wrote the traces of {write_harness_traces(traces)} runs.")
        study = hb.Study.from_traces(traces, Path(tmp) / "study.hb")
        report = study.check()

    print(f"Could the harness explain some difference? {report['answer'].upper()}\n")
    print("How often a classifier tells two agents apart after 5 steps, if it learned from")
    print("other tasks in the same harness, and if it learned in the other harness:\n")
    for pair in report["comparisons"]:
        early = next(step for step in pair["steps"] if step["cutoff"] == 5)
        # One number for each of the two harnesses.
        same, other = (mean(e["value"] for e in early[kind]) for kind in ("within", "across"))
        names = " vs ".join(pair["agents"])
        print(f"  {names:18s} same {same:4.0%}  other {other:4.0%}  -> {pair['verdict']}")


if __name__ == "__main__":
    main()
