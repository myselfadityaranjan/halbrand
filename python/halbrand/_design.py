"""Checks that a study's design is what study.toml says it is."""

from __future__ import annotations

import json
from collections import Counter, defaultdict
from datetime import UTC, datetime, timedelta
from typing import Any

# What a trial in each role is used for. A group may serve only one of these purposes.
_STAGE = {
    "fit": "development",
    "selection": "development",
    "outsider_dev": "development",
    "calibration": "calibration",
    "outsider_calibration": "calibration",
    "test": "test",
    "outsider_test": "test",
}


def group_trials(
    assignments: list[dict[str, Any]],
    context: dict[str, dict[str, Any]],
    group_by: list[str],
) -> dict[str, str]:
    """Names each trial's group: the trials that must stay together when splitting."""
    if not group_by:
        return {
            a["trial_id"]: context.get(a["trial_id"], {}).get("task_lineage", a["block_id"])
            for a in assignments
        }
    groups = {}
    for a in assignments:
        row = context.get(a["trial_id"], {})
        missing = [field for field in group_by if row.get(field) in (None, "")]
        if missing:
            raise ValueError(
                f"group_by uses {', '.join(missing)}, but trial {a['trial_id']} has no such "
                "value in its context record"
            )
        values = [str(row[field]) for field in group_by]
        # A plain separator could also occur inside a value and merge two groups.
        groups[a["trial_id"]] = values[0] if len(values) == 1 else json.dumps(values)
    return groups


def check_groups_are_not_split(
    assignments: list[dict[str, Any]], roles: dict[str, str], groups: dict[str, str]
) -> None:
    """Catches related trials on both sides of a split, whatever the split table calls them."""
    known: dict[str, set[str]] = defaultdict(set)
    stages: dict[str, set[str]] = defaultdict(set)
    for a in assignments:
        tid = a["trial_id"]
        if tid in roles:
            stages[groups[tid]].add(_STAGE[roles[tid]])
            if a["planned_role"] == "known":
                known[groups[tid]].add(roles[tid])
    for group in sorted(stages):
        crossed = known[group] if len(known[group]) > 1 else stages[group]
        if len(crossed) > 1:
            raise ValueError(
                f"split leakage detected: related trials of group '{group}' are in "
                f"{' and '.join(sorted(crossed))}"
            )


def check_labels_match_candidates(
    assignments: list[dict[str, Any]], labels: dict[str, str], candidates: list[str]
) -> None:
    listed = set(candidates)
    for a in assignments:
        label = labels.get(a["trial_id"])
        if label is None:
            continue
        if a["planned_role"] == "known" and label not in listed:
            raise ValueError(
                f"known trial {a['trial_id']} is labelled '{label}', which is not in candidates; "
                "list it there or plan the trial as an outsider"
            )
        if a["planned_role"] == "outsider" and label in listed:
            raise ValueError(
                f"outsider trial {a['trial_id']} is labelled '{label}', which is in candidates"
            )


def check_factors(vary: list[str], rows: list[dict[str, Any]]) -> dict[str, dict[str, Any]]:
    """Says whether every agent was really seen under every value of each declared factor.

    `rows` are the context records of completed development trials, each with its `candidate`.
    """
    agents = {r["candidate"] for r in rows}
    report = {}
    for name in vary:
        seen: dict[str, set[str]] = defaultdict(set)
        for r in rows:
            if r.get(name) not in (None, ""):
                seen[str(r[name])].add(r["candidate"])
        if not seen:
            status = "not_recorded"
        elif len(seen) == 1:
            status = "constant"
        elif all(found == agents for found in seen.values()):
            status = "crossed"
        else:
            status = "not_crossed"
        report[name] = {
            "status": status,
            "values": len(seen),
            "missing": {v: sorted(agents - found) for v, found in seen.items() if found != agents},
        }
    return report


def factor_warnings(factors: dict[str, dict[str, Any]]) -> list[str]:
    warnings = []
    for name, factor in factors.items():
        if factor["status"] == "not_recorded":
            warnings.append(f"vary lists {name}, but no context record says what it was")
        elif factor["status"] == "constant":
            warnings.append(f"vary lists {name}, but it had one value throughout")
        elif factor["status"] == "not_crossed":
            value, agents = min(factor["missing"].items())
            warnings.append(
                f"{name} is mixed up with the agent: for example, {', '.join(agents)} never ran "
                f"with {name} = {value}"
            )
    return warnings


def label_warnings(labels: list[dict[str, Any]]) -> list[str]:
    """Says how many labels rest on someone's word or a guess."""
    unverified = Counter(r["source"] for r in labels if r["source"] != "verified_lab")
    return [
        f"{count} labels are {source}, not verified: results are only as good as those labels"
        for source, count in sorted(unverified.items())
    ]


def retention_warnings(manifest: dict[str, Any]) -> list[str]:
    days = manifest["retention_days"]
    if manifest["created_at"] is None:
        return [
            f"this study does not say when it was created, so its retention period of {days} days "
            "cannot be checked"
        ]
    age = datetime.now(UTC) - datetime.fromisoformat(manifest["created_at"])
    if age <= timedelta(days=days):
        return []
    return [
        f"this study was created {age.days} days ago and its retention period of {days} days has "
        "ended: delete it, or set a longer retention_days if you may keep it"
    ]
