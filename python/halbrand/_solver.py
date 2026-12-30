"""Exact feasibility frontier for studies too large for the enumeration in `halbrand-estel`."""

from __future__ import annotations

import math
import time
from collections import Counter, defaultdict
from collections.abc import Iterable, Mapping
from typing import Any

import numpy as np
from scipy.optimize import LinearConstraint, milp
from scipy.sparse import coo_array

from halbrand._bridge import compute_frontier

Groups = Mapping[str, list[tuple[str, str]]]


def solve_frontier(
    groups: Groups,
    outsiders: Mapping[str, str | None],
    *,
    incomplete_groups: Iterable[str] = (),
    max_known_errors: int = 0,
    first_target: int | None = None,
    enum_width_limit: int = 16,
    time_limit_s: float = 10.0,
) -> dict[str, Any]:
    """Fewest outsiders any rule must name to complete each number of groups.

    A rule maps each key to one label or to silence. It completes a group by labelling every row
    correctly, and may give at most `max_known_errors` known rows a wrong label.

    Small tables are enumerated in Rust. Larger ones are solved as integer programs, starting with
    `first_target`. When time runs out, points that were not proved are `unresolved` and carry the
    range that was (`at_least`, `at_most`).
    """
    incomplete = sorted(set(incomplete_groups))
    if max_known_errors < 0:
        raise ValueError(f"max_known_errors cannot be negative (got {max_known_errors})")
    if max_known_errors == 0:
        report = compute_frontier(
            dict(groups),
            outsiders,
            incomplete_groups=incomplete,
            enum_width_limit=enum_width_limit,
            allow_branch_and_bound=False,
        )
        if report["status"] == "exact":
            for point in report["curve"]:
                point["known_errors"] = None if point["minimum"] is None else 0
            return {**report, "max_known_errors": 0}
    table = _Table(groups, outsiders, incomplete, max_known_errors)
    curve = table.solve_curve(first_target, time.monotonic() + time_limit_s)
    solved = all(p["status"] != "unresolved" for p in curve)
    return {
        "status": "exact" if solved else "unresolved",
        "method": "integer_program",
        "reason": None if solved else "time_limit",
        "width": min(len(table.members), len({key for key, _ in table.names})),
        "subsets_examined": 0,
        "groups": len(groups),
        "negative_rows": len(outsiders),
        "conflicting_keys": sorted(k for k, seen in table.labels.items() if len(seen) > 1),
        "blocked_groups": sorted(set(groups) - set(table.members) - set(incomplete)),
        "incomplete_groups": incomplete,
        "max_known_errors": max_known_errors,
        "curve": curve,
    }


class _Table:
    """One integer program, re-solved for each number of completed groups.

    Variables: one per (key, label) a rule might use, then one per group that could be completed.
    """

    def __init__(
        self,
        groups: Groups,
        outsiders: Mapping[str, str | None],
        incomplete: list[str],
        max_known_errors: int,
    ) -> None:
        self.max_known_errors = max_known_errors
        self.n_groups = len(groups)
        self.outsiders = {row: key for row, key in outsiders.items() if key is not None}
        self.burden = Counter(self.outsiders.values())
        self.labels: dict[str, Counter[str]] = defaultdict(Counter)
        for rows in groups.values():
            for key, label in rows:
                self.labels[key][label] += 1

        self.members: dict[str, set[tuple[str, str]]] = {}
        for name, rows in groups.items():
            names = set(rows)
            consistent = len({key for key, _ in names}) == len(names)
            if name not in incomplete and consistent and self.errors(names) <= max_known_errors:
                self.members[name] = names
        self.names = sorted(set().union(*self.members.values())) if self.members else []
        if self.members:
            self._build()

    def errors(self, names: Iterable[tuple[str, str]]) -> int:
        """Known rows that these names would get wrong."""
        return sum(self.labels[key].total() - self.labels[key][label] for key, label in names)

    def cost(self, names: Iterable[tuple[str, str]]) -> int:
        return sum(self.burden[key] for key, _ in names)

    def _build(self) -> None:
        column = {name: i for i, name in enumerate(self.names)}
        first_group = len(self.names)
        entries: list[tuple[int, int, float]] = []
        upper: list[float] = []
        # A group is complete only if all its names are used.
        for g, names in enumerate(self.members.values()):
            for name in names:
                entries += [(len(upper), first_group + g, 1.0), (len(upper), column[name], -1.0)]
                upper.append(0.0)
        # A key gets at most one label.
        by_key: dict[str, list[int]] = defaultdict(list)
        for (key, _), i in column.items():
            by_key[key].append(i)
        for columns in by_key.values():
            if len(columns) > 1:
                entries += [(len(upper), i, 1.0) for i in columns]
                upper.append(1.0)
        entries += [(len(upper), i, float(self.errors([n]))) for n, i in column.items()]
        upper.append(float(self.max_known_errors))

        shape = (len(upper), first_group + len(self.members))
        rows, columns_, values = zip(*entries, strict=True)
        matrix = coo_array((values, (rows, columns_)), shape=shape).tocsr()
        self._limits = LinearConstraint(matrix, ub=np.array(upper))
        self._count = np.r_[np.zeros(first_group), np.ones(len(self.members))]
        self._objective = np.r_[
            np.array([self.burden[key] for key, _ in self.names], dtype=float),
            np.zeros(len(self.members)),
        ]

    def solve_curve(self, first_target: int | None, deadline: float) -> list[dict[str, Any]]:
        points = {0: self._point(0, set())}
        top = len(self.members)
        for target in range(top + 1, self.n_groups + 1):
            points[target] = _impossible(target)
        if first_target is not None and 0 < first_target <= top:
            points[first_target] = self._solve(first_target, deadline)
        if top and top not in points:
            points[top] = self._solve(top, deadline)

        # The curve never falls, so a stretch with equal ends needs no more solving.
        known = sorted(t for t in points if t <= top)
        stretches = list(zip(known, known[1:], strict=False))
        while stretches:
            low, high = stretches.pop()
            if high - low < 2:
                continue
            a, b = points[low], points[high]
            if a["status"] == "impossible":
                for target in range(low + 1, high):
                    points[target] = _impossible(target)
            elif a["minimum"] is not None and a["minimum"] == b["minimum"]:
                for target in range(low + 1, high):
                    points[target] = {**b, "target": target}
            else:
                middle = (low + high) // 2
                points[middle] = self._solve(middle, deadline)
                stretches += [(low, middle), (middle, high)]
        curve = [points[target] for target in range(self.n_groups + 1)]
        _tighten(curve)
        return curve

    def _solve(self, target: int, deadline: float) -> dict[str, Any]:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return _unresolved(target, 0, None)
        result = milp(
            self._objective,
            integrality=np.ones_like(self._objective),
            bounds=(0, 1),
            constraints=[self._limits, LinearConstraint(self._count, lb=target)],
            options={"time_limit": remaining, "mip_rel_gap": 0.0},
        )
        if result.status == 2:
            return _impossible(target)
        point = None
        if result.x is not None:
            chosen = result.x[len(self.names) :] > 0.5
            groups = zip(self.members.values(), chosen, strict=True)
            done = [names for names, used in groups if used]
            point = self._point(target, set().union(*done))
        bound = result.mip_dual_bound
        at_least = max(0, math.ceil(bound - 1e-6)) if bound is not None else 0
        # Trust the solver only as far as its answer checks out on the table itself.
        if point is not None and self._valid(point) and at_least >= point["minimum"]:
            return point
        at_most = point["minimum"] if point is not None and self._valid(point) else None
        return _unresolved(target, at_least, at_most)

    def _valid(self, point: dict[str, Any]) -> bool:
        return (
            len(point["groups_met"]) >= point["target"]
            and point["known_errors"] <= self.max_known_errors
            and len(point["required_keys"]) == len(set(point["required_keys"]))
        )

    def _point(self, target: int, names: set[tuple[str, str]]) -> dict[str, Any]:
        keys = {key for key, _ in names}
        return {
            "target": target,
            "status": "exact",
            "minimum": self.cost(names),
            "known_errors": self.errors(names),
            "groups_met": sorted(g for g, needed in self.members.items() if needed <= names),
            "outside_rows_named": sorted(r for r, key in self.outsiders.items() if key in keys),
            "required_keys": sorted(key for key, _ in names),
            "at_least": None,
            "at_most": None,
        }


def _blank(target: int, status: str) -> dict[str, Any]:
    return {
        "target": target,
        "status": status,
        "minimum": None,
        "known_errors": None,
        "groups_met": [],
        "outside_rows_named": [],
        "required_keys": [],
        "at_least": None,
        "at_most": None,
    }


def _impossible(target: int) -> dict[str, Any]:
    return _blank(target, "impossible")


def _unresolved(target: int, at_least: int, at_most: int | None) -> dict[str, Any]:
    return {**_blank(target, "unresolved"), "at_least": at_least, "at_most": at_most}


def _tighten(curve: list[dict[str, Any]]) -> None:
    """Completing more groups never costs less, so solved points bound their neighbours."""
    low = 0
    for point in curve:
        if point["status"] == "unresolved":
            low = point["at_least"] = max(low, point["at_least"])
        elif point["minimum"] is not None:
            low = point["minimum"]
    above: dict[str, Any] | None = None
    high: int | None = None
    for point in reversed(curve):
        if point["status"] == "unresolved" and above and point["at_least"] == above["minimum"]:
            point.update({**above, "target": point["target"]})
        elif point["status"] == "unresolved":
            options = [x for x in (high, point["at_most"]) if x is not None]
            high = point["at_most"] = min(options) if options else None
        elif point["minimum"] is not None:
            above, high = point, point["minimum"]
