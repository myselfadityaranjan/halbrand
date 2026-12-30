"""Builds the development table that the feasibility audit solves, and reads the result."""

from __future__ import annotations

from collections import Counter, defaultdict
from collections.abc import Iterable
from typing import Any

from halbrand._bridge import (
    descriptor_for_view,
    empirical_ceiling,
    zero_budget_intersection,
)
from halbrand._solver import solve_frontier
from halbrand.hollin import estimators_for_input

# What a model reads: the numeric vector, or the readable key itself.
FEATURE_VECTOR = "feature_vector"
EXACT_KEY = "exact_key"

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


class DevelopmentTable:
    """Assigned development trials, before any view decides which of them have evidence."""

    def __init__(
        self,
        known: list[dict[str, Any]],
        outsiders: list[dict[str, Any]],
        labels: dict[str, str],
        context: dict[str, dict[str, Any]],
        candidates: list[str],
    ) -> None:
        self.known = known
        self.outsiders = outsiders
        self.labels = labels
        self.runner = {a["trial_id"]: _factor(context, a, "runner") for a in known}
        self.blocks = sorted({a["block_id"] for a in known})
        self._unassigned = self._find_unassigned_slots(context, candidates)

    def _find_unassigned_slots(
        self, context: dict[str, dict[str, Any]], candidates: list[str]
    ) -> dict[str, list[str]]:
        slots: dict[str, set[tuple[str, str, str]]] = defaultdict(set)
        for a in self.known:
            if a["trial_id"] in self.labels:
                cell = (self.runner[a["trial_id"]], _factor(context, a, "condition"))
                slots[a["block_id"]].add((self.labels[a["trial_id"]], *cell))
        cells = {(runner, cond) for found in slots.values() for _, runner, cond in found}
        runners = sorted({r for r, _ in cells})
        conditions = sorted({c for _, c in cells})
        return {
            block: [
                f"slot_not_assigned:{cand}/{runner}/{cond}"
                for cand in candidates
                for runner in runners
                for cond in conditions
                if (cand, runner, cond) not in slots[block]
            ]
            for block in self.blocks
        }

    def assess(
        self,
        features: dict[str, dict[str, Any]],
        *,
        target: int,
        max_known_errors: int,
        width_cap: int,
        time_limit_s: float,
    ) -> dict[str, Any]:
        """Solves one view and cutoff for each kind of model input."""
        solver = {
            "first_target": target,
            "max_known_errors": max_known_errors,
            "enum_width_limit": width_cap,
            "time_limit_s": time_limit_s,
        }
        views = {tid: item["view"] for tid, item in features.items()}
        problems = {
            a["trial_id"]: why_unusable(a, views[a["trial_id"]])
            for a in self.known + self.outsiders
        }
        incomplete: dict[str, list[str]] = {}
        for block in self.blocks:
            reasons = list(self._unassigned[block])
            for a in self.known:
                if a["block_id"] == block:
                    tid = a["trial_id"]
                    why = problems[tid] or (None if tid in self.labels else "no_label")
                    if why:
                        reasons.append(f"{why}:{tid}")
            if reasons:
                incomplete[block] = reasons

        usable = [
            a for a in self.known if a["trial_id"] in self.labels and not problems[a["trial_id"]]
        ]
        solved: dict[str, dict[str, Any]] = {}
        for kind, field in ((EXACT_KEY, "exact_key"), (FEATURE_VECTOR, "input_key")):
            keys = {
                tid: None if problems[tid] else view[field] for tid, view in views.items()
            }
            if kind == FEATURE_VECTOR and _same_partition(solved[EXACT_KEY]["keys"], keys):
                # Same problem, so only the names of the keys in the answer change.
                names = {str(k): keys[t] for t, k in solved[EXACT_KEY]["keys"].items()}
                solved[kind] = {
                    "keys": keys,
                    "report": _rename_keys(solved[EXACT_KEY]["report"], names),
                }
                continue
            solved[kind] = {
                "keys": keys,
                "report": self._solve(usable, keys, sorted(incomplete), solver),
            }

        return {
            "status": "assessed",
            **solved[EXACT_KEY]["report"],
            FEATURE_VECTOR: solved[FEATURE_VECTOR]["report"],
            "evidence": {
                "blocks": len(self.blocks),
                "incomplete_blocks": incomplete,
                "known_assigned": len(self.known),
                "known_usable": len(usable),
                "outsiders_assigned": len(self.outsiders),
                "outsiders_usable": sum(not problems[a["trial_id"]] for a in self.outsiders),
            },
        }

    def _solve(
        self,
        usable: list[dict[str, Any]],
        keys: dict[str, str | None],
        incomplete: list[str],
        solver: dict[str, Any],
    ) -> dict[str, Any]:
        groups: dict[str, list[tuple[str, str]]] = {block: [] for block in self.blocks}
        rows: list[tuple[str, str]] = []
        for a in usable:
            row = (str(keys[a["trial_id"]]), self.labels[a["trial_id"]])
            groups[a["block_id"]].append(row)
            rows.append(row)
        if not groups:
            return {
                "ceiling": None,
                "frontier": None,
                "zero_budget_intersection": None,
                "safe_by_runner": {},
            }

        outsider_keys = {a["trial_id"]: keys[a["trial_id"]] for a in self.outsiders}
        nameable = {tid: key for tid, key in outsider_keys.items() if key is not None}
        zero = zero_budget_intersection(groups, nameable, incomplete_groups=incomplete)
        frontier = None
        if outsider_keys:
            frontier = solve_frontier(
                groups, outsider_keys, incomplete_groups=incomplete, **solver
            )
            # One worked example is enough; repeating it for every target would swamp the report.
            for point in frontier["curve"]:
                if point["target"] != solver["first_target"]:
                    for detail in ("groups_met", "outside_rows_named", "required_keys"):
                        del point[detail]
        return {
            "ceiling": empirical_ceiling(rows) if rows else None,
            "frontier": frontier,
            "zero_budget_intersection": zero,
            "safe_by_runner": self._safe_by_runner(keys, set(zero["safe_keys"])),
        }

    def _safe_by_runner(
        self, keys: dict[str, str | None], safe_keys: set[str]
    ) -> dict[str, list[str]]:
        safe: dict[str, list[str]] = {}
        for runner in sorted(set(self.runner.values())):
            rows: dict[str, list[bool]] = defaultdict(list)
            for a in self.known:
                if self.runner[a["trial_id"]] == runner:
                    rows[a["block_id"]].append(keys[a["trial_id"]] in safe_keys)
            safe[runner] = sorted(block for block, ok in rows.items() if all(ok))
        return safe


def recommend(
    views: dict[str, dict[str, Any]],
    *,
    target: int,
    budget: int,
    max_known_errors: int,
    has_outsiders: bool,
) -> dict[str, Any]:
    """Picks the first view that meets the request, preferring one that vector models can use."""
    request = {"target": target, "budget": budget, "max_known_errors": max_known_errors}
    assessed = {name: v for name, v in views.items() if v["status"] == "assessed"}
    if not assessed:
        return {"status": "unsupported", **request}

    unresolved: list[str] = []
    not_assessed: list[str] = []
    for kind in (FEATURE_VECTOR, EXACT_KEY):
        for name, view in assessed.items():
            report = view[FEATURE_VECTOR] if kind == FEATURE_VECTOR else view
            zero, frontier = report["zero_budget_intersection"], report["frontier"]
            if zero is None:
                continue
            zero_cost = len(zero["safe_groups"]) >= target
            if not has_outsiders:
                if zero_cost and name not in not_assessed:
                    not_assessed.append(name)
                continue
            curve = frontier["curve"]
            point = curve[target] if target < len(curve) else None
            if point is None or point["status"] == "impossible":
                continue
            # An unproved minimum can still settle the question through its proven range.
            minimum = point["minimum"]
            at_most = 0 if zero_cost else point["at_most"] if minimum is None else minimum
            if at_most is not None and at_most <= budget:
                return {
                    "status": "test_on_fresh_data",
                    "view": name,
                    "input": kind,
                    "estimators": estimators_for_input(kind),
                    "minimum": at_most if zero_cost else minimum,
                    "at_most": at_most,
                    **request,
                }
            if minimum is None and point["at_least"] <= budget and name not in unresolved:
                unresolved.append(name)
    if not_assessed:
        return {"status": "outsiders_not_assessed", "views": not_assessed, **request}
    if unresolved:
        return {"status": "unresolved", "views": unresolved, **request}
    return {"status": "no_listed_view_passes", **request}


def _factor(context: dict[str, dict[str, Any]], assignment: dict[str, Any], name: str) -> str:
    return context.get(assignment["trial_id"], {}).get(name) or "default"


def why_unusable(assignment: dict[str, Any], view: dict[str, Any]) -> str | None:
    """Why a trial can be neither named nor learned from, or None if it can."""
    if assignment["terminal_status"] != "completed":
        return str(assignment["terminal_status"])
    if assignment["dropped_events"]:
        return f"dropped_{assignment['dropped_events']}_events"
    if view["state"] != "issued" or view["exact_key"] is None:
        return str(view["reason"] or view["state"])
    return None


def _same_partition(a: dict[str, str | None], b: dict[str, str | None]) -> bool:
    pairs = {(a[t], b[t]) for t in a}
    return len(pairs) == len(set(a.values())) == len(set(b.values()))


def _rename_keys(report: Any, names: dict[str, str | None]) -> Any:
    if isinstance(report, dict):
        return {
            field: sorted(str(names[key]) for key in value)
            if field in ("safe_keys", "conflicting_keys", "required_keys")
            else _rename_keys(value, names)
            for field, value in report.items()
        }
    if isinstance(report, list):
        return [_rename_keys(item, names) for item in report]
    return report
