"""Hands the development trials of a study to the audit in Rust."""

from __future__ import annotations

import json
from collections import Counter
from collections.abc import Iterable
from typing import Any

from halbrand import _core
from halbrand._bridge import descriptor_for_view
from halbrand.hollin.models import estimators_for_input

_VOCABULARY_VIEWS = {"counts_v1", "counts_bit_v1", "order_v1", "path_v1"}


def uses_vocabulary(view: str) -> bool:
    return descriptor_for_view(view)["name"] in _VOCABULARY_VIEWS


def vocabulary_coverage(
    observations: Iterable[dict[str, Any]], options: dict[str, Any]
) -> dict[str, Any]:
    """Counts recorded events inside and outside the vocabulary; an empty overlap is an error."""
    names = descriptor_for_view("counts_v1", options)["feature_names"]
    vocabulary = [n.removeprefix("count_") for n in names if n.startswith("count_")]
    # A resent or corrected event is still one event.
    events = {(o["trial_id"], o["stream_id"], o["seq"], o["event_kind"]) for o in observations}
    kinds = Counter(kind for *_, kind in events)
    unlisted = Counter({k: n for k, n in kinds.items() if k not in vocabulary})
    if kinds and len(unlisted) == len(kinds):
        seen = ", ".join(k for k in _by_count(kinds)[:12])
        raise ValueError(
            f"the action vocabulary ({', '.join(vocabulary)}) matches none of the recorded "
            f"events ({seen}); list the actions to count under [extract] vocabulary in study.toml"
        )
    return {
        "listed_events": kinds.total() - unlisted.total(),
        "unlisted_events": unlisted.total(),
        "unlisted_kinds": _by_count(unlisted)[:20],
    }


def _by_count(kinds: Counter[str]) -> list[str]:
    return sorted(kinds, key=lambda k: (-kinds[k], k))


def audit_settings(settings: dict[str, Any], **changes: int | None) -> dict[str, Any]:
    """The [audit] settings with some of them changed, checked like the study file."""
    found: dict[str, Any] = json.loads(_core.audit_settings_json(json.dumps(settings), **changes))
    return found


def planned_trial(
    assignment: dict[str, Any], labels: dict[str, str], context: dict[str, dict[str, Any]]
) -> dict[str, Any]:
    """What the audit needs to know about a trial, whatever came of it."""
    tid = assignment["trial_id"]
    recorded = context.get(tid, {})
    return {
        "trial_id": tid,
        "block_id": assignment["block_id"],
        "label": labels.get(tid),
        "runner": recorded.get("runner") or "default",
        "condition": recorded.get("condition") or "default",
        "terminal_status": assignment["terminal_status"],
        "dropped_events": assignment["dropped_events"] or 0,
    }


def view_shows(
    features: dict[str, dict[str, Any]], vocabulary: dict[str, Any] | None
) -> dict[str, Any]:
    fields = ("state", "reason", "exact_key", "input_key")
    trials = {t: {f: item["view"][f] for f in fields} for t, item in features.items()}
    return {"trials": {"trials": trials, "vocabulary": vocabulary}}


def audit_trials(table: dict[str, Any], settings: dict[str, Any]) -> dict[str, Any]:
    kinds = ("feature_vector", "exact_key")
    table = {**table, "estimators": {kind: estimators_for_input(kind) for kind in kinds}}
    report: dict[str, Any] = json.loads(_core.audit_json(json.dumps(table), json.dumps(settings)))
    return report


def audit_text(report: dict[str, Any]) -> str:
    """The report on one screen."""
    return _core.audit_text(json.dumps(report))


def audit_answer(report: dict[str, Any]) -> str:
    """The answer of the report in a sentence or two."""
    return _core.audit_answer(json.dumps(report))


def why_unusable(assignment: dict[str, Any], view: dict[str, Any]) -> str | None:
    """Why a trial can be neither named nor learned from, or None if it can."""
    return _core.why_unusable(
        assignment["terminal_status"],
        assignment["dropped_events"] or 0,
        view["state"],
        view["reason"],
        view["exact_key"],
    )
