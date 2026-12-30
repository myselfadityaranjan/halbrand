"""Breaks test results down by recording condition, so a shift cannot hide in the average."""

from __future__ import annotations

from collections import defaultdict
from typing import Any

# Names that belong to one trial or task, or that say how evidence was stored.
_NOT_CONDITIONS = {"trial_id", "task_lineage", "source_granularity"}
_MOST_VALUES = 20


def score_by_condition(
    known: list[dict[str, Any]],
    outsiders: list[dict[str, Any]],
    context: dict[str, dict[str, Any]],
    trained_on: list[str],
) -> dict[str, dict[str, Any]]:
    """Counts results for every value of each context field that differs between test trials."""
    rows = [(r, False) for r in known] + [(r, True) for r in outsiders]
    fields = {f for r, _ in rows for f in context.get(r["trial_id"], {})} - _NOT_CONDITIONS
    report: dict[str, dict[str, Any]] = {}
    for field in sorted(fields):
        by_value: dict[str, list[tuple[dict[str, Any], bool]]] = defaultdict(list)
        for r, is_outsider in rows:
            by_value[_value(context, r["trial_id"], field)].append((r, is_outsider))
        if not 2 <= len(by_value) <= _MOST_VALUES:
            continue
        familiar = {_value(context, tid, field) for tid in trained_on}
        report[field] = {
            value: _count(found, seen_in_training=value in familiar)
            for value, found in sorted(by_value.items())
        }
    return report


def _value(context: dict[str, dict[str, Any]], trial_id: str, field: str) -> str:
    value = context.get(trial_id, {}).get(field)
    return "" if value is None else str(value)


def _count(found: list[tuple[dict[str, Any], bool]], *, seen_in_training: bool) -> dict[str, Any]:
    known = [r for r, is_outsider in found if not is_outsider]
    outsiders = [r for r, is_outsider in found if is_outsider]
    named = [r for r in known if r["state"] == "issued"]
    correct = sum(r["pred_label"] == r["true_label"] for r in named)
    return {
        "seen_in_training": seen_in_training,
        "groups": len({r["group_id"] for r, _ in found}),
        "known": {
            "assigned": len(known),
            "correct": correct,
            "wrong": len(named) - correct,
            "silent": len(known) - len(named),
        },
        "outsiders": {
            "assigned": len(outsiders),
            "named": sum(r["state"] == "issued" for r in outsiders),
        },
    }


def unfamiliar_lines(slices: dict[str, dict[str, Any]]) -> list[str]:
    """One report line for each condition the model was never trained on."""
    return [
        f"  - On `{field} = {value}`, never seen in training: {s['known']['correct']} of "
        f"{s['known']['assigned']} correct, {s['known']['wrong']} wrong, "
        f"{s['known']['silent']} not named"
        for field, values in slices.items()
        for value, s in values.items()
        if not s["seen_in_training"] and s["known"]["assigned"]
    ]
