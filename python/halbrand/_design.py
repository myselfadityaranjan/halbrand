"""Hands a study's tables to Rust, which plans the study and judges its design."""

from __future__ import annotations

import json
from collections.abc import Iterable, Sequence
from datetime import UTC, datetime
from typing import Any

from halbrand import _core
from halbrand.storage import RunBundle


def plan_study(bundle: RunBundle) -> dict[str, Any]:
    """Stores the report and the splits. If the study cannot be planned, nothing is stored."""
    plan = json.loads(_core.plan_study_json(_tables(bundle, incomplete=bundle.check_trials())))
    report: dict[str, Any] = plan["report"]
    bundle.write_report("plan.json", report, sources=plan["trials"])
    # Splits are final, so they come last: until here, any failure leaves the study as it was.
    if plan["splits"] is not None:
        bundle.write_splits(plan["splits"], made_with=plan["made_with"])
    return report


def plan_as_text(report: dict[str, Any]) -> str:
    return _core.plan_text(json.dumps(report))


def check_splits(bundle: RunBundle) -> dict[str, Any]:
    """Plans the study as its tables are now, without storing anything or placing any trial.

    Refuses splits that miss a trial, or that no longer fit the tables. Returns the `report` and
    the `trials` that it is about.
    """
    tables = _tables(bundle, incomplete=bundle.check_trials())
    plan: dict[str, Any] = json.loads(_core.check_splits_json(tables))
    return plan


def check_tables(bundle: RunBundle) -> None:
    """Refuses labels that contradict the candidates, and splits that no longer fit the tables."""
    _core.check_tables_json(_tables(bundle))


def group_trials(
    assignments: list[dict[str, Any]],
    context: dict[str, dict[str, Any]],
    group_by: list[str],
) -> dict[str, str]:
    """Names each trial's group: the trials that must stay together when splitting."""
    trials = [(a["trial_id"], a["block_id"]) for a in assignments]
    rows = (context[trial] for trial, _ in trials if trial in context)
    return _core.group_trials_json(trials, json.dumps(_as_text(rows)), group_by)


def _as_text(context: Iterable[dict[str, Any]]) -> dict[str, dict[str, str | None]]:
    return {
        row["trial_id"]: {
            field: None if value is None else str(value) for field, value in row.items()
        }
        for row in context
    }


def _tables(bundle: RunBundle, *, incomplete: Sequence[str] = ()) -> str:
    cfg = bundle.read_study_config()
    manifest = bundle.read_manifest()
    created = manifest["created_at"]
    age = datetime.now(UTC) - datetime.fromisoformat(created) if created else None
    return json.dumps(
        {
            "settings": {
                "candidates": cfg["candidates"],
                "vary": cfg["vary"],
                "group_by": cfg["group_by"],
                "seed": cfg["seed"],
                "outside_candidate_test": cfg["outside_candidate_test"],
            },
            "trials": bundle.read_assignments(),
            "withdrawn": sorted(bundle.withdrawn_trials()),
            "context": _as_text(bundle.read_context()),
            "labels": bundle.read_labels(),
            "splits": bundle.read_splits(),
            "splits_made_with": manifest["splits_made_with"],
            "test_opened": bool(manifest["test_set_openings"]),
            "checked_before_split": bool(manifest.get("checked_before_split")),
            "incomplete": list(incomplete),
            "retention": {
                "days": manifest["retention_days"],
                "age_s": age.total_seconds() if age is not None else None,
            },
        }
    )
