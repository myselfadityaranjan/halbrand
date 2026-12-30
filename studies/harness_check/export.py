"""Writes the runs of an import in the form that `calibrate` and the check itself read.

python studies/harness_check/export.py TRACES trials.json
"""

from __future__ import annotations

import json
import sys
import tempfile
from collections import defaultdict
from pathlib import Path
from typing import Any

import halbrand as hb


def trials_of(bundle: hb.RunBundle) -> dict[str, Any]:
    """Every recorded run of an import, and what to ask about them."""
    study = bundle.read_study_config()
    contexts = {row["trial_id"]: row for row in bundle.read_context()}
    agents = {row["trial_id"]: row["target"] for row in bundle.read_labels()}
    outcomes = {row["trial_id"]: row for row in bundle.read_outcomes()}
    has_scores = any(row["score"] is not None for row in outcomes.values())
    events = defaultdict(list)
    for event in bundle.read_observations():
        events[event["trial_id"]].append(event)

    def trial(plan: dict[str, Any]) -> dict[str, Any]:
        name = plan["trial_id"]
        context, outcome = contexts[name], outcomes.get(name, {})
        score = outcome.get("score" if has_scores else "solved")
        return {
            "trial_id": name,
            "agent": agents[name],
            "harness": context["runner"],
            "harness_version": context.get("harness_version"),
            "task": json.dumps([plan["block_id"], context["condition"]]),
            "group": context["task_lineage"],
            "completed": plan["terminal_status"] == "completed" and not plan["dropped_events"],
            "score": None if score is None else float(score),
            "source_granularity": context["source_granularity"],
            "observations": events[name],
        }

    unit = "steps" if study["cutoffs_steps"] else "ms"
    planned = bundle.read_assignments()
    return {
        "agents": study["candidates"],
        "views": study["views"],
        "cutoffs": study[f"cutoffs_{unit}"],
        "unit": unit,
        "extract": study["extract"],
        "trials": [trial(plan) for plan in planned if plan["trial_id"] in agents],
        "seed": study["seed"],
    }


def main() -> None:
    with tempfile.TemporaryDirectory() as scratch:
        study = Path(scratch) / "study.hb"
        hb.import_traces(Path(sys.argv[1]).expanduser(), study)
        trials = trials_of(hb.RunBundle(study))
    Path(sys.argv[2]).write_text(json.dumps(trials))


if __name__ == "__main__":
    main()
